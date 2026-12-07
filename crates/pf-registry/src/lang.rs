//! Language packs. Russian and English are built in; any other language is a JSON file
//! (`<code>.json`) in the `lang` folder next to the farm database. The panel, the Telegram
//! bot, the console API and the `pf` command use it.
//!
//! The template (`pf-registry --lang-template`, GET /api/v1/lang/template, lang/TEMPLATE.json in
//! the repository) lists every text: its Russian original, the English one, where it is
//! shown, and an empty "text" to fill. Empty texts fall back to English (or Russian).
//!
//! Panel texts are keyed by their Russian original; texts the farm says (bot, console,
//! messages) by their English one, with placeholders {1}, {2}… for the parts that change.

use crate::*;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::RwLock;

pub const FORMAT: &str = "pentaframe-lang/1";

/// Texts the farm itself says, collected from the sources by lab/lang/extract.py.
const SERVER_JSON: &str = include_str!("../lang/server.json");
/// The panel: its English table and its table of the farm's English messages, read from it.
const PANEL_HTML: &str = include_str!("panel.html");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// What the text is found by: the Russian original (panel) or the English text (farm).
    pub key: String,
    pub ru: String,
    pub en: String,
    /// Where it is shown: "panel", "panel-message" (a farm message shown in the panel), or the
    /// source file of a bot/console text ("tgcmd.rs"...).
    #[serde(rename = "where")]
    pub where_: String,
    /// The translation; empty: not translated yet.
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pack {
    #[serde(default)]
    pub format: String,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    /// Shown where a text is empty: "en" or "ru".
    #[serde(default = "default_fallback")]
    pub fallback: String,
    #[serde(default)]
    pub strings: Vec<Entry>,
}

fn default_fallback() -> String {
    "en".into()
}

/// A loaded pack, ready to translate.
struct Loaded {
    pack: Pack,
    /// Panel: Russian original → translation.
    panel: HashMap<String, String>,
    /// Farm texts: English → translation (exact).
    exact: HashMap<String, String>,
    /// Farm texts with placeholders: (literal parts, translation), longest first.
    patterns: Vec<(Vec<String>, Vec<usize>, String)>,
}

static PACKS: std::sync::LazyLock<RwLock<HashMap<String, Loaded>>> = std::sync::LazyLock::new(Default::default);
static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

pub fn valid_code(c: &str) -> bool {
    (2..=8).contains(&c.len()) && c.chars().all(|x| x.is_ascii_lowercase() || x == '-') && c.chars().next().is_some_and(|x| x.is_ascii_lowercase())
}

/// Reads every pack in `dir` (call at start; again after a change).
pub fn init(dir: std::path::PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = DIR.set(dir);
    reload();
}

/// Changes with every reload: the leader copies the packs into the cluster when it moves.
pub static VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Every pack, compact (only translated texts), for the cluster copy: (file name, JSON).
pub fn snapshot() -> Vec<(String, String)> {
    PACKS
        .read()
        .unwrap()
        .values()
        .map(|l| {
            let mut p = l.pack.clone();
            p.strings.retain(|e| !e.text.trim().is_empty());
            for e in &mut p.strings {
                e.ru.clear();
                e.en.clear();
            }
            (format!("{}.json", p.code), serde_json::to_string(&p).unwrap_or_default())
        })
        .collect()
}

/// Packs from the cluster (a new leader): written into the lang folder, then loaded.
pub fn restore(files: Vec<(String, String)>) {
    let Some(dir) = DIR.get() else { return };
    for (name, body) in files {
        let code = name.trim_end_matches(".json");
        if valid_code(code) && parse(&body).is_ok() && !dir.join(&name).exists() {
            let _ = std::fs::write(dir.join(&name), body);
        }
    }
    reload();
}

pub fn reload() {
    VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let Some(dir) = DIR.get() else { return };
    let mut map = HashMap::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "json") {
            match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| parse(&t)) {
                Ok(pack) if pack.code != "ru" && pack.code != "en" => {
                    map.insert(pack.code.clone(), load(pack));
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(file = %p.display(), "language pack not loaded: {e}"),
            }
        }
    }
    if !map.is_empty() {
        tracing::info!(packs = ?map.keys().collect::<Vec<_>>(), "language packs");
    }
    *PACKS.write().unwrap() = map;
}

pub fn parse(text: &str) -> Result<Pack, String> {
    let p: Pack = serde_json::from_str(text).map_err(|e| format!("not a language pack: {e}"))?;
    if !p.format.is_empty() && p.format != FORMAT {
        return Err(format!("format {} is not {FORMAT}", p.format));
    }
    if !valid_code(&p.code) {
        return Err("code: 2-8 lowercase letters (es, fr, zh, pt-br)".into());
    }
    if p.name.trim().is_empty() || p.name.len() > 60 {
        return Err("name: the language's own name (Español)".into());
    }
    Ok(p)
}

/// Splits "Saved {1} of {2}" into literals ["Saved ", " of ", ""] and placeholders [1, 2].
fn split_template(t: &str) -> (Vec<String>, Vec<usize>) {
    let mut lits = vec![String::new()];
    let mut ph = vec![];
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        if let Some(j) = after.find('}') {
            if let Ok(n) = after[..j].parse::<usize>() {
                lits.last_mut().unwrap().push_str(&rest[..i]);
                ph.push(n);
                lits.push(String::new());
                rest = &after[j + 1..];
                continue;
            }
        }
        lits.last_mut().unwrap().push_str(&rest[..=i]);
        rest = after;
    }
    lits.last_mut().unwrap().push_str(rest);
    (lits, ph)
}

fn load(pack: Pack) -> Loaded {
    let mut panel = HashMap::new();
    let mut exact = HashMap::new();
    let mut patterns = vec![];
    for e in &pack.strings {
        let text = e.text.trim();
        if text.is_empty() {
            continue;
        }
        if e.where_ == "panel" {
            panel.insert(e.key.clone(), text.to_string());
        } else {
            let (lits, ph) = split_template(&e.key);
            if ph.is_empty() {
                exact.insert(e.key.trim().to_string(), text.to_string());
            } else {
                patterns.push((lits, ph, text.to_string()));
            }
        }
    }
    patterns.sort_by_key(|(l, _, _)| std::cmp::Reverse(l.iter().map(|x| x.len()).sum::<usize>()));
    Loaded { pack, panel, exact, patterns }
}

/// Matches `line` against literal parts; the captured pieces in order.
fn match_parts(line: &str, lits: &[String]) -> Option<Vec<String>> {
    let first = &lits[0];
    let last = lits.last().unwrap();
    if !line.starts_with(first.as_str()) || line.len() < first.len() + last.len() || !line.ends_with(last.as_str()) {
        return None;
    }
    let end = line.len() - last.len();
    let mut pos = first.len();
    let mut caps = vec![];
    for (i, lit) in lits.iter().enumerate().skip(1) {
        if i == lits.len() - 1 {
            if pos > end {
                return None;
            }
            caps.push(line[pos..end].to_string());
        } else {
            let hay = &line[pos..end];
            let at = if lit.is_empty() { Some(0) } else { hay.find(lit.as_str()) }?;
            caps.push(hay[..at].to_string());
            pos += at + lit.len();
        }
    }
    Some(caps)
}

fn translate_line(l: &Loaded, line: &str) -> String {
    let lead = &line[..line.len() - line.trim_start().len()];
    let body = line.trim();
    if body.is_empty() {
        return line.to_string();
    }
    if let Some(t) = l.exact.get(body) {
        return format!("{lead}{t}");
    }
    for (lits, ph, tr) in &l.patterns {
        if let Some(caps) = match_parts(body, lits) {
            let mut out = tr.clone();
            for (k, n) in ph.iter().enumerate() {
                out = out.replace(&format!("{{{n}}}"), caps.get(k).map(String::as_str).unwrap_or(""));
            }
            return format!("{lead}{out}");
        }
    }
    line.to_string()
}

/// The farm's English text in language `code` (as far as its pack goes; ru/en: unchanged).
pub fn tr(code: &str, text: &str) -> String {
    if code == "ru" || code == "en" || code.is_empty() {
        return text.to_string();
    }
    let packs = PACKS.read().unwrap();
    let Some(l) = packs.get(code) else { return text.to_string() };
    if let Some(t) = l.exact.get(text.trim()) {
        return t.clone();
    }
    text.split('\n').map(|line| translate_line(l, line)).collect::<Vec<_>>().join("\n")
}

/// Button labels of a Telegram-style keyboard, in language `code`.
pub fn tr_keyboard(code: &str, kb: &mut serde_json::Value) {
    if code == "ru" || code == "en" || code.is_empty() {
        return;
    }
    match kb {
        serde_json::Value::Object(m) => {
            if let Some(serde_json::Value::String(t)) = m.get_mut("text") {
                *t = tr(code, t);
            }
            for (_, v) in m.iter_mut() {
                if v.is_array() || v.is_object() {
                    tr_keyboard(code, v);
                }
            }
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(|v| tr_keyboard(code, v)),
        _ => {}
    }
}

/// Is there a pack for `code` (or is it ru/en)?
pub fn known(code: &str) -> bool {
    code == "ru" || code == "en" || PACKS.read().unwrap().contains_key(code)
}

/// The language's name for the AI ("Spanish (Español)").
pub fn ai_name(code: &str) -> String {
    match code {
        "ru" => "Russian".into(),
        "en" | "" => "English".into(),
        c => PACKS.read().unwrap().get(c).map(|l| format!("{} (ISO code {c})", l.pack.name)).unwrap_or_else(|| format!("the language with ISO code {c}")),
    }
}

/// Pairs "key": "value" of a JS object literal `const NAME = { ... };` in the panel.
fn js_table(name: &str) -> Vec<(String, String)> {
    let start = format!("const {name} = {{");
    let Some(i) = PANEL_HTML.find(&start) else { return vec![] };
    let body = &PANEL_HTML[i + start.len()..];
    let body = &body[..body.find("\n};").unwrap_or(body.len())];
    let mut out = vec![];
    let mut rest = body;
    // "key": "value" — JSON strings, so serde reads each one.
    while let Some(k0) = rest.find('"') {
        let Some(klen) = string_len(&rest[k0..]) else { break };
        let key = &rest[k0..k0 + klen];
        let after = rest[k0 + klen..].trim_start();
        let Some(after) = after.strip_prefix(':') else {
            rest = &rest[k0 + klen..];
            continue;
        };
        let after = after.trim_start();
        let Some(vlen) = after.starts_with('"').then(|| string_len(after)).flatten() else {
            rest = after;
            continue;
        };
        if let (Ok(k), Ok(v)) = (serde_json::from_str::<String>(key), serde_json::from_str::<String>(&after[..vlen])) {
            out.push((k, v));
        }
        rest = &after[vlen..];
    }
    out
}

/// Length of the JSON string literal at the start of `s` (with its quotes).
fn string_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Every text to translate, with its Russian and English versions; `text` from `pack` if given.
pub fn template(pack: Option<&Pack>) -> Vec<Entry> {
    let have: HashMap<(String, bool), String> =
        pack.map(|p| p.strings.iter().map(|e| ((e.key.clone(), e.where_ == "panel"), e.text.clone())).collect()).unwrap_or_default();
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let cyr = |s: &str| s.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c));
    for (k, v) in js_table("EN") {
        // A few rows of that table go the other way (English farm message → Russian).
        let (key, ru, en, w) = if cyr(&k) { (k.clone(), k, v, "panel") } else { (k.clone(), v, k, "panel-message") };
        if seen.insert((key.clone(), w == "panel")) {
            let text = have.get(&(key.clone(), w == "panel")).cloned().unwrap_or_default();
            out.push(Entry { key, ru, en, where_: w.into(), text });
        }
    }
    for (en, ru) in js_table("RU_SERVER") {
        if seen.insert((en.clone(), false)) {
            let text = have.get(&(en.clone(), false)).cloned().unwrap_or_default();
            out.push(Entry { key: en.clone(), ru, en, where_: "panel-message".into(), text });
        }
    }
    #[derive(Deserialize)]
    struct S {
        en: String,
        ru: String,
        #[serde(rename = "where")]
        where_: String,
    }
    for s in serde_json::from_str::<Vec<S>>(SERVER_JSON).unwrap_or_default() {
        if seen.insert((s.en.clone(), false)) {
            let text = have.get(&(s.en.clone(), false)).cloned().unwrap_or_default();
            out.push(Entry { key: s.en.clone(), ru: s.ru, en: s.en, where_: s.where_, text });
        }
    }
    out
}

/// The file a translator fills in.
pub fn template_json(pack: Option<&Pack>) -> serde_json::Value {
    let p = pack.cloned();
    serde_json::json!({
        "format": FORMAT,
        "code": p.as_ref().map(|p| p.code.clone()).unwrap_or_default(),
        "name": p.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
        "author": p.as_ref().map(|p| p.author.clone()).unwrap_or_default(),
        "fallback": p.as_ref().map(|p| p.fallback.clone()).unwrap_or_else(|| "en".into()),
        "fields": {
            "format": "do not change",
            "code": "the language's code: es, fr, de, zh, pt-br… (2-8 lowercase letters)",
            "name": "the language's own name: Español, Français, 中文",
            "author": "who translated it (optional)",
            "fallback": "shown where \"text\" is empty: en or ru",
            "strings[].key": "do not change: what the text is found by",
            "strings[].ru / strings[].en": "the Russian and English versions, for reference",
            "strings[].where": "panel: the web panel; panel-message: a farm message in the panel; *.rs: the Telegram bot, the console, messages",
            "strings[].text": "YOUR TRANSLATION. Keep {1}, {2}… (they are replaced by names and numbers), emoji, /commands, @names and code as they are"
        },
        "how_to": [
            "1. Fill \"code\" and \"name\", then \"text\" of every entry you can (empty ones stay English).",
            "2. Panel -> Settings -> Languages -> Upload a translation (or copy the file as <code>.json into the farm's lang folder, /var/lib/pf-registry/lang).",
            "3. Pick the language: the panel's language list, /lang <code> in Telegram, PF_LANG=<code> for the pf command.",
            "Get the newest template after a farm update: Settings -> Languages -> Download the template (your translations are kept in it)."
        ],
        "strings": template(pack),
    })
}

/// What the panel needs for a language.
pub fn panel_view(code: &str) -> Option<serde_json::Value> {
    let packs = PACKS.read().unwrap();
    let l = packs.get(code)?;
    let server: HashMap<String, String> = l
        .pack
        .strings
        .iter()
        .filter(|e| e.where_ != "panel" && !e.text.trim().is_empty() && !e.key.contains("{1}"))
        .map(|e| (e.key.clone(), e.text.clone()))
        .collect();
    Some(serde_json::json!({ "code": l.pack.code, "name": l.pack.name, "fallback": l.pack.fallback, "panel": l.panel, "server": server }))
}

#[derive(Serialize)]
pub struct Info {
    pub code: String,
    pub name: String,
    pub author: String,
    pub builtin: bool,
    /// Share of texts translated, percent.
    pub done: u32,
    /// The AI is translating it right now.
    pub translating: bool,
}

pub fn list() -> Vec<Info> {
    let total = template(None).len().max(1);
    let mut v = vec![
        Info { code: "ru".into(), name: "Русский".into(), author: String::new(), builtin: true, done: 100, translating: false },
        Info { code: "en".into(), name: "English".into(), author: String::new(), builtin: true, done: 100, translating: false },
    ];
    let packs = PACKS.read().unwrap();
    let mut codes: Vec<&String> = packs.keys().collect();
    codes.sort();
    for c in codes {
        let l = &packs[c];
        let done = l.pack.strings.iter().filter(|e| !e.text.trim().is_empty()).count();
        v.push(Info {
            code: c.clone(),
            name: l.pack.name.clone(),
            author: l.pack.author.clone(),
            builtin: false,
            done: (done * 100 / total).min(100) as u32,
            translating: RUNNING.lock().unwrap().contains(c),
        });
    }
    drop(packs);
    // A translation that has not saved its first part yet.
    for c in RUNNING.lock().unwrap().iter() {
        if !v.iter().any(|i| &i.code == c) {
            v.push(Info { code: c.clone(), name: c.clone(), author: "AI".into(), builtin: false, done: 0, translating: true });
        }
    }
    v
}

// ---------- translating with the connected AI ----------

static RUNNING: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);

fn placeholders(s: &str) -> Vec<String> {
    let (_, mut ph) = split_template(s);
    ph.sort();
    ph.into_iter().map(|n| n.to_string()).collect()
}

/// The answer's text, without ``` fences.
fn answer_text(msg: &serde_json::Value) -> String {
    let t = msg["content"].as_str().unwrap_or("").trim();
    let t = t.trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    t.to_string()
}

async fn ask(st: &AppState, system: &str, user: &str) -> Result<String, String> {
    let models = brain::planner_models(&brain_settings(st), false);
    let msgs = [serde_json::json!({"role": "system", "content": system}), serde_json::json!({"role": "user", "content": user})];
    brain::chat_any(&st.web, &models, &msgs, None).await.map(|(m, ..)| answer_text(&m)).map_err(|e| format!("{e:#}"))
}

fn save(pack: &Pack) -> Result<(), String> {
    let dir = DIR.get().ok_or("no language folder")?;
    let body = serde_json::to_string_pretty(&template_json(Some(pack))).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{}.json", pack.code)), body).map_err(|e| e.to_string())?;
    reload();
    Ok(())
}

/// Starts translating the farm into `code` with the connected AI: only the texts still
/// empty, in parts of 40, saved after each part (the panel shows the share growing).
pub fn start_ai(st: Shared, code: String, name: String) -> Result<usize, String> {
    if !valid_code(&code) || code == "ru" || code == "en" {
        return Err("language code: 2-8 lowercase letters, not ru/en (es, fr, de, zh, pt-br…)".into());
    }
    if !RUNNING.lock().unwrap().insert(code.clone()) {
        return Err("this language is being translated already".into());
    }
    let mut pack = PACKS.read().unwrap().get(&code).map(|l| l.pack.clone()).unwrap_or(Pack {
        format: FORMAT.into(),
        code: code.clone(),
        name: name.clone(),
        author: "AI".into(),
        fallback: "en".into(),
        strings: vec![],
    });
    if !name.is_empty() {
        pack.name = name;
    }
    pack.strings = template(Some(&pack));
    let todo: Vec<usize> = (0..pack.strings.len()).filter(|&i| pack.strings[i].text.trim().is_empty()).collect();
    let n = todo.len();
    tokio::spawn(async move {
        let result = translate_all(&st, pack, todo).await;
        RUNNING.lock().unwrap().remove(&code);
        let msg = match result {
            Ok((name, pct)) => format!("🌐 Перевод интерфейса готов: {name} ({code}) — {pct}%. Выбрать: список языков в панели, /lang {code}.\n🌐 Translation ready: {name} ({code}), {pct}%. Pick it: the panel's language list, /lang {code}."),
            Err(e) => format!("⚠️ Перевод на {code} остановился / translation into {code} stopped: {e}. Повторить / again: /translate {code}"),
        };
        alert(st, msg).await;
    });
    Ok(n)
}

async fn translate_all(st: &Shared, mut pack: Pack, todo: Vec<usize>) -> Result<(String, u32), String> {
    if pack.name.trim().is_empty() {
        let n = ask(
            st,
            "Answer with the name only, nothing else.",
            &format!("The name of the language with ISO code \"{}\", written in that language itself (e.g. Español, Français, 中文).", pack.code),
        )
        .await?;
        pack.name = n.lines().next().unwrap_or("").trim().trim_matches(['"', '.', '*']).chars().take(40).collect();
        if pack.name.is_empty() {
            pack.name = pack.code.clone();
        }
    }
    let target = format!("{} (ISO code {})", pack.name, pack.code);
    let system = format!(
        "You translate the interface of PENTAFRAME, a home compute farm (a web panel, a Telegram bot, a console), into {target}. \
For every item translate \"en\" (\"ru\" is the Russian original, for meaning). Rules: short, natural interface wording; \
keep {{1}}, {{2}}… placeholders exactly; keep emoji, /commands, @names, file paths, code, commands, URLs and product names \
(PENTAFRAME, k3s, RustDesk, Telegram, WireGuard, DeepSeek…) unchanged; keep the same number of lines. \
Reply with ONLY a JSON object mapping each item's \"i\" to its translation, e.g. {{\"12\": \"…\"}}."
    );
    let mut failed = 0;
    for part in todo.chunks(40) {
        let items: Vec<serde_json::Value> = part.iter().map(|&i| serde_json::json!({"i": i, "en": pack.strings[i].en, "ru": pack.strings[i].ru})).collect();
        let answer = match ask(st, &system, &serde_json::to_string(&items).unwrap_or_default()).await {
            Ok(a) => a,
            Err(e) => {
                failed += 1;
                if failed >= 3 {
                    save(&pack)?;
                    return Err(e);
                }
                continue;
            }
        };
        let map: HashMap<String, serde_json::Value> = serde_json::from_str(&answer).unwrap_or_default();
        for &i in part {
            if let Some(t) = map.get(&i.to_string()).and_then(|v| v.as_str()) {
                let t = t.trim();
                // A translation that lost a placeholder would show broken text: skip it.
                if !t.is_empty() && placeholders(t) == placeholders(&pack.strings[i].en) {
                    pack.strings[i].text = t.to_string();
                }
            }
        }
        save(&pack)?;
    }
    let total = pack.strings.len().max(1);
    let done = pack.strings.iter().filter(|e| !e.text.trim().is_empty()).count();
    Ok((pack.name.clone(), (done * 100 / total) as u32))
}

// ---------- API ----------

pub async fn api_list() -> Json<Vec<Info>> {
    Json(list())
}

pub async fn api_template(axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>) -> Response {
    let base = q.get("from").and_then(|c| PACKS.read().unwrap().get(c).map(|l| l.pack.clone()));
    let body = serde_json::to_string_pretty(&template_json(base.as_ref())).unwrap_or_default();
    let name = base.as_ref().map(|p| format!("{}.json", p.code)).unwrap_or_else(|| "pentaframe-lang-TEMPLATE.json".into());
    (
        [
            (axum::http::header::CONTENT_TYPE, "application/json; charset=utf-8".to_string()),
            (axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
        ],
        body,
    )
        .into_response()
}

pub async fn api_get(Path(code): Path<String>) -> Result<Json<serde_json::Value>, AppError> {
    panel_view(&code).map(Json).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such language pack"))
}

/// Adds or replaces a pack (the file a translator filled in).
pub async fn api_put(State(st): State<Shared>, headers: HeaderMap, body: String) -> Result<Json<serde_json::Value>, AppError> {
    require_admin(&st, &headers)?;
    let p = parse(&body).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    if p.code == "ru" || p.code == "en" {
        return Err(err(StatusCode::BAD_REQUEST, "ru and en are built in; give the pack another code"));
    }
    let dir = DIR.get().ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "no language folder"))?;
    std::fs::write(dir.join(format!("{}.json", p.code)), body).map_err(|e| AppError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    reload();
    let done = list().into_iter().find(|i| i.code == p.code).map(|i| i.done).unwrap_or(0);
    Ok(Json(serde_json::json!({ "code": p.code, "name": p.name, "done": done })))
}

pub async fn api_delete(State(st): State<Shared>, headers: HeaderMap, Path(code): Path<String>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if !valid_code(&code) {
        return Err(err(StatusCode::BAD_REQUEST, "bad code"));
    }
    if let Some(dir) = DIR.get() {
        let _ = std::fs::remove_file(dir.join(format!("{code}.json")));
    }
    reload();
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_has_panel_and_farm_texts() {
        let t = template(None);
        assert!(t.iter().any(|e| e.where_ == "panel" && e.key == "Войти" && e.en == "Sign in"));
        assert!(t.iter().any(|e| e.where_.ends_with(".rs")));
        assert!(t.len() > 300, "{}", t.len());
    }

    #[test]
    fn placeholders_carry_over() {
        let mut pack =
            Pack { format: FORMAT.into(), code: "es".into(), name: "Español".into(), author: String::new(), fallback: "en".into(), strings: vec![] };
        pack.strings.push(Entry {
            key: "No such command: {1}. All commands: /help".into(),
            ru: String::new(),
            en: String::new(),
            where_: "tgcmd.rs".into(),
            text: "No existe el comando {1}. Todos: /help".into(),
        });
        pack.strings.push(Entry { key: "Cancelled.".into(), ru: String::new(), en: String::new(), where_: "console.rs".into(), text: "Cancelado.".into() });
        PACKS.write().unwrap().insert("es".into(), load(pack));
        assert_eq!(tr("es", "No such command: /foo. All commands: /help"), "No existe el comando /foo. Todos: /help");
        assert_eq!(tr("es", "Cancelled.\n  Cancelled.\nother"), "Cancelado.\n  Cancelado.\nother");
        assert_eq!(tr("en", "Cancelled."), "Cancelled.");
        PACKS.write().unwrap().remove("es");
    }
}
