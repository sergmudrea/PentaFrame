//! Admin authentication: admin token + TOTP code (RFC 6238) -> short session.
//!
//! With `[admin] totp_secret` set, the admin token alone no longer opens the API:
//! the panel logs in with the token and the 6-digit code from a phone
//! authenticator (Google Authenticator, Aegis, FreeOTP...), and gets a session
//! token valid for 12 hours. Without a TOTP secret the old token-only mode stays.

use hmac::{Hmac, Mac};
use rand::RngCore;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

pub const SESSION_SECS: u64 = 12 * 3600;
const STEP: u64 = 30;
const MAX_FAILS: u32 = 5;
const LOCK_SECS: u64 = 60;

/// 6-digit TOTP for `secret` at unix time `t` (HMAC-SHA1, 30 s steps).
#[allow(dead_code)]
pub fn totp(secret: &[u8], t: u64) -> String {
    hotp(secret, t / STEP)
}

pub fn hotp(secret: &[u8], counter: u64) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret).expect("hmac key");
    mac.update(&counter.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let off = (h[19] & 0x0f) as usize;
    let bin = u32::from_be_bytes([h[off] & 0x7f, h[off + 1], h[off + 2], h[off + 3]]);
    format!("{:06}", bin % 1_000_000)
}

pub fn decode_secret(b32: &str) -> Option<Vec<u8>> {
    let clean: String = b32.chars().filter(|c| !c.is_whitespace() && *c != '=').collect::<String>().to_uppercase();
    data_encoding::BASE32_NOPAD.decode(clean.as_bytes()).ok().filter(|k| k.len() >= 10)
}

pub fn new_secret() -> String {
    let mut k = [0u8; 20];
    rand::thread_rng().fill_bytes(&mut k);
    data_encoding::BASE32_NOPAD.encode(&k)
}

fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

#[derive(Default)]
struct Inner {
    /// session hash -> expiry
    sessions: HashMap<String, u64>,
    /// last TOTP step accepted: a code works only once
    last_step: u64,
    fails: u32,
    locked_until: u64,
}

#[derive(Default)]
pub struct Sessions {
    inner: Mutex<Inner>,
}

pub enum LoginError {
    Locked(u64),
    Bad,
}

impl Sessions {
    /// Checks a TOTP code (±1 step for clock drift, no reuse) and opens a session.
    pub fn login(&self, secret: &[u8], code: &str, token_ok: bool, now: u64) -> Result<(String, u64), LoginError> {
        let mut g = self.inner.lock().unwrap();
        if now < g.locked_until {
            return Err(LoginError::Locked(g.locked_until - now));
        }
        let cur = now / STEP;
        let step = [cur.saturating_sub(1), cur, cur + 1].into_iter().find(|&s| s > g.last_step && hotp(secret, s) == code.trim());
        match (token_ok, step) {
            (true, Some(s)) => {
                g.last_step = s;
                g.fails = 0;
                let mut b = [0u8; 32];
                rand::thread_rng().fill_bytes(&mut b);
                let session = format!("pfs_{}", hex::encode(b));
                let exp = now + SESSION_SECS;
                g.sessions.retain(|_, e| *e > now);
                g.sessions.insert(hash(&session), exp);
                Ok((session, exp))
            }
            _ => {
                g.fails += 1;
                if g.fails >= MAX_FAILS {
                    g.fails = 0;
                    g.locked_until = now + LOCK_SECS;
                }
                Err(LoginError::Bad)
            }
        }
    }

    /// A fresh owner's code for something other than signing in (the hidden log): the same
    /// "each code once" record as sign-in, so a code seen once cannot open anything else.
    pub fn use_code(&self, secret: &[u8], code: &str, now: u64) -> bool {
        let mut g = self.inner.lock().unwrap();
        let cur = now / STEP;
        match [cur.saturating_sub(1), cur, cur + 1].into_iter().find(|&s| s > g.last_step && hotp(secret, s) == code.trim()) {
            Some(s) => {
                g.last_step = s;
                true
            }
            None => false,
        }
    }

    /// A session without a code: the owner's own computer, already trusted with one.
    pub fn issue(&self, now: u64) -> (String, u64) {
        let mut g = self.inner.lock().unwrap();
        let mut b = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut b);
        let session = format!("pfs_{}", hex::encode(b));
        let exp = now + SESSION_SECS;
        g.sessions.retain(|_, e| *e > now);
        g.sessions.insert(hash(&session), exp);
        (session, exp)
    }

    pub fn valid(&self, session: &str, now: u64) -> bool {
        let g = self.inner.lock().unwrap();
        g.sessions.get(&hash(session)).is_some_and(|&e| e > now)
    }

    pub fn logout(&self, session: &str) {
        self.inner.lock().unwrap().sessions.remove(&hash(session));
    }

    /// The open sessions (hashes) and the last code step, for the file that outlives a restart.
    pub fn saved(&self) -> String {
        let g = self.inner.lock().unwrap();
        let k = crate::persist::Kept {
            sessions: g.sessions.iter().map(|(h, e)| (h.clone(), ("owner".to_string(), *e))).collect(),
            last_step: [("owner".to_string(), g.last_step)].into_iter().collect(),
        };
        serde_json::to_string(&k).unwrap_or_default()
    }

    pub fn restore(&self, k: crate::persist::Kept, now: u64) {
        let mut g = self.inner.lock().unwrap();
        g.sessions.extend(k.sessions.into_iter().filter(|(_, (_, e))| *e > now).map(|(h, (_, e))| (h, e)));
        g.last_step = g.last_step.max(k.last_step.get("owner").copied().unwrap_or(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_vector() {
        // RFC 6238 SHA1 secret "12345678901234567890": T=59 -> 94287082 (last 6 digits).
        assert_eq!(totp(b"12345678901234567890", 59), "287082");
        assert_eq!(totp(b"12345678901234567890", 1_111_111_109), "081804");
    }

    #[test]
    fn login_once_per_code_and_lockout() {
        let s = Sessions::default();
        let key = b"12345678901234567890";
        let now = 1_796_551_200;
        let code = totp(key, now);
        assert!(s.login(key, &code, false, now).is_err(), "token must be right too");
        let (sess, _) = s.login(key, &code, true, now).ok().unwrap();
        assert!(s.valid(&sess, now + 10));
        assert!(!s.valid(&sess, now + SESSION_SECS + 1));
        assert!(s.login(key, &code, true, now).is_err(), "a code works only once");
        for _ in 0..5 {
            let _ = s.login(key, "000000", true, now);
        }
        assert!(matches!(s.login(key, &totp(key, now + 30), true, now), Err(LoginError::Locked(_))));
    }

    #[test]
    fn sessions_and_used_codes_survive_a_restart() {
        let key = b"12345678901234567890";
        let now = 1_800_000_000;
        let a = Sessions::default();
        let code = hotp(key, now / STEP);
        let Ok((session, _)) = a.login(key, &code, true, now) else { panic!("login") };
        let kept: crate::persist::Kept = serde_json::from_str(&a.saved()).unwrap();
        assert!(!a.saved().contains(&session), "the token itself is never saved");
        let b = Sessions::default();
        b.restore(kept, now + 5);
        assert!(b.valid(&session, now + 5), "the session is back after a restart");
        assert!(b.login(key, &code, true, now + 5).is_err(), "a used code stays used");
    }

    #[test]
    fn secret_roundtrip() {
        let sec = new_secret();
        assert_eq!(decode_secret(&sec).unwrap().len(), 20);
        assert!(decode_secret("short").is_none());
    }
}
