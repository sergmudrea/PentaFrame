//! Between the head and its workers: one TCP connection per worker, opened by the head.
//!
//! The worker speaks only to whoever proves it knows the group's key: it sends 32 random bytes,
//! the head answers HMAC-SHA256(key, bytes). Then the head sends hidden states and gets them
//! back after the worker's layers. The states themselves travel as they are; on a farm they go
//! over its encrypted network (WireGuard), and the firewall lets only the head reach the port.
//!
//! Frames: u32 length (little-endian) + body. Head → worker: `F` pos:u32 t:u32 h:u32 f32[t*h]
//! (forward from position `pos`, forgetting anything cached past it), `P` (ping). Worker →
//! head: `O` t:u32 h:u32 f32[t*h], `K` (pong), `E` text (an error).

use anyhow::{bail, Context, Result};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const MAX_FRAME: usize = 1 << 30;

pub fn write_frame(s: &mut impl Write, body: &[u8]) -> Result<()> {
    s.write_all(&(body.len() as u32).to_le_bytes())?;
    s.write_all(body)?;
    s.flush()?;
    Ok(())
}

pub fn read_frame(s: &mut impl Read) -> Result<Vec<u8>> {
    let mut n = [0u8; 4];
    s.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    anyhow::ensure!(n <= MAX_FRAME, "a frame of {n} bytes is too big");
    let mut b = vec![0u8; n];
    s.read_exact(&mut b)?;
    Ok(b)
}

fn mac(key: &[u8], nonce: &[u8]) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any key length");
    m.update(b"pf-pipe v1 ");
    m.update(nonce);
    m.finalize().into_bytes().to_vec()
}

/// The worker's side of the greeting: true when the other side knows the key.
pub fn accept(s: &mut TcpStream, key: &[u8]) -> Result<bool> {
    let mut nonce = [0u8; 32];
    getrandom::fill(&mut nonce).map_err(|e| anyhow::anyhow!("no randomness: {e}"))?;
    write_frame(s, &nonce)?;
    let answer = read_frame(s)?;
    let ok = answer.len() == 32 && constant_eq(&answer, &mac(key, &nonce));
    write_frame(s, if ok { b"ok" } else { b"no" })?;
    Ok(ok)
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The head's connection to one worker.
pub struct Link {
    pub addr: String,
    s: TcpStream,
}

impl Link {
    pub fn connect(addr: &str, key: &[u8]) -> Result<Self> {
        let sa = std::net::ToSocketAddrs::to_socket_addrs(addr)?.next().with_context(|| format!("bad address {addr}"))?;
        let mut s = TcpStream::connect_timeout(&sa, Duration::from_secs(10)).with_context(|| format!("worker {addr} does not answer"))?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(600)))?;
        let nonce = read_frame(&mut s)?;
        write_frame(&mut s, &mac(key, &nonce))?;
        if read_frame(&mut s)? != b"ok" {
            bail!("worker {addr} refused the group's key");
        }
        Ok(Link { addr: addr.into(), s })
    }

    /// Hidden states (t × h, from position `pos`) through the worker's layers.
    pub fn forward(&mut self, pos: usize, t: usize, h: usize, states: &[u8]) -> Result<Vec<u8>> {
        let mut b = Vec::with_capacity(13 + states.len());
        b.push(b'F');
        for v in [pos as u32, t as u32, h as u32] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(states);
        write_frame(&mut self.s, &b)?;
        let r = read_frame(&mut self.s).with_context(|| format!("worker {} went silent", self.addr))?;
        match r.first() {
            Some(b'O') if r.len() >= 9 => {
                let rt = u32::from_le_bytes(r[1..5].try_into()?) as usize;
                let rh = u32::from_le_bytes(r[5..9].try_into()?) as usize;
                anyhow::ensure!(rt == t && rh == h && r.len() == 9 + t * h * 4, "worker {} answered with a wrong shape", self.addr);
                Ok(r[9..].to_vec())
            }
            Some(b'E') => bail!("worker {}: {}", self.addr, String::from_utf8_lossy(&r[1..])),
            _ => bail!("worker {} answered something unknown", self.addr),
        }
    }

    #[allow(dead_code)] // for a health check from the head
    pub fn ping(&mut self) -> Result<()> {
        write_frame(&mut self.s, b"P")?;
        anyhow::ensure!(read_frame(&mut self.s)? == b"K", "worker {} answered the ping wrongly", self.addr);
        Ok(())
    }
}

/// A request read by the worker.
pub enum Req {
    Forward { pos: usize, t: usize, h: usize, states: Vec<u8> },
    Ping,
}

pub fn parse(b: &[u8]) -> Result<Req> {
    match b.first() {
        Some(b'F') if b.len() >= 13 => {
            let g = |i: usize| -> Result<usize> { Ok(u32::from_le_bytes(b[i..i + 4].try_into()?) as usize) };
            let (pos, t, h) = (g(1)?, g(5)?, g(9)?);
            anyhow::ensure!(b.len() == 13 + t * h * 4, "hidden states of a wrong size");
            Ok(Req::Forward { pos, t, h, states: b[13..].to_vec() })
        }
        Some(b'P') => Ok(Req::Ping),
        _ => bail!("unknown request"),
    }
}

pub fn answer(s: &mut impl Write, t: usize, h: usize, states: &[u8]) -> Result<()> {
    let mut b = Vec::with_capacity(9 + states.len());
    b.push(b'O');
    b.extend_from_slice(&(t as u32).to_le_bytes());
    b.extend_from_slice(&(h as u32).to_le_bytes());
    b.extend_from_slice(states);
    write_frame(s, &b)
}

pub fn error(s: &mut impl Write, text: &str) -> Result<()> {
    let mut b = vec![b'E'];
    b.extend_from_slice(text.as_bytes());
    write_frame(s, &b)
}
