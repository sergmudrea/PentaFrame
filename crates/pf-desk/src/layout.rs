//! The farm's screens in a row, and one pointer that walks across them.
//!
//! The desk takes the physical mouse away from this computer's system and moves the pointer
//! itself: on this computer through its own absolute pointer, on the others through the lane.
//! So it always knows exactly where the pointer is, on X11, Wayland or a text console alike,
//! and crossing an edge is exact.

use anyhow::{bail, Context, Result};

/// One screen in the row.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub name: String,
    /// None: this computer. Some: where its desk listens (ip:port).
    pub addr: Option<String>,
    pub w: u32,
    pub h: u32,
}

/// Where the pointer is: which screen and where on it (pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub screen: usize,
    pub x: f64,
    pub y: f64,
}

/// "name@ip:port:WxH" for another computer, "local" or "local:WxH" for this one; left to right.
pub fn parse_row(spec: &str, local_size: (u32, u32)) -> Result<Vec<Screen>> {
    let mut out = Vec::new();
    for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(rest) = part.strip_prefix("local") {
            let (w, h) = match rest.strip_prefix(':') {
                Some(s) => size(s)?,
                None => local_size,
            };
            out.push(Screen { name: "local".into(), addr: None, w, h });
            continue;
        }
        let (name, rest) = part.split_once('@').with_context(|| format!("{part}: expected name@ip:port:WxH"))?;
        let (addr, sz) = rest.rsplit_once(':').with_context(|| format!("{part}: no size"))?;
        let (w, h) = size(sz)?;
        out.push(Screen { name: name.into(), addr: Some(addr.into()), w, h });
    }
    if out.iter().filter(|s| s.addr.is_none()).count() != 1 {
        bail!("the row must have this computer (\"local\") exactly once");
    }
    if out.len() < 2 {
        bail!("the row needs at least one other computer");
    }
    Ok(out)
}

pub fn size(s: &str) -> Result<(u32, u32)> {
    let (w, h) = s.split_once('x').with_context(|| format!("{s}: expected WxH"))?;
    let (w, h): (u32, u32) = (w.trim().parse()?, h.trim().parse()?);
    if !(64..=16384).contains(&w) || !(64..=16384).contains(&h) {
        bail!("{s}: odd screen size");
    }
    Ok((w, h))
}

pub struct Row {
    pub screens: Vec<Screen>,
    pub spot: Spot,
}

impl Row {
    /// The pointer starts in the middle of this computer's screen.
    pub fn new(screens: Vec<Screen>) -> Row {
        let local = screens.iter().position(|s| s.addr.is_none()).unwrap_or(0);
        let s = &screens[local];
        let spot = Spot { screen: local, x: s.w as f64 / 2.0, y: s.h as f64 / 2.0 };
        Row { screens, spot }
    }

    pub fn local(&self) -> usize {
        self.screens.iter().position(|s| s.addr.is_none()).unwrap_or(0)
    }

    /// Moves by (dx, dy) pixels; may cross to the screen beside. `may_cross`: false keeps it on
    /// this screen (a key or button is held). Returns true when the screen changed.
    pub fn step(&mut self, dx: f64, dy: f64, may_cross: bool) -> bool {
        let before = self.spot.screen;
        let s = &self.screens[self.spot.screen];
        let (w, h) = (s.w as f64, s.h as f64);
        let mut x = self.spot.x + dx;
        let y = (self.spot.y + dy).clamp(0.0, h - 1.0);
        let mut screen = self.spot.screen;
        let mut ny = y;
        if x < 0.0 && may_cross && screen > 0 {
            screen -= 1;
            let n = &self.screens[screen];
            ny = y / h * n.h as f64;
            x += n.w as f64;
        } else if x > w - 1.0 && may_cross && screen + 1 < self.screens.len() {
            screen += 1;
            let n = &self.screens[screen];
            ny = y / h * n.h as f64;
            x -= w;
        }
        let n = &self.screens[screen];
        self.spot = Spot { screen, x: x.clamp(0.0, n.w as f64 - 1.0), y: ny.clamp(0.0, n.h as f64 - 1.0) };
        self.spot.screen != before
    }

    /// Jumps to the middle of the next screen (the hotkey).
    pub fn next(&mut self) {
        let screen = (self.spot.screen + 1) % self.screens.len();
        let s = &self.screens[screen];
        self.spot = Spot { screen, x: s.w as f64 / 2.0, y: s.h as f64 / 2.0 };
    }

    /// The spot as the lane's absolute position on its screen (0..=65535).
    pub fn abs(&self) -> (u16, u16) {
        let s = &self.screens[self.spot.screen];
        let fx = self.spot.x / (s.w.max(2) - 1) as f64;
        let fy = self.spot.y / (s.h.max(2) - 1) as f64;
        ((fx * 65535.0).round().clamp(0.0, 65535.0) as u16, (fy * 65535.0).round().clamp(0.0, 65535.0) as u16)
    }
}

/// Pointer speed: slow moves stay precise, fast ones go further (a gentle curve).
pub fn accel(d: f64, speed: f64) -> f64 {
    let a = d.abs();
    let gain = if a <= 2.0 { 1.0 } else { (1.0 + (a - 2.0) * 0.08).min(3.0) };
    d * gain * speed
}

/// The screen size of this computer from the kernel (the connected outputs side by side);
/// None when no screen is connected.
pub fn local_size() -> Option<(u32, u32)> {
    let mut w = 0;
    let mut h = 0;
    for e in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
        let p = e.path();
        if std::fs::read_to_string(p.join("status")).map(|s| s.trim() == "connected").unwrap_or(false) {
            if let Some(first) = std::fs::read_to_string(p.join("modes")).ok().and_then(|m| m.lines().next().map(str::to_string)) {
                if let Ok((mw, mh)) = size(first.trim_end_matches(|c: char| !c.is_ascii_digit())) {
                    w += mw;
                    h = h.max(mh);
                }
            }
        }
    }
    (w > 0).then_some((w, h))
}
