//! Typing text as key presses (US layout): what a phone sends when you type on it.

use crate::lane::Event;

pub const KEY_LEFTSHIFT: u16 = 42;
pub const KEY_ENTER: u16 = 28;
pub const BTN_LEFT: u16 = 272;
pub const BTN_RIGHT: u16 = 273;
pub const BTN_MIDDLE: u16 = 274;

/// The key and whether Shift is needed for a character (None: not on a US keyboard).
pub fn key_of(c: char) -> Option<(u16, bool)> {
    const ROW_Q: &str = "qwertyuiop";
    const ROW_A: &str = "asdfghjkl";
    const ROW_Z: &str = "zxcvbnm";
    let lower = c.to_ascii_lowercase();
    let shift_letter = c.is_ascii_uppercase();
    if let Some(i) = ROW_Q.find(lower) {
        return Some((16 + i as u16, shift_letter));
    }
    if let Some(i) = ROW_A.find(lower) {
        return Some((30 + i as u16, shift_letter));
    }
    if let Some(i) = ROW_Z.find(lower) {
        return Some((44 + i as u16, shift_letter));
    }
    if let Some(i) = "1234567890".find(c) {
        return Some((2 + i as u16, false));
    }
    if let Some(i) = "!@#$%^&*()".find(c) {
        return Some((2 + i as u16, true));
    }
    Some(match c {
        '-' => (12, false),
        '_' => (12, true),
        '=' => (13, false),
        '+' => (13, true),
        '\t' => (15, false),
        '[' => (26, false),
        '{' => (26, true),
        ']' => (27, false),
        '}' => (27, true),
        '\n' | '\r' => (KEY_ENTER, false),
        ';' => (39, false),
        ':' => (39, true),
        '\'' => (40, false),
        '"' => (40, true),
        '`' => (41, false),
        '~' => (41, true),
        '\\' => (43, false),
        '|' => (43, true),
        ',' => (51, false),
        '<' => (51, true),
        '.' => (52, false),
        '>' => (52, true),
        '/' => (53, false),
        '?' => (53, true),
        ' ' => (57, false),
        '\u{8}' => (14, false),
        _ => return None,
    })
}

/// Key events that type the text; characters a US keyboard has no key for are left out and
/// counted.
pub fn type_text(text: &str) -> (Vec<Event>, usize) {
    let mut out = Vec::new();
    let mut skipped = 0;
    for c in text.chars() {
        let Some((code, shift)) = key_of(c) else {
            skipped += 1;
            continue;
        };
        if shift {
            out.push(Event::Key { code: KEY_LEFTSHIFT, down: true });
        }
        out.push(Event::Key { code, down: true });
        out.push(Event::Key { code, down: false });
        if shift {
            out.push(Event::Key { code: KEY_LEFTSHIFT, down: false });
        }
    }
    (out, skipped)
}

/// Named keys a remote can press (Linux codes).
pub fn named(name: &str) -> Option<u16> {
    Some(match name.to_ascii_lowercase().as_str() {
        "esc" | "escape" => 1,
        "backspace" => 14,
        "tab" => 15,
        "enter" | "return" => KEY_ENTER,
        "ctrl" | "leftctrl" => 29,
        "shift" | "leftshift" => KEY_LEFTSHIFT,
        "alt" | "leftalt" => 56,
        "space" => 57,
        "f1" => 59,
        "f2" => 60,
        "f3" => 61,
        "f4" => 62,
        "f5" => 63,
        "f6" => 64,
        "f7" => 65,
        "f8" => 66,
        "f9" => 67,
        "f10" => 68,
        "f11" => 87,
        "f12" => 88,
        "home" => 102,
        "up" => 103,
        "pageup" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" => 109,
        "insert" => 110,
        "delete" => 111,
        "mute" => 113,
        "volumedown" => 114,
        "volumeup" => 115,
        "power" => 116,
        "meta" | "super" | "win" => 125,
        "playpause" => 164,
        "next" => 163,
        "previous" => 165,
        _ => return None,
    })
}

/// A key combination like "ctrl+alt+t" as presses and releases.
pub fn combo(spec: &str) -> Option<Vec<Event>> {
    let mut codes = Vec::new();
    for part in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let code = named(part).or_else(|| {
            let mut ch = part.chars();
            match (ch.next(), ch.next()) {
                (Some(c), None) => key_of(c).map(|k| k.0),
                _ => None,
            }
        })?;
        codes.push(code);
    }
    if codes.is_empty() {
        return None;
    }
    let mut out: Vec<Event> = codes.iter().map(|&code| Event::Key { code, down: true }).collect();
    out.extend(codes.iter().rev().map(|&code| Event::Key { code, down: false }));
    Some(out)
}
