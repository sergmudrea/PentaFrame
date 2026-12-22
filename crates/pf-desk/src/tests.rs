use crate::keys::*;
use crate::lane::*;
use crate::layout::*;

fn key() -> [u8; 32] {
    parse_key(&new_key()).unwrap()
}

fn all_events() -> Vec<Event> {
    vec![
        Event::Abs { x: 0, y: 65535 },
        Event::Rel { dx: -300, dy: 12 },
        Event::Button { code: BTN_LEFT, down: true },
        Event::Key { code: 30, down: false },
        Event::Wheel { v: -3, h: 2 },
        Event::Ping,
        Event::ReleaseAll,
    ]
}

#[test]
fn packets_open_with_the_key_once() {
    let k = key();
    let mut tx = Sender::new(&k);
    let mut rx = Receiver::new(&k);
    let events = all_events();
    let (p, rest) = tx.seal(&events);
    assert!(rest.is_empty());
    assert_eq!(rx.open(&p).unwrap(), all_events());
    // The same packet again (a repeat or a replay) is dropped.
    assert!(rx.open(&p).is_none());
}

#[test]
fn forged_and_foreign_packets_are_dropped() {
    let k = key();
    let mut tx = Sender::new(&k);
    let (mut p, _) = tx.seal(&[Event::Key { code: 30, down: true }]);
    let mut other = Receiver::new(&key());
    assert!(other.open(&p).is_none(), "another farm's key");
    let mut rx = Receiver::new(&k);
    let last = p.len() - 1;
    p[last] ^= 1;
    assert!(rx.open(&p).is_none(), "a changed byte");
    p[last] ^= 1;
    p[HEADER - 1] ^= 1;
    assert!(rx.open(&p).is_none(), "a changed number");
    assert!(rx.open(b"PFD\x01\x01short").is_none());
}

#[test]
fn late_packets_inside_the_window_count_once() {
    let k = key();
    let mut tx = Sender::new(&k);
    let mut rx = Receiver::new(&k);
    let ps: Vec<_> = (0..200).map(|i| tx.seal(&[Event::Abs { x: i, y: i }]).0).collect();
    assert!(rx.open(&ps[100]).is_some());
    assert!(rx.open(&ps[90]).is_some(), "a little late is fine");
    assert!(rx.open(&ps[90]).is_none());
    assert!(rx.open(&ps[199]).is_some());
    assert!(rx.open(&ps[10]).is_none(), "too old");
}

#[test]
fn many_events_split_into_packets() {
    let k = key();
    let mut tx = Sender::new(&k);
    let mut rx = Receiver::new(&k);
    let (events, skipped) = type_text(&"Hello, World! ".repeat(40));
    assert_eq!(skipped, 0);
    let ps = tx.seal_all(&events);
    assert!(ps.len() > 1 && ps.iter().all(|p| p.len() <= MAX_PACKET));
    let got: Vec<Event> = ps.iter().flat_map(|p| rx.open(p).unwrap()).collect();
    assert_eq!(got, events);
}

#[test]
fn keys_type_text_and_combos() {
    assert_eq!(key_of('a'), Some((30, false)));
    assert_eq!(key_of('Q'), Some((16, true)));
    assert_eq!(key_of('?'), Some((53, true)));
    assert_eq!(key_of('ж'), None);
    let (ev, skipped) = type_text("Aж");
    assert_eq!(skipped, 1);
    assert_eq!(
        ev,
        [Event::Key { code: 42, down: true }, Event::Key { code: 30, down: true }, Event::Key { code: 30, down: false }, Event::Key { code: 42, down: false }]
    );
    let c = combo("ctrl+alt+t").unwrap();
    assert_eq!(c.first(), Some(&Event::Key { code: 29, down: true }));
    assert_eq!(c.last(), Some(&Event::Key { code: 29, down: false }));
    assert!(combo("ctrl+nothing").is_none());
}

#[test]
fn keys_parse() {
    assert!(parse_key("00").is_err());
    assert!(parse_key(&"zz".repeat(32)).is_err());
    assert_eq!(parse_key(&"ab".repeat(32)).unwrap(), [0xab; 32]);
}

fn row() -> Row {
    Row::new(parse_row("local:1000x500,tiny2@10.0.0.2:51850:2000x1000", (0, 0)).unwrap())
}

#[test]
fn the_pointer_walks_across_the_edge_and_back() {
    let mut r = row();
    assert_eq!(r.spot.screen, 0);
    assert!(!r.step(400.0, 0.0, true));
    assert!(r.step(200.0, -125.0, true), "crossed to the right");
    assert_eq!(r.spot.screen, 1);
    // y keeps its share of the height: 125/500 → 250/1000.
    assert!((r.spot.y - 250.0).abs() < 1.0, "{:?}", r.spot);
    assert!(r.spot.x < 200.0);
    assert!(r.step(-1000.0, 0.0, true), "back");
    assert_eq!(r.spot.screen, 0);
}

#[test]
fn a_held_key_keeps_the_pointer_on_its_screen() {
    let mut r = row();
    assert!(!r.step(5000.0, 0.0, false));
    assert_eq!(r.spot.screen, 0);
    assert_eq!(r.spot.x, 999.0);
    assert_eq!(r.abs().0, 65535);
}

#[test]
fn the_row_wraps_with_the_hotkey_and_ends_at_the_edges() {
    let mut r = row();
    assert!(!r.step(-5000.0, 0.0, true), "nothing on the left");
    r.next();
    assert_eq!(r.spot.screen, 1);
    assert_eq!(r.abs(), (32784, 32800));
    r.next();
    assert_eq!(r.spot.screen, 0);
}

#[test]
fn rows_parse() {
    let r = parse_row("a@1.2.3.4:5:800x600, local ,b@[fd00::1]:7:1024x768", (1920, 1080)).unwrap();
    assert_eq!(r[1], Screen { name: "local".into(), addr: None, w: 1920, h: 1080 });
    assert_eq!(r[2].addr.as_deref(), Some("[fd00::1]:7"));
    assert!(parse_row("local", (1, 1)).is_err());
    assert!(parse_row("a@1:2:800x600", (1, 1)).is_err(), "no local");
    assert!(parse_row("local,local,a@1:2:800x600", (800, 600)).is_err());
    assert!(parse_row("local,a@1:2:5x5", (800, 600)).is_err());
}

#[test]
fn acceleration_is_gentle() {
    assert_eq!(accel(1.0, 1.0), 1.0);
    assert_eq!(accel(-2.0, 1.0), -2.0);
    assert!(accel(20.0, 1.0) > 20.0 && accel(20.0, 1.0) < 60.0);
    assert!(accel(1000.0, 1.0) <= 3000.0);
}

#[test]
fn files_copy_between_two_places() {
    use std::io::Write;
    let base = std::env::temp_dir().join(format!("pf-desk-test-{}", std::process::id()));
    let src = base.join("src/project");
    let dst = base.join("dst");
    std::fs::create_dir_all(src.join("sub/deeper")).unwrap();
    std::fs::create_dir_all(&dst).unwrap();
    std::fs::write(src.join("a.txt"), "alpha").unwrap();
    std::fs::write(src.join("empty"), "").unwrap();
    let mut big = std::fs::File::create(src.join("sub/big.bin")).unwrap();
    let chunk: Vec<u8> = (0..=255u8).cycle().take(1 << 20).collect();
    for _ in 0..40 {
        big.write_all(&chunk).unwrap(); // 40 MiB: three parts side by side
    }
    for i in 0..50 {
        std::fs::write(src.join(format!("sub/deeper/f{i}")), format!("file {i}")).unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", src.join("link-out")).unwrap();
    let k = key();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let root = base.join("src");
    let addr = format!("127.0.0.1:{port}");
    let a2 = addr.clone();
    std::thread::spawn(move || crate::files::give(&a2, &root, &k, 30).unwrap());
    std::thread::sleep(std::time::Duration::from_millis(300));
    let done = crate::files::take(&addr, &k, "project", &dst, 4).unwrap();
    assert_eq!(done.files, 53);
    assert_eq!(done.bytes, 40 * (1 << 20) + 5 + (0..50).map(|i| format!("file {i}").len() as u64).sum::<u64>());
    let got = dst.join("project");
    assert_eq!(std::fs::read_to_string(got.join("a.txt")).unwrap(), "alpha");
    assert_eq!(std::fs::read(got.join("sub/big.bin")).unwrap(), std::fs::read(src.join("sub/big.bin")).unwrap());
    assert_eq!(std::fs::read_to_string(got.join("sub/deeper/f49")).unwrap(), "file 49");
    assert!(!got.join("link-out").exists(), "links are left out");
    assert!(!std::fs::read_dir(got.join("sub")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".pf-part")));
    // A single file into a folder; a wrong key and a path outside are refused.
    crate::files::take(&addr, &k, "project/a.txt", &dst, 2).unwrap();
    assert_eq!(std::fs::read_to_string(dst.join("a.txt")).unwrap(), "alpha");
    assert!(crate::files::take(&addr, &key(), "project", &base.join("x"), 1).is_err());
    assert!(crate::files::take(&addr, &k, "../src/project", &dst, 1).is_err());
    assert!(crate::files::take(&addr, &k, "/etc/passwd", &dst, 1).is_err());
    let _ = std::fs::remove_dir_all(&base);
}
