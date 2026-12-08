//! Accounts besides the owner: people who run the farm with the owner (a colleague, a team).
//! Each has a name, a generated password, their own 2FA (required) and a role:
//!
//! * `admin` — everything the owner does, except the owner's own 2FA;
//! * `operator` — runs the farm (apps, computers, consoles, the AI), but not its access and
//!   settings (VPN, tunnel, entrance, Telegram, accounts, AI keys); optionally only some computers;
//! * `viewer` — sees everything, changes nothing, reads no secrets.
//!
//! Every change is in the log under the account's name. The rules are checked in one place —
//! a layer in front of every API call — so a handler cannot forget them.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const SESSION_SECS: u64 = 12 * 3600;
const MAX_FAILS: u32 = 5;
const LOCK_SECS: u64 = 600;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Account {
    pub name: String,
    pub role: String,
    pub pass_hash: String,
    pub salt: String,
    pub totp_secret: String,
    /// Computers an operator may touch (names); empty: all.
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default)]
    pub since: u64,
    #[serde(default)]
    pub last_login: u64,
    /// "" (made by the owner, generated password), "password" (registered with an
    /// invitation and their own password), "sso" (the company's accounts, no password here).
    #[serde(default)]
    pub kind: String,
    /// Another farm with the admin level: may it go on from here to the farms this one is
    /// connected to? "" none (default), "limited" look only, "full" as this farm's owner may.
    /// Set by the owner only.
    #[serde(default)]
    pub onward: String,
}

pub const ONWARD: &[&str] = &["", "limited", "full"];

/// What another farm may do on with this farm's own links: the owner's setting, and only
/// for a farm at the admin level. (allowed, reason)
pub fn onward_allowed(acct: &Account, method: &str) -> Result<(), &'static str> {
    if acct.role != "admin" {
        return Err("another farm cannot go on to the farms this one is connected to (only an admin-level farm, if the owner allows it)");
    }
    match acct.onward.as_str() {
        "full" => Ok(()),
        "limited" if method == "GET" || method == "HEAD" => Ok(()),
        "limited" => Err("another farm may only look at the farms this one is connected to (the owner's setting: limited)"),
        _ => Err("another farm cannot go on to the farms this one is connected to (the owner's setting: no access)"),
    }
}

pub const ROLES: &[&str] = &["admin", "operator", "viewer"];

/// Only the owner (the admin token): their own 2FA.
const OWNER_ONLY: &[&str] = &["/api/v1/auth/2fa", "/api/v1/forensic", "/api/v1/backup/key", "/api/v1/farm-guests"];
/// Access and settings of the farm: the owner and admins.
const ADMIN_ONLY: &[&str] = &[
    "/api/v1/pool",
    "/api/v1/ot",
    "/api/v1/micro/networks",
    "/api/v1/links",
    "/api/v1/micro/code",
    "/api/v1/micro/device",
    "/api/v1/ipmi",
    "/api/v1/accounts",
    "/api/v1/backup",
    "/api/v1/shares",
    "/api/v1/sso-config",
    "/api/v1/invites",
    "/api/v1/acme",
    "/api/v1/farms",
    "/api/v1/peer/",
    "/api/v1/settings/",
    "/api/v1/brain/settings",
    "/api/v1/brain/pull",
    "/api/v1/chat/keys",
    "/api/v1/telegram",
    "/api/v1/remote",
    "/api/v1/switch",
    "/api/v1/vpn",
    "/api/v1/ssh2fa",
    "/api/v1/tunnel",
    "/api/v1/entry",
    "/api/v1/family",
    "/api/v1/custom-apps",
    "/api/v1/devices",
];
/// Changes of these are for admins (reading is for everyone).
const ADMIN_WRITE: &[&str] = &["/api/v1/update", "/api/v1/options"];
/// Computer actions that change the farm itself.
const NODE_ADMIN: &[&str] = &["approve", "retire", "promote", "demote", "role", "2fa", "reinstall"];
/// Console and Telegram commands that change access or settings.
const ADMIN_CMDS: &[&str] = &[
    "pool",
    "ot",
    "link",
    "links",
    "micro",
    "ipmi",
    "usb",
    "tunnel",
    "entry",
    "options",
    "option",
    "ssh2fa",
    "vpn",
    "2fa",
    "access",
    "settings",
    "key",
    "ai",
    "ais",
    "delai",
    "mcp",
    "delmcp",
    "update",
    "discover",
    "translate",
    "backup",
    "backups",
    "share",
];
/// What an operator limited to some computers may ask without naming one.
const SCOPED_CMDS: &[&str] =
    &["status", "version", "v", "help", "commands", "menu", "start", "nodes", "apps", "programs", "lang", "clear", "chats", "chat", "new"];

/// Is this call allowed for this role? `node_ok` says whether a computer (id, name or @name)
/// is one the account may touch.
pub fn allowed(role: &str, nodes: &[String], method: &str, path: &str, body: &[u8], node_ok: &dyn Fn(&str) -> bool) -> Result<(), &'static str> {
    let read = method == "GET" || method == "HEAD";
    // Each person's own password vault: whatever the role.
    if path == "/api/v1/logout" || path == "/api/v1/whoami" || path == "/api/v1/farm-link" || path.starts_with("/api/v1/vault") {
        return Ok(());
    }
    if OWNER_ONLY.iter().any(|p| path.starts_with(p)) {
        return Err("only the owner");
    }
    if role == "admin" {
        return Ok(());
    }
    let admin_path = ADMIN_ONLY.iter().any(|p| path.starts_with(p))
        || (!read && ADMIN_WRITE.iter().any(|p| path.starts_with(p)))
        || (path.starts_with("/api/v1/nodes/") && NODE_ADMIN.iter().any(|a| path.ends_with(&format!("/{a}"))));
    if admin_path {
        return Err("for the owner and admins only");
    }
    if role == "viewer" {
        if !read {
            return Err("view only");
        }
        if path.starts_with("/api/v1/brain/files") {
            return Err("view only: no files");
        }
        return Ok(());
    }
    if role != "operator" {
        return Err("unknown role");
    }
    // The console: commands about access and settings are the admins'.
    let console = path == "/api/v1/console" || path == "/api/v1/console/text";
    let (text, button) = if console {
        let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        (v["text"].as_str().unwrap_or("").trim().to_string(), v["button"].as_str().unwrap_or("").to_string())
    } else {
        (String::new(), String::new())
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    let (at, rest) = match words.first() {
        Some(w) if w.starts_with('@') => (Some(w.trim_start_matches('@')), &words[1..]),
        _ => (None, &words[..]),
    };
    let cmd = rest.first().filter(|w| w.starts_with('/')).map(|w| w.trim_start_matches('/').split('@').next().unwrap_or("").to_lowercase());
    if console {
        if cmd.as_deref().is_some_and(|c| ADMIN_CMDS.contains(&c)) {
            return Err("this command is for the owner and admins");
        }
        if button.starts_with("m:option") {
            return Err("options are for the owner and admins");
        }
    }
    if nodes.is_empty() {
        return Ok(());
    }
    // Limited to some computers.
    if read {
        return Ok(());
    }
    if let Some(rest) = path.strip_prefix("/api/v1/nodes/") {
        let id = rest.split('/').next().unwrap_or("");
        return if node_ok(id) { Ok(()) } else { Err("not one of your computers") };
    }
    if let Some(rest) = path.strip_prefix("/api/v1/sessions/") {
        let node = rest.split('/').next().unwrap_or("");
        return if node_ok(node) { Ok(()) } else { Err("not one of your computers") };
    }
    if console {
        if !button.is_empty() && !button.starts_with("c:") {
            return Err("buttons: only with every computer");
        }
        return match (at, cmd.as_deref()) {
            (Some(n), _) if node_ok(n) => Ok(()),
            (Some(_), _) => Err("not one of your computers"),
            (None, Some(c)) if SCOPED_CMDS.contains(&c) => Ok(()),
            _ => Err("name one of your computers: @name command"),
        };
    }
    if path.starts_with("/api/v1/logout") {
        return Ok(());
    }
    Err("with some computers only: the AI, apps and computations are for operators of the whole farm")
}

// ---------- sessions ----------

#[derive(Default)]
struct State_ {
    /// session hash -> (account, expiry)
    sessions: HashMap<String, (String, u64)>,
    last_step: HashMap<String, u64>,
    fails: HashMap<String, (u32, u64)>,
}

fn state() -> &'static Mutex<State_> {
    static S: OnceLock<Mutex<State_>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn pass_hash(salt: &str, password: &str) -> String {
    // Passwords are generated (120 bits): one round of SHA-256 with a salt is enough.
    sha256_hex(&format!("pf-account:{salt}:{password}"))
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
    hex::encode(b)
}

fn new_password() -> String {
    const A: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::thread_rng();
    (0..20).map(|_| A[rand::Rng::gen_range(&mut r, 0..A.len())] as char).collect()
}

/// The account behind a "pfu_" session.
pub fn session_user(st: &AppState, token: &str) -> Option<Account> {
    if token.starts_with("pff_") {
        return crate::farms::farm_account(st, token);
    }
    let name = {
        let mut g = state().lock().unwrap();
        let n = now();
        g.sessions.retain(|_, (_, e)| *e > n);
        g.sessions.get(&sha256_hex(token)).map(|(u, _)| u.clone())
    }?;
    st.settings.read().unwrap().accounts.iter().find(|a| a.name == name).cloned()
}

/// Who is calling: "owner", an account's name, or None.
pub fn who(st: &AppState, headers: &HeaderMap) -> Option<(String, String)> {
    match bearer(headers) {
        Some(t) if t.starts_with("pfu_") || t.starts_with("pff_") => session_user(st, t).map(|a| (a.name, a.role)),
        Some(_) if require_admin(st, headers).is_ok() => Some(("owner".into(), "admin".into())),
        _ => None,
    }
}

/// Is the caller the owner or an admin account (for handlers that hide secrets from others).
pub fn is_admin(st: &AppState, headers: &HeaderMap) -> bool {
    who(st, headers).is_some_and(|(_, r)| r == "admin")
}

pub fn login(st: &AppState, user: &str, password: &str, code: &str) -> Result<(String, u64), AppError> {
    let n = now();
    {
        let g = state().lock().unwrap();
        if let Some((_, until)) = g.fails.get(user) {
            if n < *until {
                return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many failed attempts, wait {} s", until - n)));
            }
        }
    }
    let acct = st.settings.read().unwrap().accounts.iter().find(|a| a.name == user).cloned();
    let pass_ok = acct.as_ref().is_some_and(|a| password_ok(a, password));
    let mut g = state().lock().unwrap();
    let last = g.last_step.get(user).copied().unwrap_or(0);
    let step = acct.as_ref().and_then(|a| auth::decode_secret(&a.totp_secret)).and_then(|k| {
        let cur = n / 30;
        [cur.saturating_sub(1), cur, cur + 1].into_iter().find(|&s| s > last && auth::hotp(&k, s) == code.trim())
    });
    match (pass_ok, step) {
        (true, Some(s)) => {
            g.last_step.insert(user.to_string(), s);
            g.fails.remove(user);
            let session = format!("pfu_{}", random_hex(32));
            g.sessions.insert(sha256_hex(&session), (user.to_string(), n + SESSION_SECS));
            drop(g);
            let mut set = st.settings.read().unwrap().clone();
            if let Some(a) = set.accounts.iter_mut().find(|a| a.name == user) {
                a.last_login = n;
            }
            let _ = st.save_settings(set);
            tracing::info!(user, "account signed in");
            Ok((session, n + SESSION_SECS))
        }
        _ => {
            let e = g.fails.entry(user.to_string()).or_insert((0, 0));
            e.0 += 1;
            if e.0 >= MAX_FAILS {
                *e = (0, n + LOCK_SECS);
            }
            tracing::warn!(user, "failed account sign-in");
            Err(err(StatusCode::UNAUTHORIZED, "wrong user, password or 2FA code"))
        }
    }
}

/// The open sessions (hashes) and last code steps, for the file that outlives a restart.
pub fn saved() -> String {
    let g = state().lock().unwrap();
    serde_json::to_string(&crate::persist::Kept { sessions: g.sessions.clone(), last_step: g.last_step.clone() }).unwrap_or_default()
}

pub fn restore(k: crate::persist::Kept, now: u64) {
    let mut g = state().lock().unwrap();
    g.sessions.extend(k.sessions.into_iter().filter(|(_, (_, e))| *e > now));
    for (u, s) in k.last_step {
        let e = g.last_step.entry(u).or_insert(0);
        *e = (*e).max(s);
    }
}

fn drop_sessions(name: &str) {
    state().lock().unwrap().sessions.retain(|_, (u, _)| u != name);
}

/// A session for an account that just registered or signed in another way (SSO).
pub fn open_session(name: &str) -> (String, u64) {
    let n = now();
    let session = format!("pfu_{}", random_hex(32));
    state().lock().unwrap().sessions.insert(sha256_hex(&session), (name.to_string(), n + SESSION_SECS));
    (session, n + SESSION_SECS)
}

/// PBKDF2-HMAC-SHA256 for passwords people choose themselves.
pub fn pbkdf2(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    use hmac::{Hmac, Mac};
    type H = Hmac<sha2::Sha256>;
    let mut m = H::new_from_slice(password).expect("hmac key");
    m.update(salt);
    m.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = m.finalize().into_bytes().into();
    let mut t = u;
    for _ in 1..rounds {
        let mut m = H::new_from_slice(password).expect("hmac key");
        m.update(&u);
        u = m.finalize().into_bytes().into();
        for (a, b) in t.iter_mut().zip(u.iter()) {
            *a ^= b;
        }
    }
    t
}

pub fn slow_hash(salt: &str, password: &str) -> String {
    format!("pbkdf2${}", hex::encode(pbkdf2(password.as_bytes(), salt.as_bytes(), 100_000)))
}

fn password_ok(a: &Account, password: &str) -> bool {
    if a.pass_hash.is_empty() {
        return false;
    }
    let h = if a.pass_hash.starts_with("pbkdf2$") { slow_hash(&a.salt, password) } else { pass_hash(&a.salt, password) };
    secret_eq(&a.pass_hash, &h)
}

pub fn logout(token: &str) {
    state().lock().unwrap().sessions.remove(&sha256_hex(token));
}

// ---------- the layer in front of the API ----------

pub async fn guard(axum::extract::State(st): axum::extract::State<Shared>, req: Request, next: Next) -> Response {
    let Some(token) = bearer(req.headers()).filter(|t| t.starts_with("pfu_") || t.starts_with("pff_")).map(str::to_string) else {
        return next.run(req).await;
    };
    let Some(acct) = session_user(&st, &token) else {
        return err(StatusCode::UNAUTHORIZED, "the session ended: sign in again").into_response();
    };
    let path = req.uri().path().to_string();
    let method = req.method().as_str().to_string();
    let console = path.starts_with("/api/v1/console");
    let (parts, body) = req.into_parts();
    let (bytes, body) = if console {
        let b = axum::body::to_bytes(body, 1 << 20).await.unwrap_or_default();
        (b.clone(), axum::body::Body::from(b))
    } else {
        (Default::default(), body)
    };
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let node_ok = |x: &str| {
        let x = x.trim_start_matches('@');
        acct.nodes.iter().any(|n| n.eq_ignore_ascii_case(x))
            || rows.iter().any(|r| (r.node_id == x || r.name.eq_ignore_ascii_case(x)) && acct.nodes.contains(&r.name))
            || acct.nodes.contains(&resolve_node(&st, x))
    };
    // Another farm, whatever its level, works on this farm only: it never reaches the farms this
    // one is connected to (with this farm's keys) and never connects new ones.
    // The owner decides per admin-level farm: no access, look only, or full (onward_allowed).
    if acct.kind == "farm" && (path.starts_with("/api/v1/peer/") || path.starts_with("/api/v1/farms")) {
        if let Err(why) = onward_allowed(&acct, &method) {
            tracing::warn!(user = %acct.name, %path, "refused: {why}");
            return AppError(StatusCode::FORBIDDEN, why.into()).into_response();
        }
    }
    if let Err(why) = allowed(&acct.role, &acct.nodes, &method, &path, &bytes, &node_ok) {
        tracing::warn!(user = %acct.name, %method, %path, "refused: {why}");
        return AppError(StatusCode::FORBIDDEN, format!("{why} ({}: {})", acct.name, acct.role)).into_response();
    }
    next.run(Request::from_parts(parts, body)).await
}

// ---------- the owner's page: accounts ----------

#[derive(Serialize)]
struct AccountView {
    name: String,
    kind: String,
    role: String,
    nodes: Vec<String>,
    since: u64,
    last_login: u64,
}

fn view(s: &settings::Settings) -> serde_json::Value {
    let v: Vec<AccountView> = s
        .accounts
        .iter()
        .map(|a| AccountView {
            name: a.name.clone(),
            kind: a.kind.clone(),
            role: a.role.clone(),
            nodes: a.nodes.clone(),
            since: a.since,
            last_login: a.last_login,
        })
        .collect();
    serde_json::json!({ "accounts": v, "roles": ROLES })
}

pub async fn list(axum::extract::State(st): axum::extract::State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    Ok(Json(view(&s)))
}

#[derive(Deserialize)]
pub struct AccountReq {
    name: String,
    role: String,
    #[serde(default)]
    nodes: Vec<String>,
    /// For an existing account: a new password and a new 2FA secret.
    #[serde(default)]
    reset: bool,
}

/// Adds an account (or changes its role and computers). A new one, or one reset, gets a
/// password and a 2FA QR code, shown once.
pub async fn save(axum::extract::State(st): axum::extract::State<Shared>, headers: HeaderMap, Json(r): Json<AccountReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let name = r.name.trim().to_lowercase();
    let exists = st.settings.read().unwrap().accounts.iter().any(|a| a.name == name);
    if !exists && (name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) || name == "owner") {
        return Err(err(StatusCode::BAD_REQUEST, "the name: latin letters, digits, . _ - (not \"owner\")"));
    }
    if !ROLES.contains(&r.role.as_str()) {
        return Err(err(StatusCode::BAD_REQUEST, "the role: admin, operator or viewer"));
    }
    let nodes: Vec<String> = if r.role == "operator" { r.nodes.iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect() } else { vec![] };
    let mut s = st.settings.read().unwrap().clone();
    let fresh = !s.accounts.iter().any(|a| a.name == name);
    if fresh && s.accounts.len() >= 32 {
        return Err(err(StatusCode::BAD_REQUEST, "32 accounts at most"));
    }
    if fresh {
        s.accounts.push(Account { name: name.clone(), since: now(), ..Default::default() });
    }
    let a = s.accounts.iter_mut().find(|a| a.name == name).unwrap();
    if a.kind == "sso" && r.reset {
        return Err(err(StatusCode::BAD_REQUEST, "this account signs in with the company's accounts: no password here"));
    }
    a.role = r.role.clone();
    a.nodes = nodes;
    let mut secret = serde_json::Value::Null;
    if fresh || r.reset {
        let password = new_password();
        let totp = auth::new_secret();
        a.salt = random_hex(16);
        a.pass_hash = pass_hash(&a.salt, &password);
        a.totp_secret = totp.clone();
        let uri = format!("otpauth://totp/PENTAFRAME:{name}?secret={totp}&issuer=PENTAFRAME&digits=6&period=30");
        secret = serde_json::json!({ "password": password, "totp": totp, "uri": uri, "qr": remote::qr_svg(&uri)? });
    }
    st.save_settings(s.clone())?;
    // A new role or new computers take effect at once.
    drop_sessions(&name);
    tracing::warn!(user = %name, role = %r.role, fresh, "account saved");
    let mut v = view(&s);
    v["secret"] = secret;
    Ok(Json(v))
}

pub async fn remove(
    axum::extract::State(st): axum::extract::State<Shared>,
    axum::extract::Path(name): axum::extract::Path<String>,
    headers: HeaderMap,
) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let n = s.accounts.len();
    s.accounts.retain(|a| a.name != name);
    if s.accounts.len() == n {
        return Err(err(StatusCode::NOT_FOUND, "no such account"));
    }
    st.save_settings(s.clone())?;
    drop_sessions(&name);
    tracing::warn!(user = %name, "account removed");
    Ok(Json(view(&s)))
}

pub async fn whoami(axum::extract::State(st): axum::extract::State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    if let Some(t) = bearer(&headers).filter(|t| t.starts_with("pfu_") || t.starts_with("pff_")) {
        let a = session_user(&st, t).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "sign in again"))?;
        return Ok(Json(serde_json::json!({ "name": a.name, "role": a.role, "nodes": a.nodes })));
    }
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::json!({ "name": "owner", "role": "admin", "nodes": [] })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(role: &str, nodes: &[&str], m: &str, p: &str, body: &str) -> bool {
        let nodes: Vec<String> = nodes.iter().map(|s| s.to_string()).collect();
        let n2 = nodes.clone();
        allowed(role, &nodes, m, p, body.as_bytes(), &move |x: &str| n2.iter().any(|n| n == x)).is_ok()
    }

    #[test]
    fn roles() {
        // Nobody but the owner touches the owner's 2FA.
        assert!(!ok("admin", &[], "POST", "/api/v1/auth/2fa/disable", ""));
        assert!(ok("admin", &[], "PUT", "/api/v1/vpn/farm", ""));
        // Viewers read, change nothing, read no files.
        assert!(ok("viewer", &[], "GET", "/api/v1/nodes", ""));
        assert!(!ok("viewer", &[], "POST", "/api/v1/apps/files/install", ""));
        assert!(!ok("viewer", &[], "GET", "/api/v1/telegram", ""));
        assert!(!ok("viewer", &[], "GET", "/api/v1/brain/files/x/y", ""));
        assert!(ok("viewer", &[], "POST", "/api/v1/logout", ""));
        // Operators run the farm, not its access.
        assert!(ok("operator", &[], "POST", "/api/v1/apps/files/install", ""));
        assert!(ok("operator", &[], "POST", "/api/v1/brain/tasks", ""));
        assert!(!ok("operator", &[], "PUT", "/api/v1/vpn/farm", ""));
        assert!(!ok("operator", &[], "POST", "/api/v1/entry", ""));
        assert!(!ok("operator", &[], "GET", "/api/v1/accounts", ""));
        assert!(!ok("operator", &[], "POST", "/api/v1/nodes/n1/promote", ""));
        assert!(ok("operator", &[], "POST", "/api/v1/nodes/n1/sleep", ""));
        assert!(ok("operator", &[], "GET", "/api/v1/options", ""));
        assert!(!ok("operator", &[], "POST", "/api/v1/options", ""));
        assert!(ok("operator", &[], "POST", "/api/v1/console", r#"{"text":"/install files"}"#));
        assert!(!ok("operator", &[], "POST", "/api/v1/console", r#"{"text":"/tunnel on"}"#));
        assert!(!ok("operator", &[], "POST", "/api/v1/console", r#"{"text":"@pc /vpn off farm"}"#));
        assert!(!ok("operator", &[], "POST", "/api/v1/console", r#"{"button":"m:option auto_place off"}"#));
        // Limited to some computers.
        let mine = ["lab1"];
        assert!(ok("operator", &mine, "POST", "/api/v1/console", r#"{"text":"@lab1 apt install -y htop"}"#));
        assert!(!ok("operator", &mine, "POST", "/api/v1/console", r#"{"text":"@lab2 ls"}"#));
        assert!(!ok("operator", &mine, "POST", "/api/v1/console", r#"{"text":"ls"}"#));
        assert!(!ok("operator", &mine, "POST", "/api/v1/console", r#"{"text":"find me cameras"}"#));
        assert!(ok("operator", &mine, "POST", "/api/v1/console", r#"{"text":"/status"}"#));
        assert!(ok("operator", &mine, "POST", "/api/v1/nodes/lab1/sleep", ""));
        assert!(!ok("operator", &mine, "POST", "/api/v1/nodes/lab2/sleep", ""));
        assert!(ok("operator", &mine, "POST", "/api/v1/sessions/lab1/abc/input", ""));
        assert!(!ok("operator", &mine, "POST", "/api/v1/sessions/lab2/abc/input", ""));
        assert!(!ok("operator", &mine, "POST", "/api/v1/brain/tasks", ""));
        assert!(!ok("operator", &mine, "POST", "/api/v1/apps/files/install", ""));
        assert!(ok("operator", &mine, "GET", "/api/v1/apps", ""));
    }

    #[test]
    fn passwords() {
        // RFC 7914 / PBKDF2-HMAC-SHA256 test vector.
        assert_eq!(hex::encode(pbkdf2(b"password", b"salt", 1)), "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b");
        assert_eq!(hex::encode(pbkdf2(b"password", b"salt", 2)), "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43");
        let p = new_password();
        assert_eq!(p.len(), 20);
        assert_ne!(pass_hash("a", &p), pass_hash("b", &p));
    }
}
