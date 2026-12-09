//! Telegram bot: one more chat window to the brain. A chat pairs once with a
//! code from the panel; then every message is a task or a follow-up, and
//! approvals come as Allow / Deny buttons.

use crate::*;
use std::collections::HashMap;
use std::sync::OnceLock;

const MAX_TEXT: usize = 4000;

fn api(t: &settings::Telegram, method: &str) -> String {
    let base = if t.api_base.is_empty() { "https://api.telegram.org" } else { t.api_base.trim_end_matches('/') };
    format!("{base}/bot{}/{method}", t.token)
}

fn cut(s: &str) -> String {
    if s.chars().count() <= MAX_TEXT {
        s.to_string()
    } else {
        format!("…{}", s.chars().rev().take(MAX_TEXT).collect::<Vec<_>>().into_iter().rev().collect::<String>())
    }
}

pub async fn call(st: &AppState, t: &settings::Telegram, method: &str, body: serde_json::Value) -> anyhow::Result<serde_json::Value> {
    let r: serde_json::Value = st.web.post(api(t, method)).timeout(std::time::Duration::from_secs(70)).json(&body).send().await?.json().await?;
    if r["ok"] != true {
        anyhow::bail!("telegram {method}: {}", r["description"].as_str().unwrap_or("error"));
    }
    Ok(r["result"].clone())
}

/// A message with any inline buttons.
/// The language picked for this chat with /lang (a pack's code, or ru/en; "" if none).
fn chat_lang(t: &settings::Telegram, chat: i64) -> String {
    t.lang.get(&chat.to_string()).cloned().unwrap_or_default()
}

pub async fn send_kb(st: &AppState, t: &settings::Telegram, chat: i64, text: &str, keyboard: Option<serde_json::Value>) {
    let code = chat_lang(t, chat);
    let text = &lang::tr(&code, text);
    let mut keyboard = keyboard;
    if let Some(k) = keyboard.as_mut() {
        lang::tr_keyboard(&code, k);
    }
    audit::log(st, &format!("telegram:{chat}"), "out", "", text, audit::ok_of(text), None);
    let mut body = serde_json::json!({"chat_id": chat, "text": cut(text)});
    if let Some(k) = keyboard {
        body["reply_markup"] = k;
    }
    if let Err(e) = call(st, t, "sendMessage", body).await {
        tracing::warn!("telegram send failed: {e:#}");
    }
}

async fn send(st: &AppState, t: &settings::Telegram, chat: i64, text: &str, approve_id: Option<&str>) {
    let text = &lang::tr(&chat_lang(t, chat), text);
    audit::log(st, &format!("telegram:{chat}"), "out", "", text, audit::ok_of(text), approve_id);
    let mut body = serde_json::json!({"chat_id": chat, "text": cut(text)});
    if let Some(id) = approve_id {
        body["reply_markup"] = serde_json::json!({"inline_keyboard": [[
            {"text": "✅ Allow / Разрешить", "callback_data": format!("y:{id}")},
            {"text": "⛔ Deny / Запретить", "callback_data": format!("n:{id}")}
        ]]});
    }
    if let Err(e) = call(st, t, "sendMessage", body).await {
        tracing::warn!("telegram send failed: {e:#}");
    }
}

/// Sends a text to every paired chat (alerts).
pub async fn broadcast(st: &AppState, t: &settings::Telegram, text: &str) {
    for c in &t.chats {
        send(st, t, *c, text, None).await;
    }
}

/// Waits for the brain's answer to a chat and sends it there.
fn answer_later(st: Shared, chat: i64, id: String) {
    tokio::spawn(async move {
        let Some(task) = brain_wait(&st, &id, 3600).await else {
            return;
        };
        let Some(t) = st.settings.read().unwrap().telegram.clone() else {
            return;
        };
        let approve = (task.status == brain::Status::WaitingApproval).then_some(id.as_str());
        send(&st, &t, chat, &brain_reply(&task), approve).await;
    });
}

/// Dangerous actions waiting for a 2FA code, per chat (5 minutes).
static WAITING_CODE: std::sync::Mutex<Vec<(i64, tgcmd::Danger, u64)>> = std::sync::Mutex::new(Vec::new());

/// Asks for a code from the authenticator app; without two-factor sign-in it refuses.
async fn ask_code(st: &Shared, t: &settings::Telegram, chat: i64, ru: bool, d: tgcmd::Danger) {
    // Options → "2FA in Telegram": off, only for risky actions, or for every one.
    let mode = tgcmd::level_for(st, &d);
    if !tgcmd::needs_code(&d, &mode) {
        let approve_id = match &d {
            tgcmd::Danger::Approve(id) => Some(id.clone()),
            _ => None,
        };
        let follow = danger_log(&d);
        let msg = tgcmd::do_danger(st, d, ru).await;
        let ok = !msg.starts_with('⚠');
        send(st, t, chat, &msg, None).await;
        after_danger(st, chat, ru, follow, &msg, ok);
        if let (Some(id), true) = (approve_id, ok) {
            answer_later(st.clone(), chat, id);
        }
        return;
    }
    if st.totp_secret().is_none() {
        let msg = if ru {
            "🔐 Опасные действия из Telegram — только с двухфакторным входом. Включи его в панели: Настройки → Вход в панель. До тех пор это можно сделать в панели."
        } else {
            "🔐 Dangerous actions from Telegram need two-factor sign-in. Turn it on in the panel: Settings → Signing in. Until then, do it in the panel."
        };
        send(st, t, chat, msg, None).await;
        return;
    }
    let what = d.describe(ru);
    {
        let mut w = WAITING_CODE.lock().unwrap();
        w.retain(|(c, _, _)| *c != chat);
        w.push((chat, d, now() + 300));
    }
    let msg = if ru {
        format!("🔐 Чтобы {what}, пришли 6-значный код из приложения-аутентификатора.")
    } else {
        format!("🔐 To {what}, send the 6-digit code from your authenticator app.")
    };
    send(st, t, chat, &msg, None).await;
}

/// A 6-digit message while a dangerous action waits: checks it (no reuse, lockout) and acts.
async fn try_code(st: &Shared, t: &settings::Telegram, chat: i64, ru: bool, text: &str) -> bool {
    let pending = {
        let mut w = WAITING_CODE.lock().unwrap();
        w.retain(|(_, _, until)| *until > now());
        w.iter().find(|(c, _, _)| *c == chat).map(|(_, d, _)| d.clone())
    };
    let Some(d) = pending else { return false };
    if !(text.len() == 6 && text.chars().all(|c| c.is_ascii_digit())) {
        WAITING_CODE.lock().unwrap().retain(|(c, _, _)| *c != chat); // something else: the action is dropped
        return false;
    }
    let Some(key) = st.totp_secret() else { return false };
    match st.sessions.login(&key, text, true, now()) {
        Ok((session, _)) => st.sessions.logout(&session),
        Err(auth::LoginError::Locked(s)) => {
            send(
                st,
                t,
                chat,
                &format!("⛔ {}", if ru { format!("Слишком много ошибок, подожди {s} с.") } else { format!("Too many wrong codes, wait {s} s.") }),
                None,
            )
            .await;
            return true;
        }
        Err(auth::LoginError::Bad) => {
            send(st, t, chat, if ru { "❌ Неверный код. Попробуй следующий." } else { "❌ Wrong code. Try the next one." }, None).await;
            return true;
        }
    }
    WAITING_CODE.lock().unwrap().retain(|(c, _, _)| *c != chat);
    tracing::info!(chat, action = ?d, "telegram: dangerous action confirmed with 2FA");
    let approve_id = match &d {
        tgcmd::Danger::Approve(id) => Some(id.clone()),
        _ => None,
    };
    let follow = danger_log(&d);
    let msg = tgcmd::do_danger(st, d, ru).await;
    let ok = !msg.starts_with('⚠');
    send(st, t, chat, &msg, None).await;
    after_danger(st, chat, ru, follow, &msg, ok);
    if let (Some(id), true) = (approve_id, ok) {
        answer_later(st.clone(), chat, id);
    }
    true
}

/// What an action's log is ("" for a program window: its id comes in the answer).
fn danger_log(d: &tgcmd::Danger) -> Option<String> {
    match d {
        tgcmd::Danger::RemoveApp(a) => Some(format!("app-:{a}")),
        tgcmd::Danger::Run { .. } => Some(String::new()),
        _ => None,
    }
}

/// The log of an action confirmed (or allowed without a code), when the line asked for it.
fn after_danger(st: &Shared, chat: i64, ru: bool, follow: Option<String>, msg: &str, ok: bool) {
    let Some(k) = follow else { return };
    if !ok || !crate::live::wanted(chat) {
        return;
    }
    let k = if k.is_empty() { crate::live::kind_of_window(msg) } else { Some(k) };
    if let Some(k) = k {
        crate::live::follow_in_telegram(st.clone(), chat, k, ru);
    }
}

#[derive(Default)]
struct Strangers {
    /// chat -> (wrong tries, locked until)
    chats: HashMap<i64, (u32, u64)>,
    /// wrong tries from anywhere, with their time
    recent: Vec<u64>,
    paused_until: u64,
}

enum Gate {
    Ok,
    Silent,
}

fn strangers() -> &'static Mutex<Strangers> {
    static S: OnceLock<Mutex<Strangers>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// May this unpaired chat try a code now?
fn stranger_gate(chat: i64, n: u64) -> Gate {
    let g = strangers().lock().unwrap();
    if n < g.paused_until || g.chats.get(&chat).is_some_and(|(_, until)| n < *until) {
        return Gate::Silent;
    }
    Gate::Ok
}

/// A wrong code from an unpaired chat. True: so many from everywhere that the code must change.
fn stranger_failed(chat: i64, n: u64) -> bool {
    let mut g = strangers().lock().unwrap();
    let e = g.chats.entry(chat).or_insert((0, 0));
    e.0 += 1;
    if e.0 >= 5 {
        *e = (0, n + 3600);
    }
    g.recent.retain(|t| n < t + 600);
    g.recent.push(n);
    if g.recent.len() >= 20 {
        g.recent.clear();
        g.paused_until = n + 600;
        return true;
    }
    false
}

fn paired(st: &AppState, chat: i64) -> bool {
    st.settings.read().unwrap().telegram.as_ref().is_some_and(|t| t.chats.contains(&chat))
}

fn set_active(st: &AppState, chat: i64, id: Option<&str>) {
    let mut s = st.settings.read().unwrap().clone();
    if let Some(t) = s.telegram.as_mut() {
        match id {
            Some(id) => t.active.insert(chat.to_string(), id.to_string()),
            None => t.active.remove(&chat.to_string()),
        };
        let _ = st.save_settings(s);
    }
}

async fn on_message(st: &Shared, t: &settings::Telegram, chat: i64, msg_id: i64, tg_lang: &str, text: &str) {
    let text = text.trim();
    // Every message, paired chat or not (a stranger trying codes shows here too).
    crate::forensic::telegram(st, chat, if paired(st, chat) { "message" } else { "message (not paired)" }, text);
    // The language picked with /lang wins; else the text's, and for Latin commands the Telegram app's.
    let fixed = t.lang.get(&chat.to_string()).cloned();
    let ru = match &fixed {
        Some(l) => l == "ru",
        None => chat::lang_of(text) == "ru" || (text.starts_with('/') && tg_lang.starts_with("ru")),
    };
    let ui_ru = fixed.as_ref().map(|l| l == "ru").unwrap_or(ru || tg_lang.starts_with("ru"));
    if t.chats.contains(&chat) {
        audit::log(st, &format!("telegram:{chat}"), "in", &audit::dest(text), text, None, None);
    }
    // A family member's chat: only their AI chat and their apps.
    if !t.chats.contains(&chat) && crate::family::member_chat(st, chat).is_none() {
        // Strangers guessing codes: 5 wrong tries lock a chat for an hour; 20 from anywhere in
        // ten minutes change the pairing code and stop all pairing for ten minutes.
        match stranger_gate(chat, now()) {
            Gate::Silent => return,
            Gate::Ok => {}
        }
    }
    if !t.chats.contains(&chat) {
        if let Some(m) = crate::family::member_chat(st, chat) {
            let _ = call(st, t, "sendChatAction", serde_json::json!({"chat_id": chat, "action": "typing"})).await;
            let reply = crate::family::telegram_text(st, &m, chat, text, ui_ru).await;
            send(st, t, chat, &reply, None).await;
            return;
        }
        // An invitation token: the chat joins with its rights.
        if let Some(res) = crate::invites::telegram_join(st, chat, text, &format!("telegram:{chat}")) {
            let msg = match res {
                Ok(inv) => format!(
                    "✅ Подключено как {} / Paired as {}{}. /help",
                    inv.role,
                    inv.role,
                    if inv.nodes.is_empty() { String::new() } else { format!(" ({})", inv.nodes.join(", ")) }
                ),
                Err(e) => format!("⛔ {e}"),
            };
            send(st, t, chat, &msg, None).await;
            return;
        }
        if let Some(name) = crate::family::link_telegram(st, chat, text) {
            send(st, t, chat, &format!("✅ {name}: Telegram linked. Write a question; /new — a new conversation, /apps — your apps.\n✅ {name}: Telegram подключён. Пишите вопрос; /new — новый разговор, /apps — ваши приложения."), None).await;
            return;
        }
    }
    if !t.chats.contains(&chat) {
        let code = text.trim_start_matches("/start").trim();
        if !t.pair_code.is_empty() && secret_eq(code, &t.pair_code) {
            let mut s = st.settings.read().unwrap().clone();
            if let Some(tg) = s.telegram.as_mut() {
                tg.chats.push(chat);
                tg.pair_code = format!("{:08}", rand::random::<u32>() % 100_000_000);
                // one code, one chat
            }
            let _ = st.save_settings(s);
            tracing::info!(chat, "telegram chat paired");
            send(st, t, chat, "✅ Paired. Write what to do; /new starts a new conversation, /stop stops the current one.\n✅ Подключено. Пиши задачу; /new — новый разговор, /stop — остановить текущий.", None).await;
            let ru = ru || tg_lang.starts_with("ru");
            tgcmd::set_menu(st, t).await; // the "/" list, in case Telegram dropped it
            send_kb(st, t, chat, &tgcmd::welcome(st, ru), Some(tgcmd::menu_keyboard(ru))).await;
        } else {
            if stranger_failed(chat, now()) {
                // Someone is trying codes: a new pairing code, and the owner hears of it.
                let mut s = st.settings.read().unwrap().clone();
                if let Some(tg) = s.telegram.as_mut() {
                    tg.pair_code = format!("{:08}", rand::random::<u32>() % 100_000_000);
                }
                let _ = st.save_settings(s);
                tokio::spawn(alert(
                    st.clone(),
                    "🚨 PENTAFRAME: many wrong pairing codes sent to the Telegram bot: the code was changed and pairing is paused for 10 minutes / много неверных кодов подключения в Telegram-бот: код сменён, подключение на паузе 10 минут".into(),
                ));
            }
            send(st, t, chat, "🔒 Send the pairing code from the PENTAFRAME panel (Assistant → Other places to talk).\n🔒 Отправь код подключения из панели PENTAFRAME (Ассистент → Где ещё говорить с ассистентом).", None).await;
        }
        return;
    }
    let active = t.active.get(&chat.to_string()).cloned();
    if try_code(st, t, chat, ui_ru, text).await {
        return;
    }
    // A chat that came with an invitation: the same rules as an account in the panel.
    if let Some(why) = crate::invites::telegram_check(st, chat, text, "") {
        send(st, t, chat, &format!("⛔ {why}"), None).await;
        return;
    }
    if text == "/start" || text.starts_with("/start ") {
        tgcmd::wiz_cancel(chat);
        send_kb(st, t, chat, &tgcmd::welcome(st, ui_ru), Some(tgcmd::menu_keyboard(ui_ru))).await;
        return;
    }
    if text == "/cancel" {
        let had = tgcmd::wiz_cancel(chat);
        send(
            st,
            t,
            chat,
            if !had {
                "—"
            } else if ui_ru {
                "Отменено."
            } else {
                "Cancelled."
            },
            None,
        )
        .await;
        return;
    }
    // A step-by-step setup takes the next message as its answer; any command ends it.
    let step = if text.starts_with('/') {
        tgcmd::wiz_cancel(chat);
        None
    } else {
        tgcmd::wiz_input(st, chat, ui_ru, text)
    };
    // "/chats", "/chat 3": the list of this person's chats and going back to one.
    if step.is_none() {
        let (cmd, arg) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let owner = crate::chats::telegram_owner(st, chat);
        match cmd.to_lowercase().as_str() {
            "/chats" | "/chat" if cmd.eq_ignore_ascii_case("/chats") || arg.trim().is_empty() => {
                let (txt, kb) = crate::chats::list_reply(st, &owner, active.as_deref(), arg, ui_ru);
                send_kb(st, t, chat, &txt, kb).await;
                return;
            }
            "/chat" => {
                switch_chat(st, t, chat, &owner, arg, ui_ru).await;
                return;
            }
            _ => {}
        }
    }
    // "-v" / "--log" at the end: one message that shows the command's log as it runs.
    let (plain_text, live_log) = crate::live::strip(text);
    let text = plain_text.as_str();
    crate::live::want(chat, live_log);
    // "@office@pc1 df -h" or "@office покажи диски": another farm's chat answers.
    if step.is_none() {
        if let Some((l, line)) = crate::farms::addressed(st, text) {
            to_farm(st, t, chat, ui_ru, l, line, String::new()).await;
            return;
        }
    }
    let routed = if step.is_some() { tgcmd::Route::Ai(text.to_string()) } else { tgcmd::route(text) };
    let text = match routed {
        tgcmd::Route::NodeHelp(n) => {
            send(st, t, chat, &tgcmd::node_help(st, &n, ui_ru), None).await;
            return;
        }
        tgcmd::Route::Shell { command, .. } if command.is_empty() => {
            send(st, t, chat, if ui_ru { "Пример: df -h · @узел apt install -y htop" } else { "Example: df -h · @node apt install -y htop" }, None).await;
            return;
        }
        // With the log: in a program window, followed until it ends.
        tgcmd::Route::Shell { node, command } if live_log => {
            ask_code(st, t, chat, ui_ru, tgcmd::Danger::Run { node, distro: String::new(), command }).await;
            return;
        }
        tgcmd::Route::Shell { node, command } => {
            ask_code(st, t, chat, ui_ru, tgcmd::Danger::Shell { node, command }).await;
            return;
        }
        tgcmd::Route::Farm(x) | tgcmd::Route::Ai(x) => x,
    };
    let text = text.as_str();
    let r = match step {
        Some(r) => Some(r),
        None if text.starts_with('/') && !matches!(text, "/new" | "/stop") => tgcmd::handle(st, chat, text, ui_ru).await,
        None => None,
    };
    // The same settings and actions as the panel; a message with a key is wiped from the chat.
    if let Some(r) = r {
        if r.secret {
            let _ = call(st, t, "deleteMessage", serde_json::json!({"chat_id": chat, "message_id": msg_id})).await;
        }
        if let Some(d) = r.danger {
            ask_code(st, t, chat, ui_ru, d).await;
        } else {
            send_kb(st, t, chat, &r.text, r.keyboard).await;
            if let Some(k) = crate::live::kind_of(text).filter(|_| crate::live::wanted(chat)) {
                crate::live::follow_in_telegram(st.clone(), chat, k, ui_ru);
            }
        }
        return;
    }
    match text {
        "/new" => {
            set_active(st, chat, None);
            send(st, t, chat, if ru { "🆕 Новый разговор. Прошлые — /chats" } else { "🆕 New conversation. Earlier ones: /chats" }, None).await;
            return;
        }
        "/stop" => {
            if let Some(id) = active {
                if let Ok(Some(mut task)) = st.db.lock().unwrap().brain_get(&id) {
                    if !task.status.finished() {
                        task.status = brain::Status::Cancelled;
                        task.pending = None;
                        task.updated_at = now();
                        let _ = st.db.lock().unwrap().brain_save(&task);
                    }
                }
            }
            send(st, t, chat, "⏹", None).await;
            return;
        }
        _ => {}
    }
    let cur = active.and_then(|id| st.db.lock().unwrap().brain_get(&id).ok().flatten());
    let result = match cur {
        Some(task) if matches!(task.status, brain::Status::Running | brain::Status::Verifying) => {
            let msg = if task.lang == "ru" {
                "⏳ Ещё работаю над прошлым. /stop — остановить, /new — начать новое."
            } else {
                "⏳ Still working on the last one. /stop to stop, /new to start something else."
            };
            send(st, t, chat, msg, None).await;
            return;
        }
        Some(task) => brain_say(st, &task.id, text).map(|_| task.id),
        None => brain_start(st, text, fixed.as_deref().unwrap_or(chat::lang_of(text)), &format!("telegram:{chat}"), "", false),
    };
    match result {
        Ok(id) => {
            set_active(st, chat, Some(&id));
            let _ = call(st, t, "sendChatAction", serde_json::json!({"chat_id": chat, "action": "typing"})).await;
            answer_later(st.clone(), chat, id);
        }
        // The AI waits for a yes or no on a risky step: say so plainly.
        Err(AppError(StatusCode::CONFLICT, e)) if e.contains("waits for your decision") => {
            let msg = if ru {
                "✋ ИИ ждёт твоего решения по шагу выше: ответь «да» или «нет» (или нажми кнопку). /new — оставить это и начать новое."
            } else {
                "✋ The AI waits for your decision on the step above: answer yes or no (or press a button). /new to leave it and start something else."
            };
            send(st, t, chat, msg, None).await
        }
        // No AI connected yet: show how, instead of a bare error.
        Err(AppError(StatusCode::CONFLICT, e)) if e.contains("key first") => {
            let head = if ru {
                "Чтобы я начал работать, подключи ИИ (ключ я сразу сотру из чата).\n\n"
            } else {
                "Connect an AI so I can work (I delete the key from the chat at once).\n\n"
            };
            send_kb(st, t, chat, &format!("{head}{}", tgcmd::help(ru)), Some(tgcmd::menu_keyboard(ru))).await
        }
        Err(AppError(_, e)) => send(st, t, chat, &format!("⚠️ {e}"), None).await,
    }
}

/// Back to an earlier chat: the next message continues it.
async fn switch_chat(st: &Shared, t: &settings::Telegram, chat: i64, owner: &str, arg: &str, ru: bool) {
    match crate::chats::pick(st, owner, arg) {
        Some(task) => {
            set_active(st, chat, Some(&task.id));
            send(st, t, chat, &crate::chats::switched(&task, ru), None).await;
            if task.status == brain::Status::WaitingApproval {
                answer_later(st.clone(), chat, task.id.clone());
            }
        }
        None => send(st, t, chat, &crate::chats::not_found(ru), None).await,
    }
}

/// A line or a button for another farm. Only the owner's chats and admin members; changes
/// need the code here first (that farm runs them at once); an AI task's answer follows.
async fn to_farm(st: &Shared, t: &settings::Telegram, chat: i64, ru: bool, l: crate::farms::FarmLink, line: String, button: String) {
    let member = st.settings.read().unwrap().tg_members.get(&chat.to_string()).map(|m| m.role.clone());
    if member.is_some_and(|r| r != "admin") {
        send(
            st,
            t,
            chat,
            if ru {
                "⛔ Другие фермы — только владельцу и администраторам."
            } else {
                "⛔ Other farms: only the owner and admins."
            },
            None,
        )
        .await;
        return;
    }
    let line = if line.is_empty() && button.is_empty() { "/status".to_string() } else { line };
    let d = tgcmd::Danger::Peer { farm: l.name.clone(), text: line.clone(), button: button.clone() };
    if tgcmd::needs_code(&d, &tgcmd::level_for(st, &d)) {
        ask_code(st, t, chat, ru, d).await;
        return;
    }
    let (st, t) = (st.clone(), t.clone());
    tokio::spawn(async move {
        let a = crate::farms::send(&st, &l, &line, &button, if ru { "ru" } else { "en" }, true, 0).await;
        send_kb(&st, &t, chat, &a.text, a.keyboard).await;
        if let Some(id) = a.task {
            let a = crate::farms::wait_task(&st, &l, &id, ru, true).await;
            send_kb(&st, &t, chat, &a.text, a.keyboard).await;
        }
    });
}

async fn on_button(st: &Shared, t: &settings::Telegram, q: &serde_json::Value) {
    let chat = q["message"]["chat"]["id"].as_i64().unwrap_or(0);
    let data = q["data"].as_str().unwrap_or("");
    let _ = call(st, t, "answerCallbackQuery", serde_json::json!({"callback_query_id": q["id"]})).await;
    if !paired(st, chat) {
        return;
    }
    audit::log(st, &format!("telegram:{chat}"), "in", "button", &format!("[{data}]"), None, None);
    crate::forensic::telegram(st, chat, "button", data);
    if let Some(why) = crate::invites::telegram_check(st, chat, "", data) {
        send(st, t, chat, &format!("⛔ {why}"), None).await;
        return;
    }
    let ru = match t.lang.get(&chat.to_string()) {
        Some(l) => l == "ru",
        None => q["from"]["language_code"].as_str().unwrap_or("").starts_with("ru"),
    };
    if let Some((farm, b)) = crate::farms::button_of(data) {
        let link = st.settings.read().unwrap().links.iter().find(|l| l.name == farm).cloned();
        match link {
            Some(l) => Box::pin(to_farm(st, t, chat, ru, l, String::new(), b.to_string())).await,
            None => send(st, t, chat, &format!("⚠️ no farm {farm}"), None).await,
        }
        return;
    }
    let (allow, id) = match data.split_once(':') {
        Some(("y", id)) => (true, id),
        Some(("n", id)) => (false, id),
        // The button menu and "install" buttons: the same as the commands.
        // A step of a setup (picked service, ask / don't ask).
        Some(("w", v)) => {
            if let Some(r) = tgcmd::wiz_input(st, chat, ru, v) {
                send_kb(st, t, chat, &r.text, r.keyboard).await;
            }
            return;
        }
        Some(("m", cmd)) => {
            tgcmd::wiz_cancel(chat);
            if let Some(r) = tgcmd::handle(st, chat, &format!("/{cmd}"), ru).await {
                send_kb(st, t, chat, &r.text, r.keyboard).await;
            }
            return;
        }
        Some(("c", "new")) => {
            set_active(st, chat, None);
            send(st, t, chat, if ru { "🆕 Новый разговор. Прошлые — /chats" } else { "🆕 New conversation. Earlier ones: /chats" }, None).await;
            return;
        }
        Some(("c", id)) => {
            let owner = crate::chats::telegram_owner(st, chat);
            switch_chat(st, t, chat, &owner, id, ru).await;
            return;
        }
        Some(("i", app)) => {
            if let Some(r) = tgcmd::handle(st, chat, &format!("/install {app}"), ru).await {
                send_kb(st, t, chat, &r.text, r.keyboard).await;
            }
            return;
        }
        _ => return,
    };
    if allow {
        // Allowing a risky step from Telegram needs a fresh 2FA code.
        ask_code(st, t, chat, ru, tgcmd::Danger::Approve(id.to_string())).await;
        return;
    }
    match brain_decide(st, id, allow) {
        Ok(()) => {
            send(st, t, chat, if allow { "✅" } else { "⛔" }, None).await;
            answer_later(st.clone(), chat, id.to_string());
        }
        Err(AppError(_, e)) => send(st, t, chat, &format!("⚠️ {e}"), None).await,
    }
}

fn file_url(t: &settings::Telegram, path: &str) -> String {
    let base = if t.api_base.is_empty() { "https://api.telegram.org" } else { t.api_base.trim_end_matches('/') };
    format!("{base}/file/bot{}/{path}", t.token)
}

/// Voice message -> text with the speech-to-text service from the brain settings.
async fn transcribe(st: &AppState, t: &settings::Telegram, file_id: &str) -> anyhow::Result<String> {
    let b = st.settings.read().unwrap().brain.clone().unwrap_or_default();
    if b.stt_url.is_empty() {
        let en = t.lang.get(&t.chats.first().copied().unwrap_or(0).to_string()).is_some_and(|l| l == "en");
        anyhow::bail!(
            "{}",
            if en {
                "voice messages are off: connect speech to text with /voice (OpenAI, Groq, or the farm's own \"Speech to text\" app)"
            } else {
                "голосовые выключены: подключите распознавание речи командой /voice (OpenAI, Groq или своё приложение «Распознавание речи» на ферме)"
            }
        );
    }
    let f = call(st, t, "getFile", serde_json::json!({"file_id": file_id})).await?;
    let path = f["file_path"].as_str().ok_or_else(|| anyhow::anyhow!("no file path"))?;
    let audio = st.web.get(file_url(t, path)).send().await?.error_for_status()?.bytes().await?;
    if audio.len() > 20 * 1024 * 1024 {
        anyhow::bail!("voice message too long");
    }
    let part = reqwest::multipart::Part::bytes(audio.to_vec()).file_name("voice.ogg").mime_str("audio/ogg")?;
    let form = reqwest::multipart::Form::new().part("file", part).text("model", b.stt_model.clone());
    let mut req = st.web.post(format!("{}/audio/transcriptions", b.stt_url.trim_end_matches('/'))).multipart(form);
    if !b.stt_key.is_empty() {
        req = req.bearer_auth(&b.stt_key);
    }
    let r: serde_json::Value = req.send().await?.error_for_status()?.json().await?;
    let text = r["text"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        anyhow::bail!("could not make out any words");
    }
    Ok(text)
}

async fn on_voice(st: &Shared, t: &settings::Telegram, chat: i64, file_id: &str) {
    if !t.chats.contains(&chat) {
        return on_message(st, t, chat, 0, "", "").await; // asks for the pairing code
    }
    match transcribe(st, t, file_id).await {
        Ok(text) => {
            send(st, t, chat, &format!("🎙 «{text}»"), None).await;
            on_message(st, t, chat, 0, "", &text).await;
        }
        Err(e) => send(st, t, chat, &format!("⚠️ {e:#}"), None).await,
    }
}

/// A photo (its biggest size) or a picture sent as a file.
fn picture(m: &serde_json::Value) -> Option<String> {
    if let Some(p) = m["photo"].as_array().and_then(|a| a.last()) {
        return p["file_id"].as_str().map(str::to_string);
    }
    let d = &m["document"];
    let image = d["mime_type"].as_str().is_some_and(|t| matches!(t, "image/jpeg" | "image/png" | "image/webp"));
    (image && d["file_size"].as_u64().unwrap_or(0) <= 10 << 20).then(|| d["file_id"].as_str().map(str::to_string)).flatten()
}

/// A picture with its caption: kept on the farm and shown to the AI with the words.
async fn on_picture(st: &Shared, t: &settings::Telegram, chat: i64, msg_id: i64, lang: &str, file_id: &str, caption: &str) {
    if !t.chats.contains(&chat) {
        return on_message(st, t, chat, 0, "", "").await; // asks for the pairing code
    }
    let ru = lang != "en";
    let saved = async {
        let f = call(st, t, "getFile", serde_json::json!({"file_id": file_id})).await?;
        let path = f["file_path"].as_str().ok_or_else(|| anyhow::anyhow!("no file path"))?;
        let bytes = st.web.get(file_url(t, path)).send().await?.error_for_status()?.bytes().await?;
        anyhow::ensure!(bytes.len() <= 10 << 20, "the picture is over 10 MB");
        let dir = crate::brain::IMAGE_DIR.get().cloned().ok_or_else(|| anyhow::anyhow!("no folder for pictures"))?;
        tokio::fs::create_dir_all(&dir).await?;
        let ext = if bytes.starts_with(b"\x89PNG") {
            "png"
        } else if bytes.starts_with(b"RIFF") {
            "webp"
        } else {
            "jpg"
        };
        let file = dir.join(format!("{}-{msg_id}.{ext}", chat.unsigned_abs()));
        tokio::fs::write(&file, &bytes).await?;
        anyhow::Ok(file)
    }
    .await;
    match saved {
        Ok(file) => {
            let words = if caption.trim().is_empty() {
                if ru {
                    "Что на этой картинке?"
                } else {
                    "What is in this picture?"
                }
            } else {
                caption.trim()
            };
            let text = format!("{words}\n\n{}{}]", crate::brain::IMAGE_MARK, file.display());
            on_message(st, t, chat, msg_id, lang, &text).await;
        }
        Err(e) => send(st, t, chat, &format!("⚠️ {}: {e:#}", if ru { "картинку не получил" } else { "could not take the picture" }), None).await,
    }
}

/// Long-polls the Bot API on the leader. No webhook: works behind home NAT.
pub async fn bot_loop(st: Shared) {
    let _ = crate::brain::IMAGE_DIR.set(crate::files::root(&st).join("telegram-pictures"));
    let mut offset: i64 = 0;
    let mut menu_for = String::new();
    loop {
        let t = st.settings.read().unwrap().telegram.clone();
        let Some(t) = t.filter(|t| !t.token.is_empty() && !t.off && st.election.is_leader() && crate::modules::on(&st, "telegram")) else {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            continue;
        };
        // The "/" menu in Telegram, again whenever a module is switched on or off.
        let key = format!("{}|{:?}", t.token, st.settings.read().unwrap().modules);
        if menu_for != key {
            tgcmd::set_menu(&st, &t).await;
            menu_for = key;
        }
        let updates =
            match call(&st, &t, "getUpdates", serde_json::json!({"offset": offset, "timeout": 25, "allowed_updates": ["message", "callback_query"]})).await {
                Ok(u) => u,
                Err(e) => {
                    tracing::warn!("telegram: {e:#}");
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                    continue;
                }
            };
        for u in updates.as_array().cloned().unwrap_or_default() {
            offset = offset.max(u["update_id"].as_i64().unwrap_or(0) + 1);
            let chat = u["message"]["chat"]["id"].as_i64().unwrap_or(0);
            let voice = u["message"]["voice"]["file_id"].as_str().or(u["message"]["audio"]["file_id"].as_str());
            if let Some(text) = u["message"]["text"].as_str() {
                let lang = u["message"]["from"]["language_code"].as_str().unwrap_or("");
                on_message(&st, &t, chat, u["message"]["message_id"].as_i64().unwrap_or(0), lang, text).await;
            } else if let Some(fid) = voice {
                on_voice(&st, &t, chat, fid).await;
            } else if let Some(fid) = picture(&u["message"]) {
                let lang = u["message"]["from"]["language_code"].as_str().unwrap_or("");
                let caption = u["message"]["caption"].as_str().unwrap_or("");
                on_picture(&st, &t, chat, u["message"]["message_id"].as_i64().unwrap_or(0), lang, &fid, caption).await;
            } else if u["message"]["document"].is_object() || u["message"]["video"].is_object() || u["message"]["sticker"].is_object() {
                // Never silent: say what the bot cannot take yet.
                if t.chats.contains(&chat) {
                    let ru = u["message"]["from"]["language_code"].as_str().unwrap_or("ru") != "en";
                    let msg = if ru {
                        "📎 Такой файл бот пока не принимает: пришлите картинку как фото, а текст — сообщением. Файлы для задач — через панель (Файлы) или pentaframe.py."
                    } else {
                        "📎 The bot does not take this kind of file yet: send a picture as a photo and text as a message. Files for tasks: the panel (Files) or pentaframe.py."
                    };
                    send(&st, &t, chat, msg, None).await;
                }
            } else if u["callback_query"].is_object() {
                on_button(&st, &t, &u["callback_query"]).await;
            }
        }
    }
}

// ---------- panel ----------

#[derive(serde::Serialize)]
pub struct View {
    configured: bool,
    chats: Vec<i64>,
    pair_code: String,
    /// Chats that came with an invitation: their role.
    members: std::collections::BTreeMap<String, crate::invites::TgMember>,
}

pub async fn get_view(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<View> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    let t = s.telegram.clone().unwrap_or_default();
    Ok(Json(View { configured: !t.token.is_empty(), chats: t.chats, pair_code: t.pair_code, members: s.tg_members }))
}

#[derive(Deserialize)]
pub struct TokenReq {
    token: String,
    #[serde(default)]
    api_base: String,
}

/// Sets the bot token (checked with getMe); an empty token turns the bot off.
pub async fn set_token(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<TokenReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let token = r.token.trim().to_string();
    let mut s = st.settings.read().unwrap().clone();
    if token.is_empty() {
        s.telegram = None;
        st.save_settings(s)?;
        return Ok(Json(serde_json::json!({})));
    }
    if token.len() > 100 || !token.contains(':') || token.chars().any(char::is_whitespace) {
        return Err(err(StatusCode::BAD_REQUEST, "this does not look like a bot token from @BotFather"));
    }
    let mut t = s.telegram.clone().unwrap_or_default();
    t.token = token;
    t.api_base = r.api_base.trim().to_string();
    let me =
        call(&st, &t, "getMe", serde_json::json!({})).await.map_err(|e| err(StatusCode::BAD_GATEWAY, &format!("Telegram did not accept the token: {e}")))?;
    if t.pair_code.is_empty() {
        t.pair_code = format!("{:08}", rand::random::<u32>() % 100_000_000);
    }
    s.telegram = Some(t);
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "bot": me["username"] })))
}

pub async fn unpair(State(st): State<Shared>, Path(id): Path<i64>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    if let Some(t) = s.telegram.as_mut() {
        t.chats.retain(|c| *c != id);
        t.active.remove(&id.to_string());
    }
    s.tg_members.remove(&id.to_string());
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strangers_guessing_codes() {
        let n = 1_000_000;
        for i in 0..4 {
            assert!(matches!(stranger_gate(42, n), Gate::Ok));
            assert!(!stranger_failed(42, n + i));
        }
        assert!(!stranger_failed(42, n + 5));
        assert!(matches!(stranger_gate(42, n + 10), Gate::Silent), "5 tries lock the chat");
        assert!(matches!(stranger_gate(43, n + 10), Gate::Ok));
        let mut rotated = false;
        for c in 100..120 {
            rotated |= stranger_failed(c, n + 20);
        }
        assert!(rotated, "20 from anywhere change the code");
        assert!(matches!(stranger_gate(999, n + 30), Gate::Silent), "and pause pairing");
        assert!(matches!(stranger_gate(999, n + 700), Gate::Ok));
    }
}
