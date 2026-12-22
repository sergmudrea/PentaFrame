//! The input lane: mouse and keyboard events in small UDP packets, sealed with the farm's desk
//! key. PentaFrame's own format:
//!
//! ```text
//! header (clear, authenticated): "PFD" | version 1 | kind | sender id (16 bytes) | number (u64)
//! body (sealed, ChaCha20-Poly1305): events, one after another
//! ```
//!
//! Each sender picks a random id when it starts; its key is derived from the desk key and that
//! id (HKDF-SHA256), so two senders never share a nonce. The number only grows; the receiver
//! keeps a window of the last 128 numbers per sender and drops repeats and old packets. A
//! packet that does not open with the key is dropped.
//!
//! Pointer positions go as absolute positions (0..=65535 across the target's screen), so a
//! lost packet costs nothing: the next one puts the pointer where it belongs. Buttons, keys and
//! the wheel are sent three times under the same number: the repeats are dropped as repeats,
//! a lost first copy is covered by the next.

use anyhow::{bail, Context, Result};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::hkdf;
use std::collections::HashMap;

pub const MAGIC: &[u8; 3] = b"PFD";
pub const VERSION: u8 = 1;
pub const KIND_INPUT: u8 = 1;
pub const HEADER: usize = 3 + 1 + 1 + 16 + 8;
pub const TAG: usize = 16;
/// The biggest packet we make or take.
pub const MAX_PACKET: usize = 1200;
const WINDOW: u64 = 128;

/// One thing that happened on a mouse or keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Event {
    /// The pointer at an absolute place on the target's screen (0..=65535 both ways).
    Abs { x: u16, y: u16 },
    /// The pointer moved by this much (a phone's touchpad).
    Rel { dx: i16, dy: i16 },
    /// A mouse button (Linux code: 272 left, 273 right, 274 middle).
    Button { code: u16, down: bool },
    /// A key (Linux key code).
    Key { code: u16, down: bool },
    /// Wheel steps: v up (+) / down (-), h right (+) / left (-).
    Wheel { v: i8, h: i8 },
    /// Still here (keeps held keys held).
    Ping,
    /// Let go of every key and button held.
    ReleaseAll,
}

impl Event {
    /// Events that must not be lost (sent three times).
    pub fn must_arrive(&self) -> bool {
        matches!(self, Event::Button { .. } | Event::Key { .. } | Event::Wheel { .. } | Event::ReleaseAll)
    }

    fn put(&self, out: &mut Vec<u8>) {
        match *self {
            Event::Abs { x, y } => {
                out.push(1);
                out.extend(x.to_be_bytes());
                out.extend(y.to_be_bytes());
            }
            Event::Rel { dx, dy } => {
                out.push(2);
                out.extend(dx.to_be_bytes());
                out.extend(dy.to_be_bytes());
            }
            Event::Button { code, down } => {
                out.push(3);
                out.extend(code.to_be_bytes());
                out.push(down as u8);
            }
            Event::Key { code, down } => {
                out.push(4);
                out.extend(code.to_be_bytes());
                out.push(down as u8);
            }
            Event::Wheel { v, h } => {
                out.push(5);
                out.push(v as u8);
                out.push(h as u8);
            }
            Event::Ping => out.push(6),
            Event::ReleaseAll => out.push(7),
        }
    }
}

/// Events from a body.
pub fn decode(mut b: &[u8]) -> Result<Vec<Event>> {
    let mut out = Vec::new();
    fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
        if b.len() < n {
            bail!("short event");
        }
        let (h, t) = b.split_at(n);
        *b = t;
        Ok(h)
    }
    let u16_at = |s: &[u8], i: usize| u16::from_be_bytes([s[i], s[i + 1]]);
    while let Some((&tag, rest)) = b.split_first() {
        b = rest;
        out.push(match tag {
            1 => {
                let s = take(&mut b, 4)?;
                Event::Abs { x: u16_at(s, 0), y: u16_at(s, 2) }
            }
            2 => {
                let s = take(&mut b, 4)?;
                Event::Rel { dx: u16_at(s, 0) as i16, dy: u16_at(s, 2) as i16 }
            }
            3 | 4 => {
                let s = take(&mut b, 3)?;
                let (code, down) = (u16_at(s, 0), s[2] != 0);
                if tag == 3 {
                    Event::Button { code, down }
                } else {
                    Event::Key { code, down }
                }
            }
            5 => {
                let s = take(&mut b, 2)?;
                Event::Wheel { v: s[0] as i8, h: s[1] as i8 }
            }
            6 => Event::Ping,
            7 => Event::ReleaseAll,
            t => bail!("unknown event {t}"),
        });
    }
    Ok(out)
}

/// The desk key from its file: 32 random bytes as 64 hex digits.
pub fn parse_key(text: &str) -> Result<[u8; 32]> {
    let t = text.trim();
    if t.len() != 64 || !t.bytes().all(|c| c.is_ascii_hexdigit()) {
        bail!("the desk key must be 64 hex digits");
    }
    let mut k = [0u8; 32];
    for (i, k) in k.iter_mut().enumerate() {
        *k = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16)?;
    }
    Ok(k)
}

/// A fresh desk key (hex).
pub fn new_key() -> String {
    let mut k = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut k).expect("random");
    k.iter().map(|b| format!("{b:02x}")).collect()
}

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

/// The sealing key of one sender.
fn sender_key(desk: &[u8; 32], id: &[u8; 16]) -> LessSafeKey {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"pentaframe desk lane v1").extract(desk);
    let info = [&id[..]];
    let okm = prk.expand(&info, Len(32)).expect("hkdf");
    let mut k = [0u8; 32];
    okm.fill(&mut k).expect("hkdf");
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &k).expect("key"))
}

fn nonce(seq: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&seq.to_be_bytes());
    Nonce::assume_unique_for_key(n)
}

/// One side that sends.
pub struct Sender {
    id: [u8; 16],
    key: LessSafeKey,
    seq: u64,
}

impl Sender {
    pub fn new(desk: &[u8; 32]) -> Self {
        let mut id = [0u8; 16];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut id).expect("random");
        Sender { id, key: sender_key(desk, &id), seq: 0 }
    }

    /// One packet with these events (as many as fit; the rest is returned).
    pub fn seal<'a>(&mut self, events: &'a [Event]) -> (Vec<u8>, &'a [Event]) {
        self.seq += 1;
        let mut p = Vec::with_capacity(MAX_PACKET);
        p.extend(MAGIC);
        p.push(VERSION);
        p.push(KIND_INPUT);
        p.extend(self.id);
        p.extend(self.seq.to_be_bytes());
        let mut body = Vec::new();
        let mut used = 0;
        for e in events {
            let before = body.len();
            e.put(&mut body);
            if HEADER + body.len() + TAG > MAX_PACKET {
                body.truncate(before);
                break;
            }
            used += 1;
        }
        let tag = self.key.seal_in_place_separate_tag(nonce(self.seq), Aad::from(&p[..HEADER]), &mut body).expect("seal");
        p.extend(body);
        p.extend(tag.as_ref());
        (p, &events[used..])
    }

    /// All the packets for these events, in order.
    pub fn seal_all(&mut self, mut events: &[Event]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let (p, rest) = self.seal(events);
            out.push(p);
            if rest.is_empty() || rest.len() == events.len() {
                return out;
            }
            events = rest;
        }
    }
}

struct Seen {
    key: LessSafeKey,
    top: u64,
    bits: u128,
}

impl Seen {
    /// True the first time a number is seen inside the window.
    fn fresh(&mut self, seq: u64) -> bool {
        if seq == 0 {
            return false;
        }
        if seq > self.top {
            let shift = seq - self.top;
            self.bits = if shift >= WINDOW { 0 } else { self.bits << shift };
            self.bits |= 1;
            self.top = seq;
            return true;
        }
        let back = self.top - seq;
        if back >= WINDOW || self.bits & (1u128 << back) != 0 {
            return false;
        }
        self.bits |= 1u128 << back;
        true
    }
}

/// The side that receives: opens packets, drops what is forged, old or repeated.
pub struct Receiver {
    desk: [u8; 32],
    senders: HashMap<[u8; 16], Seen>,
}

impl Receiver {
    pub fn new(desk: &[u8; 32]) -> Self {
        Receiver { desk: *desk, senders: HashMap::new() }
    }

    /// The events of a packet, or None (not ours, forged, a repeat).
    pub fn open(&mut self, packet: &[u8]) -> Option<Vec<Event>> {
        if packet.len() < HEADER + TAG || packet.len() > MAX_PACKET || &packet[..3] != MAGIC || packet[3] != VERSION || packet[4] != KIND_INPUT {
            return None;
        }
        let id: [u8; 16] = packet[5..21].try_into().ok()?;
        let seq = u64::from_be_bytes(packet[21..29].try_into().ok()?);
        if self.senders.len() > 256 && !self.senders.contains_key(&id) {
            // Someone is making up senders: start over (real ones come back with their next packet).
            self.senders.clear();
        }
        let desk = self.desk;
        let s = self.senders.entry(id).or_insert_with(|| Seen { key: sender_key(&desk, &id), top: 0, bits: 0 });
        let mut body = packet[HEADER..].to_vec();
        let plain = s.key.open_in_place(nonce(seq), Aad::from(&packet[..HEADER]), &mut body).ok()?;
        let events = decode(plain).ok()?;
        // Only an authentic packet moves the window.
        if !s.fresh(seq) {
            return None;
        }
        Some(events)
    }
}

/// Reads the desk key file.
pub fn read_key(path: &std::path::Path) -> Result<[u8; 32]> {
    parse_key(&std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?)
}
