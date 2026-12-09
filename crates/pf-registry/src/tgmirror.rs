//! Telegram and the console with the panel's switches: modules, AI engines and their jobs,
//! connected farms, invitations. Every switch the panel has is a button here.

use crate::tgcmd::Reply;
use crate::*;
use serde_json::{json, Value};

fn reply(text: String, rows: Vec<Value>) -> Reply {
    Reply { text, secret: false, keyboard: (!rows.is_empty()).then(|| json!({ "inline_keyboard": rows })), danger: None, open: None }
}

fn btn(text: &str, cmd: &str) -> Value {
    // Telegram keeps at most 64 bytes of a button's data.
    json!({"text": text, "callback_data": format!("m:{cmd}").chars().take(64).collect::<String>()})
}

fn onoff(v: bool) -> &'static str {
    if v {
        "✅"
    } else {
        "⛔"
    }
}

// ---------- modules ----------

/// /modules: the list with a button for each module; /module NAME on|off switches it.
pub fn modules(st: &AppState, cmd: &str, args: &[&str], ru: bool) -> Reply {
    let mut text = crate::modules::command(st, cmd, args, ru);
    let s = st.settings.read().unwrap().clone();
    let rows: Vec<Value> = crate::modules::MODULES
        .iter()
        .map(|(k, r, e, ..)| {
            let on = s.modules.get(*k).copied().unwrap_or(true);
            json!([btn(&format!("{} {}", onoff(on), if ru { r } else { e }), &format!("module {k} {}", if on { "off" } else { "on" }))])
        })
        .collect();
    text.push_str(if ru {
        "\n\nКнопка — включить или выключить модуль."
    } else {
        "\n\nA button switches a module on or off."
    });
    reply(text, rows)
}

// ---------- AI engines ----------

const SW: &[(&str, &str, &str)] = &[
    ("gateway", "Адрес /v1 для программ", "The /v1 address for programs"),
    ("allow_downloads", "Скачивание из интернета", "Downloads from the internet"),
    ("external_brain", "Подключённый ИИ собирает задания", "The connected AI joins jobs"),
    ("cloud_fallback", "Внешний ИИ, когда ферма занята (позже)", "An outside AI when busy (later)"),
    ("shard_mode", "Модель на нескольких компьютерах (этап 3)", "One model over computers (stage 3)"),
    ("public_swarm", "Интернет-рои (позже)", "Internet swarms (later)"),
];

fn find_node(st: &AppState, who: &str) -> Option<NodeRow> {
    let w = who.trim_start_matches('@').to_lowercase();
    st.db.lock().unwrap().list().ok()?.into_iter().find(|n| n.node_id == w || n.name.to_lowercase() == w || (w.len() >= 6 && n.node_id.starts_with(&w)))
}

fn engines_view(st: &AppState, ru: bool, head: Option<String>) -> Reply {
    let mut text = engines::summary(st, ru);
    if let Some(h) = head {
        text = format!("{h}\n\n{text}");
    }
    let s = st.settings.read().unwrap().clone();
    let e = &s.engines;
    let mut rows: Vec<Value> = vec![];
    for (k, r, en) in SW {
        let on = match *k {
            "gateway" => e.switches.gateway,
            "allow_downloads" => e.switches.allow_downloads,
            "external_brain" => e.switches.external_brain,
            "cloud_fallback" => e.switches.cloud_fallback,
            "shard_mode" => e.switches.shard_mode,
            _ => e.switches.public_swarm,
        };
        if engines::is_live(k) || on {
            rows.push(json!([btn(&format!("{} {}", onoff(on), if ru { r } else { en }), &format!("engine switch {k} {}", if on { "off" } else { "on" }))]));
        }
    }
    if e.switches.allow_downloads {
        rows.push(json!([
            btn(&format!("⬇️ llama.cpp{}", if e.build.is_some() { " ✅" } else { "" }), "engine get llama.cpp"),
            btn(&format!("⬇️ pf-pipe{}", if e.pipe.is_some() { " ✅" } else { "" }), "engine get pf-pipe")
        ]));
    }
    let nodes = st.db.lock().unwrap().list().unwrap_or_default();
    for n in nodes.iter().filter(|n| n.host.is_none() && n.passport.os == "linux" && n.status == NodeStatus::Active) {
        let c = e.nodes.get(&n.node_id).cloned().unwrap_or_default();
        let mut row = vec![btn(&format!("{} {}", onoff(c.on), n.name), &format!("engine node {} {}", n.node_id, if c.on { "off" } else { "on" }))];
        if c.on {
            row.push(btn(if c.paused { "▶️" } else { "⏸" }, &format!("engine node {} {}", n.node_id, if c.paused { "resume" } else { "pause" })));
        }
        rows.push(Value::Array(row));
    }
    if !e.models.is_empty() {
        rows.push(json!([btn(if ru { "🧩 Группы (одна модель на несколько)" } else { "🧩 Groups (one model, several computers)" }, "engine group")]));
        rows.push(json!([btn(if ru { "🌐 Внешние серверы ИИ" } else { "🌐 Outside AI servers" }, "engine server")]));
        rows.push(json!([
            btn(if ru { "📦 Модели на складе" } else { "📦 Models in the store" }, "engine models"),
            btn(if ru { "🧮 Задания" } else { "🧮 Jobs" }, "engine jobs")
        ]));
    }
    let tail = if ru {
        "\n\nКоманды: /engine switch имя on|off · /engine node @компьютер on [модель] | off | pause | resume | model имя · /engine group … · /engine server … · /engine get llama.cpp|pf-pipe · /engine models · /engine jobs · /engine job ID · /engine run split-summarize текст"
    } else {
        "\n\nCommands: /engine switch name on|off · /engine node @computer on [model] | off | pause | resume | model name · /engine group … · /engine server … · /engine get llama.cpp|pf-pipe · /engine models · /engine jobs · /engine job ID · /engine run split-summarize text"
    };
    text.push_str(tail);
    reply(text, rows)
}

fn job_line(j: &reduce::Job, ru: bool) -> String {
    let done = j.tasks.iter().filter(|t| t.state == "done").count();
    let v = match j.verified {
        Some(true) => "✅",
        Some(false) => "⚠️",
        None => "…",
    };
    format!(
        "{v} {} · {} · {} {done}/{} {}{}",
        j.job_id,
        j.recipe,
        j.state,
        j.tasks.len(),
        if ru { "кусков" } else { "pieces" },
        if j.total_secs > 0.0 { format!(" · {:.1} s", j.total_secs) } else { String::new() }
    )
}

/// /engines and /engine ...
pub fn engines(st: &std::sync::Arc<AppState>, args: &[&str], text: &str, ru: bool, who: &str) -> Reply {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    match args.first().map(|a| a.to_lowercase()).as_deref() {
        None => engines_view(st, ru, None),
        Some("switch") => {
            let (Some(name), Some(v)) = (args.get(1), args.get(2)) else {
                return engines_view(st, ru, Some(say("Пример: /engine switch gateway on", "Example: /engine switch gateway on")));
            };
            let on = matches!(v.to_lowercase().as_str(), "on" | "вкл");
            let head = match engines::switch(st, name, on, who) {
                Ok(()) => format!("{} {name}", onoff(on)),
                Err(e) => format!("⚠️ {e}"),
            };
            engines_view(st, ru, Some(head))
        }
        Some("node") => {
            let Some(n) = args.get(1).and_then(|w| find_node(st, w)) else {
                return engines_view(
                    st,
                    ru,
                    Some(say("Нет такого компьютера. Пример: /engine node @pc1 on", "No such computer. Example: /engine node @pc1 on")),
                );
            };
            let mut r = engines::NodeReq::default();
            match args.get(2).map(|a| a.to_lowercase()).as_deref() {
                Some("on") | Some("вкл") => {
                    r.on = Some(true);
                    r.paused = Some(false);
                    r.model = args.get(3).map(|m| m.to_string());
                }
                Some("off") | Some("выкл") => r.on = Some(false),
                Some("pause") => r.paused = Some(true),
                Some("resume") => r.paused = Some(false),
                Some("model") => r.model = args.get(3).map(|m| m.to_string()),
                _ => {
                    return engines_view(
                        st,
                        ru,
                        Some(say("Что сделать: on [модель], off, pause, resume, model имя", "What to do: on [model], off, pause, resume, model name")),
                    )
                }
            }
            let head = match engines::node(st, &n.node_id, r, who) {
                Ok(()) => format!("✅ {}", n.name),
                Err(e) => format!("⚠️ {e}"),
            };
            engines_view(st, ru, Some(head))
        }
        Some("group") | Some("groups") => groups(st, &args[1..], ru, who),
        Some("server") | Some("servers") => servers(st, &args[1..], ru, who),
        // The engines' builds from the farm's signed release, as the panel's buttons.
        Some("get") => {
            let pipe = match args.get(1).map(|a| a.to_lowercase()).as_deref() {
                Some("llama.cpp") | Some("llama") => false,
                Some("pipe") | Some("pf-pipe") => true,
                _ => {
                    return engines_view(
                        st,
                        ru,
                        Some(say("Пример: /engine get llama.cpp или /engine get pf-pipe", "Example: /engine get llama.cpp or /engine get pf-pipe")),
                    )
                }
            };
            let head = match engines::get_release_file(st.clone(), pipe, who) {
                Ok(_) => say(
                    "⬇️ Скачивание началось: подписанный релиз фермы, проверка SHA-256.",
                    "⬇️ Download started: the farm's signed release, SHA-256 checked.",
                ),
                Err((_, e)) => format!("⚠️ {e}"),
            };
            engines_view(st, ru, Some(head))
        }
        Some("models") => {
            let s = st.settings.read().unwrap().engines.clone();
            let mut out = vec![say("📦 Склад фермы:", "📦 The farm's store:")];
            match &s.build {
                Some(b) => out.push(format!("llama.cpp {} · {} MB", b.name, b.size >> 20)),
                None => out.push(say("движка нет (панель → Движки ИИ)", "no engine build (panel → AI engines)")),
            }
            for m in &s.models {
                out.push(format!("• {} · {} MB · {}", m.name, m.size >> 20, &m.sha256[..12.min(m.sha256.len())]));
            }
            if s.models.is_empty() {
                out.push(say("моделей нет", "no models"));
            }
            reply(out.join("\n"), vec![])
        }
        Some("jobs") => {
            let j = reduce::recent(10);
            let mut out = vec![say("🧮 Задания (последние 10):", "🧮 Jobs (the last 10):")];
            out.extend(j.iter().map(|j| job_line(j, ru)));
            if j.is_empty() {
                out.push(say("пока нет: /engine run split-summarize текст", "none yet: /engine run split-summarize text"));
            }
            let rows: Vec<Value> = j.iter().take(5).map(|j| json!([btn(&format!("📄 {}", j.job_id), &format!("engine job {}", j.job_id))])).collect();
            reply(out.join("\n"), rows)
        }
        Some("job") => {
            let Some(j) = args.get(1).and_then(|id| reduce::by_id(id)) else {
                return reply(say("Нет такого задания: /engine jobs", "No such job: /engine jobs"), vec![]);
            };
            let mut out = job_line(&j, ru);
            if let Some(r) = &j.result {
                let body = r.as_str().map(str::to_string).unwrap_or_else(|| serde_json::to_string_pretty(r).unwrap_or_default());
                out.push_str(&format!("\n\n{}", body.chars().take(3500).collect::<String>()));
            }
            if !j.notes.is_empty() {
                out.push_str(&format!("\n\n⚠️ {}", j.notes.join("; ").chars().take(500).collect::<String>()));
            }
            if !j.error.is_empty() {
                out.push_str(&format!("\n\n⚠️ {}", j.error));
            }
            reply(out, vec![])
        }
        Some("run") => {
            let recipe = args.get(1).copied().unwrap_or("");
            // Everything after the recipe's name is the input.
            let input = text.split_once(recipe).map(|(_, rest)| rest.trim()).unwrap_or("").to_string();
            if recipe.is_empty() || input.is_empty() {
                return reply(say("Пример: /engine run split-summarize длинный текст…", "Example: /engine run split-summarize a long text…"), vec![]);
            }
            let model = reduce::default_model(st);
            match reduce::start(st, recipe, &model, vec![("telegram".into(), input)], who) {
                Ok(j) => reply(
                    format!(
                        "🧮 {} · {} {}",
                        j.job_id,
                        j.tasks.len(),
                        say("кусков в очереди. Итог: /engine job ", "pieces in line. The result: /engine job ") + &j.job_id
                    ),
                    vec![json!([btn("📄", &format!("engine job {}", j.job_id))])],
                ),
                Err(e) => reply(format!("⚠️ {e}"), vec![]),
            }
        }
        Some(_) => engines_view(st, ru, None),
    }
}

// ---------- farms ----------

/// /farms: the connected farms, their relation and whether they work as a computer of this one.
pub fn farms(st: &AppState, ru: bool) -> Reply {
    let s = st.settings.read().unwrap().clone();
    let mut out = vec![if ru { format!("🏝 Эта ферма: {}", farms::own_name(st)) } else { format!("🏝 This farm: {}", farms::own_name(st)) }];
    for l in &s.links {
        out.push(format!(
            "• {} — {}{}{}",
            l.name,
            if l.relation.is_empty() { "equal" } else { l.relation.as_str() },
            if l.computer {
                if ru {
                    " · как компьютер"
                } else {
                    " · as a computer"
                }
            } else {
                ""
            },
            if l.role.is_empty() { String::new() } else { format!(" · {}", l.role) }
        ));
    }
    if s.links.is_empty() {
        out.push(if ru {
            "Других ферм нет. Подключить — панель → Фермы.".into()
        } else {
            "No other farms. Connect one: panel → Farms.".into()
        });
    } else {
        out.push(if ru {
            "\nКоманда другой ферме: @имя /status или @имя вопрос".into()
        } else {
            "\nA command to another farm: @name /status or @name a question".into()
        });
    }
    reply(out.join("\n"), vec![])
}

// ---------- invitations ----------

/// /invites: the tokens given out; /invite new [admin|operator|viewer] [hours]: a new one for the
/// panel and Telegram, one use (shown once).
pub fn invites(st: &AppState, args: &[&str], ru: bool, who: &str) -> Reply {
    if args.first().map(|a| a.to_lowercase()).as_deref() == Some("new") {
        let role = args.get(1).copied().unwrap_or("viewer");
        let hours = args.get(2).and_then(|h| h.parse::<u64>().ok()).unwrap_or(24);
        let ch = crate::invites::Channels { panel: true, telegram: true, farm: false };
        return match crate::invites::make(st, "telegram", role, vec![], ch, 1, hours, who) {
            Ok((token, _)) => reply(
                if ru {
                    format!("🎟 Приглашение ({role}, {hours} ч, один раз) — показывается один раз:\n\n{token}\n\nПанель: «Регистрация по приглашению». Telegram: отправить боту фермы.")
                } else {
                    format!("🎟 An invitation ({role}, {hours} h, one use), shown once:\n\n{token}\n\nPanel: \"Register with an invitation\". Telegram: send it to the farm's bot.")
                },
                vec![],
            ),
            Err(e) => reply(format!("⚠️ {}", e.1), vec![]),
        };
    }
    let s = st.settings.read().unwrap().clone();
    let now = now();
    let mut out = vec![if ru { "🎟 Приглашения:".to_string() } else { "🎟 Invitations:".to_string() }];
    for i in s.invites.iter().rev().take(15) {
        let live = i.uses > 0 && i.expires > now;
        out.push(format!(
            "{} {} · {} · {} {}",
            if live { "🟢" } else { "⚪" },
            if i.label.is_empty() { &i.id } else { &i.label },
            i.role,
            i.uses,
            if ru { "раз" } else { "uses" }
        ));
    }
    if s.invites.is_empty() {
        out.push(if ru { "пока нет".into() } else { "none yet".into() });
    }
    out.push(if ru { "\nНовое: /invite new viewer 24 (роль, часы)".into() } else { "\nA new one: /invite new viewer 24 (role, hours)".into() });
    reply(out.join("\n"), vec![json!([btn(if ru { "➕ Новое (просмотр, 24 ч)" } else { "➕ New (viewer, 24 h)" }, "invite new viewer 24")])])
}

/// /engine group: shard groups (one model over several computers), as in the panel.
fn groups(st: &AppState, args: &[&str], ru: bool, who: &str) -> Reply {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let name_of = |id: &str| find_node(st, id).map(|n| n.name).unwrap_or_else(|| id.to_string());
    let mut head = String::new();
    match args.first().map(|a| a.to_lowercase()).as_deref() {
        Some("plan") => {
            let Some(m) = args.get(1) else { return reply(say("Пример: /engine group plan qwen3-32b", "Example: /engine group plan qwen3-32b"), vec![]) };
            head = match engines::plan(st, m) {
                Ok(p) => format!(
                    "{} {} MB · {} {} · {} {} · {}{}",
                    say("Нужно памяти:", "Memory needed:"),
                    p.need_mb,
                    say("главный", "head"),
                    name_of(&p.head),
                    say("рабочие", "workers"),
                    p.workers.iter().map(|w| name_of(w)).collect::<Vec<_>>().join(", "),
                    if p.fits { "✅".to_string() } else { say("⚠️ не хватает памяти", "⚠️ not enough memory") },
                    if p.alone.is_empty() {
                        String::new()
                    } else {
                        format!(" · {} {}", say("влезает и в один:", "fits on one alone:"), p.alone.iter().map(|w| name_of(w)).collect::<Vec<_>>().join(", "))
                    }
                ),
                Err(e) => format!("⚠️ {e}"),
            };
        }
        Some("new") => {
            // /engine group new NAME MODEL @head @worker...
            if args.len() < 5 {
                return reply(
                    say(
                        "Пример: /engine group new big-1 qwen3-32b @pc1 @pc2 @pc3 [pipe] (первый — главный; pipe — наш движок pf-pipe вместо llama.cpp RPC)",
                        "Example: /engine group new big-1 qwen3-32b @pc1 @pc2 @pc3 [pipe] (the first is the head; pipe: our own pf-pipe instead of llama.cpp RPC)",
                    ),
                    vec![],
                );
            }
            let pipe = args[3..].iter().any(|w| matches!(w.to_lowercase().as_str(), "pipe" | "pf-pipe"));
            let ids: Option<Vec<String>> =
                args[3..].iter().filter(|w| !matches!(w.to_lowercase().as_str(), "pipe" | "pf-pipe")).map(|w| find_node(st, w).map(|n| n.node_id)).collect();
            head = match ids {
                None => say("⚠️ нет такого компьютера", "⚠️ no such computer"),
                Some(ids) => {
                    let r = engines::GroupReq {
                        name: args[1].to_string(),
                        model: args[2].to_string(),
                        head: ids[0].clone(),
                        workers: ids[1..].to_vec(),
                        on: false,
                        rpc_port: 0,
                        engine: if pipe { "pf-pipe".into() } else { String::new() },
                    };
                    match engines::group(st, r, who) {
                        Ok(()) => say(
                            "✅ Группа сохранена, выключена. Включите её и переключатель shard_mode.",
                            "✅ Group saved, off. Turn it on and the shard_mode switch.",
                        ),
                        Err(e) => format!("⚠️ {e}"),
                    }
                }
            };
        }
        Some(name) => {
            let g = st.settings.read().unwrap().engines.groups.iter().find(|g| g.name == name).cloned();
            head = match (g, args.get(1).map(|a| a.to_lowercase()).as_deref()) {
                (None, _) => say("⚠️ нет такой группы", "⚠️ no such group"),
                (Some(g), Some("delete") | Some("удалить")) => {
                    let mut s = st.settings.read().unwrap().clone();
                    s.engines.groups.retain(|x| x.name != g.name);
                    match st.save_settings(s) {
                        Ok(_) => {
                            crate::forensic::write(st, "", who, "shard group removed", &g.name, None);
                            format!("🗑 {}", g.name)
                        }
                        Err(e) => format!("⚠️ {e}"),
                    }
                }
                (Some(g), Some(v)) => {
                    let on = matches!(v, "on" | "вкл");
                    let r = engines::GroupReq {
                        name: g.name.clone(),
                        model: g.model,
                        head: g.head,
                        workers: g.workers,
                        on,
                        rpc_port: g.rpc_port,
                        engine: g.engine,
                    };
                    match engines::group(st, r, who) {
                        Ok(()) => format!("{} {}", onoff(on), g.name),
                        Err(e) => format!("⚠️ {e}"),
                    }
                }
                (Some(_), None) => String::new(),
            };
        }
        None => {}
    }
    let e = st.settings.read().unwrap().engines.clone();
    let mut text = if head.is_empty() { String::new() } else { format!("{head}\n\n") };
    text.push_str(&format!(
        "🧩 {} · shard_mode {}\n",
        say("Группы: одна модель на несколько компьютеров", "Groups: one model over several computers"),
        onoff(e.switches.shard_mode)
    ));
    let mut rows: Vec<Value> = vec![];
    for g in &e.groups {
        text.push_str(&format!(
            "\n{} {} · {} · {} · {} {} · {} {}",
            onoff(g.on),
            g.name,
            g.served_name(),
            if g.is_pipe() { "pf-pipe" } else { "llama.cpp RPC" },
            say("главный", "head"),
            name_of(&g.head),
            say("рабочие", "workers"),
            g.workers.iter().map(|w| name_of(w)).collect::<Vec<_>>().join(", ")
        ));
        rows.push(json!([
            btn(&format!("{} {}", onoff(g.on), g.name), &format!("engine group {} {}", g.name, if g.on { "off" } else { "on" })),
            btn("🗑", &format!("engine group {} delete", g.name))
        ]));
    }
    if e.groups.is_empty() {
        text.push_str(&say("\nГрупп нет.", "\nNo groups."));
    }
    rows.push(json!([btn(
        &format!("{} shard_mode", onoff(e.switches.shard_mode)),
        &format!("engine switch shard_mode {}", if e.switches.shard_mode { "off" } else { "on" })
    )]));
    text.push_str(&say(
        "\n\nКоманды: /engine group plan МОДЕЛЬ · /engine group new ИМЯ МОДЕЛЬ @главный @рабочий… · /engine group ИМЯ on|off|delete",
        "\n\nCommands: /engine group plan MODEL · /engine group new NAME MODEL @head @worker… · /engine group NAME on|off|delete",
    ));
    reply(text, rows)
}

/// /engine server: outside servers with OpenAI's API (LocalAI, vLLM, GPUStack, exo,
/// distributed-llama), as in the panel. A key is set in the panel only: not in a chat's history.
fn servers(st: &AppState, args: &[&str], ru: bool, who: &str) -> Reply {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let mut head = String::new();
    match args.first().map(|a| a.to_lowercase()).as_deref() {
        Some("add") => {
            let (Some(name), Some(flavor), Some(base)) = (args.get(1), args.get(2), args.get(3)) else {
                return reply(
                    say(
                        "Пример: /engine server add gpu-box vllm http://192.168.1.50:8000/v1 (движки: localai, vllm, gpustack, exo, distributed-llama, openai; ключ — только в панели)",
                        "Example: /engine server add gpu-box vllm http://192.168.1.50:8000/v1 (engines: localai, vllm, gpustack, exo, distributed-llama, openai; a key: in the panel only)",
                    ),
                    vec![],
                );
            };
            let r = engines::ServerReq { name: name.to_string(), flavor: flavor.to_lowercase(), base: base.to_string(), key: None, on: true };
            head = match engines::server(st, r, who) {
                Ok(()) => {
                    say("✅ Сервер сохранён и включён: ферма проверит его за 20 секунд.", "✅ Server saved and on: the farm checks it within 20 seconds.")
                }
                Err(e) => format!("⚠️ {e}"),
            };
        }
        Some(name) => {
            let x = st.settings.read().unwrap().engines.servers.iter().find(|x| x.name == name).cloned();
            head = match (x, args.get(1).map(|a| a.to_lowercase()).as_deref()) {
                (None, _) => say("⚠️ нет такого сервера", "⚠️ no such server"),
                (Some(x), Some("delete") | Some("удалить")) => {
                    let mut s = st.settings.read().unwrap().clone();
                    s.engines.servers.retain(|y| y.name != x.name);
                    match st.save_settings(s) {
                        Ok(_) => {
                            engines::ext_live().lock().unwrap().remove(&x.name);
                            crate::forensic::write(st, "", who, "outside engine server removed", &x.name, None);
                            format!("🗑 {}", x.name)
                        }
                        Err(e) => format!("⚠️ {e}"),
                    }
                }
                (Some(x), Some(v)) => {
                    let on = matches!(v, "on" | "вкл");
                    match engines::server(st, engines::ServerReq { name: x.name.clone(), flavor: x.flavor, base: x.base, key: None, on }, who) {
                        Ok(()) => format!("{} {}", onoff(on), x.name),
                        Err(e) => format!("⚠️ {e}"),
                    }
                }
                (Some(_), None) => String::new(),
            };
        }
        None => {}
    }
    let e = st.settings.read().unwrap().engines.clone();
    let l = engines::ext_live().lock().unwrap().clone();
    let mut text = if head.is_empty() { String::new() } else { format!("{head}\n\n") };
    text.push_str(&say(
        "🌐 Внешние серверы ИИ (LocalAI, vLLM, GPUStack, exo, distributed-llama):",
        "🌐 Outside AI servers (LocalAI, vLLM, GPUStack, exo, distributed-llama):",
    ));
    let mut rows: Vec<Value> = vec![];
    for x in &e.servers {
        let seen = l.get(&x.name);
        let state = match (x.on, seen) {
            (false, _) => say("выключен", "off"),
            (true, None) => say("проверяю", "checking"),
            (true, Some(s)) if s.ok => format!("✅ {}", s.models.join(", ")),
            (true, Some(s)) => format!("⚠️ {}", s.detail.chars().take(120).collect::<String>()),
        };
        text.push_str(&format!("\n{} {} · {} · {} · {}", onoff(x.on), x.name, x.flavor, x.base, state));
        rows.push(json!([
            btn(&format!("{} {}", onoff(x.on), x.name), &format!("engine server {} {}", x.name, if x.on { "off" } else { "on" })),
            btn("🗑", &format!("engine server {} delete", x.name))
        ]));
    }
    if e.servers.is_empty() {
        text.push_str(&say("\nСерверов нет.", "\nNo servers."));
    }
    text.push_str(&say(
        "\n\nКоманды: /engine server add ИМЯ ДВИЖОК АДРЕС · /engine server ИМЯ on|off|delete. Ключ сервера — в панели (не в истории чата).",
        "\n\nCommands: /engine server add NAME ENGINE ADDRESS · /engine server NAME on|off|delete. A server's key: in the panel (not in the chat's history).",
    ));
    reply(text, rows)
}
