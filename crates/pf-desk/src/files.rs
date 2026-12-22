//! Files from one farm computer to another, straight between them.
//!
//! `give` serves one folder (read only) on a port for a while; `take` copies a file or a
//! folder from it over several connections at once, a big file in parts side by side. Every
//! piece is sealed with the desk key (ChaCha20-Poly1305, a counter per direction), so a piece
//! that was changed on the way, lost or replayed stops the copy; a file is done only when all
//! its bytes came that way.
//!
//! On the wire: the client opens with 16 random bytes; then frames both ways, each a 4-byte
//! length and a sealed body. Requests are JSON: `{"op":"list","path":..}` answers the files
//! under a path, `{"op":"get","path":..,"offset":..,"len":..}` answers the bytes in frames of
//! up to 1 MiB and an empty frame at the end.

use anyhow::{bail, Context, Result};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::hkdf;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PIECE: usize = 1 << 20;
const MAX_FRAME: usize = PIECE + 64;
/// A file bigger than this is fetched in parts side by side.
const PART: u64 = 16 << 20;

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn dir_key(desk: &[u8; 32], hello: &[u8; 16], dir: u8) -> LessSafeKey {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"pentaframe desk files v1").extract(desk);
    let d = [dir];
    let info = [&hello[..], &d[..]];
    let okm = prk.expand(&info, Len(32)).expect("hkdf");
    let mut k = [0u8; 32];
    okm.fill(&mut k).expect("hkdf");
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &k).expect("key"))
}

/// One sealed connection.
struct Wire {
    s: TcpStream,
    send_key: LessSafeKey,
    recv_key: LessSafeKey,
    sent: u64,
    got: u64,
}

fn nonce(n: u64) -> Nonce {
    let mut b = [0u8; 12];
    b[4..].copy_from_slice(&n.to_be_bytes());
    Nonce::assume_unique_for_key(b)
}

impl Wire {
    fn client(addr: &str, desk: &[u8; 32]) -> Result<Wire> {
        let mut s = TcpStream::connect(addr).with_context(|| format!("connecting to {addr}"))?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(60)))?;
        let mut hello = [0u8; 16];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut hello).expect("random");
        s.write_all(&hello)?;
        Ok(Wire { s, send_key: dir_key(desk, &hello, 1), recv_key: dir_key(desk, &hello, 2), sent: 0, got: 0 })
    }

    fn server(mut s: TcpStream, desk: &[u8; 32]) -> Result<Wire> {
        s.set_read_timeout(Some(Duration::from_secs(60)))?;
        let mut hello = [0u8; 16];
        s.read_exact(&mut hello)?;
        Ok(Wire { s, send_key: dir_key(desk, &hello, 2), recv_key: dir_key(desk, &hello, 1), sent: 0, got: 0 })
    }

    fn send(&mut self, data: &[u8]) -> Result<()> {
        self.sent += 1;
        let mut body = data.to_vec();
        let tag = self.send_key.seal_in_place_separate_tag(nonce(self.sent), Aad::empty(), &mut body).expect("seal");
        body.extend(tag.as_ref());
        self.s.write_all(&(body.len() as u32).to_be_bytes())?;
        self.s.write_all(&body)?;
        Ok(())
    }

    fn recv(&mut self) -> Result<Vec<u8>> {
        let mut len = [0u8; 4];
        self.s.read_exact(&mut len)?;
        let len = u32::from_be_bytes(len) as usize;
        if !(16..=MAX_FRAME).contains(&len) {
            bail!("bad frame size {len}");
        }
        let mut body = vec![0u8; len];
        self.s.read_exact(&mut body)?;
        self.got += 1;
        let plain = self
            .recv_key
            .open_in_place(nonce(self.got), Aad::empty(), &mut body)
            .map_err(|_| anyhow::anyhow!("a piece did not open with the desk key (changed on the way or a wrong key)"))?;
        Ok(plain.to_vec())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Entry {
    /// Relative to the path asked for ("" for the file itself).
    pub path: String,
    pub size: u64,
    pub dir: bool,
    pub mode: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Req {
    List { path: String },
    Get { path: String, offset: u64, len: u64 },
}

/// A path asked for, inside the root (no "..", no absolute paths, no links out).
fn inside(root: &Path, rel: &str) -> Result<PathBuf> {
    let rel = Path::new(rel.trim_start_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        bail!("not allowed: {}", rel.display());
    }
    let p = root.join(rel).canonicalize().with_context(|| format!("no such file: {}", rel.display()))?;
    if !p.starts_with(root) {
        bail!("outside the shared folder: {}", rel.display());
    }
    Ok(p)
}

fn mode_of(m: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o7777
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        0o644
    }
}

fn list(root: &Path, rel: &str) -> Result<Vec<Entry>> {
    let top = inside(root, rel)?;
    let meta = std::fs::metadata(&top)?;
    if !meta.is_dir() {
        return Ok(vec![Entry { path: String::new(), size: meta.len(), dir: false, mode: mode_of(&meta) }]);
    }
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(d) = stack.pop() {
        let mut items: Vec<_> = std::fs::read_dir(top.join(&d))?.flatten().collect();
        items.sort_by_key(|e| e.file_name());
        for e in items {
            // Links are left out: they could point outside the folder.
            let m = std::fs::symlink_metadata(e.path())?;
            if m.file_type().is_symlink() {
                continue;
            }
            let rp = d.join(e.file_name());
            let path = rp.to_string_lossy().to_string();
            if m.is_dir() {
                out.push(Entry { path, size: 0, dir: true, mode: mode_of(&m) });
                stack.push(rp);
            } else if m.is_file() {
                out.push(Entry { path, size: m.len(), dir: false, mode: mode_of(&m) });
            }
        }
    }
    Ok(out)
}

fn handle(s: TcpStream, root: &Path, desk: &[u8; 32]) -> Result<()> {
    let mut w = Wire::server(s, desk)?;
    loop {
        let req = match w.recv() {
            Ok(r) => r,
            Err(_) => return Ok(()),
        };
        match serde_json::from_slice::<Req>(&req)? {
            Req::List { path } => {
                let ans = match list(root, &path) {
                    Ok(l) => serde_json::json!({ "ok": l }),
                    Err(e) => serde_json::json!({ "error": format!("{e:#}") }),
                };
                w.send(&serde_json::to_vec(&ans)?)?;
            }
            Req::Get { path, offset, len } => {
                let p = inside(root, &path)?;
                let mut f = std::fs::File::open(&p)?;
                std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(offset))?;
                let mut left = len;
                let mut buf = vec![0u8; PIECE];
                while left > 0 {
                    let n = f.read(&mut buf[..(left.min(PIECE as u64) as usize)])?;
                    if n == 0 {
                        bail!("{path} got shorter while it was sent");
                    }
                    w.send(&buf[..n])?;
                    left -= n as u64;
                }
                w.send(&[])?;
            }
        }
    }
}

/// Serves `root` (read only) on `bind` until `secs` have passed.
pub fn give(bind: &str, root: &Path, desk: &[u8; 32], secs: u64) -> Result<()> {
    let root = root.canonicalize().with_context(|| format!("no such folder: {}", root.display()))?;
    let l = TcpListener::bind(bind).with_context(|| format!("listening on {bind}"))?;
    l.set_nonblocking(true)?;
    let end = Instant::now() + Duration::from_secs(secs);
    let desk = *desk;
    eprintln!("pf-desk: giving {} on {bind} for {secs} s", root.display());
    while Instant::now() < end {
        match l.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false)?;
                let root = root.clone();
                std::thread::spawn(move || {
                    if let Err(e) = handle(s, &root, &desk) {
                        eprintln!("pf-desk: {e:#}");
                    }
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// What a copy did.
#[derive(Debug, Default, Serialize)]
pub struct Copied {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub secs: f64,
}

struct Job {
    file: usize,
    offset: u64,
    len: u64,
}

/// Copies `path` from a computer that gives to `dest` here, over `parallel` connections.
/// A folder lands as `dest/<its name>`, a file as `dest/<its name>` (or `dest` itself when
/// `dest` is not a folder).
pub fn take(addr: &str, desk: &[u8; 32], path: &str, dest: &Path, parallel: usize) -> Result<Copied> {
    let started = Instant::now();
    let mut w = Wire::client(addr, desk)?;
    w.send(&serde_json::to_vec(&Req::List { path: path.into() })?)?;
    let ans: serde_json::Value = serde_json::from_slice(&w.recv()?)?;
    if let Some(e) = ans["error"].as_str() {
        bail!("{e}");
    }
    let entries: Vec<Entry> = serde_json::from_value(ans["ok"].clone())?;
    let name = Path::new(path.trim_end_matches('/')).file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "files".into());
    let single = entries.len() == 1 && entries[0].path.is_empty();
    let base = if dest.is_dir() { dest.join(&name) } else { dest.to_path_buf() };
    if !single {
        std::fs::create_dir_all(&base)?;
    }
    let mut out = Copied::default();
    let mut files: Vec<(String, PathBuf, PathBuf, &Entry)> = Vec::new();
    for e in &entries {
        let to = if single { base.clone() } else { base.join(&e.path) };
        let from = if e.path.is_empty() { path.to_string() } else { format!("{}/{}", path.trim_end_matches('/'), e.path) };
        if e.dir {
            std::fs::create_dir_all(&to)?;
            out.folders += 1;
        } else {
            if let Some(p) = to.parent() {
                std::fs::create_dir_all(p)?;
            }
            // A new file next to the place, renamed when complete.
            let mut part = to.clone().into_os_string();
            part.push(".pf-part");
            let part = PathBuf::from(part);
            std::fs::File::create(&part)?.set_len(e.size)?;
            files.push((from, part, to, e));
        }
    }
    let mut jobs = Vec::new();
    for (i, (_, _, _, e)) in files.iter().enumerate() {
        let mut off = 0;
        loop {
            let len = (e.size - off).min(PART);
            jobs.push(Job { file: i, offset: off, len });
            off += len;
            if off >= e.size {
                break;
            }
        }
    }
    let jobs = Arc::new(Mutex::new(jobs.into_iter().rev().collect::<Vec<_>>()));
    let bytes = Arc::new(AtomicU64::new(0));
    let targets: Arc<Vec<(String, PathBuf)>> = Arc::new(files.iter().map(|(f, p, _, _)| (f.clone(), p.clone())).collect());
    let mut workers = Vec::new();
    drop(w);
    for _ in 0..parallel.clamp(1, 16) {
        let (jobs, bytes, targets, desk, addr) = (jobs.clone(), bytes.clone(), targets.clone(), *desk, addr.to_string());
        workers.push(std::thread::spawn(move || -> Result<()> {
            let mut w = Wire::client(&addr, &desk)?;
            loop {
                let Some(j) = jobs.lock().unwrap().pop() else { return Ok(()) };
                let (from, to) = &targets[j.file];
                w.send(&serde_json::to_vec(&Req::Get { path: from.clone(), offset: j.offset, len: j.len })?)?;
                let f = std::fs::OpenOptions::new().write(true).open(to)?;
                let mut at = j.offset;
                loop {
                    let piece = w.recv()?;
                    if piece.is_empty() {
                        break;
                    }
                    write_at(&f, &piece, at)?;
                    at += piece.len() as u64;
                    bytes.fetch_add(piece.len() as u64, Ordering::Relaxed);
                }
                if at != j.offset + j.len {
                    bail!("{from}: {} bytes came instead of {}", at - j.offset, j.len);
                }
            }
        }));
    }
    for w in workers {
        w.join().map_err(|_| anyhow::anyhow!("a copy thread stopped"))??;
    }
    for (_, part, to, e) in &files {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(part, std::fs::Permissions::from_mode(e.mode))?;
        }
        std::fs::rename(part, to)?;
        out.files += 1;
    }
    out.bytes = bytes.load(Ordering::Relaxed);
    out.secs = started.elapsed().as_secs_f64();
    Ok(out)
}

#[cfg(unix)]
fn write_at(f: &std::fs::File, data: &[u8], at: u64) -> Result<()> {
    use std::os::unix::fs::FileExt;
    f.write_all_at(data, at)?;
    Ok(())
}

#[cfg(not(unix))]
fn write_at(f: &std::fs::File, data: &[u8], at: u64) -> Result<()> {
    use std::os::windows::fs::FileExt;
    let mut done = 0;
    while done < data.len() {
        done += f.seek_write(&data[done..], at + done as u64)?;
    }
    Ok(())
}
