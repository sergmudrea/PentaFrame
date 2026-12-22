//! The two programs of the desk on Linux:
//!
//! * `serve`: on every computer that takes input; opens lane packets and presses them.
//! * `share`: on the computer whose mouse and keyboard drive the row.

use crate::capture::{self, Kind, EV_ABS, EV_KEY, EV_REL, EV_SYN};
use crate::lane::{Event, Receiver, Sender, MAX_PACKET};
use crate::layout::{accel, Row, Screen};
use crate::uinput::Injector;
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::net::UdpSocket;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

/// Held keys are let go when nothing has come for this long (the sender is gone).
const STALE: Duration = Duration::from_millis(1500);
const KEY_SCROLLLOCK: u16 = 70;

/// A touchpad: units to pixels, the last finger position, whether a finger is on it.
type Pad = (f64, Option<(i32, i32)>, bool);

/// Takes the lane's packets on `bind` and presses them here, until killed.
pub fn serve(bind: &str, key: &[u8; 32]) -> Result<()> {
    let sock = UdpSocket::bind(bind).with_context(|| format!("listening on {bind}"))?;
    sock.set_read_timeout(Some(Duration::from_millis(300)))?;
    let mut inj = Injector::new()?;
    let mut rx = Receiver::new(key);
    let mut last = Instant::now();
    let mut buf = [0u8; MAX_PACKET + 1];
    eprintln!("pf-desk: taking input on {bind}");
    loop {
        match sock.recv_from(&mut buf) {
            Ok((n, _)) => {
                if let Some(events) = rx.open(&buf[..n]) {
                    last = Instant::now();
                    for e in events {
                        if let Err(e) = inj.apply(e) {
                            eprintln!("pf-desk: {e:#}");
                        }
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
        if inj.holding() && last.elapsed() > STALE {
            inj.release_all()?;
        }
    }
}

struct Again {
    at: Instant,
    packet: Vec<u8>,
    to: String,
}

struct Share {
    row: Row,
    inputs: Vec<capture::Input>,
    local: Injector,
    tx: Sender,
    sock: UdpSocket,
    again: Vec<Again>,
    keys: BTreeSet<u16>,
    buttons: BTreeSet<u16>,
    speed: f64,
}

impl Share {
    fn remote(&self) -> Option<String> {
        self.row.screens[self.row.spot.screen].addr.clone()
    }

    /// Sends events to whoever has the pointer (here or there).
    fn deliver(&mut self, events: &[Event]) -> Result<()> {
        match self.remote() {
            None => {
                for &e in events {
                    self.local.apply(e)?;
                }
            }
            Some(to) => self.send(&to, events)?,
        }
        Ok(())
    }

    fn send(&mut self, to: &str, events: &[Event]) -> Result<()> {
        let must = events.iter().any(Event::must_arrive);
        let now = Instant::now();
        for p in self.tx.seal_all(events) {
            let _ = self.sock.send_to(&p, to);
            // Repeats of the same packet: the receiver drops copies, a lost one is covered.
            if must {
                self.again.push(Again { at: now + Duration::from_millis(8), packet: p.clone(), to: to.into() });
                self.again.push(Again { at: now + Duration::from_millis(24), packet: p, to: to.into() });
            } else {
                self.again.retain(|a| a.at > now || a.to != to);
                self.again.push(Again { at: now + Duration::from_millis(24), packet: p, to: to.into() });
            }
        }
        Ok(())
    }

    fn keyboards(&mut self, grab: bool) {
        for i in self.inputs.iter_mut().filter(|i| i.kind == Kind::Keyboard) {
            if let Err(e) = i.grab(grab) {
                eprintln!("pf-desk: {e:#}");
            }
        }
    }

    /// The pointer went to another screen.
    fn moved_to(&mut self, from: usize) -> Result<()> {
        if let Some(addr) = self.row.screens[from].addr.clone() {
            self.send(&addr, &[Event::ReleaseAll])?;
        }
        let remote = self.remote().is_some();
        self.keyboards(remote);
        let s = &self.row.screens[self.row.spot.screen];
        eprintln!("pf-desk: the pointer is on {} now", s.name);
        Ok(())
    }

    fn pointer(&mut self) -> Result<()> {
        let (x, y) = self.row.abs();
        self.deliver(&[Event::Abs { x, y }])
    }
}

fn absinfo(fd: &std::os::fd::OwnedFd, axis: u32) -> Option<(i32, i32)> {
    let mut info = [0i32; 6];
    // EVIOCGABS(axis) = _IOR('E', 0x40 + axis, struct input_absinfo)
    let req = (0x8000_0000u32 | (24 << 16) | (0x45 << 8) | (0x40 + axis)) as libc::c_ulong;
    // SAFETY: EVIOCGABS fills 6 ints.
    let r = unsafe { libc::ioctl(fd.as_raw_fd(), req as _, info.as_mut_ptr()) };
    (r >= 0 && info[2] > info[1]).then_some((info[1], info[2]))
}

/// Drives the row `screens` with this computer's mouse and keyboard until killed.
/// Scroll Lock jumps to the next screen.
pub fn share(screens: Vec<Screen>, key: &[u8; 32], speed: f64) -> Result<()> {
    let inputs = capture::find()?;
    for i in &inputs {
        eprintln!("pf-desk: {} ({:?}, {})", i.name, i.kind, i.path);
    }
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    let mut sh = Share {
        row: Row::new(screens),
        inputs,
        local: Injector::new()?,
        tx: Sender::new(key),
        sock,
        again: Vec::new(),
        keys: BTreeSet::new(),
        buttons: BTreeSet::new(),
        speed,
    };
    // Touchpads: their units to pixels.
    let local_w = sh.row.screens[sh.row.local()].w as f64;
    let mut pads: Vec<Option<Pad>> = sh
        .inputs
        .iter()
        .map(|i| (i.kind == Kind::Touchpad).then(|| (absinfo(&i.fd, 0).map(|(a, b)| local_w * 0.6 / (b - a) as f64).unwrap_or(0.5), None, false)))
        .collect();
    for i in sh.inputs.iter_mut().filter(|i| i.kind != Kind::Keyboard) {
        i.grab(true)?;
    }
    sh.pointer()?;
    let mut last_ping = Instant::now();
    loop {
        let now = Instant::now();
        let due = sh.again.iter().map(|a| a.at).min();
        let timeout = due.map(|d| d.saturating_duration_since(now).as_millis() as i32).unwrap_or(250).clamp(0, 250);
        let mut fds: Vec<libc::pollfd> = sh.inputs.iter().map(|i| libc::pollfd { fd: i.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        // SAFETY: poll over our own fds.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout) };
        let now = Instant::now();
        let (ready, later): (Vec<_>, Vec<_>) = std::mem::take(&mut sh.again).into_iter().partition(|a| a.at <= now);
        sh.again = later;
        for a in ready {
            let _ = sh.sock.send_to(&a.packet, &a.to);
        }
        if sh.remote().is_some() && last_ping.elapsed() > Duration::from_millis(500) {
            if let Some(to) = sh.remote() {
                let p = sh.tx.seal_all(&[Event::Ping]);
                for p in p {
                    let _ = sh.sock.send_to(&p, &to);
                }
            }
            last_ping = Instant::now();
        }
        for idx in 0..sh.inputs.len() {
            if fds[idx].revents & libc::POLLIN == 0 {
                continue;
            }
            let kind = sh.inputs[idx].kind;
            let events = sh.inputs[idx].read();
            let (mut dx, mut dy) = (0.0f64, 0.0f64);
            let mut out: Vec<Event> = Vec::new();
            for (t, code, value) in events {
                match (kind, t) {
                    (Kind::Mouse, EV_REL) => match code {
                        0 => dx += value as f64,
                        1 => dy += value as f64,
                        8 => out.push(Event::Wheel { v: value.clamp(-127, 127) as i8, h: 0 }),
                        6 => out.push(Event::Wheel { v: 0, h: value.clamp(-127, 127) as i8 }),
                        _ => {}
                    },
                    (Kind::Touchpad, EV_ABS) if code == 0 || code == 1 => {
                        if let Some((scale, last, touching)) = pads[idx].as_mut() {
                            let mut p = last.unwrap_or((i32::MIN, i32::MIN));
                            if code == 0 {
                                if *touching && p.0 != i32::MIN {
                                    dx += (value - p.0) as f64 * *scale;
                                }
                                p.0 = value;
                            } else {
                                if *touching && p.1 != i32::MIN {
                                    dy += (value - p.1) as f64 * *scale;
                                }
                                p.1 = value;
                            }
                            *last = Some(p);
                        }
                    }
                    (Kind::Touchpad, EV_KEY) if code == 330 => {
                        if let Some((_, last, touching)) = pads[idx].as_mut() {
                            *touching = value != 0;
                            *last = None;
                        }
                    }
                    (Kind::Mouse | Kind::Touchpad, EV_KEY) if (272..=276).contains(&code) && value != 2 => {
                        if value == 1 {
                            sh.buttons.insert(code);
                        } else {
                            sh.buttons.remove(&code);
                        }
                        out.push(Event::Button { code, down: value == 1 });
                    }
                    (Kind::Keyboard, EV_KEY) if value != 2 => {
                        if value == 1 {
                            sh.keys.insert(code);
                        } else {
                            sh.keys.remove(&code);
                        }
                        if code == KEY_SCROLLLOCK {
                            // The hotkey: on its release, with nothing else held.
                            if value == 0 && sh.keys.is_empty() && sh.buttons.is_empty() {
                                let from = sh.row.spot.screen;
                                sh.row.next();
                                sh.moved_to(from)?;
                                sh.pointer()?;
                            }
                        } else if sh.remote().is_some() {
                            out.push(Event::Key { code, down: value == 1 });
                        }
                    }
                    (_, EV_SYN) => {}
                    _ => {}
                }
            }
            if dx != 0.0 || dy != 0.0 {
                let may_cross = sh.keys.is_empty() && sh.buttons.is_empty();
                let from = sh.row.spot.screen;
                let (ax, ay) = (accel(dx, sh.speed), accel(dy, sh.speed));
                if sh.row.step(ax, ay, may_cross) {
                    sh.moved_to(from)?;
                }
                sh.pointer()?;
            }
            if !out.is_empty() {
                sh.deliver(&out)?;
            }
        }
    }
}
