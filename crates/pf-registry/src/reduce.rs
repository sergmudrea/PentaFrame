//! PentaFrame Engines, stage 2: jobs cut into pieces (map), the pieces' answers joined (reduce)
//! and the result checked by another computer (verify).
//!
//! The queue is the farm's own, with what NATS JetStream would give here and no extra server:
//! - durable: every job and every piece is kept on disk; after a restart pieces that were
//!   being worked on go back in line (at least once; a piece's answer is kept by its id, so a
//!   second answer replaces the first, never doubles it);
//! - acknowledged: a piece is done only when its answer came back whole (and, for JSON recipes,
//!   parsed); a computer that fails or does not answer in time is skipped for that piece and
//!   the piece goes to another, at most 3 deliveries;
//! - fair and bounded: pieces fill only the free places of the computers that have the model,
//!   so a job does not crowd out people's own requests to /v1.
//!
//! Recipes are YAML files (recipes/ in the repository, built in), not code.

use crate::*;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use std::time::Duration;

const MAX_DELIVERIES: u32 = 3;
const TASK_TIMEOUT: Duration = Duration::from_secs(300);

// ---------- recipes ----------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Step {
    #[serde(default)]
    pub template: String,
    #[serde(default)]
    pub json: bool,
    #[serde(default)]
    pub system: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReduceStep {
    /// "llm": a model joins the answers; "merge": code merges JSON (no model).
    pub kind: String,
    #[serde(default)]
    pub system: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VerifyStep {
    #[serde(default)]
    pub checklist: Vec<String>,
    #[serde(default)]
    pub system: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Recipe {
    pub name: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub about_en: String,
    /// "text" (one document cut into pieces) or "files" (a piece per file).
    #[serde(default)]
    pub input: String,
    #[serde(default)]
    pub chunk_tokens: usize,
    #[serde(default)]
    pub overlap: f32,
    #[serde(default)]
    pub output_schema: Option<Value>,
    pub map: Step,
    pub reduce: ReduceStep,
    #[serde(default)]
    pub verify: VerifyStep,
}

const BUILT_IN: &[&str] = &[include_str!("../../../recipes/split-summarize.yaml"), include_str!("../../../recipes/extract-merge.yaml")];

pub fn recipes() -> &'static Vec<Recipe> {
    static R: OnceLock<Vec<Recipe>> = OnceLock::new();
    R.get_or_init(|| BUILT_IN.iter().map(|y| serde_yaml::from_str(y).expect("built-in recipe")).collect())
}

fn recipe(name: &str) -> Option<&'static Recipe> {
    recipes().iter().find(|r| r.name == name)
}

// ---------- cutting and checking ----------

/// About 4 characters a token: no tokenizer is needed to keep pieces well inside a context.
pub fn chunks(text: &str, tokens: usize, overlap: f32) -> Vec<String> {
    let size = (tokens.max(64) * 4).max(256);
    let over = ((size as f32) * overlap.clamp(0.0, 0.5)) as usize;
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= size {
        return if text.trim().is_empty() { vec![] } else { vec![text.trim().to_string()] };
    }
    let mut out = vec![];
    let mut start = 0;
    while start < chars.len() {
        let mut end = (start + size).min(chars.len());
        // End on a paragraph or a sentence when one is near.
        if end < chars.len() {
            let window = &chars[start + size / 2..end];
            if let Some(p) = window.iter().rposition(|c| *c == '\n').or_else(|| window.iter().rposition(|c| matches!(c, '.' | '!' | '?'))) {
                end = start + size / 2 + p + 1;
            }
        }
        out.push(chars[start..end].iter().collect::<String>().trim().to_string());
        if end >= chars.len() {
            break;
        }
        start = end.saturating_sub(over).max(start + 1);
    }
    out.retain(|c| !c.is_empty());
    out
}

/// The JSON in a model's answer (```json fences and words around it are dropped).
pub fn json_in(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    let (a, b) = (t.find(['{', '['])?, t.rfind(['}', ']'])?);
    (b > a).then(|| serde_json::from_str(&t[a..=b]).ok()).flatten()
}

/// The JSON Schema subset recipes use: type, required, properties, items.
pub fn schema_errors(v: &Value, schema: &Value, path: &str) -> Vec<String> {
    let mut e = vec![];
    let ty = schema["type"].as_str().unwrap_or("");
    let ok = match ty {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64(),
        "boolean" => v.is_boolean(),
        _ => true,
    };
    if !ok {
        e.push(format!("{}: should be {ty}", if path.is_empty() { "the answer" } else { path }));
        return e;
    }
    if let Some(req) = schema["required"].as_array() {
        for k in req.iter().filter_map(|k| k.as_str()) {
            if v.get(k).is_none_or(|x| x.is_null()) {
                e.push(format!("{path}.{k}: missing"));
            }
        }
    }
    if let (Some(props), Some(obj)) = (schema["properties"].as_object(), v.as_object()) {
        for (k, s) in props {
            if let Some(x) = obj.get(k).filter(|x| !x.is_null()) {
                e.extend(schema_errors(x, s, &format!("{path}.{k}")));
            }
        }
    }
    if let (Some(items), Some(arr)) = (schema.get("items"), v.as_array()) {
        for (i, x) in arr.iter().enumerate().take(500) {
            e.extend(schema_errors(x, items, &format!("{path}[{i}]")));
        }
    }
    e
}

/// Merges the pieces' JSON by code: arrays joined (identical items once), other values from
/// the first piece that has them.
pub fn merge(parts: &[Value]) -> Value {
    let mut out = serde_json::Map::new();
    for p in parts {
        let Some(o) = p.as_object() else { continue };
        for (k, v) in o {
            match (out.get_mut(k), v) {
                (Some(Value::Array(a)), Value::Array(b)) => {
                    for x in b {
                        if !a.contains(x) {
                            a.push(x.clone());
                        }
                    }
                }
                (None, v) => {
                    out.insert(k.clone(), v.clone());
                }
                _ => {}
            }
        }
    }
    Value::Object(out)
}

fn fill(t: &str, vars: &[(&str, &str)]) -> String {
    let mut s = t.to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

// ---------- jobs ----------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Task {
    /// The message of the spec ("job_id", "task_id", "recipe", "step", "model", "requires",
    /// "input.text_ref", "prompt_template", "output_schema", "timeout_s", "attempt").
    pub task_id: String,
    pub step: String,
    /// blob://<job>/chunk-007: the piece is kept in the job's folder, not in the message.
    pub text_ref: String,
    /// The file's name for "files" recipes.
    #[serde(default)]
    pub name: String,
    /// "queued", "running", "done", "failed".
    pub state: String,
    pub attempt: u32,
    #[serde(default)]
    pub node: String,
    #[serde(default)]
    pub skip: Vec<String>,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub json: Option<Value>,
    #[serde(default)]
    pub problems: Vec<String>,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub started: u64,
    #[serde(default)]
    pub secs: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Job {
    pub job_id: String,
    pub recipe: String,
    pub model: String,
    pub by: String,
    pub created: u64,
    /// "map", "reduce", "verify", "done", "failed", "stopped".
    pub state: String,
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub result: Option<Value>,
    /// None until checked; false: the check found problems (they are in `notes`).
    #[serde(default)]
    pub verified: Option<bool>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub reduce_node: String,
    #[serde(default)]
    pub verify_node: String,
    #[serde(default)]
    pub map_secs: f64,
    #[serde(default)]
    pub total_secs: f64,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub input_chars: usize,
    /// Reductions so far (a failed check gets one more, with the checker's remarks).
    #[serde(default)]
    pub rounds: u32,
    #[serde(skip)]
    started_at: Option<std::time::Instant>,
}

fn jobs() -> &'static Mutex<BTreeMap<String, Job>> {
    static J: OnceLock<Mutex<BTreeMap<String, Job>>> = OnceLock::new();
    J.get_or_init(Default::default)
}

/// Pieces in flight now (so the dispatcher does not send one twice).
fn busy() -> &'static Mutex<HashMap<String, ()>> {
    static B: OnceLock<Mutex<HashMap<String, ()>>> = OnceLock::new();
    B.get_or_init(Default::default)
}

fn dir(st: &AppState) -> std::path::PathBuf {
    files::root(st).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("engines").join("jobs")
}

fn save(st: &AppState, j: &Job) {
    let d = dir(st).join(&j.job_id);
    if std::fs::create_dir_all(&d).is_ok() {
        let tmp = d.join("job.json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec(j).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, d.join("job.json"));
        }
    }
}

fn piece(st: &AppState, r: &str) -> String {
    let rel = r.trim_start_matches("blob://");
    if rel.contains("..") {
        return String::new();
    }
    std::fs::read_to_string(dir(st).join(rel)).unwrap_or_default()
}

// ---------- the queue survives a change of the farm's main computer ----------
//
// The leader copies each job (its state and its pieces) into the cluster, one Secret per job,
// when it changes; a control computer that becomes leader writes them back to its disk and
// takes the queue over. A Secret holds at most 1 MiB: a bigger job survives a restart, not a
// change of leader, and the log says so.

/// The most a job may weigh to be copied into the cluster.
pub const REPLICA_MAX: usize = 900 * 1024;

fn replicated() -> &'static Mutex<HashMap<String, u64>> {
    static R: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

fn fingerprint(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

/// A job's files as (name, text): job.json and its pieces.
pub fn job_files(st: &AppState, id: &str) -> Vec<(String, String)> {
    let d = dir(st).join(id);
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let ok_name = !name.ends_with(".tmp") && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if ok_name && e.path().is_file() {
                if let Ok(t) = std::fs::read_to_string(e.path()) {
                    out.push((name, t));
                }
            }
        }
    }
    out.sort();
    out
}

/// Jobs changed since they were last copied, with their files (too big ones only logged).
pub fn to_replicate(st: &AppState) -> Vec<(String, Vec<(String, String)>)> {
    let ids: Vec<String> = jobs().lock().unwrap().keys().cloned().collect();
    let mut out = vec![];
    for id in ids {
        let files = job_files(st, &id);
        if files.is_empty() {
            continue;
        }
        let size: usize = files.iter().map(|(k, v)| k.len() + v.len()).sum();
        let fp = fingerprint(serde_json::to_string(&files).unwrap_or_default().as_bytes());
        if replicated().lock().unwrap().get(&id) == Some(&fp) {
            continue;
        }
        if size > REPLICA_MAX {
            tracing::warn!(job = %id, size, "job too big to copy into the cluster: it survives a restart, not a change of the main computer");
            replicated().lock().unwrap().insert(id, fp);
            continue;
        }
        out.push((id, files));
    }
    out
}

pub fn mark_replicated(st: &AppState, id: &str) {
    let files = job_files(st, id);
    replicated().lock().unwrap().insert(id.to_string(), fingerprint(serde_json::to_string(&files).unwrap_or_default().as_bytes()));
}

/// A new leader: the jobs copied in the cluster onto this disk, then into the queue.
pub fn take_over(st: &AppState, copies: Vec<(String, Vec<(String, String)>)>) -> usize {
    let mut n = 0;
    for (id, files) in copies {
        if id.contains(['/', '.']) || !id.starts_with("j-") {
            continue;
        }
        let d = dir(st).join(&id);
        if std::fs::create_dir_all(&d).is_err() {
            continue;
        }
        for (name, text) in &files {
            if name.contains('/') || name.starts_with('.') {
                continue;
            }
            let _ = std::fs::write(d.join(name), text);
        }
        replicated().lock().unwrap().insert(id.clone(), fingerprint(serde_json::to_string(&files).unwrap_or_default().as_bytes()));
        n += 1;
    }
    restore(st);
    n
}

/// At start: the jobs on disk come back; pieces that were in flight go back in line.
pub fn restore(st: &AppState) {
    let Ok(rd) = std::fs::read_dir(dir(st)) else { return };
    let mut g = jobs().lock().unwrap();
    for e in rd.flatten() {
        let Ok(b) = std::fs::read(e.path().join("job.json")) else { continue };
        let Ok(mut j) = serde_json::from_slice::<Job>(&b) else { continue };
        let mut back = 0;
        for t in j.tasks.iter_mut().filter(|t| t.state == "running") {
            t.state = "queued".into();
            back += 1;
        }
        if matches!(j.state.as_str(), "reduce" | "verify") {
            // Joined again from the kept answers.
            j.state = "map".into();
        }
        if back > 0 {
            tracing::info!(job = %j.job_id, back, "job pieces back in line after a restart");
        }
        g.insert(j.job_id.clone(), j);
    }
}

fn new_id() -> String {
    let secs = now();
    let days = secs / 86400;
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("j-{y:04}{m:02}{d:02}-{}", random_hex(3))
}

/// Starts a job: the input is cut (or a piece per file), the pieces kept on disk and queued.
pub fn start(st: &AppState, recipe_name: &str, model: &str, inputs: Vec<(String, String)>, by: &str) -> Result<Job, String> {
    let r =
        recipe(recipe_name).ok_or_else(|| format!("no recipe {recipe_name}: {}", recipes().iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ")))?;
    if !st.settings.read().unwrap().engines.models.iter().any(|m| m.name == model) {
        return Err(format!("no model {model} in the farm's store"));
    }
    let mut pieces: Vec<(String, String)> = vec![];
    for (name, text) in &inputs {
        if r.input == "files" {
            for (i, c) in chunks(text, r.chunk_tokens, 0.0).into_iter().enumerate() {
                pieces.push((if i == 0 { name.clone() } else { format!("{name} ({})", i + 1) }, c));
            }
        } else {
            pieces.extend(chunks(text, r.chunk_tokens, r.overlap).into_iter().map(|c| (name.clone(), c)));
        }
    }
    if pieces.is_empty() {
        return Err("nothing to work on: the input is empty".into());
    }
    if pieces.len() > 2000 {
        return Err(format!("too many pieces ({}): at most 2000", pieces.len()));
    }
    let id = new_id();
    let d = dir(st).join(&id);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let mut tasks = vec![];
    for (i, (name, text)) in pieces.iter().enumerate() {
        let f = format!("chunk-{:03}.txt", i + 1);
        std::fs::write(d.join(&f), text).map_err(|e| e.to_string())?;
        tasks.push(Task {
            task_id: format!("t-{:03}", i + 1),
            step: "map".into(),
            text_ref: format!("blob://{id}/{f}"),
            name: name.clone(),
            state: "queued".into(),
            ..Default::default()
        });
    }
    let j = Job {
        job_id: id.clone(),
        recipe: r.name.clone(),
        model: model.into(),
        by: by.into(),
        created: now(),
        state: "map".into(),
        tasks,
        input_chars: inputs.iter().map(|(_, t)| t.chars().count()).sum(),
        started_at: Some(std::time::Instant::now()),
        ..Default::default()
    };
    save(st, &j);
    jobs().lock().unwrap().insert(id.clone(), j.clone());
    tracing::info!(job = %id, recipe = %r.name, pieces = j.tasks.len(), "job started");
    crate::forensic::write(st, "", by, "engine job", &format!("{id} {} {} pieces", r.name, j.tasks.len()), None);
    Ok(j)
}

/// The latest jobs, newest first.
pub fn recent(n: usize) -> Vec<Job> {
    jobs().lock().unwrap().values().rev().take(n).cloned().collect()
}

pub fn by_id(id: &str) -> Option<Job> {
    jobs().lock().unwrap().get(id).cloned()
}

fn update(st: &AppState, id: &str, f: impl FnOnce(&mut Job)) {
    let mut g = jobs().lock().unwrap();
    if let Some(j) = g.get_mut(id) {
        f(j);
        save(st, j);
    }
}

/// The dispatcher: every moment, queued pieces go to free places; a job whose pieces are all
/// done is joined and checked.
pub async fn worker(st: Shared) {
    restore(&st);
    loop {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let snapshot: Vec<Job> = jobs().lock().unwrap().values().filter(|j| j.state == "map").cloned().collect();
        for j in snapshot {
            let r = match recipe(&j.recipe) {
                Some(r) => r,
                None => {
                    update(&st, &j.job_id, |j| {
                        j.state = "failed".into();
                        j.error = "the recipe is gone".into();
                    });
                    continue;
                }
            };
            if j.tasks.iter().any(|t| t.state == "failed") {
                let why = j.tasks.iter().find(|t| t.state == "failed").map(|t| format!("{}: {}", t.task_id, t.error)).unwrap_or_default();
                update(&st, &j.job_id, |j| {
                    j.state = "failed".into();
                    j.error = format!("a piece failed {MAX_DELIVERIES} times: {why}");
                });
                continue;
            }
            if j.tasks.iter().all(|t| t.state == "done") {
                let key = format!("{}/reduce", j.job_id);
                if busy().lock().unwrap().insert(key.clone(), ()).is_none() {
                    update(&st, &j.job_id, |j| {
                        j.state = "reduce".into();
                        j.map_secs = j.started_at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(j.map_secs);
                    });
                    let st2 = st.clone();
                    let id = j.job_id.clone();
                    tokio::spawn(async move {
                        finish(&st2, &id, r).await;
                        busy().lock().unwrap().remove(&key);
                    });
                }
                continue;
            }
            let mut free = engines::free_slots(&st, &j.model);
            for t in j.tasks.iter().filter(|t| t.state == "queued") {
                if free == 0 {
                    break;
                }
                let key = format!("{}/{}", j.job_id, t.task_id);
                if busy().lock().unwrap().insert(key.clone(), ()).is_some() {
                    continue;
                }
                free -= 1;
                let (st2, jid, tid) = (st.clone(), j.job_id.clone(), t.task_id.clone());
                update(&st, &jid, |j| {
                    if let Some(t) = j.tasks.iter_mut().find(|t| t.task_id == tid) {
                        t.state = "running".into();
                        t.attempt += 1;
                        t.started = now();
                    }
                });
                tokio::spawn(async move {
                    run_piece(&st2, &jid, &tid, r).await;
                    busy().lock().unwrap().remove(&key);
                });
            }
        }
    }
}

fn messages(system: &str, user: &str) -> Value {
    json!([{"role": "system", "content": system}, {"role": "user", "content": user}])
}

fn content(v: &Value) -> String {
    let m = &v["choices"][0]["message"];
    let c = m["content"].as_str().unwrap_or("").trim().to_string();
    // Thinking models: the answer after the thinking.
    match c.rfind("</think>") {
        Some(i) => c[i + 8..].trim().to_string(),
        None => c,
    }
}

async fn run_piece(st: &AppState, jid: &str, tid: &str, r: &Recipe) {
    let Some(j) = jobs().lock().unwrap().get(jid).cloned() else { return };
    let Some(t) = j.tasks.iter().find(|t| t.task_id == tid).cloned() else { return };
    let text = piece(st, &t.text_ref);
    let parts = j.tasks.len().to_string();
    let part = tid.trim_start_matches("t-").trim_start_matches('0').to_string();
    let schema = r.output_schema.as_ref().map(|s| s.to_string()).unwrap_or_default();
    let vars = [("input", text.as_str()), ("part", part.as_str()), ("parts", parts.as_str()), ("name", t.name.as_str()), ("schema", schema.as_str())];
    let mut req = json!({
        "model": j.model,
        "messages": messages(&fill(&r.map.system, &vars), &fill(&r.map.user, &vars)),
        "max_tokens": r.map.max_tokens.max(64),
        "temperature": 0.2,
        // Qwen3 and other thinking models: no thinking for these short steps.
        "chat_template_kwargs": {"enable_thinking": false},
    });
    if r.map.json {
        req["response_format"] = json!({"type": "json_object"});
    }
    let mut skip = t.skip.clone();
    let t0 = std::time::Instant::now();
    let res = engines::ask(st, req, &mut skip, TASK_TIMEOUT, Duration::from_secs(600)).await;
    let secs = t0.elapsed().as_secs_f64();
    update(st, jid, |j| {
        let Some(t) = j.tasks.iter_mut().find(|t| t.task_id == tid) else { return };
        t.skip = skip.clone();
        t.secs = secs;
        match res {
            Ok((v, node)) => {
                let out = content(&v);
                t.node = node;
                t.output = out.clone();
                t.error.clear();
                if r.map.json {
                    match json_in(&out) {
                        Some(x) => {
                            t.problems = r.output_schema.as_ref().map(|s| schema_errors(&x, s, "")).unwrap_or_default();
                            t.json = Some(x);
                        }
                        None => {
                            t.json = None;
                            t.problems = vec!["the answer is not JSON".into()];
                        }
                    }
                }
                t.state = "done".into();
            }
            Err(e) => {
                t.error = e;
                t.state = if t.attempt >= MAX_DELIVERIES { "failed".into() } else { "queued".into() };
                // Every computer failed it once: let them all try again.
                if t.state == "queued" {
                    t.skip.clear();
                }
            }
        }
    });
}

/// The strongest model there is for joining and checking: the farm's connected AI when the
/// owner allows sending data out (external_brain), else the job's model on the farm.
async fn ask_strong(st: &AppState, j: &Job, system: &str, user: &str, max_tokens: u32, skip: &mut Vec<String>) -> Result<(String, String), String> {
    if st.settings.read().unwrap().engines.switches.external_brain {
        let b = st.settings.read().unwrap().brain.clone().unwrap_or_default();
        let models = brain::planner_models(&b, false);
        if !models.is_empty() {
            let msgs = vec![json!({"role": "system", "content": system}), json!({"role": "user", "content": user})];
            return brain::chat_any(&st.web, &models, &msgs, None)
                .await
                .map(|(m, _, _, who)| (m["content"].as_str().unwrap_or("").trim().to_string(), format!("brain:{who}")))
                .map_err(|e| format!("{e:#}"));
        }
    }
    let req = json!({
        "model": j.model,
        "messages": messages(system, user),
        "max_tokens": max_tokens.max(64),
        "temperature": 0.2,
        "chat_template_kwargs": {"enable_thinking": false},
    });
    engines::ask(st, req, skip, TASK_TIMEOUT, Duration::from_secs(600)).await.map(|(v, n)| (content(&v), n))
}

/// Joins texts that do not fit one request: in batches, then the batches' results, until one.
async fn reduce_llm(st: &AppState, j: &Job, r: &Recipe, outputs: Vec<String>, remarks: &str, node: &mut String) -> Result<String, String> {
    let budget = (r.chunk_tokens.max(256) * 4).max(1200);
    let mut level = outputs;
    loop {
        let total: usize = level.iter().map(|o| o.len() + 16).sum();
        if level.len() == 1 && total <= budget {
            // A single piece needs no join, but the check still runs.
            return Ok(level.remove(0));
        }
        let mut batches: Vec<Vec<String>> = vec![vec![]];
        let mut size = 0;
        for o in level {
            if size + o.len() > budget && !batches.last().unwrap().is_empty() {
                batches.push(vec![]);
                size = 0;
            }
            size += o.len() + 16;
            batches.last_mut().unwrap().push(o);
        }
        let last_round = batches.len() == 1;
        let futs = batches.into_iter().map(|b| {
            let parts = b.len().to_string();
            let joined = b.iter().enumerate().map(|(i, o)| format!("[part {}]\n{o}", i + 1)).collect::<Vec<_>>().join("\n\n");
            let mut user = fill(&r.reduce.user, &[("outputs", &joined), ("parts", &parts)]);
            if last_round && !remarks.is_empty() {
                user.push_str(&format!("\n\nA checker found these problems in the previous result; fix them:\n{remarks}"));
            }
            let system = r.reduce.system.clone();
            async move {
                let mut skip = vec![];
                ask_strong(st, j, &system, &user, r.reduce.max_tokens, &mut skip).await
            }
        });
        let results = futures_util::future::join_all(futs).await;
        let mut next = vec![];
        for x in results {
            let (text, who) = x?;
            *node = who;
            next.push(text);
        }
        if last_round {
            return Ok(next.remove(0));
        }
        level = next;
    }
}

async fn finish(st: &AppState, jid: &str, r: &Recipe) {
    let Some(mut j) = jobs().lock().unwrap().get(jid).cloned() else { return };
    let mut remarks = String::new();
    let mut notes: Vec<String> = vec![];
    // Code checks first: every piece in, every JSON piece valid.
    for t in &j.tasks {
        if t.output.trim().is_empty() {
            notes.push(format!("{} ({}): empty answer", t.task_id, t.name));
        }
        for p in &t.problems {
            notes.push(format!("{} ({}): {p}", t.task_id, t.name));
        }
    }
    let code_ok = notes.is_empty();
    loop {
        j.rounds += 1;
        // Reduce.
        let mut reduce_node = String::new();
        let result: Result<Value, String> = if r.reduce.kind == "merge" {
            let parts: Vec<Value> = j.tasks.iter().filter_map(|t| t.json.clone()).collect();
            reduce_node = "code".into();
            Ok(merge(&parts))
        } else {
            let outs: Vec<String> = j.tasks.iter().map(|t| t.output.clone()).collect();
            reduce_llm(st, &j, r, outs, &remarks, &mut reduce_node).await.map(Value::String)
        };
        let result = match result {
            Ok(v) => v,
            Err(e) => {
                update(st, jid, |x| {
                    x.state = "failed".into();
                    x.error = format!("joining the pieces failed: {e}");
                });
                return;
            }
        };
        update(st, jid, |x| {
            x.state = "verify".into();
            x.result = Some(result.clone());
            x.reduce_node = reduce_node.clone();
            x.rounds = j.rounds;
        });
        // Verify: the schema by code; the facts by a model on another computer.
        let mut problems: Vec<String> = notes.clone();
        if let Some(s) = &r.output_schema {
            if r.reduce.kind == "merge" {
                problems.extend(schema_errors(&result, s, "").into_iter().map(|e| format!("result {e}")));
            }
        }
        let mut verify_node = String::new();
        if !r.verify.system.is_empty() && problems.is_empty() {
            let outs = j.tasks.iter().enumerate().map(|(i, t)| format!("[part {}]\n{}", i + 1, t.output)).collect::<Vec<_>>().join("\n\n");
            let checklist = r.verify.checklist.iter().map(|c| format!("- {c}")).collect::<Vec<_>>().join("\n");
            let res_text = result.as_str().map(str::to_string).unwrap_or_else(|| result.to_string());
            let system = fill(&r.verify.system, &[("checklist", &checklist)]);
            let user = fill(&r.verify.user, &[("outputs", &outs), ("result", &res_text)]);
            // Another computer than the one that joined, when the farm has one.
            let mut skip: Vec<String> = vec![reduce_node.clone()];
            if engines::candidates(st, &j.model).iter().all(|c| c.node_id == reduce_node) {
                skip.clear();
            }
            match ask_strong(st, &j, &system, &user, r.verify.max_tokens, &mut skip).await {
                Ok((text, who)) => {
                    verify_node = who;
                    match json_in(&text) {
                        Some(v) if v["ok"].as_bool() == Some(true) => {}
                        Some(v) => {
                            let p: Vec<String> =
                                v["problems"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                            problems.extend(if p.is_empty() { vec!["the checker did not accept the result".to_string()] } else { p });
                        }
                        None => problems.push("the checker's answer was not JSON".into()),
                    }
                }
                Err(e) => problems.push(format!("the check could not run: {e}")),
            }
        }
        let ok = problems.is_empty();
        // One more join with the checker's remarks; a piece that was bad stays bad.
        if !ok && j.rounds < 2 && code_ok && r.reduce.kind != "merge" {
            remarks = problems.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n");
            tracing::info!(job = %jid, "check failed, joining once more with the remarks");
            continue;
        }
        update(st, jid, |x| {
            x.state = "done".into();
            x.verified = Some(ok);
            x.notes = problems.clone();
            x.verify_node = verify_node.clone();
            x.total_secs = x.started_at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
        });
        tracing::info!(job = %jid, verified = ok, "job done");
        return;
    }
}

// ---------- API ----------

#[derive(Serialize)]
struct JobView<'a> {
    #[serde(flatten)]
    job: &'a Job,
    pieces: usize,
    done: usize,
    /// Which computers took pieces, and how many.
    nodes: BTreeMap<String, usize>,
}

fn view(j: &Job, with_tasks: bool) -> Value {
    let mut nodes = BTreeMap::new();
    for t in j.tasks.iter().filter(|t| t.state == "done") {
        *nodes.entry(t.node.clone()).or_insert(0) += 1;
    }
    let mut v =
        serde_json::to_value(JobView { job: j, pieces: j.tasks.len(), done: j.tasks.iter().filter(|t| t.state == "done").count(), nodes }).unwrap_or_default();
    if !with_tasks {
        v.as_object_mut().map(|o| o.remove("tasks"));
    }
    v
}

#[derive(Deserialize)]
pub struct JobReq {
    recipe: String,
    #[serde(default)]
    model: String,
    /// The input as text.
    #[serde(default)]
    text: String,
    /// Or files already on the farm (its files, /api/v1/brain/files/...): .txt, .md, .csv,
    /// .json, .log, .pdf (with pdftotext).
    #[serde(default)]
    paths: Vec<String>,
}

async fn read_input(st: &AppState, path: &str) -> Result<(String, String), String> {
    let root = files::root(st).canonicalize().map_err(|_| "the farm has no files yet".to_string())?;
    let p = std::path::Path::new(path).canonicalize().map_err(|_| format!("no such file on the farm: {path}"))?;
    if !p.starts_with(&root) || !p.is_file() {
        return Err("only the farm's own files (Files, /api/v1/brain/files)".into());
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if name.to_lowercase().ends_with(".pdf") {
        let o = tokio::process::Command::new("pdftotext")
            .args(["-layout"])
            .arg(&p)
            .arg("-")
            .output()
            .await
            .map_err(|_| "PDF needs pdftotext on the farm (apt install poppler-utils)".to_string())?;
        if !o.status.success() {
            return Err(format!("pdftotext: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        return Ok((name, String::from_utf8_lossy(&o.stdout).to_string()));
    }
    let b = tokio::fs::read(&p).await.map_err(|e| e.to_string())?;
    if b.len() > 64 << 20 {
        return Err("a file over 64 MB".into());
    }
    Ok((name, String::from_utf8_lossy(&b).to_string()))
}

/// The model to use when none is given: the first ready one.
pub fn default_model(st: &AppState) -> String {
    engines::candidates(st, "").into_iter().map(|c| c.model).next().unwrap_or_default()
}

/// POST /pf/v1/jobs
pub async fn create(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<JobReq>) -> Response {
    let who = match engines::caller(&st, &headers) {
        Ok(w) => w,
        Err(e) => return e,
    };
    let mut inputs = vec![];
    if !r.text.trim().is_empty() {
        inputs.push(("text".to_string(), r.text.clone()));
    }
    for p in &r.paths {
        match read_input(&st, p).await {
            Ok(x) => inputs.push(x),
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
        }
    }
    let model = if r.model.is_empty() { default_model(&st) } else { r.model.clone() };
    match start(&st, &r.recipe, &model, inputs, &who) {
        Ok(j) => (StatusCode::ACCEPTED, Json(view(&j, false))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

/// GET /pf/v1/jobs
pub async fn list(State(st): State<Shared>, headers: HeaderMap) -> Response {
    if let Err(e) = engines::caller(&st, &headers) {
        return e;
    }
    let g = jobs().lock().unwrap();
    let v: Vec<Value> = g.values().rev().take(50).map(|j| view(j, false)).collect();
    Json(json!({"jobs": v, "recipes": recipes().iter().map(|r| json!({"name": r.name, "about": r.about, "about_en": r.about_en, "input": r.input})).collect::<Vec<_>>()})).into_response()
}

/// GET /pf/v1/jobs/{id}
pub async fn get(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    if let Err(e) = engines::caller(&st, &headers) {
        return e;
    }
    match jobs().lock().unwrap().get(&id) {
        Some(j) => Json(view(j, true)).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "no such job"}))).into_response(),
    }
}

/// DELETE /pf/v1/jobs/{id}: stops it (pieces in flight finish, nothing more is sent).
pub async fn stop(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    if let Err(e) = engines::caller(&st, &headers) {
        return e;
    }
    update(&st, &id, |j| {
        if !matches!(j.state.as_str(), "done" | "failed") {
            j.state = "stopped".into();
        }
    });
    StatusCode::NO_CONTENT.into_response()
}

/// /v1/chat/completions with "model": "pf/<recipe>" (or "pf/<recipe>@<model>"): the last user
/// message is the input; the answer comes when the job is done and checked.
pub async fn as_chat(st: Shared, who: String, req: &Value) -> Response {
    let m = req["model"].as_str().unwrap_or("");
    let spec = m.trim_start_matches("pf/");
    let (recipe_name, model) = match spec.split_once('@') {
        Some((r, m)) => (r.to_string(), m.to_string()),
        None => (spec.to_string(), default_model(&st)),
    };
    let text = req["messages"].as_array().and_then(|a| a.iter().rev().find(|x| x["role"] == "user")).map(|x| match &x["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    });
    let j = match start(&st, &recipe_name, &model, vec![("message".into(), text.unwrap_or_default())], &who) {
        Ok(j) => j,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": e}}))).into_response(),
    };
    let until = std::time::Instant::now() + Duration::from_secs(3600);
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let Some(x) = jobs().lock().unwrap().get(&j.job_id).cloned() else { break };
        if matches!(x.state.as_str(), "done" | "failed" | "stopped") || std::time::Instant::now() > until {
            let text = match (&x.result, x.state.as_str()) {
                (Some(Value::String(s)), _) => s.clone(),
                (Some(v), _) => serde_json::to_string_pretty(v).unwrap_or_default(),
                (None, _) => format!("⚠️ {}", if x.error.is_empty() { &x.state } else { &x.error }),
            };
            let mut text = text;
            if x.verified == Some(false) {
                text.push_str(&format!("\n\n⚠️ verified: false — {}", x.notes.join("; ")));
            }
            return Json(json!({
                "id": x.job_id, "object": "chat.completion", "model": m,
                "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}],
                "pentaframe": {"job_id": x.job_id, "verified": x.verified, "pieces": x.tasks.len(), "seconds": x.total_secs},
            }))
            .into_response();
        }
    }
    (StatusCode::GATEWAY_TIMEOUT, Json(json!({"error": {"message": "the job did not finish"}}))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_load() {
        let names: Vec<&str> = recipes().iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["split-summarize", "extract-merge"]);
        assert!(recipe("extract-merge").unwrap().output_schema.is_some());
        assert_eq!(recipe("extract-merge").unwrap().reduce.kind, "merge");
    }

    #[test]
    fn cutting_with_overlap() {
        let text: String = (0..400).map(|i| format!("Sentence number {i} of the report. ")).collect();
        let c = chunks(&text, 200, 0.10);
        assert!(c.len() > 5, "{}", c.len());
        assert!(c.iter().all(|x| x.chars().count() <= 800));
        // Every sentence is in some piece; neighbours share a little.
        for i in [0, 137, 399] {
            assert!(c.iter().any(|x| x.contains(&format!("number {i} "))), "{i}");
        }
        let shared = c.windows(2).filter(|w| w[1].split(". ").next().is_some_and(|first| w[0].contains(first.trim()))).count();
        assert!(shared > 0, "pieces overlap");
        assert_eq!(chunks("short", 200, 0.1), vec!["short".to_string()]);
        assert!(chunks("   ", 200, 0.1).is_empty());
    }

    #[test]
    fn json_and_schema() {
        assert_eq!(json_in("```json\n{\"items\": []}\n```").unwrap()["items"], json!([]));
        assert!(json_in("{broken").is_none());
        let s = recipe("extract-merge").unwrap().output_schema.clone().unwrap();
        assert!(schema_errors(&json!({"items": [{"name": "a", "value": "1"}]}), &s, "").is_empty());
        let e = schema_errors(&json!({"items": [{"value": 1}]}), &s, "");
        assert!(e.iter().any(|x| x.contains("name: missing")) && e.iter().any(|x| x.contains("should be string")), "{e:?}");
        assert!(!schema_errors(&json!([]), &s, "").is_empty());
    }

    #[test]
    fn merge_by_code() {
        let m =
            merge(&[json!({"items": [{"name": "a"}], "title": "x"}), json!({"items": [{"name": "a"}, {"name": "b"}], "title": "y"}), json!("not an object")]);
        assert_eq!(m, json!({"items": [{"name": "a"}, {"name": "b"}], "title": "x"}));
    }

    #[test]
    fn ids_have_the_date() {
        let id = new_id();
        assert!(id.starts_with("j-20") && id.len() == "j-20261209-abcdef".len(), "{id}");
    }

    #[test]
    fn thinking_is_cut_off() {
        let v = json!({"choices": [{"message": {"content": "<think>hmm</think>\n\nfour"}}]});
        assert_eq!(content(&v), "four");
    }
}
