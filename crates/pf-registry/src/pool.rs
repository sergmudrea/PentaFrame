//! The farm's common pool: everything that thinks takes a share of a big computation.
//!
//! A pool job is one small function (Python or JavaScript) applied to a range of numbers or a
//! list of items. The farm hands out parts of it to every worker it has:
//!
//! * farm computers (Linux): Python, as an unprivileged user at the lowest priority, so the
//!   apps on them keep the CPU; a computer takes as many parts as it has free threads (its own
//!   load and free memory counted);
//! * micro-agents with "compute.py" (micro_agent.py on a router, a Pi Zero, a phone in Termux,
//!   MicroPython on an ESP32) and browsers with "compute.js" (the /m page, in a Worker).
//!
//! How it stays right when machines are slow, small or go away:
//!
//! * **A part returns what it managed.** The wrapper around the user's function watches the
//!   clock and the size of its answer between items; at the soft limit (60 s, ~12 KB on a
//!   computer) it stops and sends back the values so far and how many items they cover. The rest
//!   becomes a new part. That is progress, not an error.
//! * **Parts are cut by speed, when handed out.** Without a set `chunk`, a worker first gets a
//!   small trial part; then parts sized for about 30 seconds on that worker (its items per
//!   millisecond, smoothed, growing at most fourfold a step). The list is never cut in advance.
//! * **Order and duplicates.** Each part has a fixed id and the position of its first item; the
//!   result is joined by position. A late answer for a part that was split meanwhile is dropped.
//!   Every item is in the result exactly once.
//! * **Killed parts are halved.** A part stopped by the computer's 2-minute limit (or no answer
//!   in time) is split in two; a single item that is too slow or too big fails with a plain
//!   reason instead of being tried forever.
//! * **At the end**, when nothing is left to hand out and workers are idle, the oldest unfinished
//!   parts are given once more to another worker; the first answer wins.
//! * **It survives.** Jobs are kept on disk (written in batches) and copied into the cluster for
//!   a new main computer; parts in flight go back in line after a restart.
//! * **An incomplete result says so**: `partial: true` and the missing positions.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

/// A part with no answer for this long is treated as killed.
const CHUNK_TIMEOUT: u64 = 180;
/// Errors (not time) a part may have before it is halved or fails.
const MAX_TRIES: u32 = 4;
const MAX_JOBS: usize = 30;
/// The most parts a job may ever have (a guard; parts are cut by speed, so far fewer).
const MAX_CHUNKS: usize = 100_000;
/// Items in a worker's first, trial part.
const PROBE: u64 = 8;
/// What a part should take on its worker.
const TARGET_MS: f64 = 30_000.0;
/// A part grows at most this much from one to the next on a worker.
const MAX_GROWTH: u64 = 4;
/// A part runs this long before it may be given to a second worker at the end of a job.
const COPY_AFTER_MS: u64 = 5_000;
/// A computer keeps at least this much memory free for itself: below it, no pool parts.
const MEM_FLOOR_MB: u64 = 256;
/// Memory a part is assumed to need when the job does not say (mem_mb).
const DEFAULT_PART_MB: u64 = 64;
/// Finished jobs are forgotten (memory, disk, cluster) after this long.
const KEEP_FINISHED_SECS: u64 = 7 * 86400;

/// The wrapper's soft limits: stop after this many seconds or bytes of answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub secs: u64,
    pub bytes: usize,
}

/// A farm computer: the agent stops a command at 2 minutes and keeps its last 20 000 bytes.
pub const COMPUTER: Limits = Limits { secs: 60, bytes: 12_000 };
/// micro_agent.py: 150 s per script, the answer in a 64 KB body (escaped once in JSON).
pub const DEVICE: Limits = Limits { secs: 60, bytes: 24_000 };
/// A browser (compute.js): its Worker is stopped at 60 s.
pub const BROWSER: Limits = Limits { secs: 25, bytes: 24_000 };
/// MicroPython on a board (ESP32): little memory, a request at a time.
pub const BOARD: Limits = Limits { secs: 20, bytes: 4_000 };

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChunkState {
    Waiting,
    Running {
        worker: String,
        since: u64,
        #[serde(default)]
        since_ms: u64,
    },
    Done {
        worker: String,
        secs: u64,
        #[serde(default)]
        ms: u64,
    },
    Failed {
        error: String,
    },
}

/// One who holds a running part (the first, and at the end of a job maybe a second).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Holder {
    pub tid: String,
    pub worker: String,
    pub since_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chunk {
    /// The part's fixed id (also in its task ids).
    pub idx: usize,
    /// The position of its first item in the job (0 = the first item).
    #[serde(default)]
    pub pos: u64,
    #[serde(default)]
    pub len: u64,
    #[serde(flatten)]
    pub state: ChunkState,
    pub tries: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holders: Vec<Holder>,
}

/// What a worker computes over: a range of numbers or a list.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Source {
    /// The range's first number (None: a list).
    pub from: Option<i64>,
    pub total: u64,
}

/// A worker's measured speed on a job.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
pub struct Speed {
    /// Items per millisecond (smoothed).
    pub rate: f64,
    /// The size of the last part cut for it.
    pub last: u64,
}

/// The job's working state (kept on disk, not shown in the API).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Work {
    pub source: Source,
    /// The first position not yet cut into a part.
    pub next: u64,
    /// A set chunk size (an upper bound), 0: by speed.
    pub chunk_max: u64,
    pub mem_mb: u64,
    /// The wrapper's time limit for this job (seconds, at most the worker's).
    pub part_secs: u64,
    pub next_id: usize,
    pub chunks: Vec<Chunk>,
    pub speed: HashMap<String, Speed>,
    #[serde(skip)]
    pub items: Vec<serde_json::Value>,
    #[serde(skip)]
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    pub work: Work,
}

fn jobs() -> &'static Mutex<HashMap<String, Job>> {
    static J: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();
    J.get_or_init(Default::default)
}

/// Jobs forgotten in memory whose files and cluster copy are still to be removed.
fn gone() -> &'static Mutex<Vec<String>> {
    static G: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    G.get_or_init(Default::default)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The Python run on a worker: the user's `f` over the part, stopping at the soft limits, the
/// answer on a "PFPOOL2" line: {"n": items done, "out": values (or the fold), "big": bytes of a
/// single answer too big}. CPython prints it; MicroPython's agent reads PFPOOL_OUT.
pub fn python_script(src: &str, input: &serde_json::Value, reduce: &str, lim: Limits) -> String {
    // Sums, minimums, maximums and counts are reduced on the worker: one number comes back.
    let fold = match reduce {
        "sum" => "[sum(_r)]",
        "min" => "[min(_r)] if _r else []",
        "max" => "[max(_r)] if _r else []",
        "count" => "[len([1 for _v in _r if _v])]",
        _ => "_r",
    };
    let measure = if reduce == "list" { "1" } else { "0" };
    format!(
        "import json
try:
    from time import ticks_ms as _now, ticks_diff as _diff
except ImportError:
    import time as _t
    _now = lambda: int(_t.time() * 1000)
    _diff = lambda a, b: a - b
{src}
_c = json.loads({inp})
_xs = range(_c['from'], _c['to'] + 1) if 'from' in _c else _c['items']
_t0 = _now()
_r = []
_n = 0
_b = 0
_big = 0
for _x in _xs:
    _v = f(_x)
    if {measure}:
        _s = len(json.dumps(_v)) + 1
        if _b + _s > {bytes}:
            if _n == 0:
                _big = _s
            break
        _b += _s
    _r.append(_v)
    _n += 1
    if _diff(_now(), _t0) > {ms}:
        break
PFPOOL_OUT = {{'n': _n, 'out': {fold}, 'big': _big}}
print('PFPOOL2' + json.dumps(PFPOOL_OUT))
",
        inp = serde_json::to_string(&input.to_string()).unwrap_or_default(),
        bytes = lim.bytes,
        ms = lim.secs * 1000,
    )
}

/// The JavaScript for a browser's compute.js: f over the part, with the same soft limits.
pub fn js_wrapper(src: &str, reduce: &str, lim: Limits) -> String {
    let fold = match reduce {
        "sum" => "var s = 0; for (var k = 0; k < out.length; k++) s += out[k]; out = [s];",
        "min" => "out = out.length ? [Math.min.apply(null, out)] : [];",
        "max" => "out = out.length ? [Math.max.apply(null, out)] : [];",
        "count" => "var m = 0; for (var k = 0; k < out.length; k++) if (out[k]) m++; out = [m];",
        _ => "",
    };
    let measure = if fold.is_empty() { "true" } else { "false" };
    format!(
        "function (c) {{ var f = ({src}); var out = [], n = 0, b = 0, big = 0, t0 = Date.now(); \
         var len = c.items ? c.items.length : c.to - c.from + 1; \
         for (var i = 0; i < len; i++) {{ var v = f(c.items ? c.items[i] : c.from + i); \
         if ({measure}) {{ var s = JSON.stringify(v === undefined ? null : v).length + 1; if (b + s > {bytes}) {{ if (n === 0) big = s; break; }} b += s; }} \
         out.push(v); n++; if (Date.now() - t0 > {ms}) break; }} \
         {fold} return {{ n: n, out: out, big: big }}; }}",
        bytes = lim.bytes,
        ms = lim.secs * 1000,
    )
}

/// What a worker sent back.
#[derive(Debug, PartialEq)]
enum Reply {
    /// The whole part (the old format: "PFPOOL[...]" or a bare JSON array).
    Whole(serde_json::Value),
    /// `n` items done; their values.
    Some { n: u64, out: serde_json::Value, big: u64 },
}

fn parse_out(text: &str) -> Option<Reply> {
    let read = |v: serde_json::Value| match (&v["n"], v.get("out")) {
        (serde_json::Value::Number(n), Some(out)) if v.is_object() => {
            Some(Reply::Some { n: n.as_u64()?, out: out.clone(), big: v["big"].as_u64().unwrap_or(0) })
        }
        _ => Some(Reply::Whole(v)),
    };
    if let Some(line) = text.lines().rev().find(|l| l.starts_with("PFPOOL")) {
        // "PFPOOL2{...}" is the new format; "PFPOOL292…" an old answer that starts with a 2.
        let body = line.strip_prefix("PFPOOL2").filter(|b| b.trim_start().starts_with('{')).unwrap_or(&line["PFPOOL".len()..]);
        return read(serde_json::from_str(body).ok()?);
    }
    read(serde_json::from_str(text.trim()).ok()?)
}

#[derive(Deserialize, Default)]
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
    /// The most items per part (0: sized by each worker's speed).
    #[serde(default)]
    pub chunk: usize,
    /// "list" (default), "sum", "min", "max", "count".
    #[serde(default)]
    pub reduce: String,
    /// "all" (default), "computers", "devices".
    #[serde(default)]
    pub on: String,
    /// Memory one part needs, MB (computers short of it take fewer parts).
    #[serde(default)]
    pub mem_mb: u64,
    /// A part returns what it has after this many seconds (1 to 60; default the worker's limit).
    #[serde(default)]
    pub part_secs: u64,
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
    let (source, items) = if !r.range.trim().is_empty() {
        let (a, b) = r.range.trim().split_once('-').ok_or("range: FROM-TO, e.g. 1-1000000")?;
        let (a, b): (i64, i64) = (a.trim().parse().map_err(|_| "range: numbers")?, b.trim().parse().map_err(|_| "range: numbers")?);
        if b < a {
            return Err("range: the end is before the start".into());
        }
        let total = (b as i128 - a as i128 + 1) as u64;
        if total > 1_000_000_000_000 {
            return Err("range: at most 10^12 numbers".into());
        }
        (Source { from: Some(a), total }, vec![])
    } else if !r.items.is_empty() {
        if r.items.len() > 1_000_000 {
            return Err("at most 1 000 000 items".into());
        }
        (Source { from: None, total: r.items.len() as u64 }, r.items)
    } else {
        return Err("what to compute over: range (1-1000000) or items".into());
    };
    if r.chunk > 0 && source.total.div_ceil(r.chunk as u64) > MAX_CHUNKS as u64 {
        return Err(format!("more than {MAX_CHUNKS} chunks: make chunk bigger"));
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
        work: Work {
            source,
            chunk_max: r.chunk as u64,
            mem_mb: r.mem_mb.min(64 * 1024),
            part_secs: r.part_secs.min(60),
            items,
            dirty: true,
            ..Default::default()
        },
    };
    let mut j = jobs().lock().unwrap();
    if j.len() >= MAX_JOBS {
        // Drop the oldest finished job.
        if let Some(old) = j.values().filter(|x| x.finished.is_some() || x.stopped).min_by_key(|x| x.created).map(|x| x.id.clone()) {
            j.remove(&old);
            gone().lock().unwrap().push(old);
        } else {
            return Err(format!("{MAX_JOBS} jobs are running already"));
        }
    }
    tracing::info!(job = %id, items = job.work.source.total, lang, "pool job started");
    if let Some(d) = DIR.get() {
        save_input(d, &job);
    }
    j.insert(id.clone(), job);
    Ok(id)
}

impl Job {
    /// The input of a part, as the worker sees it.
    fn input_of(&self, c: &Chunk) -> serde_json::Value {
        match self.work.source.from {
            Some(a) => serde_json::json!({ "from": a + c.pos as i64, "to": a + (c.pos + c.len) as i64 - 1 }),
            None => {
                let (s, e) = (c.pos as usize, ((c.pos + c.len) as usize).min(self.work.items.len()));
                serde_json::json!({ "items": &self.work.items[s.min(e)..e] })
            }
        }
    }

    fn new_part(&mut self, pos: u64, len: u64) -> Chunk {
        let idx = self.work.next_id;
        self.work.next_id += 1;
        Chunk { idx, pos, len, state: ChunkState::Waiting, tries: 0, out: None, holders: vec![] }
    }

    /// The size of a new part for this worker.
    fn size_for(&self, worker: &str) -> u64 {
        let left = self.work.source.total - self.work.next;
        let max = if self.work.chunk_max > 0 { self.work.chunk_max } else { u64::MAX };
        let s = match self.work.speed.get(worker) {
            Some(sp) if sp.rate > 0.0 => ((sp.rate * TARGET_MS) as u64).clamp(1, sp.last.max(1).saturating_mul(MAX_GROWTH)),
            // A set chunk is the size to start with; else a small trial part.
            _ if self.work.chunk_max > 0 => self.work.chunk_max,
            _ => PROBE,
        };
        s.min(max).min(left).max(1)
    }

    fn all_settled(&self) -> bool {
        self.work.next >= self.work.source.total && self.work.chunks.iter().all(|c| matches!(c.state, ChunkState::Done { .. } | ChunkState::Failed { .. }))
    }

    fn settle(&mut self) {
        if self.finished.is_none() && self.all_settled() {
            self.finished = Some(now());
            tracing::info!(job = %self.id, "pool job finished");
        }
        self.work.dirty = true;
    }

    /// Splits a part in two halves (it was killed, or it keeps failing); the old one is gone, so
    /// a late answer for it is dropped.
    fn halve(&mut self, i: usize) {
        let c = self.work.chunks.remove(i);
        let first = c.len / 2;
        let a = self.new_part(c.pos, first);
        let b = self.new_part(c.pos + first, c.len - first);
        self.work.chunks.push(a);
        self.work.chunks.push(b);
    }
}

/// A part handed out: task id, language, code, input, reduce, the job's own time limit.
pub struct Given {
    pub tid: String,
    pub lang: String,
    pub src: String,
    pub input: serde_json::Value,
    pub reduce: String,
    pub part_secs: u64,
}

fn give(job: &mut Job, i: usize, worker: &str) -> Given {
    let now = now_ms();
    let tid = format!("pool-{}-{}-{:x}", job.id, job.work.chunks[i].idx, rand::random::<u16>());
    let input = job.input_of(&job.work.chunks[i]);
    let c = &mut job.work.chunks[i];
    if c.holders.is_empty() {
        c.state = ChunkState::Running { worker: worker.to_string(), since: now / 1000, since_ms: now };
    }
    c.holders.push(Holder { tid: tid.clone(), worker: worker.to_string(), since_ms: now });
    job.work.dirty = true;
    Given { tid, lang: job.lang.clone(), src: job.src.clone(), input, reduce: job.reduce.clone(), part_secs: job.work.part_secs }
}

/// The next part for a worker that speaks `lang`; None: nothing for it.
/// `relay`: the worker is another farm; jobs that came from a farm are not passed on (no loops).
fn take(worker: &str, langs: &[&str], device: bool, relay: bool) -> Option<Given> {
    let mut j = jobs().lock().unwrap();
    let mut list: Vec<&mut Job> = j
        .values_mut()
        .filter(|x| x.finished.is_none() && !x.stopped && langs.contains(&x.lang.as_str()))
        .filter(|x| !(relay && x.by.starts_with("farm:")))
        .filter(|x| x.on == "all" || (device && x.on == "devices") || (!device && x.on == "computers"))
        .collect();
    list.sort_by_key(|x| x.created);
    // Parts waiting (remainders, retries, halves) first, then a new part cut for this worker.
    for job in list.iter_mut() {
        if let Some(i) = job.work.chunks.iter().enumerate().filter(|(_, c)| c.state == ChunkState::Waiting).min_by_key(|(_, c)| c.pos).map(|(i, _)| i) {
            return Some(give(job, i, worker));
        }
        if job.work.next < job.work.source.total && job.work.chunks.len() < MAX_CHUNKS {
            let size = job.size_for(worker);
            let pos = job.work.next;
            job.work.next += size;
            job.work.speed.entry(worker.to_string()).or_default().last = size;
            let part = job.new_part(pos, size);
            job.work.chunks.push(part);
            let i = job.work.chunks.len() - 1;
            return Some(give(job, i, worker));
        }
    }
    // Nothing left to hand out: the oldest unfinished part once more, to someone else.
    let now = now_ms();
    for job in list.iter_mut() {
        let pick = job
            .work
            .chunks
            .iter()
            .enumerate()
            .filter(|(_, c)| c.holders.len() == 1 && c.holders[0].worker != worker && now.saturating_sub(c.holders[0].since_ms) >= COPY_AFTER_MS)
            .filter(|(_, c)| matches!(c.state, ChunkState::Running { .. }))
            .min_by_key(|(_, c)| c.holders[0].since_ms)
            .map(|(i, _)| i);
        if let Some(i) = pick {
            return Some(give(job, i, worker));
        }
    }
    None
}

/// The wrapper's limits for a micro-agent or a browser.
fn device_limits(board: &str, lang: &str) -> Limits {
    if lang == "js" {
        BROWSER
    } else if board.to_lowercase().contains("esp") || board.to_lowercase().contains("pico") || board.to_lowercase().contains("micropython") {
        BOARD
    } else {
        DEVICE
    }
}

fn with_secs(l: Limits, part_secs: u64) -> Limits {
    Limits { secs: if part_secs > 0 { part_secs.min(l.secs) } else { l.secs }, bytes: l.bytes }
}

/// A micro-agent asks for work: a compute.py / compute.js task, or None.
pub fn task_for_device(name: &str, caps: &[String], board: &str) -> Option<crate::micro::Task> {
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
    let g = take(&format!("📟 {name}"), &langs, true, false)?;
    let lim = with_secs(device_limits(board, &g.lang), g.part_secs);
    Some(if g.lang == "python" {
        crate::micro::Task { id: g.tid, cap: "compute.py".into(), args: serde_json::json!({ "script": python_script(&g.src, &g.input, &g.reduce, lim) }) }
    } else {
        crate::micro::Task { id: g.tid, cap: "compute.js".into(), args: serde_json::json!({ "fn": js_wrapper(&g.src, &g.reduce, lim), "input": g.input }) }
    })
}

/// Words of an answer that mean the part was stopped for time.
fn timed_out(output: &str) -> bool {
    ["stopped after 2 minutes", "took longer than", "no answer in time"].iter().any(|w| output.contains(w))
}

/// An answer for a pool part (from a device, a computer or another farm). Returns false: not a
/// pool task.
pub fn answer(tid: &str, ok: bool, output: &str) -> bool {
    let Some(rest) = tid.strip_prefix("pool-") else { return false };
    let mut it = rest.splitn(3, '-');
    let (Some(job), Some(idx)) = (it.next(), it.next().and_then(|x| x.parse::<usize>().ok())) else { return true };
    let mut j = jobs().lock().unwrap();
    let Some(job) = j.get_mut(job) else { return true };
    // A part that was halved meanwhile is gone: its late answer is dropped.
    let Some(i) = job.work.chunks.iter().position(|c| c.idx == idx) else { return true };
    let c = &job.work.chunks[i];
    if matches!(c.state, ChunkState::Done { .. } | ChunkState::Failed { .. }) {
        return true; // a late copy: the first answer won
    }
    let Some(h) = c.holders.iter().find(|h| h.tid == tid).cloned() else { return true };
    let ms = now_ms().saturating_sub(h.since_ms).max(1);
    let reply = if ok { parse_out(output) } else { None };
    match reply {
        Some(Reply::Some { n: 0, big, .. }) if big > 0 => {
            let c = &mut job.work.chunks[i];
            c.holders.clear();
            c.state = ChunkState::Failed {
                error: format!("the answer for one item is {big} bytes, more than a part may send back: return less per item, or use /split"),
            };
        }
        Some(reply) => {
            let (n, out) = match reply {
                Reply::Whole(v) => (job.work.chunks[i].len, v),
                Reply::Some { n, out, .. } => (n.min(job.work.chunks[i].len), out),
            };
            if n == 0 {
                // Nothing done and no reason: count it as an error.
                return fail(job, i, &h, "the part came back empty");
            }
            let sp = job.work.speed.entry(h.worker.clone()).or_default();
            let rate = n as f64 / ms as f64;
            sp.rate = if sp.rate > 0.0 { 0.5 * sp.rate + 0.5 * rate } else { rate };
            let (pos, len) = (job.work.chunks[i].pos, job.work.chunks[i].len);
            let c = &mut job.work.chunks[i];
            c.out = Some(out);
            c.holders.clear();
            c.len = n;
            c.state = ChunkState::Done { worker: h.worker.clone(), secs: ms / 1000, ms };
            if n < len {
                // The rest is a new part: progress, not an error.
                let rest = job.new_part(pos + n, len - n);
                job.work.chunks.push(rest);
            }
        }
        None => {
            let why: String = output.lines().rev().take(3).collect::<Vec<_>>().join(" | ").chars().take(300).collect();
            return fail(job, i, &h, &why);
        }
    }
    job.settle();
    true
}

/// A holder's part failed (`why`).
fn fail(job: &mut Job, i: usize, h: &Holder, why: &str) -> bool {
    let c = &mut job.work.chunks[i];
    c.holders.retain(|x| x.tid != h.tid);
    if !c.holders.is_empty() {
        // Another worker still has it.
        if let Some(o) = c.holders.first() {
            c.state = ChunkState::Running { worker: o.worker.clone(), since: o.since_ms / 1000, since_ms: o.since_ms };
        }
        job.work.dirty = true;
        return true;
    }
    if timed_out(why) {
        if c.len > 1 {
            tracing::info!(job = %job.id, part = c.idx, len = c.len, "pool part ran out of time: halved");
            job.halve(i);
        } else {
            c.state = ChunkState::Failed { error: "one item takes longer than 2 minutes: for that, use /split or pentaframe run".into() };
        }
    } else {
        c.tries += 1;
        if c.tries < MAX_TRIES {
            tracing::info!(job = %job.id, part = c.idx, worker = %h.worker, "pool part failed, it goes to another worker: {why}");
            c.state = ChunkState::Waiting;
        } else if c.len > 1 {
            // Keeps failing: halves find the item that breaks.
            job.halve(i);
        } else {
            c.state = ChunkState::Failed { error: why.chars().take(300).collect() };
        }
    }
    job.settle();
    true
}

/// A computer's free slots for pool parts: its threads minus the load that is not ours, fewer
/// when memory is short. `ours`: pool parts running on it now.
pub fn slots(threads: u32, load1: Option<f64>, mem_available_mb: Option<u64>, ours: usize, part_mb: u64) -> usize {
    let threads = threads.clamp(1, 16) as f64;
    let foreign = (load1.unwrap_or(0.0) - ours as f64).max(0.0);
    let mut n = (threads - foreign).floor().max(0.0) as usize;
    if let Some(m) = mem_available_mb {
        if m < MEM_FLOOR_MB {
            return 0;
        }
        // Free memory already lacks what our parts use: they keep their slots, new ones need room.
        n = n.min(ours + ((m - MEM_FLOOR_MB) / part_mb.max(1)) as usize);
    }
    n
}

/// A computer for pool parts: node id, name, threads, load1, free memory MB.
type Computer = (String, String, u32, Option<f64>, Option<u64>);

/// Farm computers that take Python parts: Linux, active, commands allowed.
fn computers(st: &AppState) -> Vec<Computer> {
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
        .map(|n| (n.node_id, n.name, n.passport.cpu_threads.clamp(1, 16), n.load1, n.mem_available_mb))
        .collect()
}

/// Parts in flight per worker (copies counted too).
fn busy() -> HashMap<String, usize> {
    let j = jobs().lock().unwrap();
    let mut m = HashMap::new();
    for job in j.values().filter(|x| x.finished.is_none() && !x.stopped) {
        for c in &job.work.chunks {
            for h in &c.holders {
                *m.entry(h.worker.clone()).or_insert(0) += 1;
            }
        }
    }
    m
}

/// Holders silent past the limit: their part counts as killed for time.
fn sweep_late() {
    let mut j = jobs().lock().unwrap();
    let now = now_ms();
    for job in j.values_mut().filter(|x| x.finished.is_none() && !x.stopped) {
        loop {
            let late = job
                .work
                .chunks
                .iter()
                .enumerate()
                .find_map(|(i, c)| c.holders.iter().find(|h| now.saturating_sub(h.since_ms) > CHUNK_TIMEOUT * 1000).map(|h| (i, h.clone())));
            let Some((i, h)) = late else { break };
            fail(job, i, &h, "no answer in time");
        }
        job.settle();
    }
}

/// Every second: parts to idle computer threads, answers back from the computers, stragglers
/// to others, the jobs to disk.
pub async fn sweeper(st: Shared) {
    let mut saved = std::time::Instant::now();
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        if saved.elapsed() >= std::time::Duration::from_millis(1500) {
            persist(&st).await;
            saved = std::time::Instant::now();
        }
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
        sweep_late();
        // Computers: as many parts as they have free threads and memory.
        let busy = busy();
        let part_mb = jobs().lock().unwrap().values().filter(|x| x.finished.is_none() && !x.stopped).map(|x| x.work.mem_mb).max().unwrap_or(0);
        let part_mb = if part_mb == 0 { DEFAULT_PART_MB } else { part_mb };
        for (node_id, name, threads, load1, mem) in computers(&st) {
            let worker = format!("🖥 {name}");
            let ours = *busy.get(&worker).unwrap_or(&0);
            let mut free = slots(threads, load1, mem, ours, part_mb).saturating_sub(ours);
            while free > 0 {
                let Some(g) = take(&worker, &["python"], false, false) else { break };
                let script = python_script(&g.src, &g.input, &g.reduce, with_secs(COMPUTER, g.part_secs));
                let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, script.as_bytes());
                let tid = g.tid;
                // Lowest priority, as nobody: the computer's own apps come first.
                let command = format!(
                    "printf '%s' '{b64}' | base64 -d > /tmp/{tid}.py && chmod 644 /tmp/{tid}.py && (command -v python3 >/dev/null || {{ echo 'no python3 on this computer'; exit 3; }}) && if [ \"$(id -u)\" = 0 ] && command -v setpriv >/dev/null; then nice -n 19 setpriv --reuid=65534 --regid=65534 --clear-groups python3 /tmp/{tid}.py; else nice -n 19 python3 /tmp/{tid}.py; fi; r=$?; rm -f /tmp/{tid}.py; exit $r"
                );
                st.exec_queue.lock().unwrap().entry(node_id.clone()).or_default().push(pf_proto::ExecRequest { id: tid, command });
                free -= 1;
            }
        }
        // Other farms as one computer each: a part becomes a job there, spread over its computers.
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
                let Some(g) = take(&worker, langs, false, true) else { break };
                tokio::spawn(relay(l.clone(), me.clone(), g.tid, g.lang, g.src, g.input, g.reduce, threads));
                free -= 1;
            }
        }
    }
}

// ---------- on disk and in the cluster ----------
//
// Each job is a folder: input.json (the code and the list, written once) and job.json (the
// parts, written in batches every 1.5 s when something changed). The main computer copies them
// into the cluster (one Secret per job, label pf/pool) so a new main computer takes them over.

static DIR: OnceLock<std::path::PathBuf> = OnceLock::new();

fn dir_of(st: &AppState) -> std::path::PathBuf {
    files::root(st).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("pool")
}

#[derive(Serialize, Deserialize)]
struct Input {
    src: String,
    #[serde(default)]
    items: Vec<serde_json::Value>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    job: Job,
    work: Work,
}

fn write_atomic(path: &std::path::Path, data: &[u8]) {
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, data).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn save_input(d: &std::path::Path, job: &Job) {
    let p = d.join(&job.id);
    if std::fs::create_dir_all(&p).is_ok() {
        write_atomic(&p.join("input.json"), &serde_json::to_vec(&Input { src: job.src.clone(), items: job.work.items.clone() }).unwrap_or_default());
    }
}

fn save_job(d: &std::path::Path, job: &Job) {
    let p = d.join(&job.id);
    if std::fs::create_dir_all(&p).is_ok() {
        if !p.join("input.json").exists() {
            save_input(d, job);
        }
        let mut work = job.work.clone();
        work.items = vec![];
        write_atomic(&p.join("job.json"), &serde_json::to_vec(&Saved { job: job.clone(), work }).unwrap_or_default());
    }
}

/// Changed jobs to disk, forgotten ones off the disk and out of the cluster.
async fn persist(st: &AppState) {
    let d = DIR.get_or_init(|| dir_of(st)).clone();
    let now = now();
    let changed: Vec<Job> = {
        let mut j = jobs().lock().unwrap();
        // Finished long ago: forgotten.
        let old: Vec<String> = j
            .values()
            .filter(|x| x.finished.or(x.stopped.then_some(x.created)).is_some_and(|f| now.saturating_sub(f) > KEEP_FINISHED_SECS))
            .map(|x| x.id.clone())
            .collect();
        for id in old {
            j.remove(&id);
            gone().lock().unwrap().push(id);
        }
        j.values_mut()
            .filter(|x| x.work.dirty)
            .map(|x| {
                x.work.dirty = false;
                x.clone()
            })
            .collect()
    };
    for job in &changed {
        save_job(&d, job);
    }
    let forgotten: Vec<String> = std::mem::take(&mut *gone().lock().unwrap());
    for id in forgotten {
        let _ = std::fs::remove_dir_all(d.join(&id));
        replicated().lock().unwrap().remove(&id);
        if st.election.is_leader() {
            if let Err(e) = crate::leader::delete_pool(&st.kube, &id).await {
                tracing::warn!(job = %id, "pool job copy in the cluster: {e:#}");
            }
        }
    }
}

/// At start: the jobs on disk come back; parts that were in flight go back in line.
pub fn restore(st: &AppState) {
    let d = DIR.get_or_init(|| dir_of(st)).clone();
    restore_from(&d);
}

fn restore_from(d: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(d) else { return };
    let mut g = jobs().lock().unwrap();
    for e in rd.flatten() {
        let (Ok(a), Ok(b)) = (std::fs::read(e.path().join("input.json")), std::fs::read(e.path().join("job.json"))) else { continue };
        let (Ok(input), Ok(saved)) = (serde_json::from_slice::<Input>(&a), serde_json::from_slice::<Saved>(&b)) else { continue };
        let mut job = saved.job;
        if g.contains_key(&job.id) {
            continue;
        }
        job.src = input.src;
        job.work = saved.work;
        job.work.items = input.items;
        let mut back = 0;
        for c in job.work.chunks.iter_mut().filter(|c| matches!(c.state, ChunkState::Running { .. })) {
            c.state = ChunkState::Waiting;
            c.holders.clear();
            back += 1;
        }
        if back > 0 {
            tracing::info!(job = %job.id, back, "pool parts back in line after a restart");
        }
        g.insert(job.id.clone(), job);
    }
}

fn replicated() -> &'static Mutex<HashMap<String, u64>> {
    static R: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

fn files_of(d: &std::path::Path, id: &str) -> Vec<(String, String)> {
    ["input.json", "job.json"].iter().filter_map(|n| std::fs::read_to_string(d.join(id).join(n)).ok().map(|t| (n.to_string(), t))).collect()
}

fn fingerprint(files: &[(String, String)]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    files.hash(&mut h);
    h.finish()
}

/// Jobs changed since they were last copied into the cluster (too big ones only logged).
pub fn to_replicate(st: &AppState) -> Vec<(String, Vec<(String, String)>)> {
    let d = DIR.get_or_init(|| dir_of(st)).clone();
    let ids: Vec<String> = jobs().lock().unwrap().keys().cloned().collect();
    let mut out = vec![];
    for id in ids {
        let files = files_of(&d, &id);
        if files.len() < 2 {
            continue;
        }
        let fp = fingerprint(&files);
        if replicated().lock().unwrap().get(&id) == Some(&fp) {
            continue;
        }
        let size: usize = files.iter().map(|(k, v)| k.len() + v.len()).sum();
        if size > crate::reduce::REPLICA_MAX {
            tracing::warn!(job = %id, size, "pool job too big to copy into the cluster: it survives a restart, not a change of the main computer");
            replicated().lock().unwrap().insert(id, fp);
            continue;
        }
        out.push((id, files));
    }
    out
}

pub fn mark_replicated(st: &AppState, id: &str, files: &[(String, String)]) {
    let _ = st;
    replicated().lock().unwrap().insert(id.to_string(), fingerprint(files));
}

/// A new main computer: the pool jobs copied in the cluster onto this disk, then into memory.
pub fn take_over(st: &AppState, copies: Vec<(String, Vec<(String, String)>)>) -> usize {
    let d = DIR.get_or_init(|| dir_of(st)).clone();
    let mut n = 0;
    for (id, files) in copies {
        if !id.starts_with('p') || !id.chars().all(|c| c.is_ascii_alphanumeric()) || jobs().lock().unwrap().contains_key(&id) {
            continue;
        }
        let p = d.join(&id);
        if std::fs::create_dir_all(&p).is_err() {
            continue;
        }
        for (name, text) in &files {
            if matches!(name.as_str(), "input.json" | "job.json") {
                let _ = std::fs::write(p.join(name), text);
            }
        }
        replicated().lock().unwrap().insert(id.clone(), fingerprint(&files));
        n += 1;
    }
    restore(st);
    n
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
                if s["failed"].as_u64().unwrap_or(0) > 0 || s["partial"].as_bool() == Some(true) {
                    return Err(format!("{}: {}", l.name, s["errors"]));
                }
                if let Some(full) = s["result"]["full"].as_str() {
                    // A long list: the whole of it from its own address.
                    let r: serde_json::Value = c
                        .get(format!("{}{full}", l.url))
                        .bearer_auth(&l.key)
                        .send()
                        .await
                        .map_err(|e| e.to_string())?
                        .json()
                        .await
                        .map_err(|e| e.to_string())?;
                    return Ok(r["result"].clone());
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

/// Every value of the done parts, in the order of their positions.
fn values(job: &Job) -> Vec<serde_json::Value> {
    let mut parts: Vec<&Chunk> = job.work.chunks.iter().filter(|c| matches!(c.state, ChunkState::Done { .. })).collect();
    parts.sort_by_key(|c| c.pos);
    let mut all: Vec<serde_json::Value> = vec![];
    for c in parts {
        match &c.out {
            Some(serde_json::Value::Array(a)) => all.extend(a.iter().cloned()),
            Some(v) => all.push(v.clone()),
            None => {}
        }
    }
    all
}

fn combine(job: &Job) -> serde_json::Value {
    let all = values(job);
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
                serde_json::json!({ "first_10000": &all[..10_000], "total": n, "full": format!("/api/v1/pool/{}/result", job.id) })
            } else {
                serde_json::Value::Array(all)
            }
        }
    }
}

/// The parts left out of the result: numbers ("17-20") for a range, positions ("items 5-9", 0 =
/// the first) for a list. Neighbouring parts are joined.
fn missing(job: &Job) -> Vec<String> {
    let mut gaps: Vec<(u64, u64)> = job.work.chunks.iter().filter(|c| matches!(c.state, ChunkState::Failed { .. })).map(|c| (c.pos, c.pos + c.len)).collect();
    if job.finished.is_some() || job.stopped {
        // A stopped job: what was never computed is missing too.
        gaps.extend(job.work.chunks.iter().filter(|c| matches!(c.state, ChunkState::Waiting | ChunkState::Running { .. })).map(|c| (c.pos, c.pos + c.len)));
        if job.work.next < job.work.source.total {
            gaps.push((job.work.next, job.work.source.total));
        }
    }
    gaps.sort();
    let mut joined: Vec<(u64, u64)> = vec![];
    for g in gaps {
        match joined.last_mut() {
            Some(l) if l.1 >= g.0 => l.1 = l.1.max(g.1),
            _ => joined.push(g),
        }
    }
    joined
        .into_iter()
        .take(50)
        .map(|(a, b)| match job.work.source.from {
            Some(f) if b - a == 1 => format!("{}", f + a as i64),
            Some(f) => format!("{}-{}", f + a as i64, f + b as i64 - 1),
            None if b - a == 1 => format!("item {a}"),
            None => format!("items {a}-{}", b - 1),
        })
        .collect()
}

#[derive(Serialize)]
pub struct Summary {
    #[serde(flatten)]
    job: Job,
    chunks: usize,
    done: usize,
    failed: usize,
    running: usize,
    /// Items in the job, and how many are computed.
    items: u64,
    computed: u64,
    /// Who computed how many parts, and their seconds.
    workers: BTreeMap<String, (usize, u64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<serde_json::Value>,
    /// The result lacks some items (failed parts, or the job was stopped).
    partial: bool,
    /// Which (see missing()).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    errors: Vec<String>,
}

fn summary(job: &Job, with_result: bool) -> Summary {
    let mut workers = BTreeMap::new();
    let (mut done, mut failed, mut running) = (0, 0, 0);
    let mut computed = 0;
    let mut errors = vec![];
    for c in &job.work.chunks {
        match &c.state {
            ChunkState::Done { worker, ms, .. } => {
                done += 1;
                computed += c.len;
                let e = workers.entry(worker.clone()).or_insert((0, 0));
                e.0 += 1;
                e.1 += ms / 1000;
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
    let missing = if failed > 0 || job.stopped { missing(job) } else { vec![] };
    Summary {
        chunks: job.work.chunks.len(),
        done,
        failed,
        running,
        items: job.work.source.total,
        computed,
        workers,
        result: (with_result && job.finished.is_some()).then(|| combine(job)),
        partial: !missing.is_empty(),
        missing,
        errors,
        job: job.clone(),
    }
}

/// A job's summary with its result (for the planner and the brain).
pub fn status(id: &str) -> Option<serde_json::Value> {
    jobs().lock().unwrap().get(id).map(|j| serde_json::to_value(summary(j, true)).unwrap_or_default())
}

/// The whole list of a finished job (the summary shows the first 10 000).
pub async fn api_result(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<serde_json::Value> {
    crate::run::compute_caller(&st, &headers)?;
    let j = jobs().lock().unwrap();
    let job = j.get(&id).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such pool job"))?;
    if job.finished.is_none() {
        return Err(err(StatusCode::CONFLICT, "the job is not finished yet"));
    }
    let s = summary(job, false);
    Ok(Json(
        serde_json::json!({ "id": id, "result": if job.reduce == "list" { serde_json::Value::Array(values(job)) } else { combine(job) }, "partial": s.partial, "missing": s.missing }),
    ))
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
        s.computed,
        s.job.work.source.total,
        state,
        if s.failed > 0 { format!(", ❌ {}", s.failed) } else { String::new() }
    ) + &if s.partial && (s.job.finished.is_some() || s.job.stopped) {
        if ru {
            format!(" ⚠ результат неполный, нет: {}", s.missing.join(", "))
        } else {
            format!(" ⚠ the result is incomplete, missing: {}", s.missing.join(", "))
        }
    } else {
        String::new()
    }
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
            let mut r = NewJob::default();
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
                } else if let Some(v) = w.strip_prefix("mem=") {
                    r.mem_mb = v.trim_end_matches("MB").trim_end_matches("mb").parse().unwrap_or(0);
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

    /// The pool is one per process: its tests take turns.
    fn turn() -> std::sync::MutexGuard<'static, ()> {
        static T: Mutex<()> = Mutex::new(());
        let g = T.lock().unwrap_or_else(|e| e.into_inner());
        jobs().lock().unwrap().clear();
        g
    }

    fn job(code: &str, range: &str, chunk: usize, reduce: &str) -> String {
        create(
            NewJob { lang: "py".into(), code: code.into(), range: range.into(), chunk, reduce: reduce.into(), on: "devices".into(), ..Default::default() },
            "t",
        )
        .unwrap()
    }

    fn input_of(t: &crate::micro::Task) -> serde_json::Value {
        let line = t.args["script"].as_str().unwrap().lines().find(|l| l.starts_with("_c = ")).unwrap().to_string();
        let s: serde_json::Value = serde_json::from_str(line.trim_start_matches("_c = json.loads(").trim_end_matches(')')).unwrap();
        serde_json::from_str(s.as_str().unwrap()).unwrap()
    }

    /// Every item is in exactly one part, parts never overlap.
    fn partition_ok(id: &str) {
        let j = jobs().lock().unwrap();
        let job = &j[id];
        let mut parts: Vec<(u64, u64)> = job.work.chunks.iter().map(|c| (c.pos, c.len)).collect();
        parts.sort();
        let mut at = 0;
        for (pos, len) in parts {
            assert_eq!(pos, at, "parts are contiguous");
            assert!(len > 0);
            at += len;
        }
        assert_eq!(at, job.work.next);
    }

    fn python() -> bool {
        std::process::Command::new("python3").arg("-c").arg("1").output().is_ok_and(|o| o.status.success())
    }

    /// Runs a device's script with python3, as micro_agent.py would.
    fn run_py(t: &crate::micro::Task) -> String {
        use std::io::Write;
        let mut c = std::process::Command::new("python3").arg("-").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(t.args["script"].as_str().unwrap().as_bytes()).unwrap();
        String::from_utf8_lossy(&c.wait_with_output().unwrap().stdout).to_string()
    }

    /// Makes a holder look like it has been running for `ms`.
    fn age(tid: &str, ms: u64) {
        let mut j = jobs().lock().unwrap();
        for job in j.values_mut() {
            for c in job.work.chunks.iter_mut() {
                for h in c.holders.iter_mut().filter(|h| h.tid == tid) {
                    h.since_ms -= ms;
                }
            }
        }
    }

    fn sum_answer(t: &crate::micro::Task) -> String {
        let c = input_of(t);
        let s: i64 = (c["from"].as_i64().unwrap()..=c["to"].as_i64().unwrap()).sum();
        format!("PFPOOL[{s}]")
    }

    #[test]
    fn chunks_answers_and_sums() {
        let _t = turn();
        let id = job("def f(x): return x", "1-1000", 300, "sum");
        let caps = vec!["compute.py".to_string()];
        let mut given = vec![];
        while let Some(t) = task_for_device("d1", &caps, "") {
            assert!(t.args["script"].as_str().unwrap().contains("def f(x)"));
            given.push(t);
        }
        assert_eq!(given.len(), 4, "1-300, 301-600, 601-900, 901-1000");
        // A failed chunk goes back and is taken again.
        assert!(answer(&given[0].id, false, "boom"));
        let again = task_for_device("d2", &caps, "").unwrap();
        for t in given.iter().skip(1).chain(std::iter::once(&again)) {
            let c = input_of(t);
            let v: Vec<i64> = (c["from"].as_i64().unwrap()..=c["to"].as_i64().unwrap()).collect();
            answer(&t.id, true, &format!("noise\nPFPOOL{}", serde_json::to_string(&v).unwrap()));
        }
        // A late answer from the first try does not count twice.
        answer(&given[0].id, true, "PFPOOL[1000000]");
        let j = jobs().lock().unwrap();
        let s = summary(&j[&id], true);
        assert_eq!(s.done, 4);
        assert_eq!(s.result, Some(serde_json::json!(500500)));
        assert!(!s.partial);
        assert!(s.workers.contains_key("📟 d2"));
    }

    #[test]
    fn checks_and_wrappers() {
        let _t = turn();
        assert!(create(NewJob { lang: "py".into(), code: "print(1)".into(), range: "1-2".into(), ..Default::default() }, "t").is_err());
        assert!(create(NewJob { lang: "cobol".into(), code: "x".into(), range: "1-2".into(), ..Default::default() }, "t").is_err());
        assert!(js_wrapper("function (x) { return x; }", "sum", BROWSER).contains("out = [s];"));
        assert_eq!(parse_out("[1,2]"), Some(Reply::Whole(serde_json::json!([1, 2]))));
        assert_eq!(parse_out("x\nPFPOOL[3]"), Some(Reply::Whole(serde_json::json!([3]))));
        // A relayed sum that starts with 2 is a number, not the new format.
        assert_eq!(parse_out("PFPOOL292041750"), Some(Reply::Whole(serde_json::json!(292041750))));
        assert_eq!(parse_out("PFPOOL2{\"n\": 2, \"out\": [5], \"big\": 0}"), Some(Reply::Some { n: 2, out: serde_json::json!([5]), big: 0 }));
        assert_eq!(parse_out("{\"n\": 1, \"out\": [1, 4], \"big\": 0}"), Some(Reply::Some { n: 1, out: serde_json::json!([1, 4]), big: 0 }));
        let py = python_script("def f(x): return x", &serde_json::json!({"from": 1, "to": 3}), "sum", COMPUTER);
        assert!(py.contains("'out': [sum(_r)]") && py.contains("> 60000") && py.contains("ticks_ms"));
        assert_eq!(device_limits("esp32-c3", "python"), BOARD);
        assert_eq!(device_limits("", "js"), BROWSER);
        assert_eq!(with_secs(COMPUTER, 5).secs, 5);
        assert_eq!(with_secs(BROWSER, 50).secs, 25);
    }

    #[test]
    fn slots_follow_load_and_memory() {
        assert_eq!(slots(4, Some(0.0), Some(8000), 0, 64), 4);
        // Someone else keeps two threads busy.
        assert_eq!(slots(4, Some(2.2), Some(8000), 0, 64), 1);
        // Our own parts do not count as load.
        assert_eq!(slots(4, Some(3.0), Some(8000), 3, 64), 4);
        assert_eq!(slots(4, Some(0.0), Some(200), 0, 64), 0, "too little memory: none");
        assert_eq!(slots(8, Some(0.0), Some(256 + 130), 0, 64), 2, "room for two parts");
        assert_eq!(slots(8, None, None, 0, 64), 8);
    }

    #[test]
    fn a_slow_function_returns_parts_and_finishes() {
        if !python() {
            return;
        }
        let _t = turn();
        // 0.2 s per number, parts return after 1 s: the rest comes back as new parts.
        let id = create(
            NewJob {
                lang: "py".into(),
                code: "import time\ndef f(x):\n    time.sleep(0.2)\n    return x".into(),
                range: "1-30".into(),
                chunk: 30,
                reduce: "sum".into(),
                on: "devices".into(),
                part_secs: 1,
                ..Default::default()
            },
            "t",
        )
        .unwrap();
        let caps = vec!["compute.py".to_string()];
        let mut rounds = 0;
        while let Some(t) = task_for_device("d1", &caps, "") {
            let out = run_py(&t);
            assert!(out.contains("PFPOOL2"), "{out}");
            assert!(answer(&t.id, true, &out));
            partition_ok(&id);
            rounds += 1;
            assert!(rounds < 40);
        }
        assert!(rounds > 2, "the part came back in pieces ({rounds})");
        let j = jobs().lock().unwrap();
        let s = summary(&j[&id], true);
        assert_eq!((s.result, s.failed, s.partial), (Some(serde_json::json!(465)), 0, false));
        assert!(j[&id].work.chunks.iter().all(|c| c.tries == 0), "returning the rest is not an error");
    }

    #[test]
    fn a_long_list_comes_back_whole_and_in_order() {
        if !python() {
            return;
        }
        let _t = turn();
        // 20 000 strings of ~12 bytes: 240 KB of answers, more than a part may send.
        let id = create(
            NewJob {
                lang: "py".into(),
                code: "def f(x): return 'v%09d' % x".into(),
                range: "1-20000".into(),
                chunk: 20000,
                on: "devices".into(),
                ..Default::default()
            },
            "t",
        )
        .unwrap();
        let caps = vec!["compute.py".to_string()];
        let mut n = 0;
        while let Some(t) = task_for_device("d1", &caps, "") {
            let out = run_py(&t);
            assert!(out.len() < 26_000, "{}", out.len());
            answer(&t.id, true, &out);
            n += 1;
            assert!(n < 100);
        }
        assert!(n >= 10, "{n} parts");
        let j = jobs().lock().unwrap();
        let all = values(&j[&id]);
        assert_eq!(all.len(), 20000);
        assert!(all.iter().enumerate().all(|(i, v)| v.as_str() == Some(&format!("v{:09}", i + 1))));
        let s = summary(&j[&id], true);
        assert_eq!(s.result.as_ref().unwrap()["total"], 20000);
        assert_eq!(s.result.as_ref().unwrap()["first_10000"].as_array().unwrap().len(), 10000);
    }

    #[test]
    fn a_fast_worker_gets_bigger_parts() {
        let _t = turn();
        let id = job("def f(x): return x", "1-100000000", 0, "sum");
        let caps = vec!["compute.py".to_string()];
        let mut last = HashMap::new();
        // Growth is at most fourfold a step: 8, 32, 128 … up to about 30 s of work.
        for _ in 0..9 {
            for (w, ms_per_item) in [("fast", 1u64), ("slow", 10)] {
                let t = task_for_device(w, &caps, "").unwrap();
                let c = input_of(&t);
                let len = (c["to"].as_i64().unwrap() - c["from"].as_i64().unwrap() + 1) as u64;
                age(&t.id, len * ms_per_item);
                answer(&t.id, true, &sum_answer(&t));
                last.insert(w, len);
            }
        }
        partition_ok(&id);
        assert!(last["fast"] >= 5 * last["slow"], "{last:?}");
        // About 30 s of work each: 30 000 items on the fast one, 3 000 on the slow one.
        assert!((15_000..=60_000).contains(&last["fast"]), "{last:?}");
    }

    #[test]
    fn restart_late_answers_and_lost_workers() {
        let _t = turn();
        let id = job("def f(x): return x", "1-1000", 100, "sum");
        let caps = vec!["compute.py".to_string()];
        let a = task_for_device("d1", &caps, "").unwrap();
        let b = task_for_device("d1", &caps, "").unwrap();
        answer(&a.id, true, &sum_answer(&a));
        // The registry stops: the job comes back from disk, the part in flight goes back in line.
        let dir = std::env::temp_dir().join(format!("pf-pool-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        {
            let j = jobs().lock().unwrap();
            save_job(&dir, &j[&id]);
        }
        jobs().lock().unwrap().clear();
        restore_from(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        {
            let j = jobs().lock().unwrap();
            let job = &j[&id];
            assert!(job.src.contains("def f"));
            assert_eq!(job.work.chunks.iter().filter(|c| matches!(c.state, ChunkState::Done { .. })).count(), 1, "the done part is kept");
            assert!(job.work.chunks.iter().all(|c| !matches!(c.state, ChunkState::Running { .. })));
        }
        // The old holder's late answer is dropped; the part is computed again.
        answer(&b.id, true, "PFPOOL[999999]");
        // A worker disappears with a part: after the time limit it is halved and others take it.
        let lost = task_for_device("gone", &caps, "").unwrap();
        age(&lost.id, (CHUNK_TIMEOUT + 1) * 1000);
        sweep_late();
        answer(&lost.id, true, "PFPOOL[123456789]");
        partition_ok(&id);
        let mut n = 0;
        while let Some(t) = task_for_device("d2", &caps, "") {
            if n == 0 {
                // A duplicate of an answer counts once.
                answer(&t.id, true, &sum_answer(&t));
            }
            answer(&t.id, true, &sum_answer(&t));
            n += 1;
        }
        let j = jobs().lock().unwrap();
        let s = summary(&j[&id], true);
        assert_eq!((s.result, s.failed, s.partial), (Some(serde_json::json!(500500)), 0, false));
        assert!(!s.workers.contains_key("📟 gone"));
    }

    #[test]
    fn copies_at_the_end_and_the_first_answer_wins() {
        let _t = turn();
        let id = job("def f(x): return x", "1-10", 10, "sum");
        let caps = vec!["compute.py".to_string()];
        let slow = task_for_device("slow", &caps, "").unwrap();
        assert!(task_for_device("fast", &caps, "").is_none(), "too early for a copy");
        age(&slow.id, COPY_AFTER_MS + 1);
        let copy = task_for_device("fast", &caps, "").unwrap();
        assert!(task_for_device("third", &caps, "").is_none(), "one copy at most");
        answer(&copy.id, true, "PFPOOL[55]");
        answer(&slow.id, true, "PFPOOL[1000]");
        let j = jobs().lock().unwrap();
        let s = summary(&j[&id], true);
        assert_eq!(s.result, Some(serde_json::json!(55)));
        assert!(s.workers.contains_key("📟 fast"));
    }

    #[test]
    fn one_slow_or_big_item_fails_plainly_and_the_result_says_partial() {
        let _t = turn();
        let id = job("def f(x): return x", "1-4", 4, "sum");
        let caps = vec!["compute.py".to_string()];
        // The whole part is killed for time: halved, then halved, then single items.
        let mut rounds = 0;
        while let Some(t) = task_for_device("d1", &caps, "") {
            let c = input_of(&t);
            let (a, b) = (c["from"].as_i64().unwrap(), c["to"].as_i64().unwrap());
            if (a..=b).contains(&3) {
                answer(&t.id, false, "stopped after 2 minutes; long programs belong in /run windows");
            } else {
                answer(&t.id, true, &format!("PFPOOL[{}]", (a..=b).sum::<i64>()));
            }
            rounds += 1;
            assert!(rounds < 20, "no endless retries");
        }
        let j = jobs().lock().unwrap();
        let s = summary(&j[&id], true);
        assert!(j[&id].finished.is_some());
        assert_eq!((s.result.clone(), s.failed, s.partial), (Some(serde_json::json!(7)), 1, true));
        assert_eq!(s.missing, vec!["3".to_string()]);
        assert!(s.errors[0].contains("longer than 2 minutes"), "{:?}", s.errors);
        assert!(line(&s, true).contains("неполный"));
        drop(j);
        // One item whose answer alone is too big.
        let id = create(
            NewJob {
                lang: "py".into(),
                code: "def f(x): return 'x' * 100000".into(),
                items: vec![serde_json::json!(1)],
                on: "devices".into(),
                ..Default::default()
            },
            "t",
        )
        .unwrap();
        let t = task_for_device("d1", &caps, "").unwrap();
        answer(&t.id, true, "PFPOOL2{\"n\": 0, \"out\": [], \"big\": 100003}");
        let j = jobs().lock().unwrap();
        let s = summary(&j[&id], true);
        assert!(s.partial && s.errors[0].contains("100003 bytes"), "{:?}", s.errors);
        assert_eq!(s.missing, vec!["item 0".to_string()]);
    }
}
