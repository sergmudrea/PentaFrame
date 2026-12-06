//! Telegram commands: the same settings and actions as the panel, from the chat.
//! The menu (setMyCommands) shows them under the "/" button in Telegram.

use crate::*;

/// (command, Russian, English) — the menu Telegram shows.
pub const MENU: &[(&str, &str, &str)] = &[
    ("menu", "Меню с кнопками", "Menu with buttons"),
    ("status", "Состояние фермы", "Farm status"),
    ("nodes", "Компьютеры фермы", "The farm's computers"),
    ("tasks", "Последние задачи", "Recent tasks"),
    ("apps", "Приложения: что стоит, что можно поставить", "Apps: installed and available"),
    ("ais", "Подключённые ИИ", "Connected AIs"),
    ("mcps", "Инструменты MCP", "MCP tools"),
    ("devices", "Внешние устройства и USB", "External devices and USB"),
    ("access", "Доступ: VPN, почта, чаты", "Access: VPN, email, chats"),
    ("settings", "Настройки ассистента и фермы", "Assistant and farm settings"),
    ("ai", "Подключить ИИ: /ai имя ключ [модель]", "Connect an AI: /ai name key [model]"),
    ("mcp", "Подключить инструмент MCP", "Connect an MCP tool"),
    ("update", "Обновить ферму из последнего релиза", "Update the farm from the latest release"),
    ("new", "Новый разговор", "New conversation"),
    ("stop", "Остановить текущую задачу", "Stop the current task"),
    ("help", "Все команды и примеры", "All commands with examples"),
];

/// The button menu: (command, Russian, English), two per row.
const BUTTONS: &[(&str, &str, &str)] = &[
    ("status", "📊 Состояние", "📊 Status"),
    ("nodes", "🖥 Узлы", "🖥 Nodes"),
    ("tasks", "📝 Задачи", "📝 Tasks"),
    ("apps", "📦 Приложения", "📦 Apps"),
    ("ais", "🤖 ИИ", "🤖 AI"),
    ("mcps", "🧰 MCP", "🧰 MCP"),
    ("devices", "🔌 Устройства", "🔌 Devices"),
    ("access", "🌐 Доступ", "🌐 Access"),
    ("settings", "⚙️ Настройки", "⚙️ Settings"),
    ("help", "❔ Помощь", "❔ Help"),
];

pub fn menu_keyboard(ru: bool) -> serde_json::Value {
    let row: Vec<serde_json::Value> =
        BUTTONS.iter().map(|(c, r, e)| serde_json::json!({"text": if ru { r } else { e }, "callback_data": format!("m:{c}")})).collect();
    serde_json::json!({ "inline_keyboard": row.chunks(2).map(|c| c.to_vec()).collect::<Vec<_>>() })
}

/// Ready AI services: name, OpenAI-compatible address. "deepseek" is the main key.
const PRESETS: &[(&str, &str)] = &[
    ("deepseek", "https://api.deepseek.com"),
    ("openai", "https://api.openai.com/v1"),
    ("openrouter", "https://openrouter.ai/api/v1"),
    ("anthropic", "https://api.anthropic.com/v1"),
    ("gemini", "https://generativelanguage.googleapis.com/v1beta/openai"),
    ("groq", "https://api.groq.com/openai/v1"),
    ("mistral", "https://api.mistral.ai/v1"),
    ("xai", "https://api.x.ai/v1"),
    ("together", "https://api.together.xyz/v1"),
    ("perplexity", "https://api.perplexity.ai"),
    ("qwen", "https://dashscope-intl.aliyuncs.com/compatible-mode/v1"),
    ("kimi", "https://api.moonshot.ai/v1"),
];

pub fn help(ru: bool) -> String {
    let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
    if ru {
        format!(
            "Пиши задачу обычным текстом — ассистент сделает её на ферме.\n\n\
             Разговор: /new — новый, /stop — остановить.\n\
             Ферма: /status, /nodes, /tasks, /apps, /install имя, /remove имя, /devices, /access, /settings, /update.\n\
             🔐 Опасное (разрешить шаг, /remove) — только с двухфакторным входом: каждый раз спрошу код из приложения.\n\n\
             🤖 ИИ (ключ сообщением, я его сразу сотру из чата):\n\
             /key sk-… — основной ключ DeepSeek\n\
             /ai имя ключ [модель] — готовые: {}\n\
             /ai имя https://адрес/v1 ключ модель — любой OpenAI-совместимый\n\
             пример: /ai openrouter sk-or-… qwen/qwen3-coder\n\
             /ais — список, /delai имя — убрать\n\n\
             🧰 Инструменты MCP:\n\
             /mcp имя https://адрес [bearer=токен] [Заголовок=значение] [noask]\n\
             /mcp имя команда аргументы [КЛЮЧ=значение] [noask]\n\
             примеры:\n/mcp github https://api.githubcopilot.com/mcp/ bearer=ghp_…\n\
             /mcp elevenlabs uvx elevenlabs-mcp ELEVENLABS_API_KEY=sk_…\n\
             noask — шаги инструмента без подтверждения (по умолчанию спрашиваю).\n\
             /mcps — список, /delmcp имя — убрать",
            names.join(", ")
        )
    } else {
        format!(
            "Write a task in plain text and the assistant does it on the farm.\n\n\
             Conversation: /new, /stop.\nFarm: /status, /nodes, /tasks, /apps, /install name, /remove name, /devices, /access, /settings, /update.\n\
             🔐 Dangerous things (allowing a step, /remove) need two-factor sign-in: I ask for a code from the app every time.\n\n\
             🤖 AI (send the key; I delete that message from the chat at once):\n\
             /key sk-… — the main DeepSeek key\n\
             /ai name key [model] — ready: {}\n\
             /ai name https://address/v1 key model — any OpenAI-compatible API\n\
             example: /ai openrouter sk-or-… qwen/qwen3-coder\n\
             /ais — list, /delai name — remove\n\n\
             🧰 MCP tools:\n\
             /mcp name https://address [bearer=token] [Header=value] [noask]\n\
             /mcp name command args [KEY=value] [noask]\n\
             examples:\n/mcp github https://api.githubcopilot.com/mcp/ bearer=ghp_…\n\
             /mcp elevenlabs uvx elevenlabs-mcp ELEVENLABS_API_KEY=sk_…\n\
             noask — the tool's steps run without asking (by default I ask).\n\
             /mcps — list, /delmcp name — remove",
            names.join(", ")
        )
    }
}

/// Shows the command menu in Telegram (Russian and default English).
pub async fn set_menu(st: &AppState, t: &settings::Telegram) {
    for (lang, ru) in [(None, false), (Some("ru"), true)] {
        let cmds: Vec<_> = MENU.iter().map(|(c, r, e)| serde_json::json!({"command": c, "description": if ru { r } else { e }})).collect();
        let mut body = serde_json::json!({ "commands": cmds });
        if let Some(l) = lang {
            body["language_code"] = serde_json::json!(l);
        }
        if let Err(e) = telegram::call(st, t, "setMyCommands", body).await {
            tracing::warn!("telegram menu: {e:#}");
        }
    }
}

fn mask(k: &str) -> String {
    if k.is_empty() {
        "—".into()
    } else if k.chars().count() <= 8 {
        "••••".into()
    } else {
        format!("{}…{}", k.chars().take(4).collect::<String>(), k.chars().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<String>())
    }
}

fn edit_brain(st: &AppState, f: impl FnOnce(&mut brain::BrainSettings) -> Result<String, String>) -> Result<String, String> {
    let mut s = st.settings.read().unwrap().clone();
    let mut b = s.brain.clone().unwrap_or_default();
    let msg = f(&mut b)?;
    s.brain = Some(b);
    st.save_settings(s).map_err(|e| format!("{e:#}"))?;
    Ok(msg)
}

fn ident_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 40 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A reply to a command, and whether the user's message held a secret (then it is deleted).
pub struct Reply {
    pub text: String,
    pub secret: bool,
    /// Inline buttons under the reply.
    pub keyboard: Option<serde_json::Value>,
    /// A dangerous action: done only after a 2FA code from the authenticator app.
    pub danger: Option<Danger>,
}

/// Actions that need a fresh 2FA code when they come from Telegram.
#[derive(Clone, Debug)]
pub enum Danger {
    /// Allow a risky step of an AI task.
    Approve(String),
    /// Remove an installed app (its data stays on disk).
    RemoveApp(String),
}

impl Danger {
    pub fn describe(&self, ru: bool) -> String {
        match (self, ru) {
            (Danger::Approve(_), true) => "разрешить опасный шаг".into(),
            (Danger::Approve(_), false) => "allow the risky step".into(),
            (Danger::RemoveApp(a), true) => format!("удалить приложение {a}"),
            (Danger::RemoveApp(a), false) => format!("remove the app {a}"),
        }
    }
}

/// Handles "/command ..."; None: not one of these commands.
pub async fn handle(st: &Shared, text: &str, ru: bool) -> Option<Reply> {
    let mut words = text.split_whitespace();
    let cmd = words.next()?.trim_start_matches('/').split('@').next().unwrap_or("").to_lowercase();
    let args: Vec<&str> = words.collect();
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let plain = |text: String| Some(Reply { text, secret: false, keyboard: None, danger: None });
    match cmd.as_str() {
        "help" | "commands" => plain(help(ru)),
        "menu" | "start" => {
            Some(Reply { text: say("Что показать?", "What to show?"), secret: false, keyboard: Some(menu_keyboard(ru)), danger: None })
        }
        "nodes" => plain(nodes(st, ru)),
        "devices" => plain(devices(st, ru)),
        "access" => plain(access(st, ru)),
        "settings" => plain(settings_text(st, ru)),
        "key" => {
            let Some(k) = args.first() else { return plain(say("Пример: /key sk-…", "Example: /key sk-…")) };
            let k = k.to_string();
            let r = edit_brain(st, |b| {
                b.api_key = k;
                Ok(say("✅ Ключ DeepSeek сохранён. Можно писать задачу.", "✅ DeepSeek key saved. You can write a task."))
            });
            Some(Reply { text: r.unwrap_or_else(|e| format!("⚠️ {e}")), secret: true, keyboard: None, danger: None })
        }
        "ai" => Some(Reply { text: add_ai(st, &args, ru).unwrap_or_else(|e| format!("⚠️ {e}")), secret: true, keyboard: None, danger: None }),
        "ais" => {
            let b = brain_settings(st);
            let mut out = vec![format!("main (DeepSeek): {} · {}", mask(&b.api_key), b.planner_model)];
            for p in &b.providers {
                out.push(format!("{}: {} · {}", p.name, p.base_url, mask(&p.api_key)));
            }
            if b.local_only {
                out.push(say("только внутренний ИИ фермы", "local AI only"));
            }
            if !b.planner_chain.is_empty() {
                out.push(format!("{}: {}", say("исполнители", "workers"), b.planner_chain.join(" → ")));
            }
            if !b.verifier_chain.is_empty() {
                out.push(format!("{}: {}", say("проверяющие", "verifiers"), b.verifier_chain.join(" → ")));
            }
            plain(out.join("\n"))
        }
        "delai" => {
            let Some(n) = args.first().map(|s| s.to_string()) else { return plain(say("Пример: /delai openrouter", "Example: /delai openrouter")) };
            let r = edit_brain(st, |b| {
                if n == "deepseek" || n == "main" {
                    b.api_key.clear();
                } else if !b.providers.iter().any(|p| p.name == n) {
                    return Err(say("Нет такого ИИ. Список: /ais", "No such AI. List: /ais"));
                }
                b.providers.retain(|p| p.name != n);
                let pre = format!("{n}/");
                b.planner_chain.retain(|c| !c.starts_with(&pre));
                b.verifier_chain.retain(|c| !c.starts_with(&pre));
                Ok(say("🗑 Убрано.", "🗑 Removed."))
            });
            plain(r.unwrap_or_else(|e| format!("⚠️ {e}")))
        }
        "mcp" => {
            let line = args.join(" ");
            let secret = args.iter().any(|a| a.contains('='));
            let r = match mcp::parse_line(&line) {
                Ok(m) if m.valid() => {
                    let name = m.name.clone();
                    edit_brain(st, |b| {
                        if b.mcp.len() >= 30 && !b.mcp.iter().any(|x| x.name == m.name) {
                            return Err(say("Слишком много инструментов (30).", "Too many tools (30)."));
                        }
                        b.mcp.retain(|x| x.name != m.name);
                        b.mcp.push(m);
                        Ok(if ru {
                            format!("✅ Инструмент «{name}» подключён. Ассистент увидит его в следующей задаче.")
                        } else {
                            format!("✅ Tool \"{name}\" connected. The assistant sees it from the next task.")
                        })
                    })
                }
                Ok(_) => Err(say(
                    "Проверь имя (латиница, цифры, - _) и адрес https://… или команду.",
                    "Check the name (letters, digits, - _) and the https://… address or the command.",
                )),
                Err(e) => Err(format!(
                    "{e}\n\n{}",
                    say(
                        "Формат: /mcp имя https://адрес [bearer=токен] [noask] или /mcp имя команда [КЛЮЧ=значение]",
                        "Format: /mcp name https://address [bearer=token] [noask] or /mcp name command [KEY=value]"
                    )
                )),
            };
            Some(Reply { text: r.unwrap_or_else(|e| format!("⚠️ {e}")), secret, keyboard: None, danger: None })
        }
        "mcps" => {
            let mut out: Vec<String> = all_mcp(st)
                .iter()
                .map(|m| {
                    let what = if m.url.is_empty() { m.command.join(" ") } else { m.url.clone() };
                    format!("{}: {}{}", m.name, what, if m.approve { "" } else { " (noask)" })
                })
                .collect();
            if out.is_empty() {
                out.push(say("Инструментов нет. Подключить: /mcp (примеры в /help)", "No tools. Connect one: /mcp (examples in /help)"));
            }
            plain(out.join("\n"))
        }
        "delmcp" => {
            let Some(n) = args.first().map(|s| s.to_string()) else { return plain(say("Пример: /delmcp github", "Example: /delmcp github")) };
            let r = edit_brain(st, |b| {
                let before = b.mcp.len();
                b.mcp.retain(|x| x.name != n);
                if b.mcp.len() == before {
                    Err(say("Нет такого (из registry.toml убираются только в файле).", "No such tool (those from registry.toml are removed in the file)."))
                } else {
                    Ok(say("🗑 Убрано.", "🗑 Removed."))
                }
            });
            plain(r.unwrap_or_else(|e| format!("⚠️ {e}")))
        }
        "status" => plain(status(st, ru)),
        "tasks" => {
            let list = st.db.lock().unwrap().brain_list(8).unwrap_or_default();
            if list.is_empty() {
                return plain(say("Задач пока нет.", "No tasks yet."));
            }
            plain(
                list.iter()
                    .map(|t| {
                        let icon = match t.status {
                            brain::Status::Done => "✅",
                            brain::Status::Failed => "❌",
                            brain::Status::Cancelled => "⏹",
                            brain::Status::WaitingApproval => "❓",
                            _ => "⏳",
                        };
                        format!("{icon} {}", t.goal.chars().take(70).collect::<String>().replace('\n', " "))
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        "apps" => {
            if st.cfg.standalone {
                return plain(say("Это компьютер без фермы: приложений нет.", "This computer has no farm: no apps."));
            }
            let apps = st.all_apps();
            let status = st.kube.app_statuses(&apps).await.unwrap_or_default();
            let mut out = vec![];
            for a in &apps {
                let s = status.iter().find(|x| x.app.name == a.name);
                let mark = match s {
                    Some(x) if x.ready => "🟢",
                    Some(x) if x.installed => "🟡",
                    _ => "⚪",
                };
                let title = if ru { a.title_ru.clone().unwrap_or_else(|| a.title.clone()) } else { a.title.clone() };
                out.push(format!("{mark} {} — {title}", a.name));
            }
            out.push(say(
                "\n🟢 работает · 🟡 запускается · ⚪ не установлено\nУстановить: кнопкой или /install имя",
                "\n🟢 running · 🟡 starting · ⚪ not installed\nInstall: a button or /install name",
            ));
            let free: Vec<serde_json::Value> = apps
                .iter()
                .filter(|a| !status.iter().any(|x| x.app.name == a.name && x.installed))
                .take(16)
                .map(|a| serde_json::json!({"text": format!("➕ {}", a.name), "callback_data": format!("i:{}", a.name)}))
                .collect();
            let kb = (!free.is_empty()).then(|| serde_json::json!({ "inline_keyboard": free.chunks(2).map(|c| c.to_vec()).collect::<Vec<_>>() }));
            Some(Reply { text: out.join("\n"), secret: false, keyboard: kb, danger: None })
        }
        "install" => {
            let Some(n) = args.first() else { return plain(say("Пример: /install cctv", "Example: /install cctv")) };
            plain(match install_app_named(st, n).await {
                Ok(()) => say("📦 Ставлю — ферма сама выберет узел. Проверить: /apps", "📦 Installing; the farm picks the node. Check: /apps"),
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            })
        }
        "update" => {
            if args.first() == Some(&"log") {
                let u = update_state(st);
                return plain(format!("{}\n{}", u["last"].as_str().unwrap_or("—"), u["log"].as_str().unwrap_or("")));
            }
            plain(match request_update(st) {
                Ok(()) => say(
                    "🔄 Обновляюсь из последнего релиза: программы фермы перезапустятся сами, данные и настройки остаются. Итог: /update log через пару минут.",
                    "🔄 Updating from the latest release: the farm's programs restart by themselves; data and settings stay. Result: /update log in a couple of minutes.",
                ),
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            })
        }
        "remove" => {
            let Some(n) = args.first() else { return plain(say("Пример: /remove cctv", "Example: /remove cctv")) };
            if st.find_app(n).is_none() {
                return plain(say("Нет такого приложения. Список: /apps", "No such app. List: /apps"));
            }
            Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::RemoveApp(n.to_string())) })
        }
        _ => None,
    }
}

fn add_ai(st: &AppState, args: &[&str], ru: bool) -> Result<String, String> {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let usage = || {
        say(
            "Пример: /ai openrouter sk-or-… qwen/qwen3-coder\nили: /ai имя https://адрес/v1 ключ модель",
            "Example: /ai openrouter sk-or-… qwen/qwen3-coder\nor: /ai name https://address/v1 key model",
        )
    };
    let name = args.first().ok_or_else(usage)?.to_lowercase();
    if !ident_ok(&name) || name == "main" || name == "local" {
        return Err(say("Имя: латиница, цифры, - _ (не main и не local).", "Name: letters, digits, - _ (not main or local)."));
    }
    let (url, key, model) = match args.get(1) {
        Some(u) if u.starts_with("http://") || u.starts_with("https://") => (u.to_string(), args.get(2).copied().ok_or_else(usage)?, args.get(3).copied()),
        Some(k) => {
            let url = PRESETS.iter().find(|p| p.0 == name).map(|p| p.1.to_string()).ok_or_else(|| {
                say(
                    "Такого готового нет: добавь адрес API, например /ai имя https://адрес/v1 ключ модель",
                    "Not a ready one: give its API address, e.g. /ai name https://address/v1 key model",
                )
            })?;
            (url, *k, args.get(2).copied())
        }
        None => return Err(usage()),
    };
    if name == "deepseek" {
        return edit_brain(st, |b| {
            b.api_key = key.to_string();
            if let Some(m) = model {
                b.planner_model = m.to_string();
            }
            Ok(say("✅ Ключ DeepSeek сохранён.", "✅ DeepSeek key saved."))
        });
    }
    edit_brain(st, |b| {
        b.providers.retain(|p| p.name != name);
        b.providers.push(brain::Provider { name: name.clone(), base_url: url, api_key: key.to_string() });
        let mut note = String::new();
        if let Some(m) = model {
            let spec = format!("{name}/{m}");
            // Without the main key this AI does the work; with it, it is the backup.
            if b.api_key.is_empty() {
                b.planner_chain.retain(|c| c != &spec);
                b.planner_chain.insert(0, spec.clone());
                if b.verifier_chain.is_empty() {
                    b.verifier_chain.push(spec.clone());
                }
                note = say(" Он теперь основной исполнитель.", " It is now the main worker.");
            } else if !b.planner_chain.contains(&spec) {
                if b.planner_chain.is_empty() {
                    b.planner_chain.push(format!("main/{}", b.planner_model));
                }
                b.planner_chain.push(spec);
                note = say(" Он подхватит работу, если DeepSeek не ответит.", " It takes over when DeepSeek does not answer.");
            }
        } else if b.api_key.is_empty() {
            note = say(" Укажи модель, чтобы он начал работать: /ai имя ключ модель.", " Give a model so it starts working: /ai name key model.");
        }
        Ok(if ru { format!("✅ ИИ «{name}» подключён.{note}") } else { format!("✅ AI \"{name}\" connected.{note}") })
    })
}

fn status(st: &AppState, ru: bool) -> String {
    let b = brain_settings(st);
    let ai = if !b.api_key.is_empty() || !b.planner_chain.is_empty() || b.local_only {
        if ru {
            "🤖 ИИ подключён"
        } else {
            "🤖 AI connected"
        }
    } else if ru {
        "🤖 ИИ не подключён: /key или /ai"
    } else {
        "🤖 No AI yet: /key or /ai"
    };
    if st.cfg.standalone {
        return ai.to_string();
    }
    let nodes = st.db.lock().unwrap().list().unwrap_or_default();
    let count = |s: NodeStatus| nodes.iter().filter(|n| n.status == s).count();
    let active: Vec<_> = nodes.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none()).collect();
    let threads: u64 = active.iter().map(|n| n.passport.cpu_threads as u64).sum();
    let ram: u64 = active.iter().map(|n| n.passport.ram_gb()).sum();
    if ru {
        format!(
            "🖥 Узлов в работе: {} из {}\n⏳ Ждут одобрения: {}\n🔴 Без связи: {}\n⚙️ Потоков: {threads}, памяти: {ram} ГБ\n{ai}",
            active.len(),
            nodes.iter().filter(|n| n.status != NodeStatus::Retired).count(),
            count(NodeStatus::Pending),
            count(NodeStatus::Offline)
        )
    } else {
        format!(
            "🖥 Nodes up: {} of {}\n⏳ Waiting for approval: {}\n🔴 Offline: {}\n⚙️ Threads: {threads}, memory: {ram} GB\n{ai}",
            active.len(),
            nodes.iter().filter(|n| n.status != NodeStatus::Retired).count(),
            count(NodeStatus::Pending),
            count(NodeStatus::Offline)
        )
    }
}

fn ago(t: Option<u64>, ru: bool) -> String {
    let Some(t) = t else { return "—".into() };
    let d = now().saturating_sub(t);
    match (d, ru) {
        (0..=59, true) => format!("{d} с назад"),
        (0..=59, false) => format!("{d} s ago"),
        (60..=3599, true) => format!("{} мин назад", d / 60),
        (60..=3599, false) => format!("{} min ago", d / 60),
        (_, true) => format!("{} ч назад", d / 3600),
        (_, false) => format!("{} h ago", d / 3600),
    }
}

fn nodes(st: &AppState, ru: bool) -> String {
    if st.cfg.standalone {
        return if ru { "Это компьютер без фермы.".into() } else { "This computer has no farm.".into() };
    }
    let list = st.db.lock().unwrap().list().unwrap_or_default();
    let mut out = vec![];
    for n in list.iter().filter(|n| n.status != NodeStatus::Retired) {
        let (icon, word) = match (n.status, n.asleep) {
            (_, true) => ("💤", if ru { "спит" } else { "asleep" }),
            (NodeStatus::Active, _) => ("🟢", if ru { "работает" } else { "up" }),
            (NodeStatus::Pending, _) => ("⏳", if ru { "ждёт одобрения" } else { "waiting for approval" }),
            (NodeStatus::Approved, _) => ("🟡", if ru { "подключается" } else { "joining" }),
            (NodeStatus::Offline, _) => ("🔴", if ru { "без связи" } else { "offline" }),
            (NodeStatus::Retired, _) => ("⚫", ""),
        };
        let crown = if n.control_actual {
            if ru {
                " · главный"
            } else {
                " · control"
            }
        } else {
            ""
        };
        let p = &n.passport;
        let load = n.load1.map(|l| format!(" · load {l:.1}")).unwrap_or_default();
        let temp = n.temp_c.map(|c| format!(" · {c:.0}°C")).unwrap_or_default();
        out.push(format!(
            "{icon} {} — {word}{crown}\n   {} {} · {} {} · {} {}{load}{temp} · {}",
            n.name,
            p.cpu_threads,
            if ru { "потоков" } else { "threads" },
            p.ram_gb(),
            if ru { "ГБ" } else { "GB" },
            p.disk_total_gb(),
            if ru { "ГБ диска" } else { "GB disk" },
            ago(n.last_seen, ru)
        ));
        if !p.rustdesk_id.is_empty() {
            out.push(format!("   RustDesk ID: {}", p.rustdesk_id));
        }
    }
    if out.is_empty() {
        out.push(if ru { "Узлов пока нет.".into() } else { "No nodes yet.".into() });
    }
    out.join("\n")
}

fn devices(st: &AppState, ru: bool) -> String {
    let s = st.settings.read().unwrap().clone();
    let mut out = vec![if ru { "🔌 Внешние устройства:".to_string() } else { "🔌 External devices:".to_string() }];
    if s.devices.is_empty() {
        out.push(if ru {
            "  нет (добавляются в панели: Устройства)".into()
        } else {
            "  none (add them in the panel: Devices)".into()
        });
    }
    for d in &s.devices {
        let ports = d.ports.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ");
        let data = if s.storage_device.as_deref() == Some(d.name.as_str()) {
            if ru {
                " · хранит данные приложений"
            } else {
                " · holds app data"
            }
        } else {
            ""
        };
        out.push(format!("  {} ({}) {} : {ports}{data}", d.name, d.kind, d.address));
    }
    let list = st.db.lock().unwrap().list().unwrap_or_default();
    let usb: Vec<String> = list
        .iter()
        .filter(|n| n.status == NodeStatus::Active)
        .flat_map(|n| n.passport.usb.iter().map(move |u| format!("  {} — {} ({})", u.name, n.name, u.busid)))
        .collect();
    out.push(if ru { "\n🔗 USB на узлах:".into() } else { "\n🔗 USB on nodes:".into() });
    if usb.is_empty() {
        out.push(if ru { "  нет".into() } else { "  none".into() });
    }
    out.extend(usb);
    out.join("\n")
}

fn access(st: &AppState, ru: bool) -> String {
    let s = st.settings.read().unwrap().clone();
    let vpn_on = st.cfg.remote.as_ref().is_some_and(|c| remote::server_public(c).is_some());
    let mut out = vec![];
    out.push(if vpn_on {
        format!("🛡 VPN: {} · {} {}", if ru { "включён" } else { "on" }, s.vpn_peers.len(), if ru { "устройств" } else { "devices" })
    } else if ru {
        "🛡 VPN: выключен".into()
    } else {
        "🛡 VPN: off".into()
    });
    if let Some(e) = s.remote_endpoint.as_ref().filter(|e| vpn_on && !e.is_empty()) {
        out.push(format!("   {}: {e}", if ru { "адрес" } else { "address" }));
    }
    for p in &s.vpn_peers {
        out.push(format!("   • {} {}", p.name, p.ip));
    }
    out.push(match &s.notify {
        Some(n) => format!("✉️ {}: {} ({})", if ru { "Почта" } else { "Email" }, n.email, n.smtp_host),
        None => {
            if ru {
                "✉️ Почта: выключена".into()
            } else {
                "✉️ Email: off".into()
            }
        }
    });
    let keys = s.chat_keys.len();
    out.push(format!("💬 {}: {keys}", if ru { "Ключей чат-приложений" } else { "Chat-app keys" }));
    let chats = s.telegram.as_ref().map(|t| t.chats.len()).unwrap_or(0);
    out.push(format!("✈️ Telegram: {chats} {}", if ru { "чатов" } else { "chats" }));
    out.push(format!(
        "🔐 2FA: {}",
        if st.totp_secret().is_some() {
            if ru {
                "включена"
            } else {
                "on"
            }
        } else if ru {
            "выключена (включается в панели: Настройки)"
        } else {
            "off (turn it on in the panel: Settings)"
        }
    ));
    out.join("\n")
}

fn settings_text(st: &AppState, ru: bool) -> String {
    let b = brain_settings(st);
    let policy = match (b.policy.as_str(), ru) {
        ("ask_all", true) => "спрашивать всё",
        ("ask_all", false) => "ask for everything",
        ("auto_all", true) => "ничего не спрашивать",
        ("auto_all", false) => "never ask",
        (_, true) => "спрашивать только опасные",
        (_, false) => "ask for risky steps only",
    };
    let verifier = match b.verifier.as_str() {
        "local" => if ru { "внутренний ИИ" } else { "local AI" }.to_string(),
        "off" => if ru { "без проверки" } else { "none" }.to_string(),
        _ => b.verifier_model.clone(),
    };
    let mut out = vec![
        format!(
            "🤖 {}: {}",
            if ru { "Исполнитель" } else { "Worker" },
            if b.planner_chain.is_empty() { b.planner_model.clone() } else { b.planner_chain.join(" → ") }
        ),
        format!("🔍 {}: {verifier}", if ru { "Проверяющий" } else { "Verifier" }),
        format!(
            "🏠 {}: {} ({})",
            if ru { "Внутренний ИИ" } else { "Local AI" },
            b.local_model,
            if b.local_only {
                if ru {
                    "только он"
                } else {
                    "only it"
                }
            } else if ru {
                "запасной"
            } else {
                "backup"
            }
        ),
        format!("✋ {}: {policy}", if ru { "Одобрение шагов" } else { "Step approval" }),
        format!("🔢 {}: {}", if ru { "Лимит шагов" } else { "Step limit" }, b.max_steps),
        format!("🧰 MCP: {}", all_mcp(st).len()),
        format!("🕒 {}: {}", if ru { "Задач по расписанию" } else { "Scheduled tasks" }, b.schedules.len()),
        format!("🧠 {}: {}", if ru { "Строк памяти" } else { "Memory lines" }, b.memory.len()),
        format!(
            "🎙 {}: {}",
            if ru { "Голосовые" } else { "Voice" },
            if b.stt_url.is_empty() {
                if ru {
                    "выключены"
                } else {
                    "off"
                }
            } else if ru {
                "включены"
            } else {
                "on"
            }
        ),
    ];
    if !st.cfg.standalone {
        out.push(format!(
            "🔓 {}: {}",
            if ru { "Подключение узлов" } else { "Joining nodes" },
            match (settings::approval_str(st.approval()), ru) {
                ("trusted", true) => "без проверки",
                ("trusted", false) => "trusted",
                (_, true) => "с проверкой кода",
                (_, false) => "with a code check",
            }
        ));
    }
    for x in &b.schedules {
        out.push(format!("   • {} {} | {}", x.days, x.at, x.goal.chars().take(60).collect::<String>()));
    }
    out.push(if ru {
        "\nМенять: в панели (Настройки) или словами ассистенту.".into()
    } else {
        "\nChange them in the panel (Settings) or ask the assistant.".into()
    });
    out.join("\n")
}

/// The first screen: with no AI connected yet, how to connect one; otherwise what to do.
pub fn welcome(st: &AppState, ru: bool) -> String {
    let b = brain_settings(st);
    let ready = !b.api_key.is_empty() || !b.planner_chain.is_empty() || b.local_only;
    match (ready, ru) {
        (true, true) => "👋 Я ассистент фермы PENTAFRAME. Напиши задачу обычным текстом или выбери раздел кнопкой. Все команды: /help".into(),
        (true, false) => "👋 I am the PENTAFRAME farm assistant. Write a task in plain text or pick a section below. All commands: /help".into(),
        (false, true) => "👋 Я ассистент фермы PENTAFRAME. Сначала подключи ИИ — одной командой (ключ я сразу сотру из чата):\n\n\
            /key sk-… — DeepSeek (основной)\n\
            /ai openrouter ключ модель — или другой: openai, anthropic, gemini, groq, mistral, xai, qwen, kimi…\n\n\
            Ферму можно смотреть уже сейчас — кнопки ниже. Все команды: /help"
            .into(),
        (false, false) => "👋 I am the PENTAFRAME farm assistant. First connect an AI with one command (I delete the key from the chat at once):\n\n\
            /key sk-… — DeepSeek (main)\n\
            /ai openrouter key model — or another one: openai, anthropic, gemini, groq, mistral, xai, qwen, kimi…\n\n\
            You can look at the farm right away with the buttons below. All commands: /help"
            .into(),
    }
}
