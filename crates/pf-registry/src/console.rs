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
    /// Who asks (set here, not by the caller): "panel" or "panel:<account>".
    #[serde(skip)]
    origin: String,
    /// How far the caller may go to other farms: "full" (the owner, admin people, an admin-level
    /// farm the owner let through), "limited" (look only), "" (not at all).
    #[serde(skip)]
    onward: String,
    /// Farms this line has already passed through.
    #[serde(skip)]
    hops: u32,
}

#[derive(serde::Serialize, Default)]
pub struct Out {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    keyboard: Option<serde_json::Value>,
    /// A program window to open: [node, id].
    #[serde(skip_serializing_if = "Option::is_none")]
    open: Option<(String, String)>,
    /// The full log to follow while the command runs ("-v" at its end): live::snapshot names.
    #[serde(skip_serializing_if = "Option::is_none")]
    live: Option<String>,
    /// When it was asked (unix seconds), for the log.
    #[serde(skip_serializing_if = "Option::is_none")]
    since: Option<u64>,
    /// An AI task to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    task: Option<String>,
    /// Another farm answered ("@office …"): {name, role}; its task is read through it.
    #[serde(skip_serializing_if = "Option::is_none")]
    farm: Option<serde_json::Value>,
}

fn from(r: tgcmd::Reply) -> Out {
    Out { text: r.text, keyboard: r.keyboard, open: r.open, task: None, farm: None, live: None, since: None }
}

/// "/chats [words]", "/chat 3", "/new": which conversation the console's AI lines go to.
fn chat_command(st: &AppState, origin: &str, text: &str, ru: bool) -> Option<Out> {
    let (cmd, arg) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let active = chats::console_active(origin);
    Some(match cmd.to_lowercase().as_str() {
        "/chats" => {
            let (text, keyboard) = chats::list_reply(st, origin, active.as_deref(), arg, ru);
            Out { text, keyboard, ..Default::default() }
        }
        "/chat" if arg.trim().is_empty() => {
            let (text, keyboard) = chats::list_reply(st, origin, active.as_deref(), "", ru);
            Out { text, keyboard, ..Default::default() }
        }
        "/chat" => match chats::pick(st, origin, arg) {
            Some(t) => {
                chats::set_console_active(origin, Some(&t.id));
                Out { text: chats::switched(&t, ru), ..Default::default() }
            }
            None => Out { text: chats::not_found(ru), ..Default::default() },
        },
        "/new" => {
            chats::set_console_active(origin, None);
            Out {
                text: if ru {
                    "🆕 Новый чат: следующее сообщение начнёт его. Прошлые — /chats".into()
                } else {
                    "🆕 New chat: the next message starts it. Earlier ones: /chats".into()
                },
                ..Default::default()
            }
        }
        _ => return None,
    })
}

/// "@office@pc1 df -h", "@office покажи диски" or a button of that farm: its console answers.
async fn to_farm(st: &AppState, l: &farms::FarmLink, text: &str, button: &str, lang: &str, onward: &str, hops: u32) -> Out {
    let line = if text.is_empty() && button.is_empty() { "/status" } else { text };
    match onward {
        "full" => {}
        "limited" if look_only(line, button) => {}
        "limited" => return Out { text: "⛔ other farms: look only (the owner's setting for this farm)".into(), ..Default::default() },
        _ => return Out { text: "⛔ other farms: only the owner or an admin".into(), ..Default::default() },
    }
    let a = farms::send(st, l, line, button, lang, false, hops).await;
    Out {
        live: None,
        since: None,
        text: a.text,
        keyboard: a.keyboard,
        task: a.task,
        open: None,
        farm: Some(serde_json::json!({"name": l.name, "role": l.role})),
    }
}

/// A line that only shows something: a computer's help, /status, /apps…; no programs, no AI.
fn look_only(line: &str, button: &str) -> bool {
    if !button.is_empty() {
        return button.strip_prefix("m:").is_some_and(|c| crate::invites::VIEW_CMDS.contains(&c));
    }
    match tgcmd::route(line) {
        tgcmd::Route::NodeHelp(_) => true,
        tgcmd::Route::Farm(c) => {
            let w = c.trim_start_matches('/').split_whitespace().next().unwrap_or("").to_lowercase();
            crate::invites::VIEW_CMDS.contains(&w.as_str())
        }
        _ => false,
    }
}

/// How far this caller may go on to other farms (see `Req::onward`).
fn onward_of(st: &AppState, headers: &HeaderMap) -> String {
    match accounts::who(st, headers) {
        Some((n, _)) if n.starts_with("farm:") => bearer(headers)
            .and_then(|t| accounts::session_user(st, t))
            .filter(|a| accounts::onward_allowed(a, "POST").is_ok() || accounts::onward_allowed(a, "GET").is_ok())
            .map(|a| a.onward)
            .unwrap_or_default(),
        Some((_, role)) if role == "admin" => "full".into(),
        _ => String::new(),
    }
}

/// Every line and every answer goes to the admin's history.
pub async fn run(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<Req>) -> ApiResult<Out> {
    require_admin(&st, &headers)?;
    let via = match accounts::who(&st, &headers) {
        Some((n, _)) if n != "owner" => format!("panel:{n}"),
        _ => "panel".to_string(),
    };
    let (to, shown) = if r.button.is_empty() { (audit::dest(&r.text), r.text.trim().to_string()) } else { ("button".to_string(), format!("[{}]", r.button)) };
    if !shown.is_empty() {
        audit::log(&st, &via, "in", &to, &shown, None, None);
    }
    let code = r.lang.clone();
    let mut r = r;
    r.origin = chats::origin_of(&st, &headers);
    // Other farms: the owner and admin people, never another farm (no hops through this one).
    r.onward = onward_of(&st, &headers);
    r.hops = farms::hops_of(&headers);
    let mut res = run_inner(st.clone(), r).await;
    // Another language (a pack): the farm answered in English; translate the answer.
    if let Ok(Json(o)) = &mut res {
        o.text = lang::tr(&code, &o.text);
        if let Some(k) = o.keyboard.as_mut() {
            lang::tr_keyboard(&code, k);
        }
    }
    match &res {
        Ok(Json(o)) if !o.text.is_empty() || o.task.is_some() => audit::log(&st, &via, "out", &to, &o.text, audit::ok_of(&o.text), o.task.as_deref()),
        Err(AppError(code, e)) => audit::log(&st, &via, "out", &to, &format!("⚠️ {code}: {e}"), Some(false), None),
        _ => {}
    }
    res
}

async fn run_inner(st: Shared, r: Req) -> ApiResult<Out> {
    // Russian unless asked otherwise; any other language is English translated afterwards.
    let ru = r.lang.is_empty() || r.lang == "ru";
    // Buttons: menu sections, installs, setup steps, approvals.
    if let Some((farm, b)) = farms::button_of(&r.button) {
        let l = st.settings.read().unwrap().links.iter().find(|l| l.name == farm).cloned();
        return Ok(Json(match l {
            Some(l) => to_farm(&st, &l, "", b, &r.lang, &r.onward, r.hops).await,
            None => Out { text: format!("⚠️ no farm {farm}"), ..Default::default() },
        }));
    }
    if let Some((kind, v)) = r.button.split_once(':') {
        return Ok(Json(match kind {
            "m" => tgcmd::handle(&st, PANEL_CHAT, &format!("/{v}"), ru).await.map(from).unwrap_or_default(),
            "i" => tgcmd::handle(&st, PANEL_CHAT, &format!("/install {v}"), ru).await.map(from).unwrap_or_default(),
            "w" => tgcmd::wiz_input(&st, PANEL_CHAT, ru, v).map(from).unwrap_or_default(),
            "c" => chat_command(&st, &r.origin, &if v == "new" { "/new".to_string() } else { format!("/chat {v}") }, ru).unwrap_or_default(),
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
    // "-v" / "--log" at the end: the command's full log while it runs.
    let (plain_text, live) = live::strip(&r.text);
    let text = plain_text.trim();
    if text.is_empty() {
        return Ok(Json(Out::default()));
    }
    if text == "/cancel" {
        tgcmd::wiz_cancel(PANEL_CHAT);
        return Ok(Json(Out { text: if ru { "Отменено.".into() } else { "Cancelled.".into() }, ..Default::default() }));
    }
    // Chats: the list, going back to one, a new one.
    if let Some(o) = chat_command(&st, &r.origin, text, ru) {
        return Ok(Json(o));
    }
    // "@office@pc1 df -h": a computer of another farm; "@office …": that farm decides.
    if let Some((l, line)) = farms::addressed(&st, text) {
        return Ok(Json(to_farm(&st, &l, &line, "", &r.lang, &r.onward, r.hops).await));
    }
    // A step-by-step setup takes the next line as its answer.
    if !text.starts_with('/') {
        if let Some(r) = tgcmd::wiz_input(&st, PANEL_CHAT, ru, text) {
            return Ok(Json(from(r)));
        }
    }
    let text = match tgcmd::route(text) {
        tgcmd::Route::NodeHelp(n) => return Ok(Json(Out { text: tgcmd::node_help(&st, &n, ru), ..Default::default() })),
        tgcmd::Route::Shell { command, .. } if command.is_empty() => {
            return Ok(Json(Out {
                text: if ru {
                    "Пример: df -h · $ ls · @узел apt install -y htop".into()
                } else {
                    "Example: df -h · $ ls · @node apt install -y htop".into()
                },
                ..Default::default()
            }))
        }
        // With the log: in a program window, the output shows as it comes, like a terminal.
        tgcmd::Route::Shell { node, command } if live => {
            return Ok(Json(match sessions::start_in(&st, &node, "", &command, "").await {
                Ok(x) => Out {
                    text: format!("▶ {} · {} · {}", x.title, if x.node.is_empty() { "-" } else { &x.node }, x.id),
                    open: Some((if x.node.is_empty() { "-".into() } else { x.node.clone() }, x.id)),
                    ..Default::default()
                },
                Err(e) => Out { text: format!("⚠️ {e}"), ..Default::default() },
            }));
        }
        tgcmd::Route::Shell { node, command } => {
            return Ok(Json(Out { text: tgcmd::do_danger(&st, tgcmd::Danger::Shell { node, command }, ru).await, ..Default::default() }))
        }
        tgcmd::Route::Farm(t) | tgcmd::Route::Ai(t) => t,
    };
    let text = text.as_str();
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
            let follow = if live { live::kind_of(text) } else { None };
            let since = follow.as_ref().map(|_| now().saturating_sub(5));
            if let Some(d) = r.danger {
                return Ok(Json(Out { text: tgcmd::do_danger(&st, d, ru).await, live: follow, since, ..Default::default() }));
            }
            return Ok(Json(Out { live: follow, since, ..from(r) }));
        }
        if matches!(text, "/start" | "/stop") {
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
    if !crate::modules::on(&st, "ai") {
        return Ok(Json(Out { text: crate::modules::off_text("ai", ru), ..Default::default() }));
    }
    // Anything else: the AI, in the chat this person is in (/chats to switch, /new for a fresh one).
    let cur = chats::console_active(&r.origin).and_then(|id| chats::pick(&st, &r.origin, &id));
    let res = match cur {
        Some(t) if matches!(t.status, brain::Status::Running | brain::Status::Verifying) => {
            return Ok(Json(Out {
                text: if ru {
                    "⏳ Ещё работаю в этом чате. Подождите ответа, /new — новый чат, /chats — другие.".into()
                } else {
                    "⏳ Still working in this chat. Wait for the answer, /new for a new chat, /chats for others.".into()
                },
                ..Default::default()
            }))
        }
        Some(t) => match brain_say(&st, &t.id, text) {
            Ok(()) => Ok(t.id),
            Err(e @ AppError(StatusCode::LOCKED, _)) => Err(e),
            Err(AppError(_, e)) => return Ok(Json(Out { text: format!("⚠️ {e}"), ..Default::default() })),
        },
        None => brain_start(&st, text, if ru { "ru" } else { "en" }, &r.origin, "", false),
    };
    match res {
        Ok(id) => {
            chats::set_console_active(&r.origin, Some(&id));
            Ok(Json(Out {
                text: if ru { "🤖 Принял, работаю…".into() } else { "🤖 On it…".into() }, task: Some(id), ..Default::default()
            }))
        }
        Err(AppError(StatusCode::CONFLICT, _)) => {
            Ok(Json(Out { text: tgcmd::welcome(&st, ru), keyboard: Some(tgcmd::menu_keyboard(ru)), ..Default::default() }))
        }
        Err(AppError(StatusCode::LOCKED, _)) => Ok(Json(Out {
            text: if ru {
                "ИИ выключен (Опции → «ИИ берёт задачи»): работают команды фермы, /help. Включить: /option ai_tasks on".into()
            } else {
                "The AI is switched off (Options → The AI takes tasks): farm commands work, /help. Turn on: /option ai_tasks on".into()
            },
            ..Default::default()
        })),
        Err(e) => Err(e),
    }
}

/// The words the router knows, so the panel shows where a line goes before it is sent.
pub async fn words(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::json!({ "farm": tgcmd::FARM_CMDS, "shell": tgcmd::SHELL_WORDS })))
}

/// The same as `run`, answered as plain text: for the `pf` command in a terminal (SSH).
pub async fn run_text(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<Req>) -> Result<String, AppError> {
    let Json(o) = run(State(st.clone()), headers.clone(), Json(r)).await?;
    let mut text = o.text;
    if let Some(id) = o.task {
        text.push_str(&format!("\n[AI task {id}: pf /tasks]"));
    }
    if let Some((node, id)) = o.open {
        text.push_str(&format!("\n[window {id} on {node}: pf /programs {id}]"));
    }
    Ok(text + "\n")
}
