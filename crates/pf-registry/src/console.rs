//! The panel's console: one input for everything. "/command" does what the Telegram
//! menu does (status, apps, programs, logs, settings), "$ command" runs a Linux
//! command on a farm computer (or "@node $ command"), anything else goes to the AI.

use crate::*;

/// The panel's own "chat" for step-by-step setups (Telegram chats are positive ids).
const PANEL_CHAT: i64 = -1;

#[derive(Deserialize)]
pub struct Req {
    #[serde(default)]
    text: String,
    /// A pressed button's data (the same as Telegram's callback data).
    #[serde(default)]
    button: String,
    #[serde(default)]
    lang: String,
}

#[derive(serde::Serialize, Default)]
pub struct Out {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    keyboard: Option<serde_json::Value>,
    /// A program window to open: [node, id].
    #[serde(skip_serializing_if = "Option::is_none")]
    open: Option<(String, String)>,
    /// An AI task to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    task: Option<String>,
}

fn from(r: tgcmd::Reply) -> Out {
    Out { text: r.text, keyboard: r.keyboard, open: r.open, task: None }
}

pub async fn run(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<Req>) -> ApiResult<Out> {
    require_admin(&st, &headers)?;
    let ru = r.lang != "en";
    // Buttons: menu sections, installs, setup steps, approvals.
    if let Some((kind, v)) = r.button.split_once(':') {
        return Ok(Json(match kind {
            "m" => tgcmd::handle(&st, PANEL_CHAT, &format!("/{v}"), ru).await.map(from).unwrap_or_default(),
            "i" => tgcmd::handle(&st, PANEL_CHAT, &format!("/install {v}"), ru).await.map(from).unwrap_or_default(),
            "w" => tgcmd::wiz_input(&st, PANEL_CHAT, ru, v).map(from).unwrap_or_default(),
            "y" | "n" => Out {
                text: match brain_decide(&st, v, kind == "y") {
                    Ok(()) => (if kind == "y" { "✅" } else { "⛔" }).into(),
                    Err(AppError(_, e)) => format!("⚠️ {e}"),
                },
                task: Some(v.to_string()),
                ..Default::default()
            },
            _ => Out::default(),
        }));
    }
    let text = r.text.trim();
    if text.is_empty() {
        return Ok(Json(Out::default()));
    }
    // "$ ls", "! ls", "@node $ ls": a Linux command, run once.
    let (node, rest) = match text.split_once(' ') {
        Some((n, rest)) if n.starts_with('@') && n.len() > 1 => (n[1..].to_string(), rest.trim()),
        _ => (String::new(), text),
    };
    if let Some(cmd) = rest.strip_prefix('$').or_else(|| rest.strip_prefix('!')) {
        let cmd = cmd.trim();
        if cmd.is_empty() {
            return Ok(Json(Out {
                text: if ru { "Пример: $ df -h или @узел $ ip a".into() } else { "Example: $ df -h or @node $ ip a".into() },
                ..Default::default()
            }));
        }
        return Ok(Json(Out { text: tgcmd::do_danger(&st, tgcmd::Danger::Shell { node, command: cmd.to_string() }, ru).await, ..Default::default() }));
    }
    if text == "/cancel" {
        tgcmd::wiz_cancel(PANEL_CHAT);
        return Ok(Json(Out { text: if ru { "Отменено.".into() } else { "Cancelled.".into() }, ..Default::default() }));
    }
    if text.starts_with('/') {
        tgcmd::wiz_cancel(PANEL_CHAT);
        if let Some(r) = tgcmd::handle(&st, PANEL_CHAT, text, ru).await {
            // The panel is the admin, already signed in: dangerous actions run right away.
            if let Some(tgcmd::Danger::Run { node, distro, command }) = &r.danger {
                return Ok(Json(match sessions::start_in(&st, node, distro, command, "").await {
                    Ok(x) => Out {
                        text: format!("▶ {} · {} · {}", x.title, if x.node.is_empty() { "-" } else { &x.node }, x.id),
                        open: Some((if x.node.is_empty() { "-".into() } else { x.node.clone() }, x.id)),
                        ..Default::default()
                    },
                    Err(e) => Out { text: format!("⚠️ {e}"), ..Default::default() },
                }));
            }
            if let Some(d) = r.danger {
                return Ok(Json(Out { text: tgcmd::do_danger(&st, d, ru).await, ..Default::default() }));
            }
            return Ok(Json(from(r)));
        }
        if matches!(text, "/start" | "/new" | "/stop") {
            return Ok(Json(Out { text: tgcmd::welcome(&st, ru), keyboard: Some(tgcmd::menu_keyboard(ru)), ..Default::default() }));
        }
        return Ok(Json(Out {
            text: if ru {
                format!("Нет такой команды: {text}. Все команды: /help")
            } else {
                format!("No such command: {text}. All commands: /help")
            },
            ..Default::default()
        }));
    }
    if let Some(r) = tgcmd::wiz_input(&st, PANEL_CHAT, ru, text) {
        return Ok(Json(from(r)));
    }
    // Anything else: a task for the AI.
    match brain_start(&st, text, if ru { "ru" } else { "en" }, "panel", "", false) {
        Ok(id) => Ok(Json(Out {
            text: if ru { "🤖 Принял, работаю…".into() } else { "🤖 On it…".into() }, task: Some(id), ..Default::default()
        })),
        Err(AppError(StatusCode::CONFLICT, _)) => {
            Ok(Json(Out { text: tgcmd::welcome(&st, ru), keyboard: Some(tgcmd::menu_keyboard(ru)), ..Default::default() }))
        }
        Err(e) => Err(e),
    }
}
