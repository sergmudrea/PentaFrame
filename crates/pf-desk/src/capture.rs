//! This computer's physical mice, touchpads and keyboards (/dev/input), read and, while the
//! desk drives them, taken from the system (EVIOCGRAB). If the desk stops for any reason, the
//! kernel gives them back by itself.

use anyhow::{bail, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_REL: u16 = 2;
pub const EV_ABS: u16 = 3;
const KEY_A: usize = 30;
const BTN_LEFT: usize = 272;
const BTN_TOUCH: usize = 330;
const REL_X: usize = 0;
const ABS_X: usize = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    Mouse,
    Touchpad,
}

pub struct Input {
    pub fd: OwnedFd,
    pub kind: Kind,
    pub name: String,
    pub path: String,
    grabbed: bool,
}

fn ioc_read(nr: u32, len: usize) -> libc::c_ulong {
    (0x8000_0000u32 | ((len as u32) << 16) | (0x45 << 8) | nr) as libc::c_ulong
}

fn bits(fd: &OwnedFd, ev: u32, len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    // SAFETY: EVIOCGBIT fills at most len bytes of buf.
    let r = unsafe { libc::ioctl(fd.as_raw_fd(), ioc_read(0x20 + ev, len) as _, buf.as_mut_ptr()) };
    if r < 0 {
        buf.clear();
    }
    buf
}

fn has(b: &[u8], bit: usize) -> bool {
    b.get(bit / 8).is_some_and(|x| x & (1 << (bit % 8)) != 0)
}

fn name_of(fd: &OwnedFd) -> String {
    let mut buf = [0u8; 256];
    // SAFETY: EVIOCGNAME writes at most 256 bytes.
    let r = unsafe { libc::ioctl(fd.as_raw_fd(), ioc_read(0x06, 256) as _, buf.as_mut_ptr()) };
    if r <= 0 {
        return String::new();
    }
    String::from_utf8_lossy(&buf[..(r as usize).saturating_sub(1)]).trim_end_matches('\0').to_string()
}

/// What a device is, from what it can send.
pub fn classify(keys: &[u8], rels: &[u8], abs: &[u8]) -> Option<Kind> {
    if has(rels, REL_X) && has(keys, BTN_LEFT) {
        return Some(Kind::Mouse);
    }
    if has(abs, ABS_X) && has(keys, BTN_TOUCH) && !has(keys, KEY_A) {
        return Some(Kind::Touchpad);
    }
    if has(keys, KEY_A) {
        return Some(Kind::Keyboard);
    }
    None
}

/// Every physical keyboard, mouse and touchpad (not the desk's own devices).
pub fn find() -> Result<Vec<Input>> {
    let mut out = Vec::new();
    let mut paths: Vec<_> = std::fs::read_dir("/dev/input")?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event")))
        .collect();
    paths.sort();
    for p in paths {
        let c = std::ffi::CString::new(p.to_string_lossy().as_bytes())?;
        // SAFETY: open(2) with a valid C string.
        let raw = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if raw < 0 {
            continue;
        }
        // SAFETY: a fresh fd we own.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let name = name_of(&fd);
        if name.starts_with("PentaFrame desk") {
            continue;
        }
        let kind = classify(&bits(&fd, EV_KEY as u32, 96), &bits(&fd, EV_REL as u32, 2), &bits(&fd, EV_ABS as u32, 8));
        if let Some(kind) = kind {
            out.push(Input { fd, kind, name, path: p.to_string_lossy().into(), grabbed: false });
        }
    }
    if !out.iter().any(|i| i.kind != Kind::Keyboard) {
        bail!("no mouse or touchpad found on this computer");
    }
    Ok(out)
}

impl Input {
    /// Takes the device from the system (true) or gives it back (false).
    pub fn grab(&mut self, on: bool) -> Result<()> {
        if self.grabbed == on {
            return Ok(());
        }
        // EVIOCGRAB = _IOW('E', 0x90, int)
        // SAFETY: EVIOCGRAB with an integer argument.
        let r = unsafe { libc::ioctl(self.fd.as_raw_fd(), 0x4004_4590 as _, on as libc::c_int) };
        if r < 0 {
            bail!("grab {}: {}", self.name, std::io::Error::last_os_error());
        }
        self.grabbed = on;
        Ok(())
    }

    /// The events waiting (type, code, value).
    pub fn read(&self) -> Vec<(u16, u16, i32)> {
        let mut out = Vec::new();
        let mut buf: [libc::input_event; 64] = unsafe { std::mem::zeroed() };
        loop {
            // SAFETY: reading into an array of input_event.
            let r = unsafe { libc::read(self.fd.as_raw_fd(), buf.as_mut_ptr() as *mut libc::c_void, std::mem::size_of_val(&buf)) };
            if r <= 0 {
                return out;
            }
            let n = r as usize / std::mem::size_of::<libc::input_event>();
            out.extend(buf[..n].iter().map(|e| (e.type_, e.code, e.value)));
            if n < buf.len() {
                return out;
            }
        }
    }
}
