//! Family mode: the people of the home (a partner, children) get their own profile with a PIN
//! and one page — /me — with what the owner gave them: an AI chat (chat only: no commands, no
//! tools, a cheap or local model, a safe tone for children), the farm's apps (NAS, cameras,
//! media…), their VLESS way in, and Telegram. Switching between profiles is a tap.
//!
//! What a profile does NOT get: the panel, the console, the farm's AI with its tools, settings.
//! The apps themselves still ask for their own passwords: the list on /me is a door, not a lock.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Sessions of the profiles, 30 days.
const SESSION_SECS: u64 = 30 * 86400;
/// Wrong PINs in a row before a profile waits.
const MAX_FAILS: u32 = 5;
const LOCK_SECS: u64 = 300;
/// Wrong PINs over all profiles in 10 minutes before every profile waits.
const MAX_FAILS_ALL: u32 = 20;
const MAX_CHATS: usize = 30;
const MAX_MESSAGES: usize = 80;
/// How much of a chat goes back to the AI.
const CONTEXT_MESSAGES: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    /// "member" or "child" (the AI keeps to what suits a child).
    #[serde(default = "default_role")]
    pub role: String,
    #[serde(default)]
    pub emoji: String,
    #[serde(default)]
    pub pin_hash: String,
    /// Apps shown on the profile's page (catalog names).
    #[serde(default)]
    pub apps: Vec<String>,
    /// The AI chat on the page and in Telegram.
    #[serde(default = "yes")]
    pub ai: bool,
    /// Telegram chats of this person (chat only).
    #[serde(default)]
    pub telegram: Vec<i64>,
    /// A one-time code to link Telegram, and until when it works.
    #[serde(default)]
    pub tg_code: String,
    #[serde(default)]
    pub tg_code_until: u64,
    #[serde(default)]
    pub since: u64,
}

fn default_role() -> String {
    "member".into()
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct FamilySettings {
    #[serde(default)]
    pub members: Vec<Member>,
    /// The AI of the family chats: "" (the farm's AI chain), "local" (the farm's own model,
    /// nothing leaves the home) or "provider/model" (a cheap one).
    #[serde(default)]
    pub ai_model: String,
}

pub fn pin_hash(farm_id: &str, id: &str, pin: &str) -> String {
    sha256_hex(&format!("pf-family:{farm_id}:{id}:{pin}"))
}

pub fn valid_pin(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.chars().all(|c| c.is_ascii_digit())
}

/// A short id from the name (latin letters and digits), unique among the members.
pub fn new_id(name: &str, taken: &[Member]) -> String {
    let base: String = name.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    let base = if base.is_empty() { "m".to_string() } else { base };
    let mut id = base.clone();
    let mut n = 2;
    while taken.iter().any(|m| m.id == id) {
        id = format!("{base}{n}");
        n += 1;
    }
    id
}

/// The instructions the family AI works by.
pub fn system_prompt(m: &Member, lang: &str) -> String {
    let mut p = format!(
        "You are the home assistant of the {name}'s family on their PENTAFRAME home server. You talk with {name}. \
         Answer in {lang_name}, clearly and kindly. You only talk: you cannot run commands, change the home \
         server, open cameras or files, or act on the internet — if asked, say so and suggest asking the owner of the home server.",
        name = m.name,
        lang_name = brain::lang_name(lang)
    );
    if m.role == "child" {
        p.push_str(
            " The person is a child. Keep everything suitable for a child: no adult, violent, frightening or dangerous content, \
             no instructions that could hurt anyone, no personal data. For homework, explain and give hints step by step \
             rather than just the answer. On anything serious (health, safety, feeling bad, strangers online) gently say \
             to talk to a parent.",
        );
    }
    p
}

// ---------- sessions ----------

#[derive(Default)]
struct Locks {
    sessions: HashMap<String, (String, u64)>,
    fails: HashMap<String, (u32, u64)>,
    all_fails: Vec<u64>,
    all_locked_until: u64,
}

/// The open sessions (hashes), for the file that outlives a restart.
pub fn saved() -> String {
    let g = locks().lock().unwrap();
    serde_json::to_string(&crate::persist::Kept { sessions: g.sessions.clone(), last_step: Default::default() }).unwrap_or_default()
}

pub fn restore(k: crate::persist::Kept, now: u64) {
    locks().lock().unwrap().sessions.extend(k.sessions.into_iter().filter(|(_, (_, e))| *e > now));
}

fn locks() -> &'static Mutex<Locks> {
    static L: OnceLock<Mutex<Locks>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// The member behind the request (a "pfm_" session).
pub fn member_of(st: &AppState, headers: &HeaderMap) -> Result<Member, AppError> {
    let t = bearer(headers).filter(|t| t.starts_with("pfm_")).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "choose your profile and enter the PIN"))?;
    let id = {
        let mut g = locks().lock().unwrap();
        let n = now();
        g.sessions.retain(|_, (_, e)| *e > n);
        g.sessions.get(&sha256_hex(t)).map(|(id, _)| id.clone())
    };
    let id = id.ok_or_else(|| err(StatusCode::UNAUTHORIZED, "the session ended: enter the PIN again"))?;
    st.settings.read().unwrap().family.members.iter().find(|m| m.id == id).cloned().ok_or_else(|| err(StatusCode::UNAUTHORIZED, "this profile was removed"))
}

fn drop_sessions(id: &str) {
    locks().lock().unwrap().sessions.retain(|_, (m, _)| m != id);
}

// ---------- chats, kept on the control computer ----------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub updated: u64,
    pub messages: Vec<ChatMsg>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMsg {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub at: u64,
}

fn chats_path(st: &AppState, id: &str) -> std::path::PathBuf {
    std::path::Path::new(&st.cfg.db_path).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("family").join(format!("{id}.json"))
}

fn load_chats(st: &AppState, id: &str) -> Vec<Chat> {
    std::fs::read_to_string(chats_path(st, id)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_chats(st: &AppState, id: &str, chats: &[Chat]) {
    let p = chats_path(st, id);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
        }
    }
    let _ = std::fs::write(&p, serde_json::to_string(chats).unwrap_or_default());
}

fn new_chat_id() -> String {
    format!("c{:x}{:04x}", now(), rand::random::<u16>())
}

/// One message of a member to their AI chat; the answer comes back (chat only, no tools).
pub async fn ask(st: &AppState, m: &Member, chat_id: Option<&str>, text: &str) -> Result<(String, String), AppError> {
    if !m.ai {
        return Err(err(StatusCode::FORBIDDEN, "the AI chat is off for this profile"));
    }
    let text: String = text.trim().chars().take(4000).collect();
    if text.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "write something"));
    }
    let s = st.settings.read().unwrap().clone();
    let b = s.brain.clone().ok_or_else(|| err(StatusCode::CONFLICT, "the home's AI is not connected yet: ask the owner (panel → Assistant)"))?;
    let models = match s.family.ai_model.as_str() {
        "" => brain::planner_models(&b, false),
        "local" => brain::planner_models(&b, true),
        spec => brain::resolve(&b, spec).into_iter().collect(),
    };
    if models.is_empty() {
        return Err(err(StatusCode::CONFLICT, "the family AI model is not set up: ask the owner (panel → Family)"));
    }
    let mut chats = load_chats(st, &m.id);
    let idx = match chat_id.and_then(|c| chats.iter().position(|x| x.id == c)) {
        Some(i) => i,
        None => {
            chats.insert(0, Chat { id: new_chat_id(), title: text.chars().take(48).collect(), updated: now(), messages: vec![] });
            chats.truncate(MAX_CHATS);
            0
        }
    };
    let lang = chat::lang_of(&text);
    let mut msgs = vec![serde_json::json!({ "role": "system", "content": system_prompt(m, lang) })];
    let hist = &chats[idx].messages;
    for h in &hist[hist.len().saturating_sub(CONTEXT_MESSAGES)..] {
        msgs.push(serde_json::json!({ "role": h.role, "content": h.content }));
    }
    msgs.push(serde_json::json!({ "role": "user", "content": text }));
    let (answer, _, _, who) =
        brain::chat_any(&st.web, &models, &msgs, None).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("the AI did not answer: {e:#}")))?;
    let reply = answer["content"].as_str().unwrap_or("").trim().to_string();
    tracing::info!(member = %m.id, model = %who, "family chat");
    let c = &mut chats[idx];
    c.messages.push(ChatMsg { role: "user".into(), content: text, at: now() });
    c.messages.push(ChatMsg { role: "assistant".into(), content: reply.clone(), at: now() });
    if c.messages.len() > MAX_MESSAGES {
        let cut = c.messages.len() - MAX_MESSAGES;
        c.messages.drain(..cut);
    }
    c.updated = now();
    let id = c.id.clone();
    let c = chats.remove(idx);
    chats.insert(0, c);
    save_chats(st, &m.id, &chats);
    Ok((id, reply))
}

// ---------- the owner's side (panel) ----------

#[derive(Serialize)]
struct MemberView {
    id: String,
    name: String,
    role: String,
    emoji: String,
    apps: Vec<String>,
    ai: bool,
    has_pin: bool,
    telegram: usize,
    vless: usize,
    since: u64,
}

fn view(s: &settings::Settings) -> serde_json::Value {
    let members: Vec<MemberView> = s
        .family
        .members
        .iter()
        .map(|m| MemberView {
            id: m.id.clone(),
            name: m.name.clone(),
            role: m.role.clone(),
            emoji: m.emoji.clone(),
            apps: m.apps.clone(),
            ai: m.ai,
            has_pin: !m.pin_hash.is_empty(),
            telegram: m.telegram.len(),
            vless: s.entry.devices.iter().filter(|d| d.user == m.id).count(),
            since: m.since,
        })
        .collect();
    let models: Vec<String> = s
        .brain
        .as_ref()
        .map(|b| {
            let mut v = vec![format!("main/{}", b.planner_model), format!("local/{}", b.local_model)];
            v.extend(b.planner_chain.iter().cloned());
            v.dedup();
            v
        })
        .unwrap_or_default();
    serde_json::json!({ "members": members, "ai_model": s.family.ai_model, "models": models, "entry": !s.entry.host.is_empty() })
}

pub async fn get_family(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    Ok(Json(view(&s)))
}

#[derive(Deserialize)]
pub struct FamilyReq {
    #[serde(default)]
    ai_model: String,
}

pub async fn set_family(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<FamilyReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let ok = r.ai_model.is_empty() || r.ai_model == "local" || r.ai_model.split_once('/').is_some_and(|(p, m)| !p.is_empty() && !m.is_empty());
    if !ok || r.ai_model.len() > 120 {
        return Err(err(StatusCode::BAD_REQUEST, "the model: empty (the farm's AI), local, or provider/model"));
    }
    let mut s = st.settings.read().unwrap().clone();
    s.family.ai_model = r.ai_model;
    st.save_settings(s.clone())?;
    Ok(Json(view(&s)))
}

#[derive(Deserialize)]
pub struct MemberReq {
    #[serde(default)]
    id: String,
    name: String,
    #[serde(default = "default_role")]
    role: String,
    #[serde(default)]
    emoji: String,
    #[serde(default)]
    pin: String,
    #[serde(default)]
    apps: Vec<String>,
    #[serde(default = "yes")]
    ai: bool,
}

pub async fn set_member(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<MemberReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let name: String = r.name.trim().chars().filter(|c| !c.is_control()).take(32).collect();
    if name.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "name the person"));
    }
    if !matches!(r.role.as_str(), "member" | "child") {
        return Err(err(StatusCode::BAD_REQUEST, "role: member or child"));
    }
    if !r.pin.is_empty() && !valid_pin(&r.pin) {
        return Err(err(StatusCode::BAD_REQUEST, "the PIN: 4 to 8 digits"));
    }
    let known: Vec<String> = st.all_apps().into_iter().map(|a| a.name).collect();
    let apps: Vec<String> = r.apps.into_iter().filter(|a| known.contains(a)).collect();
    let emoji: String = r.emoji.chars().take(4).collect();
    let mut s = st.settings.read().unwrap().clone();
    let farm_id = s.farm_id.clone();
    let m = match s.family.members.iter_mut().find(|m| !r.id.is_empty() && m.id == r.id) {
        Some(m) => m,
        None => {
            if !r.id.is_empty() {
                return Err(err(StatusCode::NOT_FOUND, "no such profile"));
            }
            if r.pin.is_empty() {
                return Err(err(StatusCode::BAD_REQUEST, "give the new profile a PIN (4 to 8 digits)"));
            }
            if s.family.members.len() >= 16 {
                return Err(err(StatusCode::BAD_REQUEST, "16 profiles at most"));
            }
            let id = new_id(&name, &s.family.members);
            s.family.members.push(Member { id, since: now(), ..Default::default() });
            s.family.members.last_mut().unwrap()
        }
    };
    m.name = name;
    m.role = r.role;
    m.emoji = emoji;
    m.apps = apps;
    m.ai = r.ai;
    if !r.pin.is_empty() {
        m.pin_hash = pin_hash(&farm_id, &m.id, &r.pin);
        drop_sessions(&m.id.clone());
    }
    let id = m.id.clone();
    st.save_settings(s.clone())?;
    tracing::warn!(member = %id, "family profile saved");
    Ok(Json(view(&s)))
}

/// A profile goes with its sessions, chats, Telegram links and VLESS devices.
pub async fn del_member(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let before = s.family.members.len();
    s.family.members.retain(|m| m.id != id);
    if s.family.members.len() == before {
        return Err(err(StatusCode::NOT_FOUND, "no such profile"));
    }
    let had_vless = s.entry.devices.iter().any(|d| d.user == id);
    s.entry.devices.retain(|d| d.user != id);
    if had_vless && !s.entry.host.is_empty() {
        entry_push(&st, &s.entry, None).await?;
    }
    st.save_settings(s.clone())?;
    drop_sessions(&id);
    let _ = std::fs::remove_file(chats_path(&st, &id));
    tracing::warn!(member = %id, "family profile removed");
    Ok(Json(view(&s)))
}

/// A VLESS way in for this person's phone.
pub async fn member_vless(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let m = st.settings.read().unwrap().family.members.iter().find(|m| m.id == id).cloned().ok_or_else(|| err(StatusCode::NOT_FOUND, "no such profile"))?;
    let n = st.settings.read().unwrap().entry.devices.iter().filter(|d| d.user == id).count();
    let name = if n == 0 { m.name.clone() } else { format!("{} {}", m.name, n + 1) };
    entry_add_device(&st, &name, &id).await?;
    let s = st.settings.read().unwrap().clone();
    Ok(Json(view(&s)))
}

// ---------- the person's side (/me) ----------

pub async fn me_page() -> axum::response::Html<&'static str> {
    axum::response::Html(include_str!("me.html"))
}

/// Who can sign in here: names and pictures only.
pub async fn profiles(State(st): State<Shared>) -> Json<serde_json::Value> {
    let s = st.settings.read().unwrap();
    let v: Vec<_> = s
        .family
        .members
        .iter()
        .filter(|m| !m.pin_hash.is_empty())
        .map(|m| serde_json::json!({ "id": m.id, "name": m.name, "emoji": m.emoji, "role": m.role }))
        .collect();
    Json(serde_json::json!({ "profiles": v }))
}

#[derive(Deserialize)]
pub struct PinReq {
    id: String,
    pin: String,
}

pub async fn me_login(State(st): State<Shared>, Json(r): Json<PinReq>) -> ApiResult<serde_json::Value> {
    let n = now();
    {
        let mut g = locks().lock().unwrap();
        if n < g.all_locked_until {
            return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many wrong PINs: wait {} s", g.all_locked_until - n)));
        }
        if let Some((_, until)) = g.fails.get(&r.id) {
            if n < *until {
                return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many wrong PINs: wait {} s", until - n)));
            }
        }
        g.all_fails.retain(|t| *t + 600 > n);
    }
    let s = st.settings.read().unwrap().clone();
    let ok = s
        .family
        .members
        .iter()
        .find(|m| m.id == r.id)
        .is_some_and(|m| !m.pin_hash.is_empty() && secret_eq(&m.pin_hash, &pin_hash(&s.farm_id, &m.id, r.pin.trim())));
    let mut g = locks().lock().unwrap();
    if !ok {
        let e = g.fails.entry(r.id.clone()).or_insert((0, 0));
        e.0 += 1;
        if e.0 >= MAX_FAILS {
            *e = (0, n + LOCK_SECS);
        }
        g.all_fails.push(n);
        if g.all_fails.len() as u32 >= MAX_FAILS_ALL {
            g.all_fails.clear();
            g.all_locked_until = n + 600;
        }
        tracing::warn!(member = %r.id, "wrong family PIN");
        return Err(err(StatusCode::UNAUTHORIZED, "wrong PIN"));
    }
    g.fails.remove(&r.id);
    let mut b = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
    let session = format!("pfm_{}", hex::encode(b));
    g.sessions.insert(sha256_hex(&session), (r.id.clone(), n + SESSION_SECS));
    tracing::info!(member = %r.id, "family profile signed in");
    Ok(Json(serde_json::json!({ "session": session, "expires_at": n + SESSION_SECS })))
}

pub async fn me_logout(headers: HeaderMap) -> StatusCode {
    if let Some(t) = bearer(&headers) {
        locks().lock().unwrap().sessions.remove(&sha256_hex(t));
    }
    StatusCode::NO_CONTENT
}

/// The person's page: their apps (running or not), the AI chat, their VLESS links, Telegram.
pub async fn me(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let m = member_of(&st, &headers)?;
    let all = st.all_apps();
    let mine: Vec<_> = all.into_iter().filter(|a| m.apps.contains(&a.name)).collect();
    let status = if st.cfg.standalone { vec![] } else { st.kube.app_statuses(&mine).await.unwrap_or_default() };
    let ru = headers.get("accept-language").and_then(|v| v.to_str().ok()).is_some_and(|l| l.starts_with("ru"));
    let apps: Vec<_> = mine
        .iter()
        .map(|a| {
            let ready = status.iter().any(|x| x.app.name == a.name && x.ready);
            let title = if ru { a.title_ru.clone().unwrap_or_else(|| a.title.clone()) } else { a.title.clone() };
            let about = if ru { a.description_ru.clone().unwrap_or_else(|| a.description.clone()) } else { a.description.clone() };
            let connect = if a.no_web { if ru { a.connect_ru.clone().or_else(|| a.connect.clone()) } else { a.connect.clone() } } else { None };
            serde_json::json!({ "name": a.name, "title": title, "about": about, "port": a.node_port, "tls": a.tls, "ready": ready, "web": !a.no_web, "connect": connect })
        })
        .collect();
    let s = st.settings.read().unwrap().clone();
    let vless: Vec<_> = s
        .entry
        .devices
        .iter()
        .filter(|d| d.user == m.id)
        .map(|d| {
            let link = crate::entry::device_link(&s.entry, d);
            serde_json::json!({ "name": d.name, "link": link, "qr": remote::qr_svg(&link).unwrap_or_default() })
        })
        .collect();
    let chats: Vec<_> = load_chats(&st, &m.id).iter().map(|c| serde_json::json!({ "id": c.id, "title": c.title, "updated": c.updated })).collect();
    Ok(Json(serde_json::json!({
        "id": m.id, "name": m.name, "role": m.role, "emoji": m.emoji,
        "ai": m.ai && s.brain.is_some(), "apps": apps, "vless": vless, "farm_addr": crate::entry::FARM_ADDR,
        "telegram": !m.telegram.is_empty(), "bot": s.telegram.as_ref().is_some_and(|t| !t.token.is_empty() && !t.off),
        "chats": chats,
    })))
}

pub async fn me_chat_get(State(st): State<Shared>, Path(cid): Path<String>, headers: HeaderMap) -> ApiResult<Chat> {
    let m = member_of(&st, &headers)?;
    load_chats(&st, &m.id).into_iter().find(|c| c.id == cid).map(Json).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such chat"))
}

pub async fn me_chat_del(State(st): State<Shared>, Path(cid): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    let m = member_of(&st, &headers)?;
    let mut chats = load_chats(&st, &m.id);
    chats.retain(|c| c.id != cid);
    save_chats(&st, &m.id, &chats);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct SayReq {
    #[serde(default)]
    chat: String,
    text: String,
}

pub async fn me_say(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<SayReq>) -> ApiResult<serde_json::Value> {
    let m = member_of(&st, &headers)?;
    let (chat, reply) = ask(&st, &m, (!r.chat.is_empty()).then_some(r.chat.as_str()), &r.text).await?;
    Ok(Json(serde_json::json!({ "chat": chat, "reply": reply })))
}

/// A one-time code: sent to the farm's bot, it links this person's Telegram (chat only).
pub async fn me_telegram(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let m = member_of(&st, &headers)?;
    let code = format!("{:08}", rand::random::<u32>() % 100_000_000);
    let mut s = st.settings.read().unwrap().clone();
    if let Some(x) = s.family.members.iter_mut().find(|x| x.id == m.id) {
        x.tg_code = code.clone();
        x.tg_code_until = now() + 600;
    }
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "code": code })))
}

/// A Telegram chat that belongs to a member (not to the owner).
pub fn member_chat(st: &AppState, chat: i64) -> Option<Member> {
    st.settings.read().unwrap().family.members.iter().find(|m| m.telegram.contains(&chat)).cloned()
}

/// "/start CODE" or "CODE" from /me: links the chat to that member. Returns their name.
pub fn link_telegram(st: &AppState, chat: i64, text: &str) -> Option<String> {
    let code = text.trim_start_matches("/start").trim();
    if code.len() != 8 || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut s = st.settings.read().unwrap().clone();
    let n = now();
    let m = s.family.members.iter_mut().find(|m| !m.tg_code.is_empty() && m.tg_code_until > n && secret_eq(&m.tg_code, code))?;
    m.tg_code.clear();
    m.tg_code_until = 0;
    if !m.telegram.contains(&chat) {
        m.telegram.push(chat);
    }
    let name = m.name.clone();
    st.save_settings(s).ok()?;
    tracing::info!(chat, "telegram chat linked to a family profile");
    Some(name)
}

/// The current Telegram conversation of each member chat (a new one after /new).
static TG: OnceLock<Mutex<HashMap<i64, String>>> = OnceLock::new();

/// What a member writes in Telegram: /new, /apps, /help, everything else goes to their AI.
pub async fn telegram_text(st: &AppState, m: &Member, chat: i64, text: &str, ru: bool) -> String {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    match text.split_whitespace().next().unwrap_or("") {
        "/start" | "/help" => say(
            &format!("👋 {}! Пишите вопрос — отвечу. /new — новый разговор, /apps — ваши приложения.", m.name),
            &format!("👋 {}! Write a question and I will answer. /new: a new conversation, /apps: your apps.", m.name),
        ),
        "/new" => {
            TG.get_or_init(Default::default).lock().unwrap().remove(&chat);
            say("🆕 Новый разговор.", "🆕 New conversation.")
        }
        "/apps" => {
            let host = tgcmd::farm_host_pub(st);
            let apps: Vec<String> = st
                .all_apps()
                .into_iter()
                .filter(|a| m.apps.contains(&a.name))
                .map(|a| {
                    let title = if ru { a.title_ru.clone().unwrap_or(a.title.clone()) } else { a.title.clone() };
                    match (&host, a.no_web) {
                        (Some(h), false) => format!("• {title}: {}://{h}:{}", if a.tls { "https" } else { "http" }, a.node_port),
                        _ => format!("• {title}"),
                    }
                })
                .collect();
            if apps.is_empty() {
                say("Приложений пока нет — их добавляет хозяин фермы.", "No apps yet: the farm's owner adds them.")
            } else {
                apps.join("\n")
            }
        }
        w if w.starts_with('/') => say("Здесь только разговор с ИИ: /new, /apps.", "Here it is only a chat with the AI: /new, /apps."),
        _ => {
            let cur = TG.get_or_init(Default::default).lock().unwrap().get(&chat).cloned();
            match ask(st, m, cur.as_deref(), text).await {
                Ok((id, reply)) => {
                    TG.get_or_init(Default::default).lock().unwrap().insert(chat, id);
                    reply
                }
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_pins_and_prompts() {
        let ms = vec![Member { id: "anna".into(), ..Default::default() }];
        assert_eq!(new_id("Anna", &ms), "anna2");
        assert_eq!(new_id("Маша", &ms), "m");
        assert!(valid_pin("1234") && valid_pin("12345678"));
        assert!(!valid_pin("123") && !valid_pin("12a4") && !valid_pin("123456789"));
        assert_ne!(pin_hash("f", "anna", "1234"), pin_hash("f", "anna", "1235"));
        assert_ne!(pin_hash("f", "anna", "1234"), pin_hash("g", "anna", "1234"));
        let kid = Member { name: "Tim".into(), role: "child".into(), ..Default::default() };
        assert!(system_prompt(&kid, "en").contains("child"));
        let grown = Member { name: "Anna".into(), ..Default::default() };
        assert!(!system_prompt(&grown, "ru").contains("is a child"));
        assert!(system_prompt(&grown, "ru").contains("cannot run commands"));
    }
}
