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
    let e = Entry { ts: now(), via: via.into(), dir: dir.into(), to: to.into(), text, ok, task: task.map(String::from) };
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

/// Where a typed line goes, as the history shows it.
pub fn dest(text: &str) -> String {
    match tgcmd::route(text) {
        tgcmd::Route::Farm(_) => "farm".into(),
        tgcmd::Route::Shell { node, .. } | tgcmd::Route::NodeHelp(node) => format!("pc:{node}"),
        tgcmd::Route::Ai(_) => "ai".into(),
    }
}

/// Did an answer report a failure? ("⚠️ …", "(exit 2)", "⛔")
pub fn ok_of(text: &str) -> Option<bool> {
    let t = text.trim_start();
    if t.is_empty() {
        return None;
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
}

/// The latest entries (newest last), filtered by text and channel; AI tasks show how they ended.
pub fn read(st: &AppState, limit: usize, q: &str, via: &str) -> Vec<serde_json::Value> {
    let all = {
        let _g = LOCK.lock().unwrap();
        std::fs::read_to_string(path(st)).unwrap_or_default()
    };
    let q = q.to_lowercase();
    let mut out: Vec<Entry> = all
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Entry>(l).ok())
        .filter(|e| via.is_empty() || e.via.starts_with(via))
        .filter(|e| q.is_empty() || e.text.to_lowercase().contains(&q) || e.to.to_lowercase().contains(&q))
        .take(limit.clamp(1, 2000))
        .collect();
    out.reverse();
    let db = st.db.lock().unwrap();
    out.into_iter()
        .map(|e| {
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
    Ok(Json(read(&st, q.limit.unwrap_or(300), q.q.as_deref().unwrap_or(""), q.via.as_deref().unwrap_or(""))))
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
        assert_eq!(mask("@pc1 apt install -y htop"), "@pc1 apt install -y htop");
        assert_eq!(mask("поставь nextcloud на /srv/cloud"), "поставь nextcloud на /srv/cloud");
    }
}
