//! Chats: each person's own conversations with the farm's AI, kept as the AI tasks they are.
//! The owner sees the conversations from the panel, Telegram and chat apps; an account only
//! its own ("panel:<name>"). New, continue, rename, delete, search, export.

use crate::*;
use serde::Deserialize;

/// Where a task from this caller comes from: "panel" for the owner, "panel:<account>".
pub fn origin_of(st: &AppState, headers: &HeaderMap) -> String {
    match accounts::who(st, headers) {
        Some((n, _)) if n != "owner" => format!("panel:{n}"),
        _ => "panel".into(),
    }
}

/// Is this conversation the caller's?
fn mine(origin_mine: &str, task_origin: &str) -> bool {
    if origin_mine == "panel" {
        // The owner: everything that is not an account's.
        !task_origin.starts_with("panel:")
    } else {
        task_origin == origin_mine
    }
}

fn title_of(t: &brain::Task) -> String {
    let s = if t.title.is_empty() { t.goal.as_str() } else { t.title.as_str() };
    let s: String = s.lines().next().unwrap_or("").chars().take(80).collect();
    if s.is_empty() {
        "…".into()
    } else {
        s
    }
}

/// The conversation as people read it: questions, answers, and short lines for actions.
pub fn transcript(t: &brain::Task) -> Vec<serde_json::Value> {
    let said: std::collections::HashSet<&str> = t.steps.iter().filter(|s| s.kind == "user").map(|s| s.detail.as_str()).collect();
    let mut out = vec![serde_json::json!({ "role": "user", "text": t.goal, "at": t.created_at })];
    let mut first_user = true;
    for m in &t.messages {
        match m["role"].as_str().unwrap_or("") {
            "user" => {
                if first_user {
                    first_user = false;
                    continue;
                }
                let c = m["content"].as_str().unwrap_or("");
                if said.contains(c) {
                    out.push(serde_json::json!({ "role": "user", "text": c }));
                }
            }
            "assistant" => {
                let mut acted = false;
                for c in m["tool_calls"].as_array().into_iter().flatten() {
                    acted = true;
                    let name = c["function"]["name"].as_str().unwrap_or("");
                    let args: serde_json::Value = serde_json::from_str(c["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or_default();
                    if name == "finish" {
                        out.push(serde_json::json!({ "role": "assistant", "text": args["summary"].as_str().unwrap_or("") }));
                    } else {
                        let what = args["command"].as_str().or(args["path"].as_str()).or(args["url"].as_str()).unwrap_or("");
                        let node = args["node"].as_str().map(|n| format!("@{n} ")).unwrap_or_default();
                        out.push(serde_json::json!({ "role": "action", "text": format!("{name}: {node}{}", what.chars().take(160).collect::<String>()) }));
                    }
                }
                let c = m["content"].as_str().unwrap_or("").trim();
                if !acted && !c.is_empty() {
                    out.push(serde_json::json!({ "role": "assistant", "text": c }));
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Deserialize)]
pub struct ListQ {
    #[serde(default)]
    q: String,
}

pub async fn list(State(st): State<Shared>, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<ListQ>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let me = origin_of(&st, &headers);
    let needle = q.q.trim().to_lowercase();
    let tasks = st.db.lock().unwrap().brain_list(500)?;
    let v: Vec<_> = tasks
        .iter()
        .filter(|t| mine(&me, &t.origin))
        .filter(|t| {
            needle.is_empty()
                || t.goal.to_lowercase().contains(&needle)
                || t.title.to_lowercase().contains(&needle)
                || t.summary.to_lowercase().contains(&needle)
                || t.messages.iter().any(|m| m["content"].as_str().is_some_and(|c| c.to_lowercase().contains(&needle)))
        })
        .map(|t| {
            serde_json::json!({
                "id": t.id, "title": title_of(t), "status": t.status, "updated_at": t.updated_at,
                "origin": t.origin, "pending": t.pending.as_ref().map(|p| p.reason.clone()),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "chats": v })))
}

fn owned(st: &AppState, headers: &HeaderMap, id: &str) -> Result<brain::Task, AppError> {
    require_admin(st, headers)?;
    let t = st.db.lock().unwrap().brain_get(id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such chat"))?;
    if !mine(&origin_of(st, headers), &t.origin) {
        return Err(err(StatusCode::NOT_FOUND, "no such chat"));
    }
    Ok(t)
}

pub async fn get(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let t = owned(&st, &headers, &id)?;
    Ok(Json(serde_json::json!({
        "id": t.id, "title": title_of(&t), "status": t.status, "updated_at": t.updated_at,
        "pending": t.pending.as_ref().map(|p| p.reason.clone()), "messages": transcript(&t),
    })))
}

#[derive(Deserialize)]
pub struct RenameReq {
    title: String,
}

pub async fn rename(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<RenameReq>) -> Result<StatusCode, AppError> {
    let mut t = owned(&st, &headers, &id)?;
    t.title = r.title.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    st.db.lock().unwrap().brain_save(&t)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    let t = owned(&st, &headers, &id)?;
    if matches!(t.status, brain::Status::Running | brain::Status::Verifying) {
        return Err(err(StatusCode::CONFLICT, "the AI is still working on it: stop it first"));
    }
    st.db.lock().unwrap().brain_delete(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The conversation as a Markdown file.
pub async fn export(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<Response, AppError> {
    let t = owned(&st, &headers, &id)?;
    let mut md = format!("# {}\n\n", title_of(&t));
    for m in transcript(&t) {
        let text = m["text"].as_str().unwrap_or("");
        match m["role"].as_str().unwrap_or("") {
            "user" => md.push_str(&format!("**> {}**\n\n", text.replace('\n', "\n> "))),
            "action" => md.push_str(&format!("- `{}`\n", text.replace('`', "'"))),
            _ => md.push_str(&format!("\n{text}\n\n")),
        }
    }
    let name: String = title_of(&t).chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).take(40).collect();
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "text/markdown; charset=utf-8".to_string()),
            (axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"chat-{}.md\"", name.trim_matches('-'))),
        ],
        md,
    )
        .into_response())
}

/// Sending into someone else's conversation is refused for accounts.
pub fn check_message(st: &AppState, headers: &HeaderMap, id: &str) -> Result<(), AppError> {
    let me = origin_of(st, headers);
    if me == "panel" {
        return Ok(());
    }
    owned(st, headers, id).map(|_| ())
}

// ---------- /chats and /chat in Telegram and the console ----------

/// The conversation the console continues, per person ("panel", "panel:ivan").
static CONSOLE_ACTIVE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

pub fn console_active(origin: &str) -> Option<String> {
    CONSOLE_ACTIVE.lock().unwrap().get(origin).cloned()
}

pub fn set_console_active(origin: &str, id: Option<&str>) {
    let mut m = CONSOLE_ACTIVE.lock().unwrap();
    match id {
        Some(id) => m.insert(origin.to_string(), id.to_string()),
        None => m.remove(origin),
    };
}

/// Whose conversations a Telegram chat sees: the owner's chats all of the owner's, an
/// invited member only the ones started from that chat.
pub fn telegram_owner(st: &AppState, chat: i64) -> String {
    if st.settings.read().unwrap().tg_members.contains_key(&chat.to_string()) {
        format!("telegram:{chat}")
    } else {
        "panel".into()
    }
}

/// This person's conversations, the latest first.
pub fn of(st: &AppState, owner: &str, needle: &str) -> Vec<brain::Task> {
    let needle = needle.trim().to_lowercase();
    let mut v: Vec<brain::Task> = st
        .db
        .lock()
        .unwrap()
        .brain_list(500)
        .unwrap_or_default()
        .into_iter()
        .filter(|t| mine(owner, &t.origin))
        .filter(|t| needle.is_empty() || title_of(t).to_lowercase().contains(&needle) || t.goal.to_lowercase().contains(&needle))
        .collect();
    v.sort_by_key(|t| std::cmp::Reverse((t.updated_at, t.created_at)));
    v
}

/// The numbers in the last list this person saw: "/chat 3" means the third line there.
static SHOWN_LIST: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Vec<String>>>> = std::sync::LazyLock::new(Default::default);

const SHOWN: usize = 10;

fn status_mark(t: &brain::Task) -> &'static str {
    match t.status {
        brain::Status::Running | brain::Status::Verifying => "⏳",
        brain::Status::WaitingApproval => "✋",
        brain::Status::Failed => "⚠️",
        _ => "💬",
    }
}

fn ago(t: u64, ru: bool) -> String {
    let d = now().saturating_sub(t);
    match (d, ru) {
        (0..=59, true) => "только что".into(),
        (0..=59, false) => "just now".into(),
        (60..=3599, true) => format!("{} мин", d / 60),
        (60..=3599, false) => format!("{} min", d / 60),
        (3600..=86399, true) => format!("{} ч", d / 3600),
        (3600..=86399, false) => format!("{} h", d / 3600),
        (_, true) => format!("{} дн", d / 86400),
        (_, false) => format!("{} d", d / 86400),
    }
}

/// "/chats [words]": the list with a button for each; ▶ marks the one being continued.
pub fn list_reply(st: &AppState, owner: &str, active: Option<&str>, needle: &str, ru: bool) -> (String, Option<serde_json::Value>) {
    let all = of(st, owner, needle);
    if all.is_empty() {
        let t = match (needle.trim().is_empty(), ru) {
            (true, true) => "Чатов пока нет: просто напишите вопрос или задачу.".to_string(),
            (true, false) => "No chats yet: just write a question or a task.".to_string(),
            (false, true) => format!("Ничего не нашлось по «{}». Все чаты: /chats", needle.trim()),
            (false, false) => format!("Nothing found for \"{}\". All chats: /chats", needle.trim()),
        };
        return (t, None);
    }
    let mut text = String::from(if ru { "Ваши чаты:\n" } else { "Your chats:\n" });
    let mut rows = vec![];
    SHOWN_LIST.lock().unwrap().insert(owner.to_string(), all.iter().take(SHOWN).map(|t| t.id.clone()).collect());
    for (i, t) in all.iter().take(SHOWN).enumerate() {
        let cur = active == Some(t.id.as_str());
        text.push_str(&format!("{}{}. {} {} · {}\n", if cur { "▶ " } else { "" }, i + 1, status_mark(t), title_of(t), ago(t.updated_at, ru)));
        let label: String = title_of(t).chars().take(28).collect();
        rows.push(vec![serde_json::json!({"text": format!("{}{}. {label}", if cur { "▶ " } else { "" }, i + 1), "callback_data": format!("c:{}", t.id)})]);
    }
    if all.len() > SHOWN {
        text.push_str(&if ru {
            format!("…и ещё {}. Поиск: /chats слово\n", all.len() - SHOWN)
        } else {
            format!("…and {} more. Search: /chats word\n", all.len() - SHOWN)
        });
    }
    text.push_str(if ru {
        "\nВернуться: кнопка или /chat номер · новый чат: /new"
    } else {
        "\nGo back: a button or /chat number · a new chat: /new"
    });
    rows.push(vec![serde_json::json!({"text": if ru { "🆕 Новый чат" } else { "🆕 New chat" }, "callback_data": "c:new"})]);
    (text, Some(serde_json::json!({ "inline_keyboard": rows })))
}

/// "/chat 3", "/chat <id>" or a button: the conversation, if it is this person's.
pub fn pick(st: &AppState, owner: &str, arg: &str) -> Option<brain::Task> {
    let arg = arg.trim();
    if let Ok(n) = arg.parse::<usize>() {
        let i = n.checked_sub(1)?;
        let shown = SHOWN_LIST.lock().unwrap().get(owner).cloned();
        let id = match shown {
            Some(ids) => ids.get(i)?.clone(),
            None => of(st, owner, "").into_iter().take(SHOWN).nth(i)?.id,
        };
        return st.db.lock().unwrap().brain_get(&id).ok().flatten().filter(|t| mine(owner, &t.origin));
    }
    st.db.lock().unwrap().brain_get(arg).ok().flatten().filter(|t| mine(owner, &t.origin))
}

/// What is said after switching: the chat, and where it stopped.
pub fn switched(t: &brain::Task, ru: bool) -> String {
    let last = transcript(t).into_iter().rev().find(|m| m["role"] != "action").and_then(|m| {
        let who = if m["role"] == "user" {
            if ru {
                "Вы"
            } else {
                "You"
            }
        } else {
            if ru {
                "ИИ"
            } else {
                "AI"
            }
        };
        m["text"].as_str().map(|x| format!("{who}: {}", brain::tail(x, 600)))
    });
    let mut s = if ru {
        format!("💬 Чат «{}». Пишите — продолжу его.", title_of(t))
    } else {
        format!("💬 Chat \"{}\". Write and I continue it.", title_of(t))
    };
    if let Some(l) = last {
        s.push_str(&format!("\n\n{l}"));
    }
    match t.status {
        brain::Status::WaitingApproval => {
            s.push_str(if ru { "\n\n✋ Ждёт вашего «да» или «нет»." } else { "\n\n✋ Waits for your yes or no." })
        }
        brain::Status::Running | brain::Status::Verifying => s.push_str(if ru {
            "\n\n⏳ ИИ ещё работает — ответ придёт сам."
        } else {
            "\n\n⏳ The AI is still working; the answer comes by itself."
        }),
        _ => {}
    }
    s
}

pub fn not_found(ru: bool) -> String {
    if ru {
        "Нет такого чата. Список: /chats".into()
    } else {
        "No such chat. The list: /chats".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose() {
        assert!(mine("panel", "panel") && mine("panel", "telegram:5") && mine("panel", "api:x"));
        assert!(!mine("panel", "panel:ivan"));
        assert!(mine("panel:ivan", "panel:ivan") && !mine("panel:ivan", "panel") && !mine("panel:ivan", "panel:olga"));
    }
}
