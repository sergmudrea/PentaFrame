//! The admin's history: every line sent from the panel console or the Telegram bot,
//! where it went (farm, a computer, the AI), and every answer, with whether it worked.
//! Kept as JSON lines next to the database; the oldest half goes when it passes 8 MB.
//! Keys, tokens and 2FA codes are masked before they are written.

use crate::*;
use serde::Serialize;
use std::io::Write as _;

static LOCK: Mutex<()> = Mutex::new(());
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub ts: u64,
    /// "panel" or "telegram:<chat>".
    pub via: String,
    /// "in": what the admin sent; "out": the answer.
    pub dir: String,
    /// Where a line went: "farm", "pc:<name>" ("pc:" = the main one), "ai", "button".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    pub text: String,
    /// For answers: did it work (None: just information).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// Started and still going (an update, a backup): the result comes as a later entry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    /// An AI task this line started or answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

fn path(st: &AppState) -> std::path::PathBuf {
    std::path::Path::new(&st.cfg.db_path).parent().unwrap_or(std::path::Path::new(".")).join("history.jsonl")
}

/// Hides what must not sit in a log: API keys, tokens, passwords, one-time codes.
pub fn mask(text: &str) -> String {
    let t = text.trim();
    if t.len() == 6 && t.chars().all(|c| c.is_ascii_digit()) {
        return "•••••• (2FA)".into();
    }
    // "/ipmi add name host user PASSWORD [@pc]": the fifth word is a password, whatever it looks like.
    let words: Vec<&str> = t.split_whitespace().collect();
    if let Some(i) = words.windows(2).position(|w| w[0] == "/ipmi" && w[1] == "add") {
        if words.len() > i + 5 {
            let head = words[..i + 5].join(" ");
            let tail = words[i + 6..].join(" ");
            return format!("{head} ••• (password){}{tail}", if tail.is_empty() { "" } else { " " });
        }
    }
    let secretish = |w: &str| {
        let w = w.trim_matches(|c: char| "\"'()[]<>,;".contains(c));
        let v = w.split_once('=').map(|(k, v)| if k.len() < 40 { v } else { w }).unwrap_or(w);
        let lower = v.to_lowercase();
        ["sk-", "sk_", "ghp_", "gho_", "github_pat_", "xoxb-", "xoxp-", "aiza", "hf_", "pfk_", "gsk_", "pplx-", "glpat-", "bearer="]
            .iter()
            .any(|p| lower.starts_with(p))
            || w.to_lowercase().starts_with("bearer=")
            || w.to_lowercase().contains("password=")
            || w.to_lowercase().contains("api_key=")
            || (v.len() >= 28 && v.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && v.chars().any(|c| c.is_ascii_digit()) && !v.contains('.'))
            || (v.contains(':') && v.len() > 40 && v.split(':').next().is_some_and(|a| a.len() >= 8 && a.chars().all(|c| c.is_ascii_digit())))
    };
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let words: Vec<String> = line
            .split(' ')
            .map(|w| {
                if secretish(w) {
                    let keep: String = w.chars().take(4).collect();
                    format!("{keep}•••")
                } else {
                    w.to_string()
                }
            })
            .collect();
        out.push_str(&words.join(" "));
    }
    out
}

pub fn log(st: &AppState, via: &str, dir: &str, to: &str, text: &str, ok: Option<bool>, task: Option<&str>) {
    let mut text = mask(text);
    if text.len() > 6000 {
        let mut cut = 6000;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str(" …");
    }
    let pending = dir == "out" && in_progress(&text);
    let ok = if pending { None } else { ok };
    let e = Entry { ts: now(), via: via.into(), dir: dir.into(), to: to.into(), text, ok, pending, task: task.map(String::from) };
    let Ok(line) = serde_json::to_string(&e) else { return };
    let _g = LOCK.lock().unwrap();
    let p = path(st);
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > MAX_BYTES) {
        if let Ok(all) = std::fs::read_to_string(&p) {
            let lines: Vec<&str> = all.lines().collect();
            let keep = lines[lines.len() / 2..].join("\n");
            let _ = std::fs::write(&p, keep + "\n");
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{line}");
    }
}

/// A panel action in words: "PUT /nodes/15704f…/label" → "Короткое имя компьютеру pf-virtualbox-15704f".
pub fn describe(st: &AppState, method: &str, path: &str) -> String {
    let seg: Vec<&str> = path.trim_matches('/').split('/').collect();
    let node = |id: &str| st.db.lock().unwrap().by_id(id).ok().flatten().map(|n| n.name).unwrap_or_else(|| id.to_string());
    let text = match (method, seg.as_slice()) {
        ("POST", ["apps", a, "install"]) => format!("Установить приложение «{a}»"),
        ("POST", ["apps", a, "remove"]) => format!("Удалить приложение «{a}»"),
        ("PUT", ["nodes", id, "label"]) => format!("Короткое имя компьютеру {}", node(id)),
        ("POST", ["nodes", id, "approve"]) => format!("Одобрить компьютер {}", node(id)),
        ("POST", ["nodes", id, "retire"]) => format!("Вывести компьютер {} из фермы", node(id)),
        ("POST", ["nodes", id, "promote"]) => format!("Сделать {} главным", node(id)),
        ("POST", ["nodes", id, "demote"]) => format!("Снять {} с главных", node(id)),
        ("POST", ["nodes", id, "role"]) => format!("Роль компьютера {}", node(id)),
        ("POST", ["nodes", id, "usb"]) => format!("USB по сети на {}", node(id)),
        ("POST", ["nodes", id, "sleep"]) => format!("Усыпить {}", node(id)),
        ("POST", ["nodes", id, "wake"]) => format!("Разбудить {}", node(id)),
        ("POST", ["nodes", id, "reinstall"]) => format!("Переустановить {}", node(id)),
        ("PUT", ["brain", "settings"]) => "Сохранить настройки ассистента и ИИ".into(),
        ("POST", ["brain", "tasks"]) => "Новая задача ИИ".into(),
        ("POST", ["brain", "tasks", id, "approve"]) => format!("Решение по шагу задачи {id}"),
        ("POST", ["brain", "tasks", id, "cancel"]) => format!("Остановить задачу {id}"),
        ("POST", ["brain", "tasks", id, "message"]) => format!("Сообщение в задачу {id}"),
        ("POST", ["brain", "pull"]) => "Скачать модель в ИИ фермы".into(),
        ("POST", ["chat", "keys"]) => "Создать ключ для чат-приложения".into(),
        ("DELETE", ["chat", "keys", k]) => format!("Удалить ключ чата «{k}»"),
        ("PUT", ["telegram"]) => "Подключить бота Telegram".into(),
        ("DELETE", ["telegram", "chats", c]) => format!("Отвязать чат Telegram {c}"),
        ("PUT", ["remote", "endpoint"]) => "Адрес фермы в интернете (VPN)".into(),
        ("POST", ["remote", "enable"]) => "Включить VPN".into(),
        ("POST", ["remote", "peers"]) => "Добавить устройство в VPN".into(),
        ("DELETE", ["remote", "peers", p]) => format!("Отключить устройство VPN «{p}»"),
        ("PUT", ["remote", "notify"]) => "Настройки письма «ферма в сети»".into(),
        ("POST", ["remote", "notify", "test"]) => "Проверочное письмо".into(),
        ("PUT", ["settings", "approval"]) => "Подключение новых узлов (с проверкой или без)".into(),
        ("PUT", ["settings", "storage"]) => "Хранилище данных приложений".into(),
        ("POST", ["devices"]) => "Добавить внешнее устройство".into(),
        ("DELETE", ["devices", d]) => format!("Убрать устройство «{d}»"),
        ("POST", ["custom-apps"]) => "Добавить своё приложение".into(),
        ("DELETE", ["custom-apps", a]) => format!("Убрать своё приложение «{a}»"),
        ("POST", ["jobs"]) => "Новое вычисление".into(),
        ("DELETE", ["jobs", j]) => format!("Удалить вычисление «{j}»"),
        ("POST", ["update"]) => "Обновить ферму".into(),
        ("POST", ["sessions"]) => "Запустить программу в окне".into(),
        ("POST", ["auth", "2fa", "setup"]) => "Двухфакторный вход: новый QR-код".into(),
        ("POST", ["auth", "2fa", "enable"]) => "Двухфакторный вход: включить".into(),
        ("POST", ["auth", "2fa", "disable"]) => "Двухфакторный вход: выключить".into(),
        _ => String::new(),
    };
    if text.is_empty() {
        format!("{method} {path}")
    } else {
        format!("{text}  ·  {method} {path}")
    }
}

/// A request's JSON in one masked line: `label: pc · lite: true`.
pub fn body_summary(bytes: &[u8]) -> String {
    let Ok(serde_json::Value::Object(m)) = serde_json::from_slice::<serde_json::Value>(bytes) else { return String::new() };
    let secret = |k: &str| ["key", "token", "password", "secret", "code", "api_key", "smtp_password"].iter().any(|x| k.to_lowercase().contains(x));
    let mut parts = vec![];
    for (k, v) in m.iter().take(12) {
        let val = if secret(k) {
            if v.as_str().is_some_and(|x| x.is_empty()) {
                "(пусто)".to_string()
            } else {
                "•••".to_string()
            }
        } else {
            match v {
                serde_json::Value::String(x) => x.chars().take(120).collect(),
                serde_json::Value::Array(a) => format!("[{} шт.]", a.len()),
                serde_json::Value::Object(_) => "{…}".into(),
                x => x.to_string(),
            }
        };
        parts.push(format!("{k}: {val}"));
    }
    parts.join(" · ")
}

pub fn ok_word(code: StatusCode) -> &'static str {
    match code.as_u16() {
        202 => "принято, выполняется в фоне",
        204 => "сделано",
        201 => "создано",
        _ => "готово",
    }
}

pub fn fail_word(code: StatusCode) -> &'static str {
    match code.as_u16() {
        400 => "не принято: неверные данные",
        403 => "запрещено",
        404 => "не найдено",
        409 => "сейчас нельзя",
        502 => "не получилось выполнить",
        503 => "ферма занята или меняется главный",
        _ => "ошибка",
    }
}

/// Where a typed line goes, as the history shows it.
pub fn dest(text: &str) -> String {
    // A bare 6-digit code is the answer to the farm's 2FA question, not a task for the AI.
    let t = text.trim();
    if t.len() == 6 && t.chars().all(|c| c.is_ascii_digit()) {
        return "farm".into();
    }
    match tgcmd::route(text) {
        tgcmd::Route::Farm(_) => "farm".into(),
        tgcmd::Route::Shell { node, .. } | tgcmd::Route::NodeHelp(node) => format!("pc:{node}"),
        tgcmd::Route::Ai(_) => "ai".into(),
    }
}

/// Did an answer report a failure? ("⚠️ …", "(exit 2)", "⛔")
/// An answer that only says something has begun: "🔄 Updating…", "💾 The backup started…".
pub fn in_progress(text: &str) -> bool {
    let t = text.trim_start();
    ["🔄", "⏳", "💾 Копия началась", "💾 The backup started", "📦 Ставлю", "📦 Installing", "🔐 Чтобы", "🔐 To ", "Настраиваю", "Setting up"]
        .iter()
        .any(|p| t.starts_with(p))
}

pub fn ok_of(text: &str) -> Option<bool> {
    let t = text.trim_start();
    if t.is_empty() || in_progress(t) {
        return None;
    }
    if t.starts_with("🔐 Опасные") || t.starts_with("🔐 Dangerous") {
        return Some(false);
    }
    if t.starts_with("⚠️")
        || t.starts_with('⛔')
        || t.contains("\n(exit ")
        || t.contains("Wrong code")
        || t.contains("Неверный код")
        || t.starts_with("Нет компьютера")
        || t.starts_with("No computer")
        || t.starts_with("Нет такой команды")
        || t.starts_with("No such command")
    {
        Some(false)
    } else {
        Some(true)
    }
}

#[derive(Deserialize)]
pub struct Query {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub via: Option<String>,
    /// Only entries after / before these Unix times (the panel's period: since the last download…).
    #[serde(default)]
    pub since: Option<u64>,
    #[serde(default)]
    pub until: Option<u64>,
}

/// The latest entries (newest last), filtered by text and channel; AI tasks show how they ended.
pub fn read(st: &AppState, limit: usize, q: &str, via: &str) -> Vec<serde_json::Value> {
    read_period(st, limit, q, via, 0, u64::MAX)
}

pub fn read_period(st: &AppState, limit: usize, q: &str, via: &str, since: u64, until: u64) -> Vec<serde_json::Value> {
    let all = {
        let _g = LOCK.lock().unwrap();
        std::fs::read_to_string(path(st)).unwrap_or_default()
    };
    let q = q.to_lowercase();
    let mut out: Vec<Entry> = all
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Entry>(l).ok())
        .filter(|e| e.ts > since && e.ts < until)
        .filter(|e| via.is_empty() || e.via.starts_with(via))
        .filter(|e| q.is_empty() || e.text.to_lowercase().contains(&q) || e.to.to_lowercase().contains(&q))
        .take(limit.clamp(1, 2000))
        .collect();
    out.reverse();
    let db = st.db.lock().unwrap();
    out.into_iter()
        .map(|e| {
            // Entries written before the "in progress" state: "🔄 Updating…" was stored as done.
            let mut e = e;
            if e.dir == "out" && !e.pending && in_progress(&e.text) {
                e.pending = true;
                e.ok = None;
            }
            let mut v = serde_json::to_value(&e).unwrap_or_default();
            if let Some(Ok(Some(t))) = e.task.as_deref().map(|id| db.brain_get(id)) {
                v["task_status"] = serde_json::to_value(t.status).unwrap_or_default();
                v["task_summary"] = serde_json::Value::String(brain::tail(&t.summary, 600).to_string());
            }
            v
        })
        .collect()
}

pub async fn api(State(st): State<Shared>, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<Query>) -> ApiResult<Vec<serde_json::Value>> {
    require_admin(&st, &headers)?;
    Ok(Json(read_period(
        &st,
        q.limit.unwrap_or(300),
        q.q.as_deref().unwrap_or(""),
        q.via.as_deref().unwrap_or(""),
        q.since.unwrap_or(0),
        q.until.unwrap_or(u64::MAX),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_reach_the_log() {
        assert_eq!(mask("123456"), "•••••• (2FA)");
        assert!(!mask("/key sk-abcdef0123456789abcdef").contains("0123456789"));
        assert!(!mask("/ai groq gsk_ABCDEF0123456789xyz llama").contains("0123456789"));
        assert!(!mask("/mcp gh https://x/mcp bearer=ghp_secret123").contains("secret123"));
        assert!(!mask("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw").contains("AAHdq"));
        assert_eq!(mask("df -h"), "df -h");
        assert!(in_progress("🔄 Обновляюсь из последнего релиза…") && ok_of("🔄 Updating…").is_none());
        assert_eq!(ok_of("✅ Обновлено до 1.0.0-rc.9"), Some(true));
        assert_eq!(ok_of("⚠️ no"), Some(false));
        assert_eq!(mask("/ipmi add r640 192.168.1.50 ADMIN Secret123"), "/ipmi add r640 192.168.1.50 ADMIN ••• (password)");
        assert!(!mask("/ipmi add r640 10.0.0.5 root pw1 @pc1").contains("pw1"));
        assert_eq!(ok_of("🔐 Dangerous actions from Telegram need two-factor sign-in."), Some(false));
        assert!(ok_of("🔐 Чтобы удалить приложение files, пришли код").is_none());
        assert_eq!(mask("@pc1 apt install -y htop"), "@pc1 apt install -y htop");
        assert_eq!(mask("поставь nextcloud на /srv/cloud"), "поставь nextcloud на /srv/cloud");
    }
}
