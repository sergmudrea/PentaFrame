//! Invitation tokens: the only way in besides the owner's token. The owner (or an admin)
//! generates a token with its rights — the role (admin, operator, viewer), the computers, where
//! it works (the panel: registration with an e-mail and password or with the company's
//! accounts; the Telegram bot), how many times and for how long. The token is shown once; only
//! its hash is kept.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Invite {
    pub id: String,
    pub hash: String,
    #[serde(default)]
    pub label: String,
    pub role: String,
    #[serde(default)]
    pub nodes: Vec<String>,
    /// Registration in the panel (e-mail and password, or the company's accounts).
    #[serde(default)]
    pub panel: bool,
    /// Pairing a Telegram chat with the bot.
    #[serde(default)]
    pub telegram: bool,
    /// Another farm connecting here.
    #[serde(default)]
    pub farm: bool,
    /// Uses left.
    pub uses: u32,
    pub expires: u64,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub created_by: String,
    #[serde(default)]
    pub used_by: Vec<String>,
}

/// A Telegram chat that came in with an invitation (not the owner's): its rights.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct TgMember {
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default)]
    pub since: u64,
}

pub fn looks_like(t: &str) -> bool {
    t.starts_with("pfi_") && t.len() >= 20 && t.len() <= 64 && t[4..].chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn find<'a>(list: &'a mut [Invite], token: &str, channel: &str, n: u64) -> Result<&'a mut Invite, &'static str> {
    let h = sha256_hex(token.trim());
    let inv = list.iter_mut().find(|i| secret_eq(&i.hash, &h)).ok_or("unknown invitation token")?;
    if inv.expires <= n {
        return Err("the invitation has expired: ask for a new one");
    }
    if inv.uses == 0 {
        return Err("the invitation was used up: ask for a new one");
    }
    let ok = match channel {
        "panel" => inv.panel,
        "telegram" => inv.telegram,
        "farm" => inv.farm,
        _ => false,
    };
    if !ok {
        return Err(match channel {
            "telegram" => "this invitation is not for Telegram",
            "farm" => "this invitation is not for another farm",
            _ => "this invitation is not for the panel",
        });
    }
    Ok(inv)
}

/// Checks a token without using it.
pub fn peek(st: &AppState, token: &str, channel: &str) -> Result<Invite, AppError> {
    slow_down()?;
    let mut list = st.settings.read().unwrap().invites.clone();
    let r = find(&mut list, token, channel, now()).map(|i| i.clone());
    r.map_err(|e| {
        failed();
        err(StatusCode::FORBIDDEN, e)
    })
}

/// Uses a token once for `who`.
pub fn redeem(st: &AppState, token: &str, channel: &str, who: &str) -> Result<Invite, AppError> {
    slow_down()?;
    let mut s = st.settings.read().unwrap().clone();
    let n = now();
    let inv = match find(&mut s.invites, token, channel, n) {
        Ok(i) => i,
        Err(e) => {
            failed();
            return Err(err(StatusCode::FORBIDDEN, e));
        }
    };
    inv.uses -= 1;
    inv.used_by.push(format!("{who} ({channel})"));
    let out = inv.clone();
    st.save_settings(s)?;
    tracing::warn!(invite = %out.id, %who, channel, role = %out.role, "invitation used");
    audit::log(st, "invite", "in", "farm", &format!("invitation {} ({}) used by {who} via {channel} as {}", out.id, out.label, out.role), Some(true), None);
    Ok(out)
}

// Wrong tokens: 20 in 10 minutes, then everyone waits.
fn fails() -> &'static Mutex<(Vec<u64>, u64)> {
    static F: OnceLock<Mutex<(Vec<u64>, u64)>> = OnceLock::new();
    F.get_or_init(Default::default)
}
fn failed() {
    let mut g = fails().lock().unwrap();
    let n = now();
    g.0.retain(|t| t + 600 > n);
    g.0.push(n);
    if g.0.len() >= 20 {
        g.0.clear();
        g.1 = n + 600;
    }
}
fn slow_down() -> Result<(), AppError> {
    let g = fails().lock().unwrap();
    if now() < g.1 {
        return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many wrong tokens: wait {} s", g.1 - now())));
    }
    Ok(())
}

// ---------- the generator (owner and admins) ----------

#[derive(Serialize)]
struct View {
    id: String,
    label: String,
    role: String,
    nodes: Vec<String>,
    panel: bool,
    telegram: bool,
    farm: bool,
    uses: u32,
    expires: u64,
    created: u64,
    created_by: String,
    used_by: Vec<String>,
}

fn view(s: &settings::Settings) -> serde_json::Value {
    let n = now();
    let v: Vec<View> = s
        .invites
        .iter()
        .map(|i| View {
            id: i.id.clone(),
            label: i.label.clone(),
            role: i.role.clone(),
            nodes: i.nodes.clone(),
            panel: i.panel,
            telegram: i.telegram,
            farm: i.farm,
            uses: if i.expires > n { i.uses } else { 0 },
            expires: i.expires,
            created: i.created,
            created_by: i.created_by.clone(),
            used_by: i.used_by.clone(),
        })
        .collect();
    let bot = s.telegram.as_ref().map(|t| !t.token.is_empty()).unwrap_or(false);
    serde_json::json!({ "invites": v, "roles": accounts::ROLES, "bot": bot })
}

pub async fn list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    Ok(Json(view(&s)))
}

#[derive(Deserialize)]
pub struct NewReq {
    #[serde(default)]
    label: String,
    role: String,
    #[serde(default)]
    nodes: Vec<String>,
    #[serde(default)]
    panel: bool,
    #[serde(default)]
    telegram: bool,
    #[serde(default)]
    farm: bool,
    #[serde(default = "one")]
    uses: u32,
    /// How long it works, hours.
    #[serde(default = "day")]
    hours: u64,
}
fn one() -> u32 {
    1
}
fn day() -> u64 {
    24
}

/// Where a token works.
#[derive(Default, Clone, Copy)]
pub struct Channels {
    pub panel: bool,
    pub telegram: bool,
    pub farm: bool,
}

/// Makes a token; returns it (shown once) and its record.
#[allow(clippy::too_many_arguments)]
pub fn make(st: &AppState, label: &str, role: &str, nodes: Vec<String>, ch: Channels, uses: u32, hours: u64, who: &str) -> Result<(String, Invite), AppError> {
    if !accounts::ROLES.contains(&role) {
        return Err(err(StatusCode::BAD_REQUEST, "the role: admin, operator or viewer"));
    }
    if !ch.panel && !ch.telegram && !ch.farm {
        return Err(err(StatusCode::BAD_REQUEST, "where it works: the panel, Telegram or another farm"));
    }
    if !(1..=100).contains(&uses) || !(1..=24 * 90).contains(&hours) {
        return Err(err(StatusCode::BAD_REQUEST, "1 to 100 uses, 1 hour to 90 days"));
    }
    let mut b = [0u8; 24];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
    let token = format!("pfi_{}", data_encoding::BASE64URL_NOPAD.encode(&b));
    let n = now();
    let inv = Invite {
        id: token[4..12].to_lowercase(),
        hash: sha256_hex(&token),
        label: label.trim().chars().filter(|c| !c.is_control()).take(40).collect(),
        role: role.to_string(),
        nodes: nodes.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        panel: ch.panel,
        telegram: ch.telegram,
        farm: ch.farm,
        uses,
        expires: n + hours * 3600,
        created: n,
        created_by: who.to_string(),
        used_by: vec![],
    };
    let mut s = st.settings.read().unwrap().clone();
    s.invites.retain(|i| i.expires > n.saturating_sub(30 * 86400));
    if s.invites.len() >= 200 {
        return Err(err(StatusCode::BAD_REQUEST, "200 invitations at most: delete old ones"));
    }
    s.invites.push(inv.clone());
    st.save_settings(s)?;
    tracing::warn!(invite = %inv.id, role = %inv.role, "invitation created");
    Ok((token, inv))
}

pub async fn create(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NewReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let who = accounts::who(&st, &headers).map(|(n, _)| n).unwrap_or_else(|| "owner".into());
    let (token, inv) = make(&st, &r.label, &r.role, r.nodes, Channels { panel: r.panel, telegram: r.telegram, farm: r.farm }, r.uses, r.hours, &who)?;
    let s = st.settings.read().unwrap().clone();
    let mut v = view(&s);
    v["token"] = serde_json::json!(token);
    v["id"] = serde_json::json!(inv.id);
    // For another farm: the whole connection string is built by the panel with this.
    v["ca"] = serde_json::json!(farms::ca_fingerprint(&st));
    Ok(Json(v))
}

pub async fn remove(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let n = s.invites.len();
    s.invites.retain(|i| i.id != id);
    if s.invites.len() == n {
        return Err(err(StatusCode::NOT_FOUND, "no such invitation"));
    }
    st.save_settings(s.clone())?;
    Ok(Json(view(&s)))
}

// ---------- registration with an e-mail and a password ----------

struct Pending {
    invite: String,
    email: String,
    pass_hash: String,
    salt: String,
    totp: String,
    at: u64,
}

fn regs() -> &'static Mutex<HashMap<String, Pending>> {
    static R: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

pub fn valid_email(e: &str) -> bool {
    let Some((u, d)) = e.split_once('@') else { return false };
    !u.is_empty()
        && d.contains('.')
        && !d.starts_with('.')
        && !d.ends_with('.')
        && e.len() <= 120
        && e.chars().all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
}

#[derive(Deserialize)]
pub struct RegReq {
    invite: String,
    email: String,
    password: String,
}

/// Step 1: the token, the e-mail and a password; back comes the 2FA QR code to scan.
pub async fn register(State(st): State<Shared>, Json(r): Json<RegReq>) -> ApiResult<serde_json::Value> {
    let email = r.email.trim().to_lowercase();
    if !valid_email(&email) {
        return Err(err(StatusCode::BAD_REQUEST, "a real e-mail address, please"));
    }
    if r.password.chars().count() < 10 {
        return Err(err(StatusCode::BAD_REQUEST, "the password: 10 characters or more"));
    }
    peek(&st, &r.invite, "panel")?;
    if st.settings.read().unwrap().accounts.iter().any(|a| a.name == email) {
        return Err(err(StatusCode::CONFLICT, "this e-mail is registered already: sign in"));
    }
    let salt = {
        let mut b = [0u8; 16];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
        hex::encode(b)
    };
    let pass_hash = accounts::slow_hash(&salt, &r.password);
    let totp = auth::new_secret();
    let mut b = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
    let id = hex::encode(b);
    let uri = format!("otpauth://totp/PENTAFRAME:{email}?secret={totp}&issuer=PENTAFRAME&digits=6&period=30");
    let qr = remote::qr_svg(&uri)?;
    {
        let mut g = regs().lock().unwrap();
        let n = now();
        g.retain(|_, p| p.at + 900 > n);
        if g.len() > 200 {
            return Err(err(StatusCode::TOO_MANY_REQUESTS, "too many registrations at once"));
        }
        g.insert(id.clone(), Pending { invite: r.invite.trim().to_string(), email, pass_hash, salt, totp: totp.clone(), at: n });
    }
    Ok(Json(serde_json::json!({ "reg": id, "totp": totp, "uri": uri, "qr": qr })))
}

#[derive(Deserialize)]
pub struct ConfirmReq {
    reg: String,
    code: String,
}

/// Step 2: the first 2FA code; the token is used, the account is made, a session opens.
pub async fn confirm(State(st): State<Shared>, Json(r): Json<ConfirmReq>) -> ApiResult<serde_json::Value> {
    let p = {
        let g = regs().lock().unwrap();
        let p = g.get(&r.reg).ok_or_else(|| err(StatusCode::NOT_FOUND, "start the registration again"))?;
        (p.invite.clone(), p.email.clone(), p.pass_hash.clone(), p.salt.clone(), p.totp.clone(), p.at)
    };
    let (invite, email, pass_hash, salt, totp, at) = p;
    if at + 900 < now() {
        return Err(err(StatusCode::GONE, "the registration took too long: start again"));
    }
    let key = auth::decode_secret(&totp).ok_or_else(|| err(StatusCode::BAD_REQUEST, "start again"))?;
    let cur = now() / 30;
    if ![cur.saturating_sub(1), cur, cur + 1].iter().any(|s| auth::hotp(&key, *s) == r.code.trim()) {
        return Err(err(StatusCode::BAD_REQUEST, "wrong code: check the phone's clock and try the next code"));
    }
    regs().lock().unwrap().remove(&r.reg);
    let inv = redeem(&st, &invite, "panel", &email)?;
    let mut s = st.settings.read().unwrap().clone();
    if s.accounts.iter().any(|a| a.name == email) {
        return Err(err(StatusCode::CONFLICT, "this e-mail is registered already: sign in"));
    }
    s.accounts.push(accounts::Account {
        name: email.clone(),
        role: inv.role.clone(),
        pass_hash,
        salt,
        totp_secret: totp,
        nodes: if inv.role == "operator" { inv.nodes.clone() } else { vec![] },
        since: now(),
        last_login: now(),
        kind: "password".into(),
        onward: String::new(),
    });
    st.save_settings(s)?;
    let (session, expires_at) = accounts::open_session(&email);
    tracing::warn!(user = %email, role = %inv.role, "registered with an invitation");
    Ok(Json(serde_json::json!({ "session": session, "expires_at": expires_at, "role": inv.role })))
}

/// A company account (SSO) the first time: with an invitation it becomes an account.
pub fn sso_account(st: &AppState, email: &str, invite: &str) -> Result<accounts::Account, AppError> {
    let inv = redeem(st, invite, "panel", email)?;
    let mut s = st.settings.read().unwrap().clone();
    let a = accounts::Account {
        name: email.to_string(),
        role: inv.role.clone(),
        nodes: if inv.role == "operator" { inv.nodes.clone() } else { vec![] },
        since: now(),
        last_login: now(),
        kind: "sso".into(),
        ..Default::default()
    };
    s.accounts.retain(|x| x.name != email);
    s.accounts.push(a.clone());
    st.save_settings(s)?;
    Ok(a)
}

// ---------- Telegram ----------

/// "/start pfi_…" from a chat that is not paired yet: the chat joins with the token's rights.
pub fn telegram_join(st: &AppState, chat: i64, text: &str, name: &str) -> Option<Result<Invite, String>> {
    let tok = text.trim_start_matches("/start").trim();
    if !looks_like(tok) {
        return None;
    }
    Some(match redeem(st, tok, "telegram", &format!("telegram:{chat}")) {
        Ok(inv) => {
            let mut s = st.settings.read().unwrap().clone();
            if let Some(t) = s.telegram.as_mut() {
                if !t.chats.contains(&chat) {
                    t.chats.push(chat);
                }
            }
            if inv.role == "admin" {
                s.tg_members.remove(&chat.to_string());
            } else {
                let name = if inv.label.is_empty() { name.to_string() } else { inv.label.clone() };
                s.tg_members.insert(chat.to_string(), TgMember { name, role: inv.role.clone(), nodes: inv.nodes.clone(), since: now() });
            }
            match st.save_settings(s) {
                Ok(_) => Ok(inv),
                Err(e) => Err(e.to_string()),
            }
        }
        Err(AppError(_, e)) => Err(e),
    })
}

/// What a viewer may ask in Telegram.
pub const VIEW_CMDS: &[&str] =
    &["status", "version", "v", "help", "commands", "menu", "start", "nodes", "apps", "jobs", "found", "lang", "devices", "tasks", "result"];

/// May this Telegram chat (that came with an invitation) do this? None: yes.
pub fn telegram_check(st: &AppState, chat: i64, text: &str, button: &str) -> Option<String> {
    let m = st.settings.read().unwrap().tg_members.get(&chat.to_string()).cloned()?;
    let words: Vec<&str> = text.split_whitespace().collect();
    if m.role == "viewer" {
        if !button.is_empty() {
            return Some("view only".into());
        }
        let cmd = words.first().filter(|w| w.starts_with('/')).map(|w| w.trim_start_matches('/').split('@').next().unwrap_or("").to_lowercase());
        return match cmd {
            Some(c) if VIEW_CMDS.contains(&c.as_str()) => None,
            _ => Some("view only: /status, /apps, /nodes, /jobs, /version".into()),
        };
    }
    let body = serde_json::json!({ "text": text, "button": button }).to_string();
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let node_ok = |x: &str| {
        let x = x.trim_start_matches('@');
        m.nodes.iter().any(|n| n.eq_ignore_ascii_case(x))
            || rows.iter().any(|r| (r.node_id == x || r.name.eq_ignore_ascii_case(x)) && m.nodes.contains(&r.name))
            || m.nodes.contains(&resolve_node(st, x))
    };
    accounts::allowed(&m.role, &m.nodes, "POST", "/api/v1/console", body.as_bytes(), &node_ok).err().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_and_emails() {
        assert!(looks_like("pfi_abcdefghijklmnopqrstuvwxyz012345"));
        assert!(!looks_like("pfi_short") && !looks_like("123456") && !looks_like("pfi_abc def ghi jkl mno pqr"));
        assert!(valid_email("anna@corp.com") && valid_email("a.b+x@mail.co.uk"));
        assert!(!valid_email("anna") && !valid_email("a@b") && !valid_email("a b@c.com") && !valid_email("<x>@c.com"));
        let n = 1000;
        let mut list =
            vec![Invite { id: "x".into(), hash: sha256_hex("pfi_t"), role: "viewer".into(), panel: true, uses: 1, expires: 2000, ..Default::default() }];
        assert!(find(&mut list, "pfi_t", "panel", n).is_ok());
        assert!(find(&mut list, "pfi_t", "telegram", n).is_err());
        assert!(find(&mut list, "pfi_u", "panel", n).is_err());
        assert!(find(&mut list, "pfi_t", "panel", 3000).is_err());
        list[0].uses = 0;
        assert!(find(&mut list, "pfi_t", "panel", n).is_err());
    }
}
