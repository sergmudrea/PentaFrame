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
    /// For the team vault: this person's public key (P-256, base64) and their private key,
    /// sealed with their master password like an entry.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pubkey: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub privkey: String,
}

/// The team's shared vault: entries sealed with one team key; each member has that key sealed
/// for their public key. The farm sees neither the key nor the entries.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct TeamVault {
    pub keys: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub by: String,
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
            serde_json::json!({ "exists": true, "salt": v.salt, "iter": v.iter, "check": v.check, "items": items, "pubkey": v.pubkey, "privkey": v.privkey })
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

// ---------- the team's shared vault ----------

#[derive(Deserialize)]
pub struct KeysReq {
    pubkey: String,
    privkey: String,
}

/// POST /api/v1/vault/keys: this person's key pair for the team vault (made in the browser).
pub async fn set_keys(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<KeysReq>) -> Result<StatusCode, AppError> {
    let owner = owner_of(&st, &headers)?;
    if !blob_ok(&r.pubkey) || !blob_ok(&r.privkey) || r.pubkey.len() < 80 || r.privkey.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "a strange key"));
    }
    let mut s = st.settings.read().unwrap().clone();
    let v = s.vaults.get_mut(&owner).ok_or_else(|| err(StatusCode::CONFLICT, "create the vault first"))?;
    if !v.pubkey.is_empty() && v.pubkey != r.pubkey && s.team_vault.as_ref().is_some_and(|t| t.keys.contains_key(&owner)) {
        return Err(err(StatusCode::CONFLICT, "you are in the team vault with your key: it stays"));
    }
    v.pubkey = r.pubkey;
    v.privkey = r.privkey;
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

fn team_items(t: &TeamVault) -> Vec<serde_json::Value> {
    t.items.iter().map(|i| serde_json::json!({ "id": i.id, "meta": i.meta, "updated": i.updated, "has_secret": !i.secret.is_empty() })).collect()
}

/// GET /api/v1/vault/team: the team key sealed for me, the entries, who is in, who can be added.
pub async fn team_get(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let me = owner_of(&st, &headers)?;
    let s = st.settings.read().unwrap();
    let people: Vec<_> = s.vaults.iter().filter(|(_, v)| !v.pubkey.is_empty()).map(|(n, v)| serde_json::json!({ "name": n, "pubkey": v.pubkey })).collect();
    Ok(Json(match &s.team_vault {
        None => serde_json::json!({ "exists": false, "people": people }),
        Some(t) => match t.keys.get(&me) {
            Some(k) => {
                serde_json::json!({ "exists": true, "member": true, "key": k, "members": t.keys.keys().collect::<Vec<_>>(), "items": team_items(t), "people": people, "by": t.by })
            }
            None => serde_json::json!({ "exists": true, "member": false, "members": t.keys.keys().collect::<Vec<_>>() }),
        },
    }))
}

#[derive(Deserialize)]
pub struct TeamKeyReq {
    #[serde(default)]
    name: String,
    key: String,
}

/// POST /api/v1/vault/team: a new team vault, the team key sealed for its creator.
pub async fn team_create(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<TeamKeyReq>) -> Result<StatusCode, AppError> {
    let me = owner_of(&st, &headers)?;
    if !blob_ok(&r.key) || r.key.len() < 100 {
        return Err(err(StatusCode::BAD_REQUEST, "a strange key"));
    }
    let mut s = st.settings.read().unwrap().clone();
    if s.team_vault.is_some() {
        return Err(err(StatusCode::CONFLICT, "the team vault exists: ask a member to add you"));
    }
    if s.vaults.get(&me).is_none_or(|v| v.pubkey.is_empty()) {
        return Err(err(StatusCode::CONFLICT, "open your own vault first"));
    }
    let mut keys = std::collections::BTreeMap::new();
    keys.insert(me.clone(), r.key);
    s.team_vault = Some(TeamVault { keys, items: vec![], by: me.clone() });
    st.save_settings(s)?;
    tracing::warn!(by = %me, "team vault created");
    Ok(StatusCode::NO_CONTENT)
}

fn team_member(st: &AppState, me: &str) -> Result<TeamVault, AppError> {
    let t = st.settings.read().unwrap().team_vault.clone().ok_or_else(|| err(StatusCode::NOT_FOUND, "no team vault"))?;
    if !t.keys.contains_key(me) {
        return Err(err(StatusCode::FORBIDDEN, "you are not in the team vault: ask a member to add you"));
    }
    Ok(t)
}

/// PUT /api/v1/vault/team/members: a member adds someone, the team key sealed for them.
pub async fn team_add(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<TeamKeyReq>) -> Result<StatusCode, AppError> {
    let me = owner_of(&st, &headers)?;
    team_member(&st, &me)?;
    if !blob_ok(&r.key) || r.key.len() < 100 {
        return Err(err(StatusCode::BAD_REQUEST, "a strange key"));
    }
    let mut s = st.settings.read().unwrap().clone();
    if s.vaults.get(&r.name).is_none_or(|v| v.pubkey.is_empty()) {
        return Err(err(StatusCode::CONFLICT, "that person has not opened their own vault yet"));
    }
    s.team_vault.as_mut().unwrap().keys.insert(r.name.clone(), r.key);
    st.save_settings(s)?;
    tracing::warn!(by = %me, added = %r.name, "a member added to the team vault");
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /api/v1/vault/team/members/{name}: out of the team vault (change the passwords they
/// saw: they knew them).
pub async fn team_remove(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    let me = owner_of(&st, &headers)?;
    let t = team_member(&st, &me)?;
    if !t.keys.contains_key(&name) {
        return Err(err(StatusCode::NOT_FOUND, "not a member"));
    }
    if t.keys.len() == 1 {
        return Err(err(StatusCode::CONFLICT, "the last member: nobody could open it any more"));
    }
    let mut s = st.settings.read().unwrap().clone();
    s.team_vault.as_mut().unwrap().keys.remove(&name);
    st.save_settings(s)?;
    tracing::warn!(by = %me, removed = %name, "a member taken out of the team vault");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn team_put(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<ItemReq>) -> ApiResult<serde_json::Value> {
    let me = owner_of(&st, &headers)?;
    team_member(&st, &me)?;
    if !blob_ok(&r.meta) || r.meta.is_empty() || !blob_ok(&r.secret) {
        return Err(err(StatusCode::BAD_REQUEST, "a strange entry (sealed in the browser?)"));
    }
    let mut s = st.settings.read().unwrap().clone();
    let t = s.team_vault.as_mut().unwrap();
    let id = if r.id.is_empty() {
        if t.items.len() >= MAX_ITEMS {
            return Err(err(StatusCode::BAD_REQUEST, "1000 entries at most"));
        }
        let mut b = [0u8; 9];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
        let id = hex::encode(b);
        t.items.push(Item { id: id.clone(), meta: r.meta, secret: r.secret, updated: now() });
        id
    } else {
        let i = t.items.iter_mut().find(|i| i.id == r.id).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such entry"))?;
        i.meta = r.meta;
        if !r.secret.is_empty() {
            i.secret = r.secret;
        }
        i.updated = now();
        r.id
    };
    st.save_settings(s)?;
    audit::log(&st, &format!("vault:{me}"), "in", "vault", "a team vault entry saved", Some(true), None);
    Ok(Json(serde_json::json!({ "id": id })))
}

pub async fn team_delete(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    let me = owner_of(&st, &headers)?;
    team_member(&st, &me)?;
    let mut s = st.settings.read().unwrap().clone();
    let t = s.team_vault.as_mut().unwrap();
    let before = t.items.len();
    t.items.retain(|i| i.id != id);
    if t.items.len() == before {
        return Err(err(StatusCode::NOT_FOUND, "no such entry"));
    }
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A team entry's password: with the person's own 2FA code, like their own entries.
pub async fn team_reveal(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<RevealReq>) -> ApiResult<serde_json::Value> {
    let me = owner_of(&st, &headers)?;
    let t = team_member(&st, &me)?;
    let v = st.settings.read().unwrap().vaults.get(&me).cloned().ok_or_else(|| err(StatusCode::NOT_FOUND, "no vault"))?;
    check_code(&st, &me, bearer(&headers).unwrap_or(""), &v, &r.code)?;
    let i = t.items.iter().find(|i| i.id == r.id).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such entry"))?;
    audit::log(&st, &format!("vault:{me}"), "in", "vault", "a team password was shown (2FA)", Some(true), None);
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
