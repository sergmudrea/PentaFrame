//! The farm's common pool: everything that thinks takes a share of a big computation.
//!
//! A pool job is one small function (Python or JavaScript) applied to a range of numbers or a
//! list of items. The farm cuts it into chunks and hands them out to every worker it has:
//!
//! * farm computers (Linux): Python, as an unprivileged user at the lowest priority, so the
//!   apps on them keep the CPU; a computer takes up to one chunk per thread;
//! * micro-agents with "compute.py" (micro_agent.py on a router, a Pi Zero, a phone in Termux,
//!   MicroPython on an ESP32) and browsers with "compute.js" (the /m page, in a Worker).
//!
//! Work is pulled, not pushed by speed estimates: a fast worker simply comes back sooner and
//! takes more. A chunk that does not come back in time goes to someone else; the first answer
//! wins. The result is combined in order (list, sum, min, max, count).

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

const CHUNK_TIMEOUT: u64 = 180;
const MAX_TRIES: u32 = 4;
const MAX_JOBS: usize = 30;
const MAX_CHUNKS: usize = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChunkState {
    Waiting,
    Running { worker: String, since: u64 },
    Done { worker: String, secs: u64 },
    Failed { error: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct Chunk {
    pub idx: usize,
    pub input: serde_json::Value,
    #[serde(flatten)]
    pub state: ChunkState,
    pub tries: u32,
    #[serde(skip)]
    pub out: Option<serde_json::Value>,
    /// The ids handed out for it (a straggler's late answer still counts once).
    #[serde(skip)]
    pub given: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub lang: String,
    #[serde(skip)]
    pub src: String,
    pub reduce: String,
    /// "all", "computers" or "devices".
    pub on: String,
    pub by: String,
    pub created: u64,
    pub finished: Option<u64>,
    pub stopped: bool,
    #[serde(skip)]
    pub chunks: Vec<Chunk>,
}

fn jobs() -> &'static Mutex<HashMap<String, Job>> {
    static J: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();
    J.get_or_init(Default::default)
}

/// The Python run on a worker: the user's `f`, the chunk, the answer on a "PFPOOL" line
/// (CPython prints it; MicroPython reads PFPOOL_OUT).
pub fn python_script(src: &str, input: &serde_json::Value, reduce: &str) -> String {
    // Sums, minimums, maximums and counts are reduced on the worker: one number comes back, not a
    // long list (a command's output is cut on the computers).
    let fold = match reduce {
        "sum" => "[sum(_r)]",
        "min" => "[min(_r)] if _r else []",
        "max" => "[max(_r)] if _r else []",
        "count" => "[len([1 for _v in _r if _v])]",
        _ => "_r",
    };
    format!(
        "import json\n{src}\n_c = json.loads({inp})\n_xs = range(_c['from'], _c['to'] + 1) if 'from' in _c else _c['items']\n_r = [f(_x) for _x in _xs]\nPFPOOL_OUT = {fold}\nprint('PFPOOL' + json.dumps(PFPOOL_OUT))\n",
        inp = serde_json::to_string(&input.to_string()).unwrap_or_default()
    )
}

/// The JavaScript for a browser's compute.js: f over the chunk.
pub fn js_wrapper(src: &str, reduce: &str) -> String {
    let fold = match reduce {
        "sum" => "var s = 0; for (var k = 0; k < out.length; k++) s += out[k]; return [s];",
        "min" => "return out.length ? [Math.min.apply(null, out)] : [];",
        "max" => "return out.length ? [Math.max.apply(null, out)] : [];",
        "count" => "var n = 0; for (var k = 0; k < out.length; k++) if (out[k]) n++; return [n];",
        _ => "return out;",
    };
    format!(
        "function (c) {{ var f = ({src}); var out = []; if (c.items) {{ for (var i = 0; i < c.items.length; i++) out.push(f(c.items[i])); }} else {{ for (var x = c.from; x <= c.to; x++) out.push(f(x)); }} {fold} }}"
    )
}

/// A worker's answer: JSON, or a "PFPOOL[...]" line in its output.
fn parse_out(text: &str) -> Option<serde_json::Value> {
    if let Some(line) = text.lines().rev().find(|l| l.starts_with("PFPOOL")) {
        return serde_json::from_str(&line["PFPOOL".len()..]).ok();
    }
    serde_json::from_str(text.trim()).ok()
}

#[derive(Deserialize)]
pub struct NewJob {
    #[serde(default)]
    pub name: String,
    /// "python" (default) or "js".
    #[serde(default)]
    pub lang: String,
    /// Python: defines f(x). JavaScript: a function (x) { … }.
    pub code: String,
    /// "1-1000000" (both ends included) …
    #[serde(default)]
    pub range: String,
    /// … or a list of items.
    #[serde(default)]
    pub items: Vec<serde_json::Value>,
    /// Numbers or items per chunk (0: chosen by the size).
    #[serde(default)]
    pub chunk: usize,
    /// "list" (default), "sum", "min", "max", "count".
    #[serde(default)]
    pub reduce: String,
    /// "all" (default), "computers", "devices".
    #[serde(default)]
    pub on: String,
}

pub fn create(r: NewJob, by: &str) -> Result<String, String> {
    let lang = match r.lang.trim().to_lowercase().as_str() {
        "" | "py" | "python" => "python",
        "js" | "javascript" => "js",
        l => return Err(format!("language {l}: python or js")),
    };
    let code = r.code.trim().to_string();
    if code.is_empty() || code.len() > 20_000 {
        return Err("the code: a function, up to 20 000 characters".into());
    }
    let defines_f = code.contains("def f(") || code.lines().any(|l| l.starts_with("f =") || l.starts_with("f="));
    if lang == "python" && !defines_f {
        return Err("Python: define f, e.g. def f(x): return x * x".into());
    }
    if lang == "js" && !code.starts_with("function") && !code.contains("=>") {
        return Err("JavaScript: a function, e.g. function (x) { return x * x; }".into());
    }
    let reduce = match r.reduce.trim() {
        "" | "list" => "list",
        "sum" => "sum",
        "min" => "min",
        "max" => "max",
        "count" => "count",
        x => return Err(format!("reduce {x}: list, sum, min, max or count")),
    };
    let on = match r.on.trim() {
        "" | "all" => "all",
        "computers" | "nodes" => "computers",
        "devices" => "devices",
        x => return Err(format!("on {x}: all, computers or devices")),
    };
    let mut chunks = vec![];
    if !r.range.trim().is_empty() {
        let (a, b) = r.range.trim().split_once('-').ok_or("range: FROM-TO, e.g. 1-1000000")?;
        let (a, b): (i64, i64) = (a.trim().parse().map_err(|_| "range: numbers")?, b.trim().parse().map_err(|_| "range: numbers")?);
        if b < a {
            return Err("range: the end is before the start".into());
        }
        let n = (b - a + 1) as usize;
        let size = if r.chunk > 0 { r.chunk } else { n.div_ceil(200).max(1) };
        let mut x = a;
        while x <= b {
            let to = (x + size as i64 - 1).min(b);
            chunks.push(serde_json::json!({ "from": x, "to": to }));
            x = to + 1;
            if chunks.len() > MAX_CHUNKS {
                return Err(format!("more than {MAX_CHUNKS} chunks: make chunk bigger"));
            }
        }
    } else if !r.items.is_empty() {
        if r.items.len() > 1_000_000 {
            return Err("at most 1 000 000 items".into());
        }
        let size = if r.chunk > 0 { r.chunk } else { r.items.len().div_ceil(200).max(1) };
        for c in r.items.chunks(size) {
            chunks.push(serde_json::json!({ "items": c }));
            if chunks.len() > MAX_CHUNKS {
                return Err(format!("more than {MAX_CHUNKS} chunks: make chunk bigger"));
            }
        }
    } else {
        return Err("what to compute over: range (1-1000000) or items".into());
    }
    let id = format!("p{:x}", rand::random::<u32>());
    let name = if r.name.trim().is_empty() { id.clone() } else { r.name.trim().chars().take(60).collect() };
    let job = Job {
        id: id.clone(),
        name,
        lang: lang.into(),
        src: code,
        reduce: reduce.into(),
        on: on.into(),
        by: by.into(),
        created: now(),
        finished: None,
        stopped: false,
        chunks: chunks
            .into_iter()
            .enumerate()
            .map(|(idx, input)| Chunk { idx, input, state: ChunkState::Waiting, tries: 0, out: None, given: vec![] })
            .collect(),
    };
    let mut j = jobs().lock().unwrap();
    if j.len() >= MAX_JOBS {
        // Drop the oldest finished job.
        if let Some(old) = j.values().filter(|x| x.finished.is_some() || x.stopped).min_by_key(|x| x.created).map(|x| x.id.clone()) {
            j.remove(&old);
        } else {
            return Err(format!("{MAX_JOBS} jobs are running already"));
        }
    }
    tracing::info!(job = %id, chunks = job.chunks.len(), lang, "pool job started");
    j.insert(id.clone(), job);
    Ok(id)
}

/// The next chunk for a worker that speaks `lang`; None: nothing for it.
/// `relay`: the worker is another farm; jobs that came from a farm are not passed on (no loops).
fn take(worker: &str, langs: &[&str], device: bool, relay: bool) -> Option<(String, String, String, serde_json::Value, String)> {
    let mut j = jobs().lock().unwrap();
    let now = now();
    let mut list: Vec<&mut Job> = j
        .values_mut()
        .filter(|x| x.finished.is_none() && !x.stopped && langs.contains(&x.lang.as_str()))
        .filter(|x| !(relay && x.by.starts_with("farm:")))
        .filter(|x| x.on == "all" || (device && x.on == "devices") || (!device && x.on == "computers"))
        .collect();
    list.sort_by_key(|x| x.created);
    for job in list {
        if let Some(c) = job.chunks.iter_mut().find(|c| c.state == ChunkState::Waiting) {
            c.tries += 1;
            c.state = ChunkState::Running { worker: worker.to_string(), since: now };
            let tid = format!("pool-{}-{}-{:x}", job.id, c.idx, rand::random::<u16>());
            c.given.push(tid.clone());
            return Some((tid, job.lang.clone(), job.src.clone(), c.input.clone(), job.reduce.clone()));
        }
    }
    None
}

/// A micro-agent asks for work: a compute.py / compute.js task, or None.
pub fn task_for_device(name: &str, caps: &[String]) -> Option<crate::micro::Task> {
    let mut langs = vec![];
    if caps.iter().any(|c| c == "compute.py") {
        langs.push("python");
    }
    if caps.iter().any(|c| c == "compute.js") {
        langs.push("js");
    }
    if langs.is_empty() {
        return None;
    }
    let (tid, lang, src, input, reduce) = take(&format!("📟 {name}"), &langs, true, false)?;
    Some(if lang == "python" {
        crate::micro::Task { id: tid, cap: "compute.py".into(), args: serde_json::json!({ "script": python_script(&src, &input, &reduce) }) }
    } else {
        crate::micro::Task { id: tid, cap: "compute.js".into(), args: serde_json::json!({ "fn": js_wrapper(&src, &reduce), "input": input }) }
    })
}

/// An answer for a pool chunk (from a device or a computer). Returns false: not a pool task.
pub fn answer(tid: &str, ok: bool, output: &str) -> bool {
    let Some(rest) = tid.strip_prefix("pool-") else { return false };
    let mut it = rest.splitn(3, '-');
    let (Some(job), Some(idx)) = (it.next(), it.next().and_then(|x| x.parse::<usize>().ok())) else { return true };
    let mut j = jobs().lock().unwrap();
    let Some(job) = j.get_mut(job) else { return true };
    let Some(c) = job.chunks.get_mut(idx) else { return true };
    if matches!(c.state, ChunkState::Done { .. }) || !c.given.iter().any(|g| g == tid) {
        return true; // a late duplicate: the first answer won
    }
    let (worker, since) = match &c.state {
        ChunkState::Running { worker, since } => (worker.clone(), *since),
        _ => ("?".into(), now()),
    };
    match (ok, parse_out(output)) {
        (true, Some(v)) => {
            c.out = Some(v);
            c.state = ChunkState::Done { worker, secs: now().saturating_sub(since) };
        }
        _ => {
            let why: String = output.lines().rev().take(3).collect::<Vec<_>>().join(" | ").chars().take(300).collect();
            if c.tries >= MAX_TRIES {
                c.state = ChunkState::Failed { error: why };
            } else {
                tracing::info!(job = %job.id, chunk = idx, %worker, "pool chunk failed, it goes to another worker: {why}");
                c.state = ChunkState::Waiting;
            }
        }
    }
    if job.chunks.iter().all(|c| matches!(c.state, ChunkState::Done { .. } | ChunkState::Failed { .. })) && job.finished.is_none() {
        job.finished = Some(now());
        tracing::info!(job = %job.id, "pool job finished");
    }
    true
}

/// Farm computers that take Python chunks: Linux, active, commands allowed.
fn computers(st: &AppState) -> Vec<(String, String, u32)> {
    let live = st.live.lock().unwrap().clone();
    let now = now();
    st.db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.status == pf_proto::NodeStatus::Active && n.host.is_none() && !n.asleep)
        .filter(|n| n.passport.os.is_empty() || n.passport.os.to_lowercase().contains("linux"))
        .filter(|n| now.saturating_sub(n.last_seen.unwrap_or(0)) < 60)
        .filter(|n| live.get(&n.node_id).is_some_and(|l| l.1))
        .map(|n| (n.node_id, n.name, n.passport.cpu_threads.clamp(1, 16)))
        .collect()
}

/// Every second: chunks to idle computer threads, answers back from the computers, stragglers
/// to others.
pub async fn sweeper(st: Shared) {
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        if jobs().lock().unwrap().values().all(|j| j.finished.is_some() || j.stopped) {
            continue;
        }
        // Answers from the computers.
        let done: Vec<pf_proto::ExecResult> = {
            let mut d = st.exec_done.lock().unwrap();
            let ids: Vec<String> = d.keys().filter(|k| k.starts_with("pool-")).cloned().collect();
            ids.into_iter().filter_map(|k| d.remove(&k)).collect()
        };
        for r in done {
            answer(&r.id, r.code == 0, &r.output);
        }
        // Stragglers go back to the queue.
        {
            let mut j = jobs().lock().unwrap();
            let now = now();
            for job in j.values_mut().filter(|x| x.finished.is_none() && !x.stopped) {
                for c in job.chunks.iter_mut() {
                    if let ChunkState::Running { since, .. } = c.state {
                        if now.saturating_sub(since) > CHUNK_TIMEOUT {
                            c.state = if c.tries >= MAX_TRIES { ChunkState::Failed { error: "no answer in time".into() } } else { ChunkState::Waiting };
                        }
                    }
                }
                if job.chunks.iter().all(|c| matches!(c.state, ChunkState::Done { .. } | ChunkState::Failed { .. })) {
                    job.finished = Some(now);
                }
            }
        }
        // Computers: up to one chunk per thread at a time.
        let busy: HashMap<String, usize> = {
            let j = jobs().lock().unwrap();
            let mut m = HashMap::new();
            for job in j.values() {
                for c in &job.chunks {
                    if let ChunkState::Running { worker, .. } = &c.state {
                        *m.entry(worker.clone()).or_insert(0) += 1;
                    }
                }
            }
            m
        };
        for (node_id, name, threads) in computers(&st) {
            let worker = format!("🖥 {name}");
            let mut free = (threads as usize).saturating_sub(*busy.get(&worker).unwrap_or(&0));
            while free > 0 {
                let Some((tid, _, src, input, reduce)) = take(&worker, &["python"], false, false) else { break };
                let script = python_script(&src, &input, &reduce);
                let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, script.as_bytes());
                // Lowest priority, as nobody: the computer's own apps come first.
                let command = format!(
                    "printf '%s' '{b64}' | base64 -d > /tmp/{tid}.py && chmod 644 /tmp/{tid}.py && (command -v python3 >/dev/null || {{ echo 'no python3 on this computer'; exit 3; }}) && if [ \"$(id -u)\" = 0 ] && command -v setpriv >/dev/null; then nice -n 19 setpriv --reuid=65534 --regid=65534 --clear-groups python3 /tmp/{tid}.py; else nice -n 19 python3 /tmp/{tid}.py; fi; r=$?; rm -f /tmp/{tid}.py; exit $r"
                );
                st.exec_queue.lock().unwrap().entry(node_id.clone()).or_default().push(pf_proto::ExecRequest { id: tid, command });
                free -= 1;
            }
        }
        // Other farms as one computer each: a chunk becomes a job there, spread over its computers.
        refresh_power(&st).await;
        let me = crate::farms::own_name(&st);
        for l in farm_computers(&st) {
            let Some((threads, js)) = farm_power().lock().unwrap().get(&l.name).map(|p| (p.0, p.1)) else { continue };
            if threads == 0 {
                continue;
            }
            let worker = format!("🏝 {}", l.name);
            let mut free = (threads as usize).min(FARM_SLOTS).saturating_sub(*busy.get(&worker).unwrap_or(&0));
            let langs: &[&str] = if js { &["python", "js"] } else { &["python"] };
            while free > 0 {
                let Some((tid, lang, src, input, reduce)) = take(&worker, langs, false, true) else { break };
                tokio::spawn(relay(l.clone(), me.clone(), tid, lang, src, input, reduce, threads));
                free -= 1;
            }
        }
    }
}

/// At most this many chunks at a time on one other farm (each is a whole job there).
const FARM_SLOTS: usize = 8;

/// Linked farms switched to "as one computer" (only with the admin level there).
fn farm_computers(st: &AppState) -> Vec<crate::farms::FarmLink> {
    st.settings.read().unwrap().links.iter().filter(|l| l.computer && l.role == "admin").cloned().collect()
}

/// A farm-computer's power: (threads, runs JavaScript, checked at).
type Power = Mutex<HashMap<String, (u32, bool, u64)>>;

fn farm_power() -> &'static Power {
    static P: OnceLock<Power> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// Asks each farm-computer for its power every 30 seconds.
pub async fn refresh_power(st: &AppState) {
    let links = farm_computers(st);
    let names: Vec<String> = links.iter().map(|l| l.name.clone()).collect();
    farm_power().lock().unwrap().retain(|n, _| names.contains(n));
    let now = now();
    for l in links {
        if farm_power().lock().unwrap().get(&l.name).is_some_and(|p| now.saturating_sub(p.2) < 30) {
            continue;
        }
        let power = async {
            let c = crate::farms::client(&l.ca_pem).ok()?;
            let v: serde_json::Value = c
                .get(format!("{}/api/v1/farm-summary", l.url))
                .bearer_auth(&l.key)
                .timeout(std::time::Duration::from_secs(8))
                .send()
                .await
                .ok()?
                .json()
                .await
                .ok()?;
            let p = &v["pool"];
            let threads = p["computer_threads"].as_u64().unwrap_or(0) + p["device_threads"].as_u64().unwrap_or(0);
            Some((threads.min(512) as u32, p["devices_js"].as_u64().unwrap_or(0) > 0))
        }
        .await
        .unwrap_or((0, false));
        farm_power().lock().unwrap().insert(l.name.clone(), (power.0, power.1, now));
    }
}

/// This farm's own computer threads (the share of a split it keeps).
pub fn local_threads(st: &AppState) -> u32 {
    computers(st).iter().map(|c| c.2).sum::<u32>().max(1)
}

/// The farms working as one computer of this one, with their power (threads), for /split.
pub fn farm_shares(st: &AppState) -> Vec<(crate::farms::FarmLink, u32)> {
    let p = farm_power().lock().unwrap().clone();
    farm_computers(st).into_iter().filter_map(|l| p.get(&l.name).map(|x| x.0).filter(|t| *t > 0).map(|t| (l, t))).collect()
}

/// The farm-computers and their threads, for the capacity line.
pub fn farm_threads() -> Vec<(String, u32)> {
    farm_power().lock().unwrap().iter().map(|(n, p)| (n.clone(), p.0)).collect()
}

/// One chunk on another farm: a job there, split over its own computers; its result comes back
/// as this chunk's answer.
#[allow(clippy::too_many_arguments)]
async fn relay(l: crate::farms::FarmLink, me: String, tid: String, lang: String, src: String, input: serde_json::Value, reduce: String, threads: u32) {
    let res: Result<serde_json::Value, String> = async {
        let c = crate::farms::client(&l.ca_pem).map_err(|e| e.to_string())?;
        let n = match (input["from"].as_i64(), input["to"].as_i64(), input["items"].as_array()) {
            (Some(a), Some(b), _) => (b - a + 1).max(1) as usize,
            (_, _, Some(i)) => i.len().max(1),
            _ => 1,
        };
        let mut body = serde_json::json!({
            "name": format!("{me} · {tid}").chars().take(60).collect::<String>(), "lang": lang, "code": src, "reduce": reduce,
            "chunk": n.div_ceil(threads.max(1) as usize).max(1),
        });
        match (input["from"].as_i64(), input["to"].as_i64()) {
            (Some(a), Some(b)) => body["range"] = serde_json::json!(format!("{a}-{b}")),
            _ => body["items"] = input["items"].clone(),
        }
        let r =
            c.post(format!("{}/api/v1/pool", l.url)).bearer_auth(&l.key).json(&body).send().await.map_err(|e| format!("{} does not answer: {e}", l.name))?;
        let status = r.status();
        let v: serde_json::Value = r.json().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("{}: {}", l.name, v["error"].as_str().unwrap_or(status.as_str())));
        }
        let id = v["id"].as_str().ok_or("no job id")?.to_string();
        let until = now() + CHUNK_TIMEOUT - 10;
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            if now() > until {
                let _ = c.delete(format!("{}/api/v1/pool/{id}", l.url)).bearer_auth(&l.key).send().await;
                return Err(format!("{}: no answer in time", l.name));
            }
            let Ok(r) = c.get(format!("{}/api/v1/pool/{id}", l.url)).bearer_auth(&l.key).send().await else { continue };
            let s: serde_json::Value = r.json().await.unwrap_or_default();
            if s["stopped"].as_bool() == Some(true) {
                return Err(format!("{}: the job was stopped there", l.name));
            }
            if s["finished"].is_u64() {
                if s["failed"].as_u64().unwrap_or(0) > 0 {
                    return Err(format!("{}: {}", l.name, s["errors"]));
                }
                return Ok(s["result"].clone());
            }
        }
    }
    .await;
    match res {
        Ok(v) => answer(&tid, true, &format!("PFPOOL{v}")),
        Err(e) => answer(&tid, false, &e),
    };
}

// ---------- results and views ----------

fn combine(job: &Job) -> serde_json::Value {
    let mut all: Vec<serde_json::Value> = vec![];
    for c in &job.chunks {
        match &c.out {
            Some(serde_json::Value::Array(a)) => all.extend(a.iter().cloned()),
            Some(v) => all.push(v.clone()),
            None => {}
        }
    }
    let nums = || all.iter().filter_map(|v| v.as_f64());
    let int = |x: f64| if x.fract() == 0.0 && x.abs() < 9e15 { serde_json::json!(x as i64) } else { serde_json::json!(x) };
    match job.reduce.as_str() {
        "sum" => {
            // Exact for integers (i128), then floats.
            if all.iter().all(|v| v.is_i64() || v.is_u64()) {
                let s: i128 = all.iter().map(|v| v.as_i64().map(|x| x as i128).unwrap_or_else(|| v.as_u64().unwrap_or(0) as i128)).sum();
                serde_json::json!(s.to_string().parse::<i64>().map(serde_json::Value::from).unwrap_or(serde_json::Value::String(s.to_string())))
            } else {
                int(nums().sum())
            }
        }
        "min" => nums().reduce(f64::min).map(int).unwrap_or(serde_json::Value::Null),
        "max" => nums().reduce(f64::max).map(int).unwrap_or(serde_json::Value::Null),
        // Workers count their own part: the counts add up.
        "count" => serde_json::json!(all.iter().filter_map(|v| v.as_u64()).sum::<u64>()),
        _ => {
            let n = all.len();
            if n > 10_000 {
                serde_json::json!({ "first_10000": &all[..10_000], "total": n })
            } else {
                serde_json::Value::Array(all)
            }
        }
    }
}

#[derive(Serialize)]
pub struct Summary {
    #[serde(flatten)]
    job: Job,
    chunks: usize,
    done: usize,
    failed: usize,
    running: usize,
    /// Who computed how many chunks, and their seconds.
    workers: BTreeMap<String, (usize, u64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    errors: Vec<String>,
}

fn summary(job: &Job, with_result: bool) -> Summary {
    let mut workers = BTreeMap::new();
    let (mut done, mut failed, mut running) = (0, 0, 0);
    let mut errors = vec![];
    for c in &job.chunks {
        match &c.state {
            ChunkState::Done { worker, secs } => {
                done += 1;
                let e = workers.entry(worker.clone()).or_insert((0, 0));
                e.0 += 1;
                e.1 += secs;
            }
            ChunkState::Failed { error } => {
                failed += 1;
                if errors.len() < 5 {
                    errors.push(format!("#{}: {error}", c.idx));
                }
            }
            ChunkState::Running { .. } => running += 1,
            ChunkState::Waiting => {}
        }
    }
    Summary {
        chunks: job.chunks.len(),
        done,
        failed,
        running,
        workers,
        result: (with_result && job.finished.is_some()).then(|| combine(job)),
        errors,
        job: job.clone(),
    }
}

#[derive(Serialize)]
pub struct Capacity {
    /// Other farms working as one computer each: name and threads.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    farms: Vec<(String, u32)>,
    computers: usize,
    computer_threads: u32,
    devices: usize,
    device_threads: u64,
    devices_py: usize,
    devices_js: usize,
}

pub fn capacity(st: &AppState) -> Capacity {
    let comps = computers(st);
    let devs: Vec<_> = crate::micro::online_with(st, &["compute.py", "compute.js"]);
    Capacity {
        farms: farm_threads(),
        computers: comps.len(),
        computer_threads: comps.iter().map(|c| c.2).sum(),
        devices: devs.len(),
        device_threads: devs.iter().map(|d| d.2.max(1)).sum(),
        devices_py: devs.iter().filter(|d| d.1.iter().any(|c| c == "compute.py")).count(),
        devices_js: devs.iter().filter(|d| d.1.iter().any(|c| c == "compute.js")).count(),
    }
}

pub async fn api_list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    crate::run::compute_caller(&st, &headers)?;
    let mut list: Vec<Summary> = jobs().lock().unwrap().values().map(|j| summary(j, false)).collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.job.created));
    Ok(Json(serde_json::json!({ "capacity": capacity(&st), "jobs": list })))
}

pub async fn api_get(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<Summary> {
    crate::run::compute_caller(&st, &headers)?;
    jobs().lock().unwrap().get(&id).map(|j| Json(summary(j, true))).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such pool job"))
}

pub async fn api_create(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NewJob>) -> ApiResult<serde_json::Value> {
    let caller = crate::run::compute_caller(&st, &headers)?;
    let by = if caller.starts_with("key:") { caller } else { accounts::who(&st, &headers).map(|w| w.0).unwrap_or_else(|| "owner".into()) };
    let id = create(r, &by).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(Json(serde_json::json!({ "id": id })))
}

pub async fn api_stop(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, AppError> {
    crate::run::compute_caller(&st, &headers)?;
    let mut j = jobs().lock().unwrap();
    let job = j.get_mut(&id).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such pool job"))?;
    job.stopped = true;
    Ok(StatusCode::NO_CONTENT)
}

fn cap_text(st: &AppState, ru: bool) -> String {
    let c = capacity(st);
    if ru {
        format!(
            "⚡ Общий пул: компьютеров {} ({} потоков) + малых устройств {} (~{} потоков; Python {}, браузеров {})",
            c.computers, c.computer_threads, c.devices, c.device_threads, c.devices_py, c.devices_js
        )
    } else {
        format!(
            "⚡ Common pool: {} computers ({} threads) + {} small devices (~{} threads; Python {}, browsers {})",
            c.computers, c.computer_threads, c.devices, c.device_threads, c.devices_py, c.devices_js
        )
    }
}

fn line(s: &Summary, ru: bool) -> String {
    let state = if s.job.stopped {
        if ru { "остановлено" } else { "stopped" }.to_string()
    } else if s.job.finished.is_some() {
        if ru { "готово" } else { "done" }.to_string()
    } else if ru {
        format!("идёт, {} в работе", s.running)
    } else {
        format!("running, {} in progress", s.running)
    };
    format!(
        "{} «{}» {}: {}/{} {}{}",
        s.job.id,
        s.job.name,
        s.job.lang,
        s.done,
        s.chunks,
        state,
        if s.failed > 0 { format!(", ❌ {}", s.failed) } else { String::new() }
    )
}

/// "/pool", "/pool run [py|js] range=1-1000 [chunk=N] [sum|min|max|count|list] [on=all|computers|devices] CODE", "/pool ID", "/pool stop ID".
pub fn command(st: &AppState, args: &[&str], raw: &str, ru: bool, by: &str) -> String {
    match args.first().copied().unwrap_or("") {
        "" | "list" => {
            let mut out = cap_text(st, ru);
            let mut list: Vec<Summary> = jobs().lock().unwrap().values().map(|j| summary(j, false)).collect();
            list.sort_by_key(|s| std::cmp::Reverse(s.job.created));
            for s in list.iter().take(10) {
                out.push('\n');
                out.push_str(&line(s, ru));
            }
            out.push_str(if ru {
                "\nЗапуск: /pool run py range=1-1000000 sum def f(x): return x * x\nили js: /pool run js range=1-1000 list function (x) { return x * 2; }"
            } else {
                "\nRun: /pool run py range=1-1000000 sum def f(x): return x * x\nor js: /pool run js range=1-1000 list function (x) { return x * 2; }"
            });
            out
        }
        "run" => {
            // Options first, then the code: everything from the first word that is not an option.
            let mut r = NewJob {
                name: String::new(),
                lang: String::new(),
                code: String::new(),
                range: String::new(),
                items: vec![],
                chunk: 0,
                reduce: String::new(),
                on: String::new(),
            };
            let after_run = raw.split_once("run").map(|x| x.1).unwrap_or("").trim_start();
            let mut rest = after_run;
            loop {
                let w = rest.split_whitespace().next().unwrap_or("");
                let used = if matches!(w, "py" | "python" | "js" | "javascript") {
                    r.lang = w.into();
                    true
                } else if matches!(w, "sum" | "min" | "max" | "count" | "list") {
                    r.reduce = w.into();
                    true
                } else if let Some(v) = w.strip_prefix("range=") {
                    r.range = v.into();
                    true
                } else if let Some(v) = w.strip_prefix("chunk=") {
                    r.chunk = v.parse().unwrap_or(0);
                    true
                } else if let Some(v) = w.strip_prefix("on=") {
                    r.on = v.into();
                    true
                } else if let Some(v) = w.strip_prefix("name=") {
                    r.name = v.into();
                    true
                } else if let Some(v) = w.strip_prefix("items=") {
                    r.items = v
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(|s| s.parse::<f64>().map(serde_json::Value::from).unwrap_or_else(|_| serde_json::Value::String(s.into())))
                        .collect();
                    true
                } else {
                    false
                };
                if !used || w.is_empty() {
                    break;
                }
                rest = rest[rest.find(w).unwrap_or(0) + w.len()..].trim_start();
            }
            r.code = rest.to_string();
            match create(r, by) {
                Ok(id) => {
                    if ru {
                        format!("⚡ Задача {id} в пуле. Ход: /pool {id}\n{}", cap_text(st, ru))
                    } else {
                        format!("⚡ Job {id} is in the pool. Progress: /pool {id}\n{}", cap_text(st, ru))
                    }
                }
                Err(e) => format!("❌ {e}"),
            }
        }
        "stop" => {
            let id = args.get(1).copied().unwrap_or("");
            match jobs().lock().unwrap().get_mut(id) {
                Some(j) => {
                    j.stopped = true;
                    if ru {
                        format!("⏹ {id} остановлена")
                    } else {
                        format!("⏹ {id} stopped")
                    }
                }
                None => {
                    if ru {
                        format!("❌ Нет задачи {id}")
                    } else {
                        format!("❌ No job {id}")
                    }
                }
            }
        }
        id => match jobs().lock().unwrap().get(id) {
            Some(j) => {
                let s = summary(j, true);
                let mut out = line(&s, ru);
                for (w, (n, secs)) in &s.workers {
                    out.push_str(&format!("\n  {w}: {n} ({secs} s)"));
                }
                if let Some(r) = &s.result {
                    let t = r.to_string();
                    out.push_str(&format!("\n{} {}", if ru { "Результат:" } else { "Result:" }, if t.len() > 1500 { format!("{}…", &t[..1500]) } else { t }));
                }
                for e in &s.errors {
                    out.push_str(&format!("\n❌ {e}"));
                }
                out
            }
            None => {
                if ru {
                    format!("❌ Нет задачи {id}: /pool")
                } else {
                    format!("❌ No job {id}: /pool")
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_answers_and_sums() {
        let id = create(
            NewJob {
                name: "t".into(),
                lang: "py".into(),
                code: "def f(x): return x".into(),
                range: "1-1000".into(),
                items: vec![],
                chunk: 300,
                reduce: "sum".into(),
                on: "devices".into(),
            },
            "t",
        )
        .unwrap();
        let caps = vec!["compute.py".to_string()];
        let mut given = vec![];
        while let Some(t) = task_for_device("d1", &caps) {
            assert!(t.args["script"].as_str().unwrap().contains("def f(x)"));
            given.push(t);
        }
        assert_eq!(given.len(), 4, "1-300, 301-600, 601-900, 901-1000");
        // A failed chunk goes back and is taken again.
        assert!(answer(&given[0].id, false, "boom"));
        let again = task_for_device("d2", &caps).unwrap();
        for t in given.iter().skip(1).chain(std::iter::once(&again)) {
            let c: serde_json::Value = serde_json::from_str(
                t.args["script"]
                    .as_str()
                    .unwrap()
                    .lines()
                    .find(|l| l.starts_with("_c = "))
                    .unwrap()
                    .trim_start_matches("_c = json.loads(")
                    .trim_end_matches(')'),
            )
            .unwrap();
            let c: serde_json::Value = serde_json::from_str(c.as_str().unwrap()).unwrap();
            let v: Vec<i64> = (c["from"].as_i64().unwrap()..=c["to"].as_i64().unwrap()).collect();
            answer(&t.id, true, &format!("noise\nPFPOOL{}", serde_json::to_string(&v).unwrap()));
        }
        // A late answer from the first try does not count twice.
        answer(&given[0].id, true, "PFPOOL[1000000]");
        let j = jobs().lock().unwrap();
        let s = summary(&j[&id], true);
        assert_eq!(s.done, 4);
        assert_eq!(s.result, Some(serde_json::json!(500500)));
        assert!(s.workers.contains_key("📟 d2"));
    }

    #[test]
    fn checks_and_wrappers() {
        assert!(create(
            NewJob {
                name: String::new(),
                lang: "py".into(),
                code: "print(1)".into(),
                range: "1-2".into(),
                items: vec![],
                chunk: 0,
                reduce: String::new(),
                on: String::new()
            },
            "t"
        )
        .is_err());
        assert!(create(
            NewJob {
                name: String::new(),
                lang: "cobol".into(),
                code: "x".into(),
                range: "1-2".into(),
                items: vec![],
                chunk: 0,
                reduce: String::new(),
                on: String::new()
            },
            "t"
        )
        .is_err());
        assert!(js_wrapper("function (x) { return x; }", "sum").contains("return [s];"));
        assert_eq!(parse_out("[1,2]"), Some(serde_json::json!([1, 2])));
        assert!(python_script("def f(x): return x", &serde_json::json!({"from": 1, "to": 3}), "sum").contains("PFPOOL_OUT = [sum(_r)]"));
    }
}
