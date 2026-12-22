//! Virtual keyboard and mice in the Linux kernel (/dev/uinput): what arrives on the lane is
//! pressed here, for X11, Wayland and the text console alike.
//!
//! Two devices: a keyboard with a relative mouse (keys, touchpad moves) and an absolute
//! pointer like a drawing tablet (exact positions, buttons, the wheel).

use crate::lane::Event;
use anyhow::{bail, Context, Result};
use std::collections::BTreeSet;
use std::os::fd::{AsRawFd, OwnedFd};

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const BUS_VIRTUAL: u16 = 0x06;

// _IOW('U', n, int) and _IO('U', n).
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
const UI_SET_ABSBIT: libc::c_ulong = 0x4004_5567;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

/// The names the devices show (the desk's capture skips them).
pub const KEYBOARD_NAME: &str = "PentaFrame desk keyboard";
pub const POINTER_NAME: &str = "PentaFrame desk pointer";

/// The kernel's old uinput_user_dev (works on every kernel since 2.6).
#[repr(C)]
struct UserDev {
    name: [u8; 80],
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
    ff_effects_max: u32,
    absmax: [i32; 64],
    absmin: [i32; 64],
    absfuzz: [i32; 64],
    absflat: [i32; 64],
}

struct Device {
    fd: OwnedFd,
}

fn ioctl(fd: &OwnedFd, req: libc::c_ulong, arg: libc::c_ulong) -> Result<()> {
    // SAFETY: plain uinput ioctls with an integer argument on an open uinput fd.
    let r = unsafe { libc::ioctl(fd.as_raw_fd(), req as _, arg) };
    if r < 0 {
        bail!("uinput ioctl {req:#x}: {}", std::io::Error::last_os_error());
    }
    Ok(())
}

impl Device {
    fn create(name: &str, product: u16, keys: &[u16], rels: &[u16], abs: bool) -> Result<Device> {
        let path = std::ffi::CString::new("/dev/uinput")?;
        // SAFETY: open(2) with a valid C string.
        let raw = unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if raw < 0 {
            bail!("/dev/uinput: {} (load it: modprobe uinput; run as root)", std::io::Error::last_os_error());
        }
        // SAFETY: raw is a fresh fd we own.
        let fd = unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(raw) };
        ioctl(&fd, UI_SET_EVBIT, EV_KEY as _)?;
        for &k in keys {
            ioctl(&fd, UI_SET_KEYBIT, k as _)?;
        }
        if !rels.is_empty() {
            ioctl(&fd, UI_SET_EVBIT, EV_REL as _)?;
            for &r in rels {
                ioctl(&fd, UI_SET_RELBIT, r as _)?;
            }
        }
        // SAFETY: UserDev is plain old data; all zero is a valid value.
        let mut dev: UserDev = unsafe { std::mem::zeroed() };
        if abs {
            ioctl(&fd, UI_SET_EVBIT, EV_ABS as _)?;
            for a in [ABS_X, ABS_Y] {
                ioctl(&fd, UI_SET_ABSBIT, a as _)?;
                dev.absmax[a as usize] = 65535;
            }
        }
        let n = name.as_bytes();
        dev.name[..n.len().min(79)].copy_from_slice(&n[..n.len().min(79)]);
        dev.bustype = BUS_VIRTUAL;
        dev.vendor = 0x5046; // "PF"
        dev.product = product;
        dev.version = 1;
        let size = std::mem::size_of::<UserDev>();
        // SAFETY: writing the bytes of a repr(C) struct we own.
        let w = unsafe { libc::write(fd.as_raw_fd(), &dev as *const UserDev as *const libc::c_void, size) };
        if w != size as isize {
            bail!("uinput setup: {}", std::io::Error::last_os_error());
        }
        ioctl(&fd, UI_DEV_CREATE, 0)?;
        Ok(Device { fd })
    }

    fn emit(&self, events: &[(u16, u16, i32)]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        // SAFETY: input_event is plain old data.
        let mut buf: Vec<libc::input_event> = Vec::with_capacity(events.len() + 1);
        for &(type_, code, value) in events.iter().chain(std::iter::once(&(EV_SYN, 0, 0))) {
            let mut e: libc::input_event = unsafe { std::mem::zeroed() };
            e.type_ = type_;
            e.code = code;
            e.value = value;
            buf.push(e);
        }
        let size = std::mem::size_of_val(&buf[..]);
        // SAFETY: writing a slice of input_event structs we own.
        let w = unsafe { libc::write(self.fd.as_raw_fd(), buf.as_ptr() as *const libc::c_void, size) };
        if w != size as isize {
            bail!("uinput write: {}", std::io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = ioctl(&self.fd, UI_DEV_DESTROY, 0);
    }
}

/// Presses what arrives, and remembers what is held so it can let go of it all.
pub struct Injector {
    keyboard: Device,
    pointer: Device,
    held_keys: BTreeSet<u16>,
    held_buttons: BTreeSet<u16>,
}

fn is_key(code: u16) -> bool {
    (1..=248).contains(&code)
}

fn is_button(code: u16) -> bool {
    (272..=276).contains(&code)
}

impl Injector {
    pub fn new() -> Result<Injector> {
        let keys: Vec<u16> = (1..=248).chain(272..=276).collect();
        let keyboard = Device::create(KEYBOARD_NAME, 1, &keys, &[REL_X, REL_Y, REL_WHEEL, REL_HWHEEL], false).context("the virtual keyboard")?;
        let pointer = Device::create(POINTER_NAME, 2, &(272..=276).collect::<Vec<_>>(), &[REL_WHEEL, REL_HWHEEL], true).context("the virtual pointer")?;
        Ok(Injector { keyboard, pointer, held_keys: BTreeSet::new(), held_buttons: BTreeSet::new() })
    }

    /// Something is held (a key or a button).
    pub fn holding(&self) -> bool {
        !self.held_keys.is_empty() || !self.held_buttons.is_empty()
    }

    pub fn apply(&mut self, e: Event) -> Result<()> {
        match e {
            Event::Abs { x, y } => self.pointer.emit(&[(EV_ABS, ABS_X, x as i32), (EV_ABS, ABS_Y, y as i32)]),
            Event::Rel { dx, dy } => self.keyboard.emit(&[(EV_REL, REL_X, dx as i32), (EV_REL, REL_Y, dy as i32)]),
            Event::Button { code, down } if is_button(code) => {
                if down {
                    self.held_buttons.insert(code);
                } else {
                    self.held_buttons.remove(&code);
                }
                self.pointer.emit(&[(EV_KEY, code, down as i32)])
            }
            Event::Key { code, down } if is_key(code) => {
                if down {
                    self.held_keys.insert(code);
                } else {
                    self.held_keys.remove(&code);
                }
                self.keyboard.emit(&[(EV_KEY, code, down as i32)])
            }
            Event::Wheel { v, h } => {
                let mut ev = Vec::new();
                if v != 0 {
                    ev.push((EV_REL, REL_WHEEL, v as i32));
                }
                if h != 0 {
                    ev.push((EV_REL, REL_HWHEEL, h as i32));
                }
                self.pointer.emit(&ev)
            }
            Event::ReleaseAll => self.release_all(),
            Event::Ping | Event::Button { .. } | Event::Key { .. } => Ok(()),
        }
    }

    pub fn release_all(&mut self) -> Result<()> {
        let keys: Vec<_> = std::mem::take(&mut self.held_keys).into_iter().map(|k| (EV_KEY, k, 0)).collect();
        let buttons: Vec<_> = std::mem::take(&mut self.held_buttons).into_iter().map(|k| (EV_KEY, k, 0)).collect();
        self.keyboard.emit(&keys)?;
        self.pointer.emit(&buttons)
    }
}
