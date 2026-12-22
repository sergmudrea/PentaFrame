//! Micro-agents: small devices (an ESP32, a router, an old phone, a Raspberry Pi Zero) that are too
//! small for k3s. Instead of a role, each sends a passport: what it can do ("temperature",
//! "relay", "camera", "say", "display", "shell", …), its board and where it is ("kitchen").
//! The farm picks the device for a task by that passport: "switch the relay in the kitchen" goes
//! to whichever device has a relay there and is online, the least busy first.
//!
//! The protocol is plain HTTPS + JSON, so a 20-line MicroPython program speaks it:
//! * `POST /api/v1/micro/hello` {code, name, passport}: joins with a one-time code from the panel,
//!   gets its own token (`pfm_…`, kept only as a hash here);
//! * `POST /api/v1/micro/poll` (token) {readings, results}: reports, gets the tasks waiting for it.
//!
//! MQTT devices (Tasmota, ESPHome, Zigbee2MQTT) join through `agents/micro/micro_agent.py --mqtt`,
//! which speaks this protocol for them.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

/// What a device says it can do and where it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Passport {
    /// Capabilities: "temperature", "humidity", "relay", "camera", "say", "display", "shell", …
    #[serde(default)]
    pub caps: Vec<String>,
    /// "esp32", "rpi-zero", "openwrt", "android", …
    #[serde(default)]
    pub board: String,
    /// Places or groups: "kitchen", "garage".
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mem_kb: Option<u64>,
    /// Seconds between polls it intends (it may sleep on a battery).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_secs: Option<u64>,
}

/// A joined device, kept in the settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MicroDevice {
    pub id: String,
    pub name: String,
    pub token_hash: String,
    #[serde(default)]
    pub passport: Passport,
    #[serde(default)]
    pub added: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub cap: String,
    #[serde(default)]
    pub args: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TaskState {
    pub id: String,
    pub cap: String,
    pub device: String,
    /// "waiting" | "done" | "failed" | "expired"
    pub state: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub output: String,
    pub created: u64,
}

#[derive(Default)]
struct Live {
    seen: u64,
    readings: BTreeMap<String, serde_json::Value>,
    queue: VecDeque<Task>,
}

#[derive(Default)]
struct Runtime {
    live: HashMap<String, Live>,
    tasks: HashMap<String, TaskState>,
    /// hash of a one-time code → when it expires.
    codes: HashMap<String, u64>,
}

fn rt() -> &'static Mutex<Runtime> {
    static RT: OnceLock<Mutex<Runtime>> = OnceLock::new();
    RT.get_or_init(Default::default)
}

const CODE_TTL: u64 = 3600;
const TASK_TTL: u64 = 600;
const MAX_QUEUE: usize = 20;

/// Known capabilities and what the farm does with them (shown in the panel).
pub const USES: &[(&str, &str, &str)] = &[
    ("temperature", "показания в панели и в /micro", "readings in the panel and in /micro"),
    ("humidity", "показания в панели и в /micro", "readings in the panel and in /micro"),
    ("power", "показания в панели и в /micro", "readings in the panel and in /micro"),
    ("motion", "показание в панели и в /micro", "a reading in the panel and in /micro"),
    ("door", "показание в панели и в /micro", "a reading in the panel and in /micro"),
    ("relay", "включить/выключить: /micro do relay {\"on\":true}", "switch it: /micro do relay {\"on\":true}"),
    ("led", "включить/выключить: /micro do led {\"on\":true}", "switch it: /micro do led {\"on\":true}"),
    ("buzzer", "сигнал: /micro do buzzer {\"ms\":300}", "a beep: /micro do buzzer {\"ms\":300}"),
    (
        "say",
        "сказать вслух: /micro do say {\"text\":\"…\"}; голос фермы: /micro voice on",
        "speak: /micro do say {\"text\":\"…\"}; the farm's voice: /micro voice on",
    ),
    (
        "display",
        "табло: /micro do display {\"text\":\"…\"}; тревоги фермы на нём: /micro voice on",
        "a board: /micro do display {\"text\":\"…\"}; the farm's alerts on it: /micro voice on",
    ),
    ("shell", "команда на устройстве: /micro do shell {…}", "a command on the device: /micro do shell {…}"),
];

fn valid_word(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

fn clean_passport(mut p: Passport) -> Result<Passport, String> {
    p.caps = p.caps.into_iter().map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect();
    p.caps.sort();
    p.caps.dedup();
    p.tags = p.tags.into_iter().map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect();
    if p.caps.is_empty() {
        return Err("the passport names no capability (caps)".into());
    }
    if p.caps.len() > 32 || p.tags.len() > 16 {
        return Err("too many caps or tags".into());
    }
    if let Some(bad) = p.caps.iter().chain(p.tags.iter()).find(|c| !valid_word(c, 32)) {
        return Err(format!("bad capability or tag: {bad}"));
    }
    if !p.board.is_empty() && !valid_word(&p.board, 32) {
        return Err("bad board".into());
    }
    p.every_secs = p.every_secs.map(|s| s.clamp(2, 3600));
    Ok(p)
}

fn every(d: &MicroDevice) -> u64 {
    d.passport.every_secs.unwrap_or(10)
}

fn online(d: &MicroDevice, seen: u64, now: u64) -> bool {
    seen > 0 && now.saturating_sub(seen) <= (every(d) * 3).max(30)
}

/// Which device gets a task: the named one, or the online device with that capability (and
/// place, if one is asked), the least busy first, then the most recently seen.
fn pick<'a>(devices: &'a [MicroDevice], r: &Runtime, cap: &str, place: Option<&str>, name: Option<&str>, now: u64) -> Result<&'a MicroDevice, String> {
    let seen = |d: &MicroDevice| r.live.get(&d.id).map(|l| l.seen).unwrap_or(0);
    let queued = |d: &MicroDevice| r.live.get(&d.id).map(|l| l.queue.len()).unwrap_or(0);
    let mut c: Vec<&MicroDevice> = devices
        .iter()
        .filter(|d| name.is_none_or(|n| d.name.eq_ignore_ascii_case(n) || d.id == n))
        .filter(|d| d.passport.caps.iter().any(|x| x == cap))
        .filter(|d| place.is_none_or(|p| d.passport.tags.iter().any(|t| t.eq_ignore_ascii_case(p))))
        .collect();
    if c.is_empty() {
        return Err(match (name, place) {
            (Some(n), _) => format!("{n} cannot do \"{cap}\" (or there is no such device)"),
            (None, Some(p)) => format!("no device can do \"{cap}\" in \"{p}\""),
            _ => format!("no device can do \"{cap}\""),
        });
    }
    c.retain(|d| online(d, seen(d), now));
    c.sort_by_key(|d| (queued(d), std::cmp::Reverse(seen(d))));
    c.into_iter().next().ok_or_else(|| format!("the devices that can do \"{cap}\" are offline"))
}

/// Queues a task for the device the passport points to. Returns (task id, device name).
pub fn assign(st: &AppState, cap: &str, args: serde_json::Value, place: Option<&str>, name: Option<&str>) -> Result<(String, String), String> {
    let cap = cap.trim().to_lowercase();
    if !valid_word(&cap, 32) {
        return Err("bad capability".into());
    }
    if crate::weak::is_ot_cap(&cap) && !crate::weak::ot_allowed(st) {
        return Err(format!("\"{cap}\" touches industrial equipment: allowed only after the owner's consent (/ot)"));
    }
    let devices = st.settings.read().unwrap().micro.clone();
    let now = now();
    let mut r = rt().lock().unwrap();
    expire(&mut r, now);
    let d = pick(&devices, &r, &cap, place, name, now)?.clone();
    let live = r.live.entry(d.id.clone()).or_default();
    if live.queue.len() >= MAX_QUEUE {
        return Err(format!("{} has {MAX_QUEUE} tasks waiting already", d.name));
    }
    let id = format!("m{:x}", rand::random::<u64>());
    live.queue.push_back(Task { id: id.clone(), cap: cap.clone(), args });
    r.tasks.insert(id.clone(), TaskState { id: id.clone(), cap, device: d.name.clone(), state: "waiting".into(), output: String::new(), created: now });
    tracing::info!(task = %id, device = %d.name, "micro task queued");
    Ok((id, d.name))
}

fn expire(r: &mut Runtime, now: u64) {
    r.codes.retain(|_, exp| *exp > now);
    let mut gone = vec![];
    for t in r.tasks.values_mut() {
        if t.state == "waiting" && now.saturating_sub(t.created) > TASK_TTL {
            t.state = "expired".into();
            gone.push(t.id.clone());
        }
    }
    for l in r.live.values_mut() {
        l.queue.retain(|t| !gone.contains(&t.id));
    }
    r.tasks.retain(|_, t| now.saturating_sub(t.created) <= 24 * 3600);
}

/// Online devices with any of these capabilities: (name, caps, CPU threads it reported).
pub fn online_with(st: &AppState, caps: &[&str]) -> Vec<(String, Vec<String>, u64)> {
    let devices = st.settings.read().unwrap().micro.clone();
    let r = rt().lock().unwrap();
    let now = now();
    devices
        .into_iter()
        .filter(|d| d.passport.caps.iter().any(|c| caps.contains(&c.as_str())))
        .filter_map(|d| {
            let l = r.live.get(&d.id)?;
            online(&d, l.seen, now).then(|| (d.name.clone(), d.passport.caps.clone(), l.readings.get("cpu_threads").and_then(|v| v.as_u64()).unwrap_or(1)))
        })
        .collect()
}

pub fn task(id: &str) -> Option<TaskState> {
    rt().lock().unwrap().tasks.get(id).cloned()
}

// ---------- the device side ----------

#[derive(Deserialize)]
pub struct HelloReq {
    code: String,
    name: String,
    #[serde(default)]
    passport: Passport,
}

#[derive(Serialize)]
pub struct HelloResp {
    id: String,
    token: String,
    every_secs: u64,
}

pub async fn api_hello(State(st): State<Shared>, Json(r): Json<HelloReq>) -> ApiResult<HelloResp> {
    let name = r.name.trim().to_lowercase();
    if !valid_word(&name, 40) {
        return Err(err(StatusCode::BAD_REQUEST, "name: letters, digits, - _ . (up to 40)"));
    }
    let passport = clean_passport(r.passport).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    {
        let mut rt = rt().lock().unwrap();
        expire(&mut rt, now());
        if rt.codes.remove(&sha256_hex(r.code.trim())).is_none() {
            return Err(err(StatusCode::FORBIDDEN, "the join code is wrong, used or expired: make a new one in the panel"));
        }
    }
    let mut s = st.settings.read().unwrap().clone();
    if s.micro.iter().any(|d| d.name == name) {
        return Err(err(StatusCode::CONFLICT, "a device with this name has joined already: remove it in the panel first, or pick another name"));
    }
    let id = format!("u{:x}", rand::random::<u32>());
    let token = format!("pfm_{}", hex::encode(rand::random::<[u8; 24]>()));
    let every = passport.every_secs.unwrap_or(10);
    s.micro.push(MicroDevice { id: id.clone(), name: name.clone(), token_hash: sha256_hex(&token), passport, added: now() });
    st.save_settings(s)?;
    tracing::info!(device = %name, "micro-agent joined");
    Ok(Json(HelloResp { id, token, every_secs: every }))
}

#[derive(Deserialize, Default)]
pub struct PollReq {
    #[serde(default)]
    readings: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    results: Vec<ResultIn>,
    /// The device may send a new passport (a sensor added).
    #[serde(default)]
    passport: Option<Passport>,
}

#[derive(Deserialize)]
pub struct ResultIn {
    id: String,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    output: String,
}

#[derive(Serialize)]
pub struct PollResp {
    tasks: Vec<Task>,
    every_secs: u64,
}

pub async fn api_poll(State(st): State<Shared>, headers: HeaderMap, body: axum::body::Bytes) -> ApiResult<PollResp> {
    let token = bearer(&headers).filter(|t| t.starts_with("pfm_")).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "device token required"))?;
    let h = sha256_hex(token);
    let mut d = st
        .settings
        .read()
        .unwrap()
        .micro
        .iter()
        .find(|d| secret_eq(&d.token_hash, &h))
        .cloned()
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "unknown device: join again"))?;
    if body.len() > 64 * 1024 {
        return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "too much at once"));
    }
    let r: PollReq =
        if body.is_empty() { PollReq::default() } else { serde_json::from_slice(&body).map_err(|e| err(StatusCode::BAD_REQUEST, &format!("{e}")))? };
    if let Some(p) = r.passport {
        let p = clean_passport(p).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
        if p != d.passport {
            let mut s = st.settings.read().unwrap().clone();
            if let Some(x) = s.micro.iter_mut().find(|x| x.id == d.id) {
                x.passport = p.clone();
            }
            st.save_settings(s)?;
            d.passport = p;
        }
    }
    let now = now();
    let mut rt = rt().lock().unwrap();
    expire(&mut rt, now);
    for res in r.results.into_iter().take(MAX_QUEUE) {
        if crate::pool::answer(&res.id, res.ok, &res.output) {
            continue;
        }
        if let Some(t) = rt.tasks.get_mut(&res.id).filter(|t| t.device == d.name && t.state == "waiting") {
            t.state = if res.ok { "done" } else { "failed" }.into();
            t.output = res.output.chars().take(4000).collect();
        }
    }
    let kept: BTreeMap<String, serde_json::Value> =
        r.readings.iter().take(32).filter(|(k, v)| valid_word(k, 32) && !v.is_object() && !v.is_array()).map(|(k, v)| (k.clone(), v.clone())).collect();
    let live = rt.live.entry(d.id.clone()).or_default();
    live.seen = now;
    for (k, v) in r.readings.into_iter().take(32) {
        if valid_word(&k, 32) && !v.is_object() && !v.is_array() {
            live.readings.insert(k, v);
        }
    }
    // Tasks are handed out once; a device that loses them reports nothing and they expire.
    let mut tasks: Vec<Task> = live.queue.drain(..).collect();
    drop(rt);
    if !kept.is_empty() {
        crate::watch_micro::record(&st, &d.name, &kept);
    }
    // Nothing else to do: a share of a pool computation.
    if tasks.is_empty() {
        if let Some(t) = crate::pool::task_for_device(&d.name, &d.passport.caps, &d.passport.board) {
            tasks.push(t);
        }
    }
    Ok(Json(PollResp { tasks, every_secs: every(&d) }))
}

// ---------- the owner's side ----------

#[derive(Serialize)]
pub struct View {
    id: String,
    name: String,
    passport: Passport,
    online: bool,
    seen: u64,
    readings: BTreeMap<String, serde_json::Value>,
    queued: usize,
    /// What the farm does with its capabilities.
    uses: Vec<String>,
}

pub fn views(st: &AppState, ru: bool) -> Vec<View> {
    let devices = st.settings.read().unwrap().micro.clone();
    let r = rt().lock().unwrap();
    let now = now();
    devices
        .into_iter()
        .map(|d| {
            let l = r.live.get(&d.id);
            let seen = l.map(|l| l.seen).unwrap_or(0);
            let uses = d.passport.caps.iter().filter_map(|c| USES.iter().find(|u| u.0 == c).map(|u| format!("{c}: {}", if ru { u.1 } else { u.2 }))).collect();
            View {
                online: online(&d, seen, now),
                seen,
                readings: l.map(|l| l.readings.clone()).unwrap_or_default(),
                queued: l.map(|l| l.queue.len()).unwrap_or(0),
                uses,
                id: d.id,
                name: d.name,
                passport: d.passport,
            }
        })
        .collect()
}

#[derive(Deserialize, Default)]
pub struct ListQ {
    #[serde(default)]
    lang: String,
}

pub async fn api_list(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<ListQ>) -> ApiResult<Vec<View>> {
    require_admin(&st, &headers)?;
    Ok(Json(views(&st, q.lang != "en")))
}

/// A one-time join code, valid for an hour.
pub fn new_code() -> String {
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let code: String = (0..10).map(|_| A[rand::random::<usize>() % A.len()] as char).collect();
    let mut r = rt().lock().unwrap();
    r.codes.insert(sha256_hex(&code), now() + CODE_TTL);
    code
}

pub async fn api_code(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::json!({ "code": new_code(), "expires_in": CODE_TTL })))
}

pub async fn api_remove(State(st): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let Some(d) = s.micro.iter().find(|d| d.name == name || d.id == name).cloned() else {
        return Err(err(StatusCode::NOT_FOUND, "no such device"));
    };
    s.micro.retain(|x| x.id != d.id);
    st.save_settings(s)?;
    rt().lock().unwrap().live.remove(&d.id);
    tracing::info!(device = %d.name, "micro-agent removed");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct TaskReq {
    cap: String,
    #[serde(default)]
    args: serde_json::Value,
    /// A place ("kitchen") the device must be in.
    #[serde(default)]
    place: Option<String>,
    /// A device by name; empty: the farm picks by passport.
    #[serde(default)]
    device: Option<String>,
}

pub async fn api_task(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<TaskReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let place = r.place.as_deref().filter(|s| !s.is_empty());
    let device = r.device.as_deref().filter(|s| !s.is_empty());
    let (id, device) = assign(&st, &r.cap, r.args, place, device).map_err(|e| err(StatusCode::CONFLICT, &e))?;
    Ok(Json(serde_json::json!({ "id": id, "device": device })))
}

pub async fn api_task_state(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<TaskState> {
    require_admin(&st, &headers)?;
    task(&id).map(Json).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))
}

// ---------- console: /micro ----------

/// "/micro", "/micro code", "/micro do relay [kitchen] [{json}]", "/micro rm NAME".
pub async fn command(st: &AppState, args: &[&str], ru: bool) -> String {
    match args.first().copied().unwrap_or("") {
        "" | "list" | "ls" => {
            let v = views(st, ru);
            if v.is_empty() {
                return if ru {
                    "📟 Микро-устройств нет. Подключить: /micro code — одноразовый код, потом на устройстве agents/micro (ESP32, роутер, Raspberry Pi Zero, телефон).".into()
                } else {
                    "📟 No micro devices. To add one: /micro code for a one-time code, then agents/micro on the device (ESP32, router, Raspberry Pi Zero, phone).".into()
                };
            }
            let mut out = String::from(if ru { "📟 Микро-устройства\n" } else { "📟 Micro devices\n" });
            for d in v {
                let readings: Vec<String> = d.readings.iter().map(|(k, v)| format!("{k}={}", v.to_string().trim_matches('"'))).collect();
                out.push_str(&format!(
                    "{} {} ({}){}: {}{}\n",
                    if d.online { "🟢" } else { "⚪" },
                    d.name,
                    if d.passport.board.is_empty() { "?" } else { &d.passport.board },
                    if d.passport.tags.is_empty() { String::new() } else { format!(" @{}", d.passport.tags.join(",")) },
                    d.passport.caps.join(", "),
                    if readings.is_empty() { String::new() } else { format!(" · {}", readings.join(" ")) },
                ));
            }
            out.push_str(if ru {
                "Задача: /micro do relay kitchen {\"on\":true} — ферма сама выберет устройство"
            } else {
                "A task: /micro do relay kitchen {\"on\":true}: the farm picks the device"
            });
            out
        }
        "code" => {
            let c = new_code();
            if ru {
                format!("🔑 Код для подключения устройства (на час, один раз): {c}\nНа устройстве: python3 micro_agent.py --farm https://АДРЕС:7700 --code {c} --name имя --caps temperature,relay")
            } else {
                format!("🔑 A one-time code to join a device (one hour): {c}\nOn the device: python3 micro_agent.py --farm https://ADDRESS:7700 --code {c} --name NAME --caps temperature,relay")
            }
        }
        "do" => {
            let Some(cap) = args.get(1) else {
                return if ru {
                    "Как: /micro do ВОЗМОЖНОСТЬ [место] [{json}]".into()
                } else {
                    "Usage: /micro do CAPABILITY [place] [{json}]".into()
                };
            };
            let rest = args[2..].join(" ");
            let (place, json) = match rest.find('{') {
                Some(i) => (rest[..i].trim().to_string(), rest[i..].to_string()),
                None => (rest.trim().to_string(), String::new()),
            };
            let a = if json.is_empty() {
                serde_json::Value::Null
            } else {
                match serde_json::from_str(&json) {
                    Ok(v) => v,
                    Err(e) => return format!("❌ JSON: {e}"),
                }
            };
            let place = (!place.is_empty()).then_some(place);
            match assign(st, cap, a, place.as_deref(), None) {
                Ok((id, dev)) => {
                    // Wait a little for the answer: most devices poll every few seconds.
                    for _ in 0..30 {
                        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        if let Some(t) = task(&id).filter(|t| t.state != "waiting") {
                            let ok = t.state == "done";
                            return format!("{} {dev}: {}", if ok { "✅" } else { "❌" }, if t.output.is_empty() { t.state } else { t.output });
                        }
                    }
                    if ru {
                        format!("⏳ Задача {id} отдана устройству {dev}; ответа пока нет (устройство может спать)")
                    } else {
                        format!("⏳ Task {id} given to {dev}; no answer yet (the device may be asleep)")
                    }
                }
                Err(e) => format!("❌ {e}"),
            }
        }
        "chart" | "alarm" | "alarms" | "voice" => crate::watch_micro::command(st, args, ru),
        "rm" | "remove" => {
            let Some(n) = args.get(1) else { return "/micro rm NAME".into() };
            let mut s = st.settings.read().unwrap().clone();
            let before = s.micro.len();
            s.micro.retain(|d| d.name != *n);
            if s.micro.len() == before {
                return if ru { format!("❌ Нет устройства {n}") } else { format!("❌ No device {n}") };
            }
            match st.save_settings(s) {
                Ok(()) => {
                    if ru {
                        format!("🗑 {n} отключено (его ключ больше не действует)")
                    } else {
                        format!("🗑 {n} removed (its key no longer works)")
                    }
                }
                Err(e) => format!("❌ {e}"),
            }
        }
        _ => {
            if ru {
                "Как: /micro · /micro code · /micro do ВОЗМОЖНОСТЬ [место] [{json}] · /micro chart ИМЯ показание · /micro alarm temperature >30 [ИМЯ] [say] · /micro alarms · /micro voice on|off · /micro rm ИМЯ".into()
            } else {
                "Usage: /micro · /micro code · /micro do CAPABILITY [place] [{json}] · /micro chart NAME reading · /micro alarm temperature >30 [NAME] [say] · /micro alarms · /micro voice on|off · /micro rm NAME".into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, caps: &[&str], tags: &[&str]) -> MicroDevice {
        MicroDevice {
            id: format!("id-{name}"),
            name: name.into(),
            token_hash: String::new(),
            passport: Passport { caps: caps.iter().map(|s| s.to_string()).collect(), tags: tags.iter().map(|s| s.to_string()).collect(), ..Default::default() },
            added: 0,
        }
    }

    #[test]
    fn the_farm_picks_by_passport() {
        let ds = vec![dev("esp-kitchen", &["relay", "temperature"], &["kitchen"]), dev("esp-garage", &["relay"], &["garage"]), dev("cam", &["camera"], &[])];
        let mut r = Runtime::default();
        for d in &ds {
            r.live.entry(d.id.clone()).or_default().seen = 1000;
        }
        assert_eq!(pick(&ds, &r, "relay", Some("garage"), None, 1005).unwrap().name, "esp-garage");
        assert_eq!(pick(&ds, &r, "camera", None, None, 1005).unwrap().name, "cam");
        assert!(pick(&ds, &r, "say", None, None, 1005).unwrap_err().contains("no device"));
        assert!(pick(&ds, &r, "camera", Some("kitchen"), None, 1005).is_err());
        // The least busy one.
        r.live.get_mut("id-esp-kitchen").unwrap().queue.push_back(Task { id: "x".into(), cap: "relay".into(), args: serde_json::Value::Null });
        assert_eq!(pick(&ds, &r, "relay", None, None, 1005).unwrap().name, "esp-garage");
        // Offline ones are skipped, with a clear reason when none is left.
        assert!(pick(&ds, &r, "camera", None, None, 2000).unwrap_err().contains("offline"));
        // By name.
        assert_eq!(pick(&ds, &r, "relay", None, Some("esp-kitchen"), 1005).unwrap().name, "esp-kitchen");
        assert!(pick(&ds, &r, "camera", None, Some("esp-kitchen"), 1005).is_err());
    }

    #[test]
    fn passports_are_checked() {
        let p = clean_passport(Passport { caps: vec!["Relay".into(), "relay".into(), " temperature".into()], ..Default::default() }).unwrap();
        assert_eq!(p.caps, vec!["relay", "temperature"]);
        assert!(clean_passport(Passport::default()).is_err());
        assert!(clean_passport(Passport { caps: vec!["rm -rf".into()], ..Default::default() }).is_err());
        assert_eq!(clean_passport(Passport { caps: vec!["x".into()], every_secs: Some(1), ..Default::default() }).unwrap().every_secs, Some(2));
    }
}
