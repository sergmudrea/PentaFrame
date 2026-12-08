//! A command's full log while it runs: "-v" (or "--log", "-лог") at the end of a command.
//!
//! What can be followed is named, not stored, so it survives this program restarting (an update
//! restarts it): "update" (the farm updating itself), "app+:files" / "app-:files" (an app being
//! installed or removed), "win:pf-1a2b3c" (a command running in a program window). The panel asks
//! for a snapshot every two seconds; Telegram edits one message until the command is done.

use crate::*;
use serde::{Deserialize, Serialize};

/// The words that ask for the full log, at the end of a line.
const FLAGS: &[&str] = &["-v", "--log", "--verbose", "-лог", "--лог"];

/// "/install files -v" → ("/install files", true). A computer's own command keeps "-v" (grep -v,
/// ls -v are its own options): there only "--log" or "-лог" ask for the log.
pub fn strip(text: &str) -> (String, bool) {
    let t = text.trim_end();
    for f in FLAGS {
        if !t.trim_start().starts_with('/') && matches!(*f, "-v" | "--verbose") {
            continue;
        }
        if let Some(rest) = t.strip_suffix(f) {
            if rest.ends_with(char::is_whitespace) && !rest.trim().is_empty() {
                return (rest.trim_end().to_string(), true);
            }
        }
    }
    (t.to_string(), false)
}

/// What a farm command will be followed by: "/update" → "update", "/install files" → "app+:files".
pub fn kind_of(text: &str) -> Option<String> {
    let w: Vec<&str> = text.split_whitespace().collect();
    match w.as_slice() {
        ["/update"] => Some("update".into()),
        ["/install" | "/update", app, ..] if !app.starts_with('-') => Some(format!("app+:{app}")),
        ["/remove", app, ..] => Some(format!("app-:{app}")),
        _ => None,
    }
}

/// A program window started by a command: "▶ … pf-1a2b3c …" → "win:pf-1a2b3c".
pub fn kind_of_window(msg: &str) -> Option<String> {
    msg.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .find(|w| w.len() == 9 && w.starts_with("pf-") && w[3..].chars().all(|c| c.is_ascii_hexdigit()))
        .map(|id| format!("win:{id}"))
}

#[derive(Serialize, Default)]
pub struct Snap {
    pub title: String,
    pub text: String,
    pub done: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
}

fn tail_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn mtime(path: &str) -> u64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// The state of what is followed, now. `since`: when the command was given (unix seconds).
pub async fn snapshot(st: &AppState, what: &str, since: u64) -> Snap {
    if what == "update" {
        let dir = crate::UPDATE_DIR;
        let log = std::fs::read_to_string(format!("{dir}/last.log")).unwrap_or_default();
        let request = std::path::Path::new(&st.cfg.db_path).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("update-request");
        let finished_at = mtime(&format!("{dir}/last"));
        // Each program that "restarts in a moment" says later that "the new version runs".
        let waiting = log.matches("restarts in a moment").count() > log.matches("the new version runs").count() && !log.contains("ROLLED BACK");
        let done = !request.exists() && finished_at + 1 >= since && (!waiting || now() > finished_at + 180);
        let ok = std::fs::read_to_string(format!("{dir}/last-rc")).unwrap_or_default().trim() == "0" && !log.contains("ROLLED BACK");
        let text = if finished_at + 1 < since && log.is_empty() { "…".into() } else { tail_lines(&log, 80) };
        return Snap { title: "pf-update".into(), text, done, ok: done.then_some(ok) };
    }
    if let Some(id) = what.strip_prefix("win:") {
        let Some(s) = crate::sessions::list(st).await.into_iter().find(|s| s.id == id) else {
            return Snap { title: id.into(), text: "the window is gone / окна уже нет".into(), done: true, ok: None };
        };
        let node = if s.node.is_empty() { "-".to_string() } else { s.node.clone() };
        let out = crate::sessions::read(st, &node, id, 200).await.unwrap_or_else(|e| e);
        let end = out.lines().rev().find(|l| l.starts_with("[program finished, exit"));
        let ok = end.map(|l| l.contains("exit 0]"));
        return Snap { title: format!("{} · {}", s.title, node), text: tail_lines(out.trim_end(), 120), done: end.is_some() || s.finished, ok };
    }
    let (adding, app) = match what.split_once(':') {
        Some(("app+", a)) => (true, a),
        Some(("app-", a)) => (false, a),
        _ => return Snap { title: what.into(), text: "unknown / неизвестно".into(), done: true, ok: None },
    };
    let statuses = st.kube.app_statuses(st.kube.catalog()).await.unwrap_or_default();
    let s = statuses.iter().find(|a| a.app.name == app);
    let mut text = String::new();
    if let Some(s) = s {
        text.push_str(&format!(
            "{app}: {}{}{}\n",
            if !s.installed {
                "not installed / не установлено"
            } else if s.ready {
                "running / работает"
            } else {
                "starting / запускается"
            },
            s.node.as_deref().map(|n| format!(" · {n}")).unwrap_or_default(),
            if s.reason.is_empty() { String::new() } else { format!(" · {}: {}", s.reason, s.detail) },
        ));
    }
    // What the cluster did with it: the pods, the events (image pulls, scheduling), the app's own output.
    let ns = crate::orchestrator::APPS_NS;
    let script = format!(
        "k3s kubectl -n {ns} get pods -o wide 2>/dev/null | awk 'NR==1 || $1 ~ /^{app}-/'; echo; \
         k3s kubectl -n {ns} get events --sort-by=.lastTimestamp 2>/dev/null | grep -E '(^LAST| {app}-| {app} )' | tail -15; echo; \
         k3s kubectl -n {ns} logs deployment/{app} --tail=20 2>/dev/null"
    );
    if app.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        let (_, out) = crate::brain::run_quiet(&script, 20).await;
        text.push_str(out.trim());
    }
    let installed = s.is_some_and(|s| s.installed);
    let ready = s.is_some_and(|s| s.ready);
    let crashed = s.is_some_and(|s| s.reason == "crash");
    let done = if adding { ready || crashed } else { !installed && !text.contains(&format!("{app}-")) };
    Snap { title: format!("{} {app}", if adding { "install" } else { "remove" }), text, done, ok: done.then_some(if adding { ready } else { true }) }
}

#[derive(Deserialize)]
pub struct Q {
    what: String,
    #[serde(default)]
    since: u64,
}

pub async fn api(State(st): State<Shared>, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<Q>) -> ApiResult<Snap> {
    require_admin(&st, &headers)?;
    Ok(Json(snapshot(&st, &q.what, q.since).await))
}

/// Telegram: one message that grows with the log until the command is done (20 minutes at most).
pub fn follow_in_telegram(st: Shared, chat: i64, what: String, ru: bool) {
    tokio::spawn(async move {
        let since = now().saturating_sub(5);
        let Some(t) = st.settings.read().unwrap().telegram.clone() else { return };
        let head = |s: &Snap| {
            let mark = match (s.done, s.ok) {
                (false, _) => "⏳",
                (true, Some(true)) => "✅",
                (true, Some(false)) => "❌",
                (true, None) => "⏹",
            };
            format!(
                "{mark} 📜 {}{}\n",
                s.title,
                if ru && !s.done {
                    " — идёт"
                } else if !s.done {
                    " — running"
                } else {
                    ""
                }
            )
        };
        let body = |s: &Snap| {
            // A Telegram message holds 4096 characters: the end of the log.
            let chars: Vec<char> = s.text.chars().collect();
            let tail: String = chars[chars.len().saturating_sub(3600)..].iter().collect();
            format!("{}{}", head(s), tail)
        };
        let first = snapshot(&st, &what, since).await;
        let Ok(sent) = crate::telegram::call(
            &st,
            &t,
            "sendMessage",
            serde_json::json!({"chat_id": chat, "text": body(&first), "link_preview_options": {"is_disabled": true}}),
        )
        .await
        else {
            return;
        };
        let Some(msg) = sent["message_id"].as_i64() else { return };
        let mut last = body(&first);
        let mut done = first.done;
        for _ in 0..400 {
            if done {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let s = snapshot(&st, &what, since).await;
            done = s.done;
            let b = body(&s);
            if b != last {
                let _ = crate::telegram::call(
                    &st,
                    &t,
                    "editMessageText",
                    serde_json::json!({"chat_id": chat, "message_id": msg, "text": b, "link_preview_options": {"is_disabled": true}}),
                )
                .await;
                last = b;
            }
        }
    });
}

/// Chats that asked for the log with their last line (a 2FA code may come between): 5 minutes.
static WANT: std::sync::Mutex<Vec<(i64, u64)>> = std::sync::Mutex::new(Vec::new());

pub fn want(chat: i64, yes: bool) {
    let mut w = WANT.lock().unwrap();
    w.retain(|(c, until)| *c != chat && *until > now());
    if yes {
        w.push((chat, now() + 300));
    }
}

pub fn wanted(chat: i64) -> bool {
    let mut w = WANT.lock().unwrap();
    let found = w.iter().any(|(c, until)| *c == chat && *until > now());
    w.retain(|(c, _)| *c != chat);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_and_kinds() {
        assert_eq!(strip("/install files -v"), ("/install files".into(), true));
        assert_eq!(strip("@pc1 apt upgrade --log"), ("@pc1 apt upgrade".into(), true));
        assert_eq!(strip("/update -лог"), ("/update".into(), true));
        assert_eq!(strip("@pc1 grep -v"), ("@pc1 grep -v".into(), false));
        assert_eq!(strip("-v"), ("-v".into(), false));
        assert_eq!(strip("/status"), ("/status".into(), false));
        assert_eq!(kind_of("/update").as_deref(), Some("update"));
        assert_eq!(kind_of("/install files").as_deref(), Some("app+:files"));
        assert_eq!(kind_of("/remove files").as_deref(), Some("app-:files"));
        assert_eq!(kind_of("/status"), None);
        assert_eq!(kind_of_window("▶ Запущено в окне pf-1a2b3c на pc1.").as_deref(), Some("win:pf-1a2b3c"));
        assert_eq!(kind_of_window("nothing"), None);
    }
}
