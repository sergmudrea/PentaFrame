//! The farm brain: AI tasks on the control node (moved from main.rs).

use crate::*;

// ---------- farm brain: AI tasks on the control node ----------

#[derive(serde::Serialize)]
pub(crate) struct BrainView {
    configured: bool,
    key_set: bool,
    settings: brain::BrainSettings,
    tasks: Vec<BrainTaskBrief>,
}

#[derive(serde::Serialize)]
pub(crate) struct BrainTaskBrief {
    id: String,
    goal: String,
    status: brain::Status,
    created_at: u64,
    updated_at: u64,
    steps: usize,
    tokens_in: u64,
    tokens_out: u64,
    pending: Option<String>,
    planner: String,
    origin: String,
}

pub(crate) fn brain_settings(st: &AppState) -> brain::BrainSettings {
    st.settings.read().unwrap().brain.clone().unwrap_or_default()
}

pub(crate) async fn get_brain(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<BrainView> {
    require_admin(&st, &headers)?;
    let mut s = brain_settings(&st);
    let key_set = !s.api_key.is_empty();
    s.api_key = String::new(); // never leaves the registry
    for p in &mut s.providers {
        p.api_key = if p.api_key.is_empty() { String::new() } else { "•".into() };
    }
    for f in &mut s.farms {
        f.token = if f.token.is_empty() { String::new() } else { "•".into() };
    }
    if !s.stt_key.is_empty() {
        s.stt_key = "•".into();
    }
    for m in &mut s.mcp {
        m.env.values_mut().chain(m.headers.values_mut()).for_each(|v| *v = "•".into());
    }
    let tasks = st
        .db
        .lock()
        .unwrap()
        .brain_list(50)?
        .into_iter()
        .map(|t| BrainTaskBrief {
            pending: t.pending.as_ref().map(|p| p.reason.clone()),
            steps: t.steps.len(),
            id: t.id,
            goal: t.goal,
            status: t.status,
            created_at: t.created_at,
            updated_at: t.updated_at,
            tokens_in: t.tokens_in,
            tokens_out: t.tokens_out,
            planner: t.planner,
            origin: t.origin,
        })
        .collect();
    let configured = key_set || s.local_only || !s.planner_chain.is_empty();
    Ok(Json(BrainView { configured, key_set, settings: s, tasks }))
}

pub(crate) async fn set_brain(State(st): State<Shared>, headers: HeaderMap, Json(mut b): Json<brain::BrainSettings>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let url_ok = |u: &str| (u.starts_with("https://") || u.starts_with("http://")) && !u.chars().any(char::is_whitespace) && u.len() < 300;
    let name_ok = |m: &str| !m.is_empty() && m.len() < 100 && !m.chars().any(char::is_whitespace);
    if !url_ok(&b.base_url) || !url_ok(&b.local_url) || !name_ok(&b.planner_model) || !name_ok(&b.verifier_model) || !name_ok(&b.local_model) {
        return Err(err(StatusCode::BAD_REQUEST, "check the API addresses and model names"));
    }
    if !["external", "local", "off"].contains(&b.verifier.as_str()) || !["safe_auto", "ask_all", "auto_all"].contains(&b.policy.as_str()) {
        return Err(err(StatusCode::BAD_REQUEST, "verifier: external|local|off; policy: safe_auto|ask_all|auto_all"));
    }
    b.max_steps = b.max_steps.clamp(5, 200);
    let ident_ok = |n: &str| !n.is_empty() && n.len() <= 40 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    for p in &b.providers {
        if !ident_ok(&p.name) || p.name == "main" || p.name == "local" || !url_ok(&p.base_url) {
            return Err(err(StatusCode::BAD_REQUEST, "check the extra AI providers: name (letters, digits, - _; not main/local) and API address"));
        }
    }
    for f in &b.farms {
        if !ident_ok(&f.name) || !url_ok(&f.url) {
            return Err(err(StatusCode::BAD_REQUEST, "check the farms: name (letters, digits, - _) and panel address"));
        }
    }
    if b.schedules.len() > 50 || !b.schedules.iter().all(|x| x.valid()) {
        return Err(err(StatusCode::BAD_REQUEST, "check the schedule: \"HH:MM\" or \"every N h\", days like mon,fri, and a task"));
    }
    if b.mcp.len() > 30 || !b.mcp.iter().all(|m| m.valid()) {
        return Err(err(StatusCode::BAD_REQUEST, "check the MCP servers: a name, and a command or an https:// address"));
    }
    if b.memory.len() > 100 || b.memory.iter().any(|m| m.len() > 600) {
        return Err(err(StatusCode::BAD_REQUEST, "memory: up to 100 lines of up to 300 characters"));
    }
    if !(b.stt_url.is_empty() || url_ok(&b.stt_url)) || !(-14 * 60..=14 * 60).contains(&b.tz_offset_min) {
        return Err(err(StatusCode::BAD_REQUEST, "check the speech-to-text address"));
    }
    for c in b.planner_chain.iter().chain(&b.verifier_chain) {
        if brain::resolve(&b, c).is_none() {
            return Err(err(StatusCode::BAD_REQUEST, &format!("unknown provider or model in the chain: {c} (use provider/model)")));
        }
    }
    let mut s = st.settings.read().unwrap().clone();
    let old = s.brain.clone().unwrap_or_default();
    if b.api_key.is_empty() {
        b.api_key = old.api_key.clone(); // empty keeps the key
    }
    // "•" or empty keeps the stored secret of the same name.
    for p in &mut b.providers {
        if p.api_key.is_empty() || p.api_key == "•" {
            p.api_key = old.providers.iter().find(|o| o.name == p.name).map(|o| o.api_key.clone()).unwrap_or_default();
        }
        // The panel does not edit the workspace: it stays.
        if p.workspace.is_empty() {
            p.workspace = old.providers.iter().find(|o| o.name == p.name).map(|o| o.workspace.clone()).unwrap_or_default();
        }
    }
    for m in &mut b.mcp {
        let o = old.mcp.iter().find(|o| o.name == m.name);
        for (k, v) in m.env.iter_mut() {
            if v == "•" {
                *v = o.and_then(|o| o.env.get(k)).cloned().unwrap_or_default();
            }
        }
        for (k, v) in m.headers.iter_mut() {
            if v == "•" {
                *v = o.and_then(|o| o.headers.get(k)).cloned().unwrap_or_default();
            }
        }
    }
    if b.stt_key == "•" {
        b.stt_key = old.stt_key.clone();
    }
    // A schedule keeps its last start time when the list is saved again.
    for x in &mut b.schedules {
        if let Some(o) = old.schedules.iter().find(|o| o.same(x)) {
            x.last_run = o.last_run;
        } else {
            x.last_run = now().saturating_sub(120); // new: the next slot (also one in the current minute)
        }
    }
    for f in &mut b.farms {
        if f.token.is_empty() || f.token == "•" {
            f.token = old.farms.iter().find(|o| o.name == f.name).map(|o| o.token.clone()).unwrap_or_default();
        }
    }
    s.brain = Some(b);
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct NewTaskReq {
    goal: String,
    /// Panel language: summaries come back in it.
    #[serde(default)]
    lang: String,
}

pub(crate) async fn new_brain_task(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NewTaskReq>) -> ApiResult<serde_json::Value> {
    // The panel (admin), or an agent with a chat key: works with 2FA on.
    let who = chat::caller(&st, &headers)?;
    let origin = if who == "admin" { chats::origin_of(&st, &headers) } else { format!("api:{who}") };
    let id = brain_start(&st, &r.goal, &r.lang, &origin, "", false)?;
    Ok(Json(serde_json::json!({ "id": id })))
}

/// Starts a conversation with the brain; every chat window comes through here.
pub(crate) fn brain_start(st: &Shared, goal: &str, lang: &str, origin: &str, conv: &str, local: bool) -> Result<String, AppError> {
    if !st.settings.read().unwrap().options.ai_tasks {
        return Err(err(StatusCode::LOCKED, "the AI is switched off (Options → The AI takes tasks): farm commands still work, /help"));
    }
    let s = brain_settings(st);
    let local = local || s.local_only;
    if s.api_key.is_empty() && s.planner_chain.is_empty() && !local {
        return Err(err(StatusCode::CONFLICT, "set the DeepSeek API key first (or switch to local only)"));
    }
    let lang = if lang == "ru" { "ru".to_string() } else { "en".to_string() };
    let goal = goal.trim();
    if goal.is_empty() || goal.len() > 8000 {
        return Err(err(StatusCode::BAD_REQUEST, "describe the task (up to 8000 characters)"));
    }
    let mut t = brain::Task {
        id: random_hex(6),
        goal: goal.into(),
        status: brain::Status::Running,
        created_at: now(),
        updated_at: now(),
        messages: vec![
            {
                let mut m = brain::system_message(&lang, st.cfg.standalone);
                m["content"] = format!("{}{}", m["content"].as_str().unwrap_or(""), brain::memory_note(&s.memory)).into();
                m
            },
            serde_json::json!({"role": "user", "content": format!("{goal}\n\n{}", farm_inventory(st))}),
        ],
        steps: vec![],
        pending: None,
        summary: String::new(),
        verdict: String::new(),
        rounds: 0,
        tokens_in: 0,
        tokens_out: 0,
        planner: if local { "local".into() } else { "external".into() },
        queue: vec![],
        approved: vec![],
        turns: 0,
        nudges: 0,
        lang,
        origin: origin.into(),
        title: String::new(),
        conv: conv.into(),
    };
    brain_step(&mut t, "user", goal, "", None, "", false);
    st.db.lock().unwrap().brain_save(&t)?;
    tracing::info!(task = %t.id, origin, "AI task started");
    tokio::spawn(brain_drive(st.clone(), t.id.clone()));
    Ok(t.id)
}

#[derive(Deserialize)]
pub(crate) struct MessageReq {
    text: String,
}

/// The owner writes again in a conversation: a follow-up, or yes/no to a pending approval.
pub(crate) async fn brain_message(
    State(st): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<MessageReq>,
) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    chats::check_message(&st, &headers, &id)?;
    brain_say(&st, &id, &r.text)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Continues a conversation. Waiting for approval: yes/no decides. Finished: a new turn.
pub(crate) fn brain_say(st: &Shared, id: &str, text: &str) -> Result<(), AppError> {
    if !st.settings.read().unwrap().options.ai_tasks {
        return Err(err(StatusCode::LOCKED, "the AI is switched off (Options → The AI takes tasks): farm commands still work, /help"));
    }
    let text = text.trim();
    if text.is_empty() || text.len() > 8000 {
        return Err(err(StatusCode::BAD_REQUEST, "write a message (up to 8000 characters)"));
    }
    {
        let db = st.db.lock().unwrap();
        let mut t = db.brain_get(id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))?;
        match t.status {
            brain::Status::WaitingApproval => {
                let Some(allow) = brain::yes_no(text) else {
                    return Err(err(StatusCode::CONFLICT, "the AI waits for your decision: answer yes or no"));
                };
                drop(db);
                return brain_decide(st, id, allow);
            }
            brain::Status::Running | brain::Status::Verifying => {
                return Err(err(StatusCode::CONFLICT, "the AI is still working on this; wait for its answer"));
            }
            _ => {}
        }
        brain_step(&mut t, "user", text, "", None, "", false);
        t.messages.push(serde_json::json!({"role": "user", "content": text}));
        t.status = brain::Status::Running;
        t.summary.clear();
        t.verdict.clear();
        t.rounds = 0;
        t.turns = 0;
        t.nudges = 0;
        t.updated_at = now();
        db.brain_save(&t)?;
    }
    tokio::spawn(brain_drive(st.clone(), id.to_string()));
    Ok(())
}

/// Waits until the brain answers, asks for approval, or the time is up.
pub(crate) async fn brain_wait(st: &AppState, id: &str, secs: u64) -> Option<brain::Task> {
    let end = now() + secs;
    loop {
        let t = st.db.lock().unwrap().brain_get(id).ok().flatten()?;
        if t.status.finished() || t.status == brain::Status::WaitingApproval || now() >= end {
            return Some(t);
        }
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    }
}

/// The brain's reply for a chat window, in the conversation's language.
pub(crate) fn brain_reply(t: &brain::Task) -> String {
    let ru = t.lang == "ru";
    match t.status {
        brain::Status::Done => {
            let a = t.steps.iter().rev().take_while(|s| s.kind != "user").find(|s| s.kind == "answer").map(|s| s.detail.clone());
            a.unwrap_or_else(|| t.summary.clone())
        }
        brain::Status::Failed => {
            let hint = brain::explain(&t.verdict, ru).map(|h| format!("\n💡 {h}")).unwrap_or_default();
            format!("{} {}{hint}\n\n{}", if ru { "⚠️ Не получилось:" } else { "⚠️ It did not work out:" }, t.verdict, t.summary).trim().to_string()
        }
        brain::Status::Cancelled => (if ru { "⏹ Остановлено." } else { "⏹ Stopped." }).into(),
        brain::Status::WaitingApproval => {
            let (what, why) = t.pending.as_ref().map(|p| (brain_call_text(&p.call), p.reason.clone())).unwrap_or_default();
            if ru {
                format!("✋ Нужно твоё разрешение ({why}):\n{what}\n\nОтветь «да» или «нет».")
            } else {
                format!("✋ I need your approval ({why}):\n{what}\n\nAnswer yes or no.")
            }
        }
        _ => {
            if ru {
                format!("⏳ Ещё работаю (задача {}). Спроси ещё раз чуть позже.", t.id)
            } else {
                format!("⏳ Still working (task {}). Ask again a bit later.", t.id)
            }
        }
    }
}

/// A tool call as the owner sees it.
pub(crate) fn brain_call_text(call: &serde_json::Value) -> String {
    let name = call["function"]["name"].as_str().unwrap_or("");
    let args: serde_json::Value = serde_json::from_str(call["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or_default();
    let at = args["node"].as_str().map(|n| format!("[{n}] ")).unwrap_or_default();
    match name {
        "run_shell" => format!("{at}$ {}", args["command"].as_str().unwrap_or("")),
        "program_start" => format!("{at}▶ {}", args["command"].as_str().unwrap_or("")),
        "program_input" => format!("{at}⌨ {}: {}", args["id"].as_str().unwrap_or(""), args["text"].as_str().unwrap_or("")),
        "write_file" => format!("{at}write {}", args["path"].as_str().unwrap_or("")),
        "read_file" => format!("{at}read {}", args["path"].as_str().unwrap_or("")),
        "farm_task" => format!("{}: {}", args["farm"].as_str().unwrap_or(""), args["task"].as_str().unwrap_or("")),
        _ => format!("{name} {args}"),
    }
}

pub(crate) async fn get_brain_task(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let who = chat::caller(&st, &headers)?;
    let mut t = st.db.lock().unwrap().brain_get(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))?;
    if who != "admin" && t.origin != format!("api:{who}") {
        return Err(err(StatusCode::NOT_FOUND, "no such task")); // a key sees only its own tasks
    }
    t.messages.clear(); // large, and holds the model's reasoning: not for the panel
    Ok(Json(serde_json::to_value(&t).map_err(anyhow::Error::from)?))
}

#[derive(Deserialize)]
pub(crate) struct ApproveReq {
    allow: bool,
}

pub(crate) async fn approve_brain_task(
    State(st): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<ApproveReq>,
) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    brain_decide(&st, &id, r.allow)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn brain_decide(st: &Shared, id: &str, allow: bool) -> Result<(), AppError> {
    {
        let db = st.db.lock().unwrap();
        let mut t = db.brain_get(id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))?;
        let p = match (&t.status, t.pending.take()) {
            (brain::Status::WaitingApproval, Some(p)) => p,
            _ => return Err(err(StatusCode::CONFLICT, "nothing waits for approval")),
        };
        let call_id = p.call["id"].as_str().unwrap_or("").to_string();
        if allow {
            t.approved.push(call_id);
            t.queue = std::iter::once(p.call).chain(p.rest).collect();
        } else {
            t.messages.push(serde_json::json!({"role": "tool", "tool_call_id": call_id,
                "content": "DENIED by the owner. Do not try this again; find another way or finish and explain."}));
            t.steps.push(brain::Step {
                at: now(),
                kind: "note".into(),
                detail: "denied by the owner".into(),
                purpose: p.reason,
                exit: None,
                output: String::new(),
                risky: true,
            });
            t.queue = p.rest;
        }
        t.status = brain::Status::Running;
        t.updated_at = now();
        db.brain_save(&t)?;
    }
    tokio::spawn(brain_drive(st.clone(), id.to_string()));
    Ok(())
}

pub(crate) async fn cancel_brain_task(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let db = st.db.lock().unwrap();
    let mut t = db.brain_get(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))?;
    if !t.status.finished() {
        t.status = brain::Status::Cancelled;
        t.pending = None;
        t.updated_at = now();
        db.brain_save(&t)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// One runner per task: drives it until it finishes or waits for the owner.
pub(crate) async fn brain_drive(st: Shared, id: String) {
    if !st.brain_active.lock().unwrap().insert(id.clone()) {
        return;
    }
    if let Err(e) = brain_loop(&st, &id).await {
        tracing::warn!(task = %id, "AI task failed: {e:#}");
        let db = st.db.lock().unwrap();
        if let Ok(Some(mut t)) = db.brain_get(&id) {
            if !t.status.finished() {
                t.status = brain::Status::Failed;
                t.verdict = format!("error: {e:#}");
                t.updated_at = now();
                let _ = db.brain_save(&t);
            }
        }
    }
    st.brain_active.lock().unwrap().remove(&id);
}

/// Node list for the planner: where it may run things.
pub(crate) fn farm_inventory(st: &AppState) -> String {
    let farms = brain_settings(st).farms;
    let farms_line = if farms.is_empty() {
        String::new()
    } else {
        format!("Other farms you can hand work to (farm_task): {}\n", farms.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", "))
    };
    if st.cfg.standalone {
        let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        let mut s = format!("You run on the owner's computer \"{}\" ({}).\n{farms_line}", host.trim(), std::env::consts::OS);
        if !all_mcp(st).is_empty() {
            s.push_str(&format!("External tool servers (mcp_list/mcp_call): {}\n", all_mcp(st).iter().map(|m| m.name.clone()).collect::<Vec<_>>().join(", ")));
        }
        return s;
    }
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let mut s = farms_line + "Farm nodes (name, role, threads, RAM GB, notes):\n";
    for n in rows.iter().filter(|n| n.status == NodeStatus::Active) {
        let note = if n.host.is_some() {
            format!("{} computer, not runnable (its VM is a separate node)", n.passport.os)
        } else if n.control_actual {
            "control node".into()
        } else if n.parent.is_some() {
            "VM on a host computer".into()
        } else {
            String::new()
        };
        let mut note = note;
        for (on, what) in [
            (!n.passport.form.is_empty(), n.passport.form.clone()),
            (!n.passport.gpus.is_empty(), format!("GPU {}", n.passport.gpus.join("+"))),
            (n.passport.arch == "aarch64", "ARM64".to_string()),
        ] {
            if on {
                note = if note.is_empty() { what } else { format!("{note}, {what}") };
            }
        }
        s.push_str(&format!("- {} | {} | {} | {} | {}\n", n.name, n.role.as_deref().unwrap_or("-"), n.passport.cpu_threads, n.passport.ram_gb(), note));
    }
    if !all_mcp(st).is_empty() {
        s.push_str(&format!("External tool servers (mcp_list/mcp_call): {}\n", all_mcp(st).iter().map(|m| m.name.clone()).collect::<Vec<_>>().join(", ")));
    }
    s
}

/// Runs a script on the control node (no node) or on a Linux node of the farm.
/// Free space of the disk this registry keeps k3s images and data on.
pub fn local_disk() -> Option<pf_proto::DiskUse> {
    ["/var/lib/rancher", "/var/lib", "/"].iter().find(|p| std::path::Path::new(p).exists()).and_then(|p| pf_proto::disk_use(p))
}

/// Runs a command on a host computer (Windows, macOS) through its agent: it is handed over
/// with the next heartbeat, the answer comes with the one after.
pub(crate) async fn host_exec(st: &AppState, node_id: &str, name: &str, command: &str) -> (i32, String) {
    let accepts = st.live.lock().unwrap().get(node_id).map(|x| x.1).unwrap_or(false);
    if !accepts {
        return (
            -1,
            format!(
                "{name} does not take commands from the farm (its owner has not allowed it). On that computer run the agent installer again with -AllowCommands (Windows) or PF_ALLOW_COMMANDS=1."
            ),
        );
    }
    let id = format!("x{:x}", rand::random::<u64>());
    st.exec_queue.lock().unwrap().entry(node_id.to_string()).or_default().push(pf_proto::ExecRequest { id: id.clone(), command: command.to_string() });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(st.cfg.brain.command_timeout_secs.max(30) + 90);
    while std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if let Some(r) = st.exec_done.lock().unwrap().remove(&id) {
            return (r.code, r.output);
        }
    }
    if let Some(q) = st.exec_queue.lock().unwrap().get_mut(node_id) {
        q.retain(|r| r.id != id);
    }
    (-1, format!("{name} did not answer in time (asleep or offline?)"))
}

/// How messages name a computer: its short name when it has one ("@laptop (pf-virtualbox-15704f)").
pub(crate) fn shown_name(st: &AppState, node_id: &str, name: &str) -> String {
    match st.settings.read().unwrap().node_labels.get(node_id) {
        Some(l) if !l.is_empty() => format!("@{l} ({name})"),
        _ => name.to_string(),
    }
}

/// A computer's farm name from what the owner typed: its short name (label) or its farm name.
pub(crate) fn resolve_node(st: &AppState, name: &str) -> String {
    let labels = st.settings.read().unwrap().node_labels.clone();
    let Some((id, _)) = labels.iter().find(|(_, l)| l.eq_ignore_ascii_case(name)) else { return name.to_string() };
    st.db.lock().unwrap().by_id(id).ok().flatten().map(|n| n.name).unwrap_or_else(|| name.to_string())
}

#[derive(Deserialize)]
pub(crate) struct LabelReq {
    #[serde(default)]
    label: String,
}

/// Gives a computer a short name for @name (empty: none).
pub(crate) async fn set_label(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<LabelReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    set_node_label(&st, &id, &r.label).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn set_node_label(st: &AppState, id: &str, label: &str) -> Result<(), String> {
    let label = label.trim().trim_start_matches('@').to_string();
    let rows = st.db.lock().unwrap().list().map_err(|e| e.to_string())?;
    if !rows.iter().any(|n| n.node_id == id) {
        return Err("no such computer".into());
    }
    if !label.is_empty() {
        let ok = label.chars().count() <= 24 && label.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
        if !ok {
            return Err("short name: letters, digits, - and _, up to 24".into());
        }
        if tgcmd::THIS.contains(&label.to_lowercase().as_str()) {
            return Err("this name is taken by @this (the orchestrator's computer)".into());
        }
        let mut s = st.settings.read().unwrap().clone();
        let taken = s.node_labels.iter().any(|(i, l)| i != id && l.eq_ignore_ascii_case(&label))
            || rows.iter().any(|n| n.node_id != id && n.name.eq_ignore_ascii_case(&label));
        if taken {
            return Err("another computer already has this name".into());
        }
        s.node_labels.insert(id.to_string(), label);
        st.save_settings(s).map_err(|e| format!("{e:#}"))?;
    } else {
        let mut s = st.settings.read().unwrap().clone();
        s.node_labels.remove(id);
        st.save_settings(s).map_err(|e| format!("{e:#}"))?;
    }
    Ok(())
}

pub(crate) async fn brain_exec(st: &AppState, node: Option<&str>, script: &str, stdin: Option<&str>) -> (i32, String) {
    let Some(n) = node else {
        return brain::run(&st.cfg.brain, script, stdin).await.unwrap_or_else(|e| (-1, format!("could not run: {e:#}")));
    };
    let resolved = resolve_node(st, n);
    let n = resolved.as_str();
    // A sleeping computer: wake it, the command goes when it is back.
    let sleeping = st.db.lock().unwrap().list().ok().and_then(|l| l.into_iter().find(|x| x.name == n && x.asleep));
    if let Some(z) = sleeping {
        let woke = do_wake(st, &z.node_id).await.is_ok();
        return (
            -1,
            if woke {
                format!("{n} was asleep: Wake-on-LAN sent, it is back in a minute or two; send the command again then")
            } else {
                format!("{n} is asleep and could not be woken (no MAC address?)")
            },
        );
    }
    let host = st.db.lock().unwrap().list().ok().and_then(|l| l.into_iter().find(|x| x.name == n && x.status == NodeStatus::Active && x.host.is_some()));
    if let Some(h) = host {
        if stdin.is_some() {
            return (-1, format!("{n} is a host computer: only plain commands run there"));
        }
        return host_exec(st, &h.node_id, n, script).await;
    }
    // This very computer (the control node the panel runs on): no detour through a pod,
    // which would need its image pulled first (slow on a fresh or nearly full disk).
    if std::fs::read_to_string("/etc/hostname").is_ok_and(|h| h.trim().eq_ignore_ascii_case(n)) && !st.cfg.brain.runner.is_empty() {
        return brain::run(&st.cfg.brain, script, stdin).await.unwrap_or_else(|e| (-1, format!("could not run: {e:#}")));
    }
    let ok = st.db.lock().unwrap().list().map(|l| l.iter().any(|x| x.name == n && x.status == NodeStatus::Active && x.host.is_none())).unwrap_or(false);
    if !ok {
        return (-1, format!("нет работающего компьютера @{n} / no running computer @{n}: /nodes"));
    }
    st.kube.exec_on_node(n, script, stdin, st.cfg.brain.command_timeout_secs).await.unwrap_or_else(|e| (-1, format!("could not run on {n}: {e:#}")))
}

/// Node labels follow the card's readiness (k3s only reads its own labels at registration).
pub(crate) async fn label_gpus(st: Shared, node: String, ready: Vec<String>) {
    if !st.election.is_leader() {
        return;
    }
    let mut args = vec!["label".to_string(), "node".into(), node.clone(), "--overwrite".into()];
    for v in ["nvidia", "amd", "intel"] {
        args.push(if ready.iter().any(|r| r == v) { format!("pf/gpu-ready-{v}=true") } else { format!("pf/gpu-ready-{v}-") });
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Err(e) = st.kube.kubectl(&refs, None).await {
        tracing::warn!(%node, "GPU labels: {e:#}");
    }
}

pub(crate) const K3S_CONFIG: &str = "/etc/rancher/k3s/config.yaml";
pub(crate) static ETCD_CONVERTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The ready VM starts k3s on SQLite (one file, far fewer disk writes than etcd).
pub(crate) fn k3s_on_sqlite() -> bool {
    std::fs::read_to_string(K3S_CONFIG).map(|c| !c.lines().any(|l| l.trim_start().starts_with("cluster-init:"))).unwrap_or(false)
}

/// k3s moves its SQLite data into embedded etcd when it restarts with cluster-init.
pub(crate) async fn convert_to_etcd() -> anyhow::Result<()> {
    tracing::info!("a second control node is wanted: switching k3s from SQLite to embedded etcd");
    let c = tokio::fs::read_to_string(K3S_CONFIG).await?;
    tokio::fs::write(K3S_CONFIG, format!("cluster-init: true\n{c}")).await?;
    anyhow::ensure!(tokio::process::Command::new("systemctl").args(["restart", "k3s"]).status().await?.success(), "systemctl restart k3s failed");
    for _ in 0..100 {
        let ready =
            tokio::process::Command::new("k3s").args(["kubectl", "get", "--raw", "/readyz"]).output().await.map(|o| o.status.success()).unwrap_or(false);
        if ready {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
    anyhow::bail!("k3s did not come back within 5 minutes")
}

/// The GPU maker to use: one with a ready card on an active node, NVIDIA first.
pub(crate) fn pick_gpu(rows: &[NodeRow]) -> String {
    let ready: Vec<&String> = rows.iter().filter(|n| n.status == NodeStatus::Active).flat_map(|n| n.passport.gpus_ready.iter()).collect();
    ["nvidia", "amd", "intel"].iter().find(|v| ready.iter().any(|r| r == *v)).map(|v| v.to_string()).unwrap_or_default()
}

/// MCP servers from registry.toml plus those added in the panel (the panel's win on a name clash).
pub(crate) fn all_mcp(st: &AppState) -> Vec<mcp::McpServer> {
    let panel = brain_settings(st).mcp;
    let mut v: Vec<mcp::McpServer> = st.cfg.brain.mcp.iter().filter(|m| !panel.iter().any(|p| p.name == m.name)).cloned().collect();
    v.extend(panel);
    v
}

/// Hands a task to another farm's brain and waits for its report ("spider" mode).
pub(crate) async fn farm_delegate(st: &AppState, f: &brain::Farm, task: &str, send: &[String], lang: &str, timeout_secs: u64) -> anyhow::Result<String> {
    // Big files: no overall timeout, only for connecting.
    let mut b = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(20));
    if !f.ca_pem.trim().is_empty() {
        b = b.add_root_certificate(reqwest::Certificate::from_pem(f.ca_pem.as_bytes()).context("the farm's CA certificate")?);
    }
    let http = b.build()?;
    let base = f.url.trim_end_matches('/');
    let xfer = files::Transfer { http: http.clone(), base: base.to_string(), token: f.token.clone(), job: format!("job-{}", random_hex(5)) };
    let mut goal = task.to_string();
    if !send.is_empty() {
        let dir = xfer.send(send).await?;
        let names: Vec<String> =
            send.iter().map(|p| files::clean_name(&std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())).collect();
        goal.push_str(&format!(
            "\n\nInput files (on the control node): {dir}/in/ — {}.\nPut every result file into {dir}/out/ (create it): they are sent back automatically.",
            names.join(", ")
        ));
    }
    let r: serde_json::Value = http
        .post(format!("{base}/api/v1/brain/tasks"))
        .timeout(std::time::Duration::from_secs(60))
        .bearer_auth(&f.token)
        .json(&serde_json::json!({"goal": goal, "lang": lang}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let id = r["id"].as_str().context("no task id in the answer")?.to_string();
    let end = now() + timeout_secs.max(300) * 2;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let t: serde_json::Value = http
            .get(format!("{base}/api/v1/brain/tasks/{id}"))
            .timeout(std::time::Duration::from_secs(60))
            .bearer_auth(&f.token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let status = t["status"].as_str().unwrap_or("");
        match status {
            "done" | "failed" | "cancelled" => {
                let local = files::root(st).join(format!("from-{}", files::clean_name(&f.name))).join(&xfer.job);
                let got = xfer.fetch(&local).await.unwrap_or_default();
                let got = if got.is_empty() { String::new() } else { format!("\nresult files, now on this computer: {}", got.join(", ")) };
                return Ok(format!(
                    "{} task {id}: {status}\n{}\nverifier: {}{got}",
                    f.name,
                    t["summary"].as_str().unwrap_or(""),
                    t["verdict"].as_str().unwrap_or("")
                ));
            }
            "waiting_approval" => {
                return Ok(format!(
                    "{} task {id} waits for its owner's approval in that farm's panel ({}). Tell the owner.",
                    f.name,
                    t["pending"]["reason"].as_str().unwrap_or("")
                ));
            }
            _ if now() > end => return Ok(format!("{} task {id} is still running; its report will be in that farm's panel.", f.name)),
            _ => {}
        }
    }
}

/// The worker's summary becomes the answer in the conversation.
pub(crate) fn brain_answer(t: &mut brain::Task) {
    if !t.summary.is_empty() {
        let s = t.summary.clone();
        brain_step(t, "answer", &s, "", None, "", false);
    }
}

pub(crate) fn brain_load(st: &AppState, id: &str) -> anyhow::Result<brain::Task> {
    st.db.lock().unwrap().brain_get(id)?.context("task vanished")
}

/// Saves unless the owner cancelled meanwhile; returns false then.
pub(crate) fn brain_store(st: &AppState, t: &mut brain::Task) -> anyhow::Result<bool> {
    let db = st.db.lock().unwrap();
    if db.brain_get(&t.id)?.is_some_and(|cur| cur.status == brain::Status::Cancelled) {
        return Ok(false);
    }
    t.updated_at = now();
    db.brain_save(t)?;
    Ok(true)
}

pub(crate) fn brain_step(t: &mut brain::Task, kind: &str, detail: &str, purpose: &str, exit: Option<i32>, output: &str, risky: bool) {
    t.steps.push(brain::Step {
        at: now(),
        kind: kind.into(),
        detail: brain::tail(detail, 4000),
        purpose: purpose.into(),
        exit,
        output: brain::tail(output, 20_000),
        risky,
    });
}

pub(crate) async fn brain_loop(st: &AppState, id: &str) -> anyhow::Result<()> {
    let s = brain_settings(st);
    let mcps = all_mcp(st);
    let mut all_farms = s.farms.clone();
    all_farms.extend(st.settings.read().unwrap().links.iter().filter(|l| l.role != "viewer").map(farms::as_brain_farm));
    let mut tools = brain::tools(&mcps, &all_farms, !st.cfg.brain.browser.is_empty());
    if modules::on(st, "planner") {
        if let Some(a) = tools.as_array_mut() {
            a.extend(brain::planner_tools());
        }
    }
    loop {
        let mut t = brain_load(st, id)?;
        if t.status != brain::Status::Running {
            return Ok(());
        }
        // 1. Run the tool calls of the latest model turn.
        if !t.queue.is_empty() {
            let call = t.queue.remove(0);
            let call_id = call["id"].as_str().unwrap_or("").to_string();
            let name = call["function"]["name"].as_str().unwrap_or("").to_string();
            let args: serde_json::Value = serde_json::from_str(call["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or_default();
            if !t.approved.contains(&call_id) {
                if let Some(reason) = brain::needs_approval(&s.policy, &name, &args, &mcps) {
                    let what = args["command"].as_str().or(args["path"].as_str()).unwrap_or("").to_string();
                    brain_step(&mut t, "note", &format!("waits for approval: {what}"), &reason, None, "", true);
                    t.pending = Some(brain::Pending { call, rest: std::mem::take(&mut t.queue), reason });
                    t.status = brain::Status::WaitingApproval;
                    brain_store(st, &mut t)?;
                    tracing::info!(task = %t.id, "AI task waits for approval");
                    return Ok(());
                }
            }
            let risky = t.approved.contains(&call_id);
            let node = args["node"].as_str().filter(|n| !n.is_empty()).map(str::to_string);
            let at = node.as_ref().map(|n| format!("[{n}] ")).unwrap_or_default();
            let reply = match name.as_str() {
                "run_shell" => {
                    let cmd = args["command"].as_str().unwrap_or("");
                    let (code, out) = brain_exec(st, node.as_deref(), cmd, None).await;
                    brain_step(&mut t, "shell", &format!("{at}{cmd}"), args["purpose"].as_str().unwrap_or(""), Some(code), &out, risky);
                    format!("exit {code}\n{}", brain::tail(&out, 6000))
                }
                "read_file" => {
                    let path = args["path"].as_str().unwrap_or("");
                    let (code, out) = brain_exec(st, node.as_deref(), &format!("head -c 20000 -- {}", brain::sh_quote(path)), None).await;
                    brain_step(&mut t, "read", &format!("{at}{path}"), "", Some(code), &brain::tail(&out, 2000), risky);
                    format!("exit {code}\n{out}")
                }
                "write_file" => {
                    let path = args["path"].as_str().unwrap_or("");
                    let content = args["content"].as_str().unwrap_or("");
                    let q = brain::sh_quote(path);
                    let (code, out) = brain_exec(st, node.as_deref(), &format!("mkdir -p -- \"$(dirname -- {q})\" && cat > {q}"), Some(content)).await;
                    brain_step(&mut t, "write", &format!("{at}{path}"), &format!("{} bytes", content.len()), Some(code), &out, risky);
                    format!("exit {code}\n{out}")
                }
                "program_start" => {
                    let cmd = args["command"].as_str().unwrap_or("");
                    let r =
                        sessions::start_in(st, node.as_deref().unwrap_or(""), args["system"].as_str().unwrap_or(""), cmd, args["title"].as_str().unwrap_or(""))
                            .await;
                    let out = match &r {
                        Ok(s) => format!("started window {} on {}", s.id, if s.node.is_empty() { "this computer" } else { &s.node }),
                        Err(e) => format!("error: {e}"),
                    };
                    brain_step(
                        &mut t,
                        "shell",
                        &format!("{at}▶ {cmd}"),
                        args["purpose"].as_str().unwrap_or(""),
                        Some(if r.is_ok() { 0 } else { 1 }),
                        &out,
                        risky,
                    );
                    out
                }
                "split_job" => {
                    let cmd = args["command"].as_str().unwrap_or("");
                    let parts = args["parts"].as_u64().unwrap_or(0) as u32;
                    let j = orchestrator::JobRequest {
                        name: String::new(),
                        image: args["image"].as_str().unwrap_or("").to_string(),
                        command: vec![],
                        completions: parts.max(1),
                        parallelism: parts.clamp(1, 100),
                        cpu_millis: 500,
                        mem_mb: 256,
                        min_node_ram_gb: 0,
                        prefer_role: None,
                        shell: cmd.to_string(),
                        items: args["items"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
                        range_from: args["range_from"].as_i64().unwrap_or(0),
                        range_to: args["range_to"].as_i64().unwrap_or(0),
                        auto: parts == 0,
                        vpn: String::new(),
                        pentest: None,
                    };
                    let r = start_split(st, j).await;
                    let out = match &r {
                        Ok(j) => format!("started split job {}: {} parts, {} at a time; follow it with job_result", j.name, j.completions, j.parallelism),
                        Err(AppError(_, e)) => format!("error: {e}"),
                    };
                    brain_step(&mut t, "shell", &format!("🧩 {cmd}"), args["purpose"].as_str().unwrap_or(""), Some(if r.is_ok() { 0 } else { 1 }), &out, risky);
                    out
                }
                "pool_run" => {
                    let code = args["code"].as_str().unwrap_or("");
                    let r = pool::create(
                        pool::NewJob {
                            name: args["purpose"].as_str().unwrap_or("").chars().take(60).collect(),
                            lang: args["lang"].as_str().unwrap_or("python").to_string(),
                            code: code.to_string(),
                            range: args["range"].as_str().unwrap_or("").to_string(),
                            items: args["items"].as_array().cloned().unwrap_or_default(),
                            reduce: args["reduce"].as_str().unwrap_or("").to_string(),
                            ..Default::default()
                        },
                        "brain",
                    );
                    let out = match &r {
                        Ok(id) => format!("started pool job {id}; follow it with pool_result"),
                        Err(e) => format!("error: {e}"),
                    };
                    brain_step(
                        &mut t,
                        "shell",
                        &format!("⚡ pool: {}", brain::tail(code, 200)),
                        args["purpose"].as_str().unwrap_or(""),
                        Some(if r.is_ok() { 0 } else { 1 }),
                        &out,
                        risky,
                    );
                    out
                }
                "pool_result" => match pool::status(args["id"].as_str().unwrap_or("")) {
                    Some(s) => {
                        let v = serde_json::json!({ "computed": s["computed"], "items": s["items"], "finished": s["finished"], "stopped": s["stopped"], "result": s["result"], "partial": s["partial"], "missing": s["missing"], "errors": s["errors"] });
                        brain::tail(&v.to_string(), 8000)
                    }
                    None => "no such pool job".into(),
                },
                "engine_job" => {
                    let model = args["model"].as_str().map(String::from).unwrap_or_else(|| reduce::default_model(st));
                    let recipe = args["recipe"].as_str().filter(|r| !r.is_empty()).unwrap_or("split-summarize");
                    let r = if modules::on(st, "engines") {
                        reduce::start(st, recipe, &model, vec![("text".into(), args["text"].as_str().unwrap_or("").to_string())], "brain")
                    } else {
                        Err(modules::off_text("engines", false))
                    };
                    let out = match &r {
                        Ok(j) => format!("started engines job {}; follow it with engine_job_result", j.job_id),
                        Err(e) => format!("error: {e}"),
                    };
                    brain_step(&mut t, "shell", "🧠 engines job", args["purpose"].as_str().unwrap_or(""), Some(if r.is_ok() { 0 } else { 1 }), &out, risky);
                    out
                }
                "engine_job_result" => match reduce::by_id(args["id"].as_str().unwrap_or("")) {
                    Some(j) => brain::tail(&serde_json::json!({ "state": j.state, "result": j.result, "notes": j.notes }).to_string(), 8000),
                    None => "no such engines job".into(),
                },
                "plan_task" => {
                    let task: planner::Task = serde_json::from_value(args.clone()).unwrap_or_default();
                    let p = planner::plan(st, task, "brain");
                    planner::text(&p, false)
                }
                "found_devices" => {
                    let list = st.found.lock().unwrap().clone();
                    if list.is_empty() {
                        "no new devices on the farm network".to_string()
                    } else {
                        serde_json::to_string(&list).unwrap_or_default()
                    }
                }
                "adopt_device" => {
                    let addr = args["address"].as_str().unwrap_or("");
                    let r = adopt_found(st, addr, args["name"].as_str().map(String::from), args["kind"].as_str().map(String::from), false).await;
                    let out = match &r {
                        Ok((d, next)) => format!("connected {} ({}) as {}. {next}", d.name, d.address, d.kind),
                        Err(AppError(_, e)) => format!("error: {e}"),
                    };
                    brain_step(
                        &mut t,
                        "shell",
                        &format!("🔌 {addr}"),
                        "connect a device found on the farm network",
                        Some(if r.is_ok() { 0 } else { 1 }),
                        &out,
                        risky,
                    );
                    out
                }
                "job_result" => {
                    let name = args["name"].as_str().unwrap_or("");
                    let status = st.kube.job_statuses().await.unwrap_or_default().into_iter().find(|j| j.name == name);
                    match status {
                        None => format!("no computation named {name}"),
                        Some(s) => {
                            let tail = args["tail"].as_u64().unwrap_or(200).clamp(10, 5000) as u32;
                            let out = st.kube.job_result(name, tail).await.unwrap_or_else(|e| format!("{e:#}"));
                            format!(
                                "{name}: {}/{} parts done, {} running, {} failed\n{}",
                                s.succeeded,
                                s.completions,
                                s.active,
                                s.failed,
                                brain::tail(&out, 12_000)
                            )
                        }
                    }
                }
                "program_list" => {
                    let list = sessions::list(st).await;
                    let out = if list.is_empty() {
                        "no program windows".to_string()
                    } else {
                        list.iter()
                            .map(|x| {
                                format!(
                                    "{} on {}: {}{}",
                                    x.id,
                                    if x.node.is_empty() { "-" } else { &x.node },
                                    x.command,
                                    if x.finished { " (finished)" } else { "" }
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    brain_step(&mut t, "note", "program windows", "", None, &brain::tail(&out, 2000), false);
                    out
                }
                "program_output" => {
                    let id = args["id"].as_str().unwrap_or("");
                    let out = sessions::read(st, node.as_deref().unwrap_or("-"), id, args["lines"].as_u64().unwrap_or(200) as u32)
                        .await
                        .unwrap_or_else(|e| format!("error: {e}"));
                    brain_step(&mut t, "read", &format!("{at}window {id}"), "", None, &brain::tail(&out, 2000), false);
                    brain::tail(&out, 8000)
                }
                "program_input" => {
                    let id = args["id"].as_str().unwrap_or("");
                    let text = args["text"].as_str().unwrap_or("");
                    let key = args["key"].as_str().unwrap_or("");
                    let r = sessions::send(st, node.as_deref().unwrap_or("-"), id, text, key, args["enter"].as_bool().unwrap_or(true)).await;
                    let out = r.map(|_| "sent".to_string()).unwrap_or_else(|e| format!("error: {e}"));
                    brain_step(&mut t, "shell", &format!("{at}⌨ {id}: {text}{key}"), "", None, &out, risky);
                    out
                }
                "program_stop" => {
                    let id = args["id"].as_str().unwrap_or("");
                    let out =
                        sessions::stop(st, node.as_deref().unwrap_or("-"), id).await.map(|_| "closed".to_string()).unwrap_or_else(|e| format!("error: {e}"));
                    brain_step(&mut t, "note", &format!("{at}close window {id}"), "", None, &out, false);
                    out
                }
                "remember" | "forget" => {
                    let mut set = st.settings.read().unwrap().clone();
                    let mut b = set.brain.clone().unwrap_or_default();
                    let reply = if name == "remember" {
                        let f = args["fact"].as_str().unwrap_or("");
                        if brain::remember(&mut b.memory, f) {
                            "remembered".to_string()
                        } else {
                            "already known or empty".to_string()
                        }
                    } else {
                        format!("forgot {}", brain::forget(&mut b.memory, args["text"].as_str().unwrap_or("")))
                    };
                    set.brain = Some(b);
                    st.save_settings(set)?;
                    brain_step(&mut t, "memory", &format!("{name}: {}", args["fact"].as_str().or(args["text"].as_str()).unwrap_or("")), "", None, "", false);
                    reply
                }
                "browser" => {
                    let session: String = args["session"]
                        .as_str()
                        .unwrap_or("default")
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                        .take(40)
                        .collect();
                    let input = serde_json::json!({"steps": args["steps"], "session": if session.is_empty() { "default".into() } else { session }}).to_string();
                    let cmd = st.cfg.brain.browser.iter().map(|a| brain::sh_quote(a)).collect::<Vec<_>>().join(" ");
                    let (code, out) = brain_exec(st, node.as_deref(), &cmd, Some(&input)).await;
                    let first = args["steps"].as_array().and_then(|s| s.first()).map(|s| s.to_string()).unwrap_or_default();
                    brain_step(
                        &mut t,
                        "browser",
                        &format!("{at}{first}"),
                        &format!("{} steps", args["steps"].as_array().map_or(0, |s| s.len())),
                        Some(code),
                        &brain::tail(&out, 3000),
                        risky,
                    );
                    format!("exit {code}\n{}", brain::tail(&out, 8000))
                }
                "mcp_list" | "mcp_call" => {
                    let server = args["server"].as_str().unwrap_or("");
                    match mcps.iter().find(|m| m.name == server) {
                        None => format!("no tool server named {server}"),
                        Some(m) if name == "mcp_list" => {
                            let filter = args["filter"].as_str().unwrap_or("");
                            let out = mcp::list(m, filter).await.unwrap_or_else(|e| format!("error: {e:#}"));
                            brain_step(&mut t, "mcp", &format!("{server}: tool list {filter}"), "", None, &brain::tail(&out, 3000), false);
                            out
                        }
                        Some(m) => {
                            let tool = args["tool"].as_str().unwrap_or("");
                            let targs = args.get("arguments").cloned().unwrap_or(serde_json::json!({}));
                            let (code, out) = match mcp::call(m, tool, &targs, st.cfg.brain.command_timeout_secs).await {
                                Ok((err, out)) => (if err { 1 } else { 0 }, out),
                                Err(e) => (-1, format!("error: {e:#}")),
                            };
                            brain_step(&mut t, "mcp", &format!("{server}.{tool} {targs}"), "", Some(code), &out, risky);
                            format!("exit {code}\n{}", brain::tail(&out, 8000))
                        }
                    }
                }
                "farm_task" => {
                    let farm = args["farm"].as_str().unwrap_or("");
                    let task = args["task"].as_str().unwrap_or("");
                    let send: Vec<String> = args["send"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
                    let linked = st.settings.read().unwrap().links.iter().find(|l| l.name == farm).map(farms::as_brain_farm);
                    let (code, out) = match s.farms.iter().find(|f| f.name == farm).cloned().or(linked).as_ref() {
                        None => (-1, format!("no farm named {farm}")),
                        Some(f) => match farm_delegate(st, f, task, &send, &t.lang, st.cfg.brain.command_timeout_secs).await {
                            Ok(r) => (0, r),
                            Err(e) => (-1, format!("farm {farm} failed: {e:#}")),
                        },
                    };
                    brain_step(&mut t, "farm", &format!("{farm}: {task}"), "", Some(code), &out, risky);
                    brain::tail(&out, 6000)
                }
                "finish" => {
                    t.summary = args["summary"].as_str().unwrap_or("").to_string();
                    // Every call of the turn needs an answer before the next request.
                    for rest in std::mem::take(&mut t.queue) {
                        t.messages.push(serde_json::json!({"role": "tool", "tool_call_id": rest["id"], "content": "skipped: finish was called"}));
                    }
                    "ok".into()
                }
                other => format!("unknown tool {other}"),
            };
            t.messages.push(serde_json::json!({"role": "tool", "tool_call_id": call_id, "content": reply}));
            if name == "finish" {
                // 2. The planner says it is done: let the verifier judge.
                t.status = brain::Status::Verifying;
                if !brain_store(st, &mut t)? {
                    return Ok(());
                }
                brain_verify(st, &s, &mut t).await?;
                if !brain_store(st, &mut t)? {
                    return Ok(());
                }
                continue;
            }
            if !brain_store(st, &mut t)? {
                return Ok(());
            }
            continue;
        }
        // 3. Ask the planner what to do next.
        if t.turns >= s.max_steps {
            t.status = brain::Status::Failed;
            t.verdict = format!("step limit reached ({})", s.max_steps);
            brain_store(st, &mut t)?;
            return Ok(());
        }
        let models = brain::planner_models(&s, t.planner == "local");
        let (msg, tin, tout, who) = brain::chat_any(&st.web, &models, &t.messages, Some(&tools)).await?;
        tracing::debug!(task = %t.id, %who, "planner answered");
        let mut t2 = brain_load(st, id)?;
        if t2.status != brain::Status::Running {
            return Ok(()); // cancelled while the model was thinking
        }
        t2.turns += 1;
        t2.tokens_in += tin;
        t2.tokens_out += tout;
        let calls: Vec<serde_json::Value> = msg["tool_calls"].as_array().cloned().unwrap_or_default();
        let text = msg["content"].as_str().unwrap_or("").to_string();
        t2.messages.push(msg);
        if calls.is_empty() {
            t2.nudges += 1;
            if !text.trim().is_empty() || t2.nudges > 2 {
                // It keeps talking instead of acting: take the text as its summary.
                t2.summary = text;
                t2.status = brain::Status::Verifying;
                brain_store(st, &mut t2)?;
                brain_verify(st, &s, &mut t2).await?;
            } else {
                if !text.is_empty() {
                    brain_step(&mut t2, "note", &text, "", None, "", false);
                }
                t2.messages.push(serde_json::json!({"role": "user", "content": "Use the tools to act, or call finish with the summary."}));
            }
        } else {
            t2.queue = calls;
        }
        if !brain_store(st, &mut t2)? {
            return Ok(());
        }
    }
}

pub(crate) async fn brain_verify(st: &AppState, s: &brain::BrainSettings, t: &mut brain::Task) -> anyhow::Result<()> {
    let models = brain::verifier_models(s, t.planner == "local");
    // A plain answer with no action since the owner's last message: nothing to verify.
    let acted = t.steps.iter().rev().take_while(|x| x.kind != "user").any(|x| matches!(x.kind.as_str(), "shell" | "write" | "mcp" | "farm"));
    if models.is_empty() || !acted {
        t.status = brain::Status::Done;
        brain_answer(t);
        return Ok(());
    }
    let (msg, tin, tout, who) = brain::chat_any(&st.web, &models, &brain::verify_prompt(t), None).await?;
    let m = brain::Model { url: String::new(), key: String::new(), model: who, workspace: String::new() };

    t.tokens_in += tin;
    t.tokens_out += tout;
    let (pass, reasons, fix) = brain::parse_verdict(msg["content"].as_str().unwrap_or(""));
    brain_step(t, "verdict", if pass { "verification passed" } else { "verification failed" }, &m.model, None, &format!("{reasons}\n{fix}"), false);
    t.verdict = reasons.clone();
    if pass {
        t.status = brain::Status::Done;
        brain_answer(t);
    } else if t.rounds < 2 {
        t.rounds += 1;
        t.status = brain::Status::Running;
        t.messages.push(serde_json::json!({"role": "user", "content": format!(
            "The verifier did not accept the work: {reasons}\nWhat to fix: {fix}\nFix it, check it, then call finish again.")}));
    } else {
        t.status = brain::Status::Failed;
    }
    Ok(())
}
