//! Chat windows to the brain ("spider" mode): an OpenAI-compatible API, so any
//! chat app (Open WebUI, LibreChat, Chatbox, phone apps, code editors) can talk
//! to the farm's brain, plus the keys those apps use.

use crate::*;
use axum::response::sse::{Event, KeepAlive, Sse};
use std::convert::Infallible;

pub const MODEL: &str = "pentaframe";
pub const MODEL_LOCAL: &str = "pentaframe-local";

/// "ru" when a fair share of the letters is Cyrillic (names of programs are Latin), else "en".
pub fn lang_of(text: &str) -> &'static str {
    let cyr = text.chars().filter(|c| ('\u{400}'..='\u{4FF}').contains(c)).count();
    let lat = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    if cyr > 0 && cyr * 2 >= lat {
        "ru"
    } else {
        "en"
    }
}

/// Text of an OpenAI message: a string, or an array of parts.
pub fn content_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Conversation key: the key's name plus the chat's first message.
pub fn conv_key(key_name: &str, first: &str) -> String {
    sha256_hex(&format!("{key_name}\n{first}"))[..20].to_string()
}

// ---------- keys (panel) ----------

#[derive(serde::Serialize)]
pub struct KeyView {
    name: String,
    created_at: u64,
    compute: bool,
}

#[derive(serde::Serialize)]
pub struct KeysView {
    keys: Vec<KeyView>,
    models: [&'static str; 2],
}

pub async fn list_keys(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<KeysView> {
    require_admin(&st, &headers)?;
    let keys = st.settings.read().unwrap().chat_keys.iter().map(|k| KeyView { name: k.name.clone(), created_at: k.created_at, compute: k.compute }).collect();
    Ok(Json(KeysView { keys, models: [MODEL, MODEL_LOCAL] }))
}

#[derive(Deserialize)]
pub struct NewKeyReq {
    name: String,
    /// Also for computing on the farm (programs from a computer, pool jobs).
    #[serde(default)]
    compute: bool,
}

pub async fn new_key(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NewKeyReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let name = r.name.trim().to_string();
    if name.is_empty() || name.len() > 40 || !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
        return Err(err(StatusCode::BAD_REQUEST, "key name: letters, digits, - and _, up to 40"));
    }
    let mut s = st.settings.read().unwrap().clone();
    if s.chat_keys.iter().any(|k| k.name == name) {
        return Err(err(StatusCode::CONFLICT, "a key with this name already exists"));
    }
    let key = format!("pfk_{}", random_hex(24));
    s.chat_keys.push(settings::ChatKey { name: name.clone(), hash: sha256_hex(&key), created_at: now(), compute: r.compute });
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "name": name, "key": key, "model": MODEL })))
}

pub async fn delete_key(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let before = s.chat_keys.len();
    s.chat_keys.retain(|k| k.name != name);
    if s.chat_keys.len() == before {
        return Err(err(StatusCode::NOT_FOUND, "no such key"));
    }
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Name of the chat key in the request, or "admin" for an admin session.
pub fn caller(st: &AppState, headers: &HeaderMap) -> Result<String, AppError> {
    if let Some(t) = bearer(headers) {
        if t.starts_with("pfk_") {
            let h = sha256_hex(t);
            if let Some(k) = st.settings.read().unwrap().chat_keys.iter().find(|k| secret_eq(&k.hash, &h)) {
                return Ok(k.name.clone());
            }
            return Err(err(StatusCode::UNAUTHORIZED, "unknown chat key"));
        }
    }
    require_admin(st, headers).map(|_| "admin".to_string())
}

// ---------- OpenAI-compatible API ----------

pub async fn models(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    caller(&st, &headers)?;
    let m = |id: &str| serde_json::json!({"id": id, "object": "model", "created": 0, "owned_by": "pentaframe"});
    Ok(Json(serde_json::json!({"object": "list", "data": [m(MODEL), m(MODEL_LOCAL)]})))
}

#[derive(Deserialize)]
pub struct ChatReq {
    #[serde(default)]
    pub model: String,
    pub messages: Vec<serde_json::Value>,
    #[serde(default)]
    pub stream: bool,
}

/// Finds or starts the conversation for this request; returns the task id.
fn route(st: &Shared, key: &str, r: &ChatReq) -> Result<String, AppError> {
    let users: Vec<String> = r.messages.iter().filter(|m| m["role"] == "user").map(|m| content_text(&m["content"])).filter(|t| !t.trim().is_empty()).collect();
    let (Some(first), Some(last)) = (users.first(), users.last()) else {
        return Err(err(StatusCode::BAD_REQUEST, "no user message"));
    };
    let conv = conv_key(key, first);
    if users.len() > 1 {
        let found = st.db.lock().unwrap().brain_list(300)?.into_iter().find(|t| t.conv == conv);
        if let Some(t) = found {
            if t.status == brain::Status::Running || t.status == brain::Status::Verifying {
                return Ok(t.id); // still busy: wait for it again
            }
            brain_say(st, &t.id, last)?;
            return Ok(t.id);
        }
    }
    // Chat apps send their own title/tag/follow-up generation requests; those are not tasks.
    brain_start(st, last, lang_of(last), &format!("api:{key}"), &conv, r.model == MODEL_LOCAL)
}

fn completion(id: &str, model: &str, (tin, tout): (u64, u64), text: String) -> serde_json::Value {
    serde_json::json!({
        "id": format!("chatcmpl-{id}"),
        "object": "chat.completion",
        "created": now(),
        "model": model,
        "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": tin, "completion_tokens": tout, "total_tokens": tin + tout}
    })
}

fn chunk(id: &str, model: &str, content: &str, done: bool) -> Event {
    let v = serde_json::json!({
        "id": format!("chatcmpl-{id}"),
        "object": "chat.completion.chunk",
        "created": now(),
        "model": model,
        "choices": [{"index": 0, "delta": if done { serde_json::json!({}) } else { serde_json::json!({"role": "assistant", "content": content}) },
            "finish_reason": if done { serde_json::json!("stop") } else { serde_json::Value::Null }}]
    });
    Event::default().data(v.to_string())
}

/// One progress line for a step, as a chat app shows it while the brain works.
pub fn progress_line(s: &brain::Step) -> Option<String> {
    let first = s.detail.lines().next().unwrap_or("");
    let short: String = first.chars().take(160).collect();
    match s.kind.as_str() {
        "shell" => Some(format!("> ⚙️ `{short}`{}\n", s.exit.filter(|e| *e != 0).map(|e| format!(" → exit {e}")).unwrap_or_default())),
        "write" => Some(format!("> 📝 {short}\n")),
        "read" => Some(format!("> 📖 {short}\n")),
        "mcp" => Some(format!("> 🧰 {short}\n")),
        "farm" => Some(format!("> 🕸 {short}\n")),
        "verdict" => Some(format!("> 🔎 {short}\n")),
        _ => None,
    }
}

/// Chat apps ask on the side for a title, tags or follow-up ideas. Those go
/// straight to the model as plain chat, not to the brain as tasks.
pub fn is_side_request(last: &str) -> bool {
    let l = last.trim_start();
    l.starts_with("### Task:") || l.starts_with("Generate a concise") || l.contains("<chat_history>")
}

pub async fn completions(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<ChatReq>) -> Result<Response, AppError> {
    let key = caller(&st, &headers)?;
    let model = if r.model == MODEL_LOCAL { MODEL_LOCAL } else { MODEL }.to_string();
    let last = r.messages.iter().rev().find(|m| m["role"] == "user").map(|m| content_text(&m["content"])).unwrap_or_default();
    if is_side_request(&last) {
        let s = brain_settings(&st);
        let models = brain::planner_models(&s, r.model == MODEL_LOCAL);
        let msgs: Vec<serde_json::Value> = r.messages.iter().map(|m| serde_json::json!({"role": m["role"], "content": content_text(&m["content"])})).collect();
        let (msg, _, _, _) = brain::chat_any(&st.web, &models, &msgs, None).await.map_err(|e| err(StatusCode::BAD_GATEWAY, &format!("{e:#}")))?;
        let text = msg["content"].as_str().unwrap_or("").to_string();
        let id = random_hex(6);
        if r.stream {
            use futures_util::StreamExt;
            let evs: Vec<Result<Event, Infallible>> =
                vec![Ok(chunk(&id, &model, &text, false)), Ok(chunk(&id, &model, "", true)), Ok(Event::default().data("[DONE]"))];
            return Ok(Sse::new(futures_util::stream::iter(evs).boxed()).into_response());
        }
        return Ok(Json(completion(&id, &model, (0, 0), text)).into_response());
    }
    let id = route(&st, &key, &r)?;
    if !r.stream {
        let t = brain_wait(&st, &id, 900).await.ok_or_else(|| err(StatusCode::NOT_FOUND, "task vanished"))?;
        let text = brain_reply(&t);
        return Ok(Json(completion(&id, &model, (t.tokens_in, t.tokens_out), text)).into_response());
    }
    // Stream: progress lines while it works, then the answer.
    let seen = st.db.lock().unwrap().brain_get(&id)?.map(|t| t.steps.len()).unwrap_or(0);
    let end = now() + 3600;
    // Progress lines while it works, then the answer; then the stop chunk and [DONE].
    let stream = futures_util::stream::unfold((st, id.clone(), model.clone(), seen, false), move |(st, id, model, mut seen, over)| async move {
        if over {
            return None;
        }
        loop {
            let t = st.db.lock().unwrap().brain_get(&id).ok().flatten()?;
            let lines: String = t.steps.iter().skip(seen).filter_map(progress_line).collect();
            seen = t.steps.len();
            if t.status.finished() || t.status == brain::Status::WaitingApproval || now() >= end {
                let text = format!("{lines}{}{}", if lines.is_empty() { "" } else { "\n" }, brain_reply(&t));
                let ev: Result<Event, Infallible> = Ok(chunk(&id, &model, &text, false));
                return Some((ev, (st, id, model, seen, true)));
            }
            if !lines.is_empty() {
                return Some((Ok(chunk(&id, &model, &lines, false)), (st, id, model, seen, false)));
            }
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        }
    });
    use futures_util::StreamExt;
    let tail: Vec<Result<Event, Infallible>> = vec![Ok(chunk(&id, &model, "", true)), Ok(Event::default().data("[DONE]"))];
    let stream = stream.chain(futures_util::stream::iter(tail));
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(lang_of("поставь Jellyfin"), "ru");
        assert_eq!(lang_of("install Jellyfin"), "en");
        assert_eq!(content_text(&serde_json::json!([{"type": "text", "text": "a"}, {"type": "image_url"}, {"type": "text", "text": "b"}])), "a\nb");
        assert_eq!(conv_key("k", "hi"), conv_key("k", "hi"));
        assert!(is_side_request("### Task:\nGenerate a concise title"));
        assert!(!is_side_request("install jellyfin"));
        assert_ne!(conv_key("k", "hi"), conv_key("j", "hi"));
    }
}
