//! The task planner (Options → Modules → "Task planner", off until switched on): the owner
//! gives the farm a task and does not think about how to divide it.
//!
//! A task comes in words or as a structure (code, a command, a list, a range, a text, files).
//! Words go to the connected AI, which only turns them into the structure; the way to run it is
//! chosen by code, by the rules below, so the choice is predictable and tested. The owner sees
//! the plan (the way and why, how many workers, how it is divided, what leaves the farm) and
//! confirms it; then it runs through what the farm already has:
//!
//! | what the task is                                   | the way                      |
//! |----------------------------------------------------|------------------------------|
//! | a big text or files, work for a model              | an engines job (map-reduce)  |
//! | a pure function over a range or a list             | the common pool              |
//! | a command or an image, with a list or a range      | /split over the computers    |
//! | one program that cannot be divided                 | run on the freest computer   |
//! | no computer fits                                   | refused, with the reason     |
//!
//! "Run a plan without confirmation" (Options, off by default) skips the confirmation, never
//! for a risky plan.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

const MAX_PLANS: usize = 50;

/// A task as a structure.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Task {
    /// The owner's words (kept for the plan).
    #[serde(default)]
    pub goal: String,
    /// "python" or "js" for code.
    #[serde(default)]
    pub lang: String,
    /// A function f(x) for the pool.
    #[serde(default)]
    pub code: String,
    /// A shell command.
    #[serde(default)]
    pub command: String,
    /// A container image for the command.
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub items: Vec<serde_json::Value>,
    /// "A-B", both ends included.
    #[serde(default)]
    pub range: String,
    /// A text for a model.
    #[serde(default)]
    pub text: String,
    /// The farm's files (paths in the files area) for a model.
    #[serde(default)]
    pub files: Vec<String>,
    /// list, sum, min, max, count.
    #[serde(default)]
    pub reduce: String,
    /// The engines recipe (split-summarize, extract-merge).
    #[serde(default)]
    pub recipe: String,
    /// false: one program that cannot be divided.
    #[serde(default)]
    pub divisible: Option<bool>,
}

/// What the farm has now, for the rules.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    pub computers: usize,
    pub threads: u32,
    pub devices: usize,
    pub devices_js: usize,
    /// Linked farms working as one computer each.
    pub farms: Vec<String>,
    /// Computers that run the farm's containers (for /split).
    pub container_nodes: usize,
    /// A computer is free for one program.
    pub run_free: bool,
    pub engines_on: bool,
    pub model: Option<String>,
}

/// The way a task runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Engines,
    Pool,
    Split,
    Run,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    pub method: Method,
    /// Why this way (Russian, English).
    pub why: (String, String),
    /// Who works (Russian, English).
    pub workers: (String, String),
    /// How it is divided (Russian, English).
    pub divide: (String, String),
    /// What leaves the farm (Russian, English).
    pub outside: (String, String),
    /// A module to switch on first (its key); the planner never switches it itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch: Option<String>,
    /// Some(reason): risky, it needs the owner's yes even with automatic runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risky: Option<String>,
    pub task: Task,
    /// planned, running, done, failed, refused, cancelled.
    pub state: String,
    /// The job it became (pool id, split job, run id, engines job).
    #[serde(default)]
    pub job: String,
    pub by: String,
    pub created: u64,
}

fn plans() -> &'static Mutex<BTreeMap<String, Plan>> {
    static P: OnceLock<Mutex<BTreeMap<String, Plan>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

fn two(ru: impl Into<String>, en: impl Into<String>) -> (String, String) {
    (ru.into(), en.into())
}

fn has_list(t: &Task) -> bool {
    !t.items.is_empty() || !t.range.trim().is_empty()
}

fn list_size(t: &Task) -> u64 {
    if let Some((a, b)) = t.range.trim().split_once('-') {
        if let (Ok(a), Ok(b)) = (a.trim().parse::<i64>(), b.trim().parse::<i64>()) {
            return (b - a + 1).max(0) as u64;
        }
    }
    t.items.len() as u64
}

/// Is the code of a pool job risky (it reaches the system, files or the network)? The same
/// strictness as commands: foreign code must not become a way around the owner's approval.
pub fn risk_of_code(code: &str) -> Option<&'static str> {
    // Commands inside strings count as commands.
    if let Some(r) = brain::risk_of_command(&code.replace(['\'', '"', '`'], " ")) {
        return Some(r);
    }
    let c = code.to_lowercase().replace(' ', "");
    let reach = [
        "importos",
        "fromos",
        "os.",
        "subprocess",
        "socket",
        "shutil",
        "ctypes",
        "__import__",
        "importlib",
        "exec(",
        "eval(",
        "compile(",
        "open(",
        "urllib",
        "requests",
        "http.",
        "importpty",
        "sys.modules",
        "globals(",
        "builtins",
        "pathlib",
        "require(",
        "child_process",
        "process.",
        "fetch(",
        "xmlhttprequest",
        "websocket",
        "importscripts",
        "deno.",
    ];
    reach.iter().any(|w| c.contains(w)).then_some("code that reaches the system, files or the network")
}

/// The rules, top to bottom. Pure: the same task and farm give the same plan.
pub fn choose(t: &Task, c: &Ctx) -> (Method, (String, String), Option<String>) {
    let text_work = (!t.text.trim().is_empty() || !t.files.is_empty()) && t.code.trim().is_empty() && t.command.trim().is_empty();
    if text_work {
        if !c.engines_on {
            return (
                Method::Engines,
                two(
                    "текст для модели: это задание движков, но модуль «Движки ИИ» выключен — включите его в Опции → Модули",
                    "a text for a model: an engines job, but the \"AI engines\" module is off: switch it on in Options → Modules",
                ),
                Some("engines".into()),
            );
        }
        if c.model.is_none() {
            return (Method::None, two("нет модели в хранилище фермы: добавьте её в «Движках»", "no model in the farm's store: add one in Engines"), None);
        }
        return (
            Method::Engines,
            two(
                "большой текст или файлы для модели: куски идут через модели фермы и сводятся (map-reduce)",
                "a big text or files for a model: pieces go through the farm's models and are joined (map-reduce)",
            ),
            None,
        );
    }
    if !t.code.trim().is_empty() {
        if !has_list(t) {
            return (
                Method::None,
                two(
                    "для пула нужен диапазон (range) или список (items), над которым считать функцию",
                    "the pool needs a range or a list of items to apply the function to",
                ),
                None,
            );
        }
        let js = t.lang.to_lowercase().starts_with("j");
        let workers = if js { c.devices_js + c.farms.len() } else { c.computers + c.devices + c.farms.len() };
        if workers == 0 {
            return (
                Method::None,
                two(
                    if js {
                        "некому считать JavaScript: откройте /m в браузере или подключите микро-агента с node"
                    } else {
                        "некому считать: нет компьютеров с командами и малых устройств"
                    },
                    if js {
                        "no one runs JavaScript: open /m in a browser or connect a micro-agent with node"
                    } else {
                        "no one to compute: no computers that take commands and no small devices"
                    },
                ),
                None,
            );
        }
        return (
            Method::Pool,
            two(
                "чистая функция над диапазоном или списком: общий пул режет её на части под скорость каждой машины",
                "a pure function over a range or a list: the common pool cuts it into parts sized for each machine's speed",
            ),
            None,
        );
    }
    if !t.command.trim().is_empty() {
        if has_list(t) && t.divisible != Some(false) {
            if c.container_nodes == 0 {
                return (
                    Method::None,
                    two(
                        "для /split нужны компьютеры фермы с контейнерами, их сейчас нет",
                        "/split needs farm computers that run containers; there are none now",
                    ),
                    None,
                );
            }
            return (
                Method::Split,
                two(
                    "команда и список или диапазон: /split делит их по компьютерам, каждый берёт свою часть",
                    "a command with a list or a range: /split shares them over the computers, each takes its part",
                ),
                None,
            );
        }
        if !c.run_free {
            return (Method::None, two("нет свободного компьютера, который выполняет команды", "no free computer that runs commands"), None);
        }
        return (
            Method::Run,
            two(
                "одна программа, её нельзя поделить: она идёт целиком на самый свободный компьютер — быстрее от числа машин не станет",
                "one program that cannot be divided: it runs whole on the freest computer; more machines will not make it faster",
            ),
            None,
        );
    }
    (
        Method::None,
        two(
            "непонятно, что считать: дайте код и диапазон, команду и список, программу или текст",
            "nothing to run: give code and a range, a command and a list, a program or a text",
        ),
        None,
    )
}

/// What the farm has now.
pub fn ctx(st: &AppState) -> Ctx {
    let cap = serde_json::to_value(pool::capacity(st)).unwrap_or_default();
    let model = reduce::default_model(st);
    let container_nodes =
        st.db.lock().unwrap().list().unwrap_or_default().iter().filter(|n| n.status == pf_proto::NodeStatus::Active && n.host.is_none() && !n.asleep).count();
    Ctx {
        computers: cap["computers"].as_u64().unwrap_or(0) as usize,
        threads: cap["computer_threads"].as_u64().unwrap_or(0) as u32,
        devices: cap["devices"].as_u64().unwrap_or(0) as usize,
        devices_js: cap["devices_js"].as_u64().unwrap_or(0) as usize,
        farms: pool::farm_threads().into_iter().map(|f| f.0).collect(),
        container_nodes,
        run_free: run::pick(st).is_some(),
        engines_on: modules::on(st, "engines"),
        model: (!model.is_empty()).then_some(model),
    }
}

/// A plan for a structured task (nothing starts).
pub fn plan(st: &AppState, task: Task, by: &str) -> Plan {
    let c = ctx(st);
    let (method, why, switch) = choose(&task, &c);
    let n = list_size(&task);
    let (workers, divide, outside) = match method {
        Method::Pool => {
            let farms = if c.farms.is_empty() {
                (String::new(), String::new())
            } else {
                (format!(", фермы: {}", c.farms.join(", ")), format!(", farms: {}", c.farms.join(", ")))
            };
            (
                two(
                    format!("компьютеров {} ({} потоков), малых устройств {}{}", c.computers, c.threads, c.devices, farms.0),
                    format!("{} computers ({} threads), {} small devices{}", c.computers, c.threads, c.devices, farms.1),
                ),
                two(
                    format!("{n} элементов, части под скорость каждой машины (~30 с), остаток доделывают другие"),
                    format!("{n} items, parts sized for each machine (~30 s), others finish what is left"),
                ),
                if c.farms.is_empty() {
                    two("ничего: считают компьютеры и устройства фермы", "nothing: the farm's own computers and devices compute")
                } else {
                    two(
                        format!("код и части могут уйти на связанные фермы: {}", c.farms.join(", ")),
                        format!("the code and parts may go to linked farms: {}", c.farms.join(", ")),
                    )
                },
            )
        }
        Method::Split => (
            two(format!("компьютеров с контейнерами: {}", c.container_nodes), format!("{} computers that run containers", c.container_nodes)),
            two(format!("{n} элементов на части по компьютерам (по 2 на компьютер)"), format!("{n} items in parts over the computers (2 per computer)")),
            two("ничего, кроме образа контейнера, который скачается", "nothing, except the container image that is downloaded"),
        ),
        Method::Run => (two("один, самый свободный компьютер", "one, the freest computer"), two("не делится", "not divided"), two("ничего", "nothing")),
        Method::Engines => (
            two(format!("модели фермы ({})", c.model.clone().unwrap_or_default()), format!("the farm's models ({})", c.model.clone().unwrap_or_default())),
            two("текст режется на куски, ответы сводятся", "the text is cut into pieces, the answers joined"),
            two("ничего: модели работают на компьютерах фермы", "nothing: the models run on the farm's computers"),
        ),
        Method::None => (two("—", "—"), two("—", "—"), two("—", "—")),
    };
    let risky = match method {
        Method::Pool => risk_of_code(&task.code),
        Method::Split | Method::Run => brain::risk_of_command(&task.command),
        _ => None,
    }
    .map(str::to_string);
    let refused = method == Method::None || switch.is_some();
    let p = Plan {
        id: format!("P{}", random_hex(3)),
        method,
        why,
        workers,
        divide,
        outside,
        switch,
        risky,
        task,
        state: if refused { "refused" } else { "planned" }.into(),
        job: String::new(),
        by: by.into(),
        created: now(),
    };
    let mut g = plans().lock().unwrap();
    while g.len() >= MAX_PLANS {
        let Some(old) = g.values().min_by_key(|p| p.created).map(|p| p.id.clone()) else { break };
        g.remove(&old);
    }
    g.insert(p.id.clone(), p.clone());
    p
}

const STRUCTURE: &str = "You turn a farm owner's task into JSON for the planner of PENTAFRAME, a farm of small computers. Answer with ONE JSON object and nothing else. Fields (leave out what does not apply): \
\"code\": Python that defines f(x), when the task is the same pure function of every number or item (no files, no network); \"lang\": \"python\"; \"range\": \"A-B\" (both ends included) or \"items\": [...]; \
\"reduce\": \"list\", \"sum\", \"min\", \"max\" or \"count\"; \"command\": a shell command, when a program does the work; \"image\": its container image; \"divisible\": false when it is one program that cannot be split; \
\"text\": the text, when a model should read or summarise it; \"recipe\": \"split-summarize\" or \"extract-merge\". Never invent data the owner did not give.";

/// Words → a structured task, with the connected AI.
pub async fn structure(st: &AppState, words: &str) -> Result<Task, String> {
    let models = brain::planner_models(&brainwork::brain_settings(st), false);
    if models.is_empty() {
        return Err("no AI is connected to turn words into a task: give the task as JSON ({\"code\": …, \"range\": \"1-100\"}) or connect an AI".into());
    }
    let msgs = [serde_json::json!({"role": "system", "content": STRUCTURE}), serde_json::json!({"role": "user", "content": words})];
    let (m, ..) = brain::chat_any(&st.web, &models, &msgs, None).await.map_err(|e| format!("{e:#}"))?;
    let text = m["content"].as_str().unwrap_or("");
    let v = reduce::json_in(text).ok_or_else(|| format!("the AI did not answer with a task: {}", brain::tail(text, 300)))?;
    let mut t: Task = serde_json::from_value(v).map_err(|e| format!("the AI's task: {e}"))?;
    t.goal = words.chars().take(500).collect();
    Ok(t)
}

/// Starts a planned task through the mechanism its plan chose.
pub async fn launch(st: &AppState, id: &str) -> Result<Plan, String> {
    let p = plans().lock().unwrap().get(id).cloned().ok_or("no such plan")?;
    if p.state != "planned" {
        return Err(format!("the plan is {} already", p.state));
    }
    let t = &p.task;
    let job = match p.method {
        Method::Pool => pool::create(
            pool::NewJob {
                name: t.goal.chars().take(60).collect(),
                lang: if t.lang.is_empty() { "python".into() } else { t.lang.clone() },
                code: t.code.clone(),
                range: t.range.clone(),
                items: t.items.clone(),
                reduce: t.reduce.clone(),
                ..Default::default()
            },
            &format!("plan:{}", p.by),
        )?,
        Method::Split => {
            let j = orchestrator::JobRequest {
                name: String::new(),
                image: t.image.clone(),
                command: vec![],
                completions: 1,
                parallelism: 1,
                cpu_millis: 500,
                mem_mb: 256,
                min_node_ram_gb: 0,
                prefer_role: None,
                shell: t.command.clone(),
                items: t.items.iter().map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).collect(),
                range_from: t.range.split_once('-').and_then(|x| x.0.trim().parse().ok()).unwrap_or(0),
                range_to: t.range.split_once('-').and_then(|x| x.1.trim().parse().ok()).unwrap_or(0),
                auto: true,
                vpn: String::new(),
                pentest: None,
            };
            crate::start_split(st, j).await.map_err(|AppError(_, e)| e)?.name
        }
        Method::Run => run::command_run(st, &format!("plan:{}", p.by), &t.command).map_err(|AppError(_, e)| e)?.0,
        Method::Engines => {
            let mut inputs = vec![];
            if !t.text.trim().is_empty() {
                inputs.push(("text".to_string(), t.text.clone()));
            }
            for f in &t.files {
                let rel = files::safe_rel(f).ok_or_else(|| format!("{f}: a path in the farm's files"))?;
                let text = std::fs::read_to_string(files::root(st).join(rel)).map_err(|e| format!("{f}: {e}"))?;
                inputs.push((f.clone(), text));
            }
            let recipe = if t.recipe.is_empty() { "split-summarize" } else { &t.recipe };
            reduce::start(st, recipe, &reduce::default_model(st), inputs, &format!("plan:{}", p.by))?.job_id
        }
        Method::None => return Err("this plan was refused: nothing to start".into()),
    };
    let mut g = plans().lock().unwrap();
    let p = g.get_mut(id).ok_or("no such plan")?;
    p.state = "running".into();
    p.job = job;
    tracing::info!(plan = %p.id, method = ?p.method, job = %p.job, by = %p.by, "a plan started");
    Ok(p.clone())
}

/// One shape for every way: number, way, progress, result, partial.
pub async fn status(st: &AppState, id: &str) -> Option<serde_json::Value> {
    let mut p = plans().lock().unwrap().get(id).cloned()?;
    let (progress, result, partial, finished) = match p.method {
        _ if p.job.is_empty() => (String::new(), serde_json::Value::Null, false, false),
        Method::Pool => match pool::status(&p.job) {
            Some(s) => (
                format!("{}/{}", s["computed"], s["items"]),
                s["result"].clone(),
                s["partial"].as_bool().unwrap_or(false),
                s["finished"].is_u64() || s["stopped"] == true,
            ),
            None => ("?".into(), serde_json::Value::Null, false, true),
        },
        Method::Split => match st.kube.job_statuses().await.unwrap_or_default().into_iter().find(|j| j.name == p.job) {
            Some(s) => {
                let done = s.succeeded + s.failed >= s.completions && s.active == 0;
                let out = if done { st.kube.job_result(&p.job, 200).await.unwrap_or_default() } else { String::new() };
                (format!("{}/{}", s.succeeded, s.completions), serde_json::json!(brain::tail(&out, 8000)), s.failed > 0, done)
            }
            None => ("?".into(), serde_json::Value::Null, false, false),
        },
        Method::Run => match run::state_of(&p.job) {
            Some((state, code, node)) => {
                let done = state != "running";
                (
                    format!("{state} ({node})"),
                    serde_json::json!({ "code": code, "files_and_output": format!("/api/v1/run/{}/result", p.job) }),
                    state == "failed",
                    done,
                )
            }
            None => ("?".into(), serde_json::Value::Null, false, true),
        },
        Method::Engines => match reduce::by_id(&p.job) {
            Some(j) => {
                let done = matches!(j.state.as_str(), "done" | "failed" | "stopped");
                let finished_tasks = j.tasks.iter().filter(|t| t.state == "done").count();
                (format!("{} ({}/{})", j.state, finished_tasks, j.tasks.len()), j.result.clone().unwrap_or_default(), j.state != "done" && done, done)
            }
            None => ("?".into(), serde_json::Value::Null, false, true),
        },
        Method::None => (String::new(), serde_json::Value::Null, false, false),
    };
    if finished && p.state == "running" {
        p.state = if partial { "failed" } else { "done" }.into();
        if let Some(x) = plans().lock().unwrap().get_mut(id) {
            x.state = p.state.clone();
        }
    }
    Some(
        serde_json::json!({ "id": p.id, "method": p.method, "state": p.state, "job": p.job, "progress": progress, "result": result, "partial": partial, "plan": p }),
    )
}

/// The plan in words.
pub fn text(p: &Plan, ru: bool) -> String {
    let pick = |x: &(String, String)| if ru { x.0.clone() } else { x.1.clone() };
    let way = match (p.method, ru) {
        (Method::Pool, true) => "общий пул",
        (Method::Pool, false) => "the common pool",
        (Method::Split, true) => "/split по компьютерам",
        (Method::Split, false) => "/split over the computers",
        (Method::Run, true) => "целиком на свободном компьютере",
        (Method::Run, false) => "whole on a free computer",
        (Method::Engines, true) => "задание движков",
        (Method::Engines, false) => "an engines job",
        (Method::None, true) => "нет",
        (Method::None, false) => "none",
    };
    let mut out =
        if ru { format!("🗺 План {}: {way}\nПочему: {}", p.id, pick(&p.why)) } else { format!("🗺 Plan {}: {way}\nWhy: {}", p.id, pick(&p.why)) };
    if p.state == "refused" {
        out.push_str(if ru { "\n❌ Не запускается." } else { "\n❌ It does not run." });
        return out;
    }
    if ru {
        out.push_str(&format!("\nРаботники: {}\nДеление: {}\nНаружу: {}", pick(&p.workers), pick(&p.divide), pick(&p.outside)));
    } else {
        out.push_str(&format!("\nWorkers: {}\nDivided: {}\nLeaves the farm: {}", pick(&p.workers), pick(&p.divide), pick(&p.outside)));
    }
    if let Some(r) = &p.risky {
        out.push_str(&if ru {
            format!("\n⚠️ Рискованно ({r}): нужно ваше «да» всегда.")
        } else {
            format!("\n⚠️ Risky ({r}): it always needs your yes.")
        });
    }
    if p.state == "planned" {
        out.push_str(&if ru {
            format!("\nЗапустить: /do yes {id} · отменить: /do no {id}", id = p.id)
        } else {
            format!("\nRun it: /do yes {id} · cancel: /do no {id}", id = p.id)
        });
    }
    out
}

fn status_text(v: &serde_json::Value, ru: bool) -> String {
    let r = v["result"].to_string();
    let r = if r.len() > 1500 { format!("{}…", &r[..r.char_indices().nth(1500).map(|x| x.0).unwrap_or(r.len())]) } else { r };
    let job = v["job"].as_str().unwrap_or("");
    let mut out = format!(
        "🗺 {} · {} · {} · {}{}",
        v["id"].as_str().unwrap_or(""),
        v["method"].as_str().unwrap_or(""),
        v["state"].as_str().unwrap_or(""),
        v["progress"].as_str().unwrap_or(""),
        if job.is_empty() { String::new() } else { format!(" ({job})") }
    );
    if !v["result"].is_null() {
        out.push_str(&if ru { format!("\nРезультат: {r}") } else { format!("\nResult: {r}") });
    }
    if v["partial"] == true {
        out.push_str(if ru { "\n⚠ Результат неполный." } else { "\n⚠ The result is incomplete." });
    }
    out
}

/// Parses "/do" input: JSON is a structure, anything else is words.
async fn task_of(st: &AppState, input: &str) -> Result<Task, String> {
    let s = input.trim();
    if s.starts_with('{') {
        let mut t: Task = serde_json::from_str(s).map_err(|e| format!("the task as JSON: {e}"))?;
        if t.goal.is_empty() {
            t.goal = s.chars().take(200).collect();
        }
        return Ok(t);
    }
    structure(st, s).await
}

/// After the plan is made: run it at once when the owner allowed that and it is not risky.
async fn maybe_autorun(st: &AppState, p: Plan, ru: bool) -> String {
    let auto = st.settings.read().unwrap().options.plan_autorun;
    if auto && p.state == "planned" && p.risky.is_none() {
        return match launch(st, &p.id).await {
            Ok(p2) => format!(
                "{}\n▶ {}",
                text(&p2, ru),
                if ru {
                    format!("запущено без подтверждения (Опции): {}", p2.job)
                } else {
                    format!("started without confirmation (Options): {}", p2.job)
                }
            ),
            Err(e) => format!("{}\n❌ {e}", text(&p, ru)),
        };
    }
    text(&p, ru)
}

/// "/do TASK", "/do yes ID", "/do no ID", "/do ID", "/do" (the list).
pub async fn command(st: &AppState, args: &[&str], raw: &str, ru: bool, by: &str) -> String {
    let rest = raw.trim_start().trim_start_matches('/').trim_start_matches("do").trim();
    match args.first().copied().unwrap_or("") {
        "" | "list" => {
            let list: Vec<Plan> = plans().lock().unwrap().values().rev().take(10).cloned().collect();
            let mut out = if ru {
                "🗺 Планировщик: /do задача словами или JSON ({\"code\": \"def f(x): return x*x\", \"range\": \"1-1000\", \"reduce\": \"sum\"})".to_string()
            } else {
                "🗺 Planner: /do a task in words or JSON ({\"code\": \"def f(x): return x*x\", \"range\": \"1-1000\", \"reduce\": \"sum\"})".to_string()
            };
            for p in list {
                out.push_str(&format!("\n{} · {:?} · {} · {}", p.id, p.method, p.state, p.task.goal.chars().take(60).collect::<String>()));
            }
            out
        }
        "yes" | "да" | "run" => {
            let id = args.get(1).copied().unwrap_or("");
            match launch(st, id).await {
                Ok(p) => {
                    if ru {
                        format!("▶ {} запущен: {} · ход: /do {}", p.id, p.job, p.id)
                    } else {
                        format!("▶ {} started: {} · progress: /do {}", p.id, p.job, p.id)
                    }
                }
                Err(e) => format!("❌ {e}"),
            }
        }
        "no" | "нет" | "cancel" => {
            let id = args.get(1).copied().unwrap_or("");
            match plans().lock().unwrap().get_mut(id) {
                Some(p) if p.state == "planned" => {
                    p.state = "cancelled".into();
                    if ru {
                        format!("✖ {id} отменён")
                    } else {
                        format!("✖ {id} cancelled")
                    }
                }
                Some(p) => format!("❌ {id}: {}", p.state),
                None => format!("❌ {id}?"),
            }
        }
        a if a.starts_with('P') && args.len() == 1 && plans().lock().unwrap().contains_key(a) => match status(st, a).await {
            Some(v) => status_text(&v, ru),
            None => format!("❌ {a}?"),
        },
        _ => match task_of(st, rest).await {
            Ok(t) => {
                let p = plan(st, t, by);
                maybe_autorun(st, p, ru).await
            }
            Err(e) => format!("❌ {e}"),
        },
    }
}

// ---------- the panel's and other programs' API ----------

#[derive(Deserialize)]
pub struct PlanReq {
    /// Words (the AI makes the structure) …
    #[serde(default)]
    pub words: String,
    /// … or the structure.
    #[serde(default)]
    pub task: Option<Task>,
}

pub async fn api_plan(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<PlanReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let t = match r.task {
        Some(t) => t,
        None => structure(&st, &r.words).await.map_err(|e| err(StatusCode::BAD_REQUEST, &e))?,
    };
    let p = plan(&st, t, "owner");
    Ok(Json(serde_json::to_value(&p).unwrap_or_default()))
}

pub async fn api_run(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let p = launch(&st, &id).await.map_err(|e| err(StatusCode::CONFLICT, &e))?;
    Ok(Json(serde_json::to_value(&p).unwrap_or_default()))
}

pub async fn api_get(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    status(&st, &id).await.map(Json).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such plan"))
}

pub async fn api_list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let list: Vec<Plan> = plans().lock().unwrap().values().rev().cloned().collect();
    Ok(Json(serde_json::json!({ "plans": list, "autorun": st.settings.read().unwrap().options.plan_autorun })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn farm() -> Ctx {
        Ctx {
            computers: 3,
            threads: 12,
            devices: 2,
            devices_js: 1,
            farms: vec![],
            container_nodes: 3,
            run_free: true,
            engines_on: true,
            model: Some("qwen".into()),
        }
    }

    fn t(v: serde_json::Value) -> Task {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_rules_pick_the_way() {
        use serde_json::json;
        let empty = Ctx::default();
        let full = farm();
        let no_free = Ctx { run_free: false, ..farm() };
        let no_containers = Ctx { container_nodes: 0, ..farm() };
        let no_engines = Ctx { engines_on: false, ..farm() };
        let no_model = Ctx { model: None, ..farm() };
        let only_browsers = Ctx { computers: 0, devices: 1, devices_js: 1, ..farm() };
        let cases: Vec<(Task, &Ctx, Method)> = vec![
            (t(json!({"code": "def f(x): return x*x", "range": "1-1000000", "reduce": "sum"})), &full, Method::Pool),
            (t(json!({"code": "def f(x): return len(x)", "items": ["a", "bb"]})), &full, Method::Pool),
            (t(json!({"lang": "js", "code": "function (x) { return x; }", "range": "1-10"})), &only_browsers, Method::Pool),
            (t(json!({"code": "def f(x): return x", "range": "1-10"})), &empty, Method::None),
            (t(json!({"code": "def f(x): return x"})), &full, Method::None),
            (t(json!({"command": "nmap -sV $(cat $PF_ITEMS)", "image": "instrumentisto/nmap", "items": ["10.0.0.1", "10.0.0.2"]})), &full, Method::Split),
            (t(json!({"command": "seq $PF_FROM $PF_TO | wc -l", "range": "1-100000"})), &full, Method::Split),
            (t(json!({"command": "make -j4", "items": ["x"], "divisible": false})), &full, Method::Run),
            (t(json!({"command": "ffmpeg -i in.mp4 out.webm"})), &full, Method::Run),
            (t(json!({"command": "ffmpeg -i in.mp4 out.webm"})), &no_free, Method::None),
            (t(json!({"command": "nmap $(cat $PF_ITEMS)", "items": ["a"]})), &no_containers, Method::None),
            (t(json!({"text": "a long report …", "recipe": "split-summarize"})), &full, Method::Engines),
            (t(json!({"files": ["docs/report.txt"]})), &full, Method::Engines),
            (t(json!({"text": "summarise this"})), &no_engines, Method::Engines),
            (t(json!({"text": "summarise this"})), &no_model, Method::None),
            (t(json!({"goal": "do something nice"})), &full, Method::None),
        ];
        assert!(cases.len() >= 12);
        for (i, (task, c, want)) in cases.iter().enumerate() {
            let (got, why, _) = choose(task, c);
            assert_eq!(got, *want, "case {i}: {task:?} → {why:?}");
            assert!(!why.0.is_empty() && !why.1.is_empty());
        }
        // A module that is off is named, never switched on.
        assert_eq!(choose(&cases[13].0, &no_engines).2.as_deref(), Some("engines"));
    }

    #[test]
    fn risky_code_is_caught() {
        assert!(risk_of_code("def f(x): return x * x").is_none());
        assert!(risk_of_code("import math\ndef f(x): return math.sqrt(x)").is_none());
        assert!(risk_of_code("import time\ndef f(x):\n    time.sleep(1)\n    return x").is_none());
        for bad in [
            "import os\ndef f(x): return os.system('id')",
            "import subprocess\ndef f(x): return 1",
            "def f(x): return __import__('os').listdir('/')",
            "def f(x): return open('/etc/passwd').read()",
            "def f(x): return eval(x)",
            "function (x) { return require('child_process').execSync('id'); }",
            "function (x) { fetch('http://evil'); return x; }",
            "def f(x): return 'rm -rf /'",
        ] {
            assert!(risk_of_code(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn plans_read_in_both_languages() {
        let p = Plan {
            id: "P1".into(),
            method: Method::Run,
            why: two("одна программа", "one program"),
            workers: two("один", "one"),
            divide: two("не делится", "not divided"),
            outside: two("ничего", "nothing"),
            switch: None,
            risky: Some("disk operations".into()),
            task: Task::default(),
            state: "planned".into(),
            job: String::new(),
            by: "t".into(),
            created: 0,
        };
        let ru = text(&p, true);
        assert!(ru.contains("План P1") && ru.contains("/do yes P1") && ru.contains("Рискованно"));
        assert!(text(&p, false).contains("Leaves the farm: nothing"));
    }
}
