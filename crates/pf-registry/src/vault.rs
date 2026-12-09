//! A password manager. Encryption happens in the browser: the master password becomes a key
//! (PBKDF2-SHA256, 600 000 rounds) and every entry is sealed with AES-256-GCM before it leaves
//! the page — the farm keeps only ciphertext and cannot read it, nor can anyone who steals
//! its disk. On top of that the farm hands out an entry's secret part (the password itself)
//! only after a fresh 2FA code: a stolen session and even a known master password are not
//! enough. Each person (the owner, each account) has their own vault.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const MAX_ITEMS: usize = 1000;
const MAX_BLOB: usize = 16 * 1024;
/// After a good code, reveals work this long without another one.
const UNLOCK_SECS: u64 = 60;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Vault {
    /// Key derivation: salt (base64) and rounds; `check` is a known text sealed with the key.
    pub salt: String,
    pub iter: u32,
    pub check: String,
    /// The vault's own 2FA secret, for people without one (an account from SSO, an owner
    /// without 2FA); empty: their usual 2FA.
    #[serde(default)]
    pub totp: String,
    #[serde(default)]
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Item {
    pub id: String,
    /// Sealed title, login, address and notes (shown in the list once unlocked).
    pub meta: String,
    /// Sealed password: given out only with a fresh 2FA code.
    #[serde(default)]
    pub secret: String,
    pub updated: u64,
}

fn blob_ok(b: &str) -> bool {
    b.len() <= MAX_BLOB && b.chars().all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c))
}

/// Whose vault: "owner" or the account's name. Farms and others have none.
fn owner_of(st: &AppState, headers: &HeaderMap) -> Result<String, AppError> {
    require_admin(st, headers)?;
    match bearer(headers) {
        Some(t) if t.starts_with("pff_") => Err(err(StatusCode::FORBIDDEN, "another farm has no password vault here")),
        Some(t) if t.starts_with("pfu_") => accounts::session_user(st, t).map(|a| a.name).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "sign in again")),
        _ => Ok("owner".into()),
    }
}

/// The 2FA secret that guards this person's vault.
fn totp_for(st: &AppState, owner: &str, v: &Vault) -> Option<Vec<u8>> {
    if !v.totp.is_empty() {
        return auth::decode_secret(&v.totp);
    }
    if owner == "owner" {
        return st.totp_secret();
    }
    let a = st.settings.read().unwrap().accounts.iter().find(|a| a.name == owner).cloned()?;
    auth::decode_secret(&a.totp_secret)
}

#[derive(Default)]
struct Gate {
    last_step: HashMap<String, u64>,
    fails: HashMap<String, (u32, u64)>,
    unlocked: HashMap<String, u64>,
}

fn gate() -> &'static Mutex<Gate> {
    static G: OnceLock<Mutex<Gate>> = OnceLock::new();
    G.get_or_init(Default::default)
}

/// A fresh 2FA code (each works once), or a recent one for this session.
fn check_code(st: &AppState, owner: &str, session: &str, v: &Vault, code: &str) -> Result<(), AppError> {
    let n = now();
    let mut g = gate().lock().unwrap();
    if code.trim().is_empty() {
        if g.unlocked.get(&sha256_hex(session)).is_some_and(|t| *t > n) {
            return Ok(());
        }
        return Err(err(StatusCode::FORBIDDEN, "the 2FA code is needed to see a password"));
    }
    if let Some((_, until)) = g.fails.get(owner) {
        if n < *until {
            return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many wrong codes: wait {} s", until - n)));
        }
    }
    let key = totp_for(st, owner, v).ok_or_else(|| err(StatusCode::CONFLICT, "no 2FA to check: turn it on first"))?;
    let last = g.last_step.get(owner).copied().unwrap_or(0);
    let cur = n / 30;
    match [cur.saturating_sub(1), cur, cur + 1].into_iter().find(|&s| s > last && auth::hotp(&key, s) == code.trim()) {
        Some(s) => {
            g.last_step.insert(owner.to_string(), s);
            g.fails.remove(owner);
            g.unlocked.retain(|_, t| *t > n);
            g.unlocked.insert(sha256_hex(session), n + UNLOCK_SECS);
            Ok(())
        }
        None => {
            let e = g.fails.entry(owner.to_string()).or_insert((0, 0));
            e.0 += 1;
            if e.0 >= 5 {
                *e = (0, n + 300);
            }
            tracing::warn!(%owner, "wrong 2FA code for the password vault");
            Err(err(StatusCode::FORBIDDEN, "wrong 2FA code"))
        }
    }
}

pub async fn get(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let owner = owner_of(&st, &headers)?;
    let v = st.settings.read().unwrap().vaults.get(&owner).cloned();
    Ok(Json(match v {
        None => serde_json::json!({ "exists": false, "has_2fa": totp_for(&st, &owner, &Vault::default()).is_some() }),
        Some(v) => {
            let items: Vec<_> =
                v.items.iter().map(|i| serde_json::json!({ "id": i.id, "meta": i.meta, "updated": i.updated, "has_secret": !i.secret.is_empty() })).collect();
            serde_json::json!({ "exists": true, "salt": v.salt, "iter": v.iter, "check": v.check, "items": items })
        }
    }))
}

#[derive(Deserialize)]
pub struct InitReq {
    salt: String,
    iter: u32,
    check: String,
    /// Replacing an existing vault (everything in it is lost): the 2FA code.
    #[serde(default)]
    reset_code: String,
}

/// A new vault. Without a 2FA of one's own, the vault gets one: its QR comes back and the
/// first reveal confirms it.
pub async fn init(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<InitReq>) -> ApiResult<serde_json::Value> {
    let owner = owner_of(&st, &headers)?;
    if !blob_ok(&r.salt) || !blob_ok(&r.check) || r.salt.len() < 16 || !(100_000..=10_000_000).contains(&r.iter) {
        return Err(err(StatusCode::BAD_REQUEST, "a strange vault header"));
    }
    let existing = st.settings.read().unwrap().vaults.get(&owner).cloned();
    if let Some(v) = &existing {
        check_code(&st, &owner, bearer(&headers).unwrap_or(""), v, &r.reset_code)?;
    }
    let mut v = Vault { salt: r.salt, iter: r.iter, check: r.check, ..Default::default() };
    let mut out = serde_json::json!({ "ok": true });
    if totp_for(&st, &owner, &v).is_none() {
        let sec = auth::new_secret();
        let uri = format!("otpauth://totp/PENTAFRAME:vault-{owner}?secret={sec}&issuer=PENTAFRAME&digits=6&period=30");
        out["totp"] = serde_json::json!(sec);
        out["qr"] = serde_json::json!(remote::qr_svg(&uri)?);
        v.totp = sec;
    }
    let mut s = st.settings.read().unwrap().clone();
    s.vaults.insert(owner.clone(), v);
    st.save_settings(s)?;
    tracing::warn!(%owner, reset = existing.is_some(), "password vault created");
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct ItemReq {
    #[serde(default)]
    id: String,
    meta: String,
    /// Empty: keep the saved password.
    #[serde(default)]
    secret: String,
}

pub async fn put(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<ItemReq>) -> ApiResult<serde_json::Value> {
    let owner = owner_of(&st, &headers)?;
    if !blob_ok(&r.meta) || r.meta.is_empty() || !blob_ok(&r.secret) {
        return Err(err(StatusCode::BAD_REQUEST, "a strange entry (sealed in the browser?)"));
    }
    let mut s = st.settings.read().unwrap().clone();
    let v = s.vaults.get_mut(&owner).ok_or_else(|| err(StatusCode::CONFLICT, "create the vault first"))?;
    let id = if r.id.is_empty() {
        if v.items.len() >= MAX_ITEMS {
            return Err(err(StatusCode::BAD_REQUEST, "1000 entries at most"));
        }
        let mut b = [0u8; 9];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
        let id = hex::encode(b);
        v.items.push(Item { id: id.clone(), meta: r.meta, secret: r.secret, updated: now() });
        id
    } else {
        let i = v.items.iter_mut().find(|i| i.id == r.id).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such entry"))?;
        i.meta = r.meta;
        if !r.secret.is_empty() {
            i.secret = r.secret;
        }
        i.updated = now();
        r.id
    };
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "id": id })))
}

#[derive(Deserialize)]
pub struct ImportReq {
    items: Vec<ImportItem>,
}

#[derive(Deserialize)]
pub struct ImportItem {
    meta: String,
    #[serde(default)]
    secret: String,
}

/// POST /api/v1/vault/import: many entries at once (from Bitwarden or KeePass), sealed in the
/// browser like any other; one save.
pub async fn import(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<ImportReq>) -> ApiResult<serde_json::Value> {
    let owner = owner_of(&st, &headers)?;
    if r.items.iter().any(|i| !blob_ok(&i.meta) || i.meta.is_empty() || !blob_ok(&i.secret)) {
        return Err(err(StatusCode::BAD_REQUEST, "a strange entry (sealed in the browser?)"));
    }
    let mut s = st.settings.read().unwrap().clone();
    let v = s.vaults.get_mut(&owner).ok_or_else(|| err(StatusCode::CONFLICT, "create the vault first"))?;
    if v.items.len() + r.items.len() > MAX_ITEMS {
        return Err(AppError(StatusCode::BAD_REQUEST, format!("1000 entries at most: {} are here, {} more do not fit", v.items.len(), r.items.len())));
    }
    let n = r.items.len();
    for i in r.items {
        let mut b = [0u8; 9];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
        v.items.push(Item { id: hex::encode(b), meta: i.meta, secret: i.secret, updated: now() });
    }
    st.save_settings(s)?;
    tracing::info!(%owner, n, "vault entries imported");
    Ok(Json(serde_json::json!({ "imported": n })))
}

pub async fn delete(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    let owner = owner_of(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let v = s.vaults.get_mut(&owner).ok_or_else(|| err(StatusCode::NOT_FOUND, "no vault"))?;
    let n = v.items.len();
    v.items.retain(|i| i.id != id);
    if v.items.len() == n {
        return Err(err(StatusCode::NOT_FOUND, "no such entry"));
    }
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct RevealReq {
    id: String,
    #[serde(default)]
    code: String,
}

/// The sealed password of one entry, after the 2FA code.
pub async fn reveal(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<RevealReq>) -> ApiResult<serde_json::Value> {
    let owner = owner_of(&st, &headers)?;
    let v = st.settings.read().unwrap().vaults.get(&owner).cloned().ok_or_else(|| err(StatusCode::NOT_FOUND, "no vault"))?;
    check_code(&st, &owner, bearer(&headers).unwrap_or(""), &v, &r.code)?;
    let i = v.items.iter().find(|i| i.id == r.id).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such entry"))?;
    audit::log(&st, &format!("vault:{owner}"), "in", "vault", "a password was shown (2FA)", Some(true), None);
    Ok(Json(serde_json::json!({ "secret": i.secret, "unlocked_for": UNLOCK_SECS })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blobs() {
        assert!(blob_ok("AAECAw==") && blob_ok(""));
        assert!(!blob_ok("plain text") && !blob_ok(&"A".repeat(MAX_BLOB + 1)));
    }
}
