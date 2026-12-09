//! PentaFrame Engines, stage 1: inference engines on the farm's computers behind one
//! OpenAI-compatible address.
//!
//! - The owner turns the engine on per computer and picks a model; nothing starts by itself.
//! - The farm keeps the engine's build and the models in its own store and hands them to the
//!   computers over the local network, checked by SHA-256. Fetching anything from the
//!   internet is a button, and only with the `allow_downloads` switch on.
//! - The gateway (`/v1/models`, `/v1/chat/completions`) sends each request to one computer:
//!   only computers whose engine is ready and recently heard from, those with the model first,
//!   the least busy for their speed. A computer that fails is skipped and the request goes to
//!   another (at most 2 more tries); with none free the request waits in line up to a minute.
//!   Answers that are not streamed are only sent once whole, so a computer pulled out midway
//!   loses nothing.
//! - Everything here has a switch, off by default (see [`Switches`]).

use crate::*;
use axum::body::Body;
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use pf_engine::{EngineAdapter, EngineHandle};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 7710;
/// A computer not heard from for longer is left out: 15 s, or three heartbeats when the farm's
/// heartbeats are slower.
fn fresh_secs(st: &AppState) -> u64 {
    (st.cfg.heartbeat_secs * 3).max(15)
}
/// How long a request waits in line for a free computer.
const QUEUE_SECS: u64 = 60;
const RETRIES: usize = 2;
const RELEASE: &str = "https://github.com/sergmudrea/PentaFrame/releases/download/latest";
pub const BUILD_FILE: &str = "llama.cpp-linux-x86_64.tar.gz";
pub const PIPE_FILE: &str = "pf-pipe-linux-x86_64.tar.gz";
const RELEASE_KEY: &str = include_str!("../../../deploy/release-key.pub");

/// The owner's switches. Every one is off until the owner turns it on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Switches {
    /// The OpenAI-compatible address /v1 for programs (Open WebUI, scripts).
    #[serde(default)]
    pub gateway: bool,
    /// Downloading engines and models from the internet (by the owner's button only).
    #[serde(default)]
    pub allow_downloads: bool,
    /// Sending a request to an outside AI when the farm is busy (later stage: stays off).
    #[serde(default)]
    pub cloud_fallback: bool,
    /// Jobs: the farm's connected AI (an outside service) joins and checks the pieces' answers.
    /// Off: the farm's own models do it, nothing leaves the farm.
    #[serde(default)]
    pub external_brain: bool,
    /// One model over several computers (stage 3).
    #[serde(default)]
    pub shard_mode: bool,
    /// Taking part in internet swarms (Petals, Parallax): stage 3 at the earliest.
    #[serde(default)]
    pub public_swarm: bool,
}

/// Switches that do something now; the others are kept off until their stage.
const LIVE_SWITCHES: &[&str] = &["gateway", "allow_downloads", "external_brain", "shard_mode"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct NodeEngine {
    #[serde(default)]
    pub on: bool,
    /// The model's name in the store.
    #[serde(default)]
    pub model: String,
    /// Taken out of work from the panel (the computer's owner has `pf-agent pause`).
    #[serde(default)]
    pub paused: bool,
    /// The engine's own key (only the gateway and the engine know it).
    #[serde(default)]
    pub key: String,
    /// 0: as recommended for this computer.
    #[serde(default)]
    pub ctx: u32,
    #[serde(default)]
    pub parallel: u32,
    /// 0: the farm's port for engines.
    #[serde(default)]
    pub port: u16,
    /// Processor threads for the engine (0: all of the computer's).
    #[serde(default)]
    pub threads: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StoredFile {
    /// For models, the name clients ask for ("qwen3-0.6b"); for the build, its version.
    pub name: String,
    /// The file in the store.
    pub file: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub added: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EngineSettings {
    #[serde(default)]
    pub switches: Switches,
    #[serde(default)]
    pub nodes: BTreeMap<String, NodeEngine>,
    #[serde(default)]
    pub models: Vec<StoredFile>,
    /// The llama.cpp build from the farm's own signed release.
    #[serde(default)]
    pub build: Option<StoredFile>,
    #[serde(default)]
    pub port: u16,
    /// Shard groups: one model over several computers (stage 3).
    #[serde(default)]
    pub groups: Vec<ShardGroup>,
    /// pf-pipe, the farm's own engine for groups (from the farm's signed release).
    #[serde(default)]
    pub pipe: Option<StoredFile>,
    /// Servers that speak OpenAI's API, run by their owner (LocalAI, vLLM, GPUStack, exo,
    /// distributed-llama…): the farm checks them and routes requests to them (stage 4).
    #[serde(default)]
    pub servers: Vec<ExtServer>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ExtServer {
    pub name: String,
    /// pf_engine_openai::FLAVORS: localai, vllm, gpustack, exo, distributed-llama, openai.
    pub flavor: String,
    /// The OpenAI base address (…/v1).
    pub base: String,
    /// Its key, if it wants one (never shown back).
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub on: bool,
}

/// What the farm last heard from each outside server.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ExtSeen {
    pub ok: bool,
    pub models: Vec<String>,
    pub detail: String,
    pub at: u64,
}

pub fn ext_live() -> &'static Mutex<HashMap<String, ExtSeen>> {
    static L: OnceLock<Mutex<HashMap<String, ExtSeen>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Every 20 seconds: each outside server that is on — does it answer, which models does it offer.
pub async fn ext_watch(st: Shared) {
    loop {
        let servers = st.settings.read().unwrap().engines.servers.clone();
        let on_engines = modules::on(&st, "engines");
        for x in servers {
            if !x.on || !on_engines {
                ext_live().lock().unwrap().remove(&x.name);
                continue;
            }
            let seen = match pf_engine_openai::Endpoint::new(&x.flavor, &x.base) {
                Ok(e) => match e.models(&x.key).await {
                    Ok(models) => ExtSeen {
                        ok: !models.is_empty(),
                        detail: if models.is_empty() { "no models offered".into() } else { String::new() },
                        models,
                        at: now(),
                    },
                    Err(err) => ExtSeen { ok: false, models: vec![], detail: format!("{err:#}"), at: now() },
                },
                Err(err) => ExtSeen { ok: false, models: vec![], detail: format!("{err:#}"), at: now() },
            };
            let was = ext_live().lock().unwrap().insert(x.name.clone(), seen.clone());
            if was.map(|w| w.ok) != Some(seen.ok) {
                tracing::info!(server = %x.name, ok = seen.ok, models = %seen.models.join(","), "outside engine server");
            }
        }
        tokio::time::sleep(Duration::from_secs(20)).await;
    }
}

/// One model over several computers: the head serves it with the workers' memory (llama.cpp
/// RPC). While a group is on, its computers take no other engine work.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ShardGroup {
    pub name: String,
    pub model: String,
    pub head: String,
    pub workers: Vec<String>,
    #[serde(default)]
    pub on: bool,
    /// The workers' port (50052 by default).
    #[serde(default)]
    pub rpc_port: u16,
    /// The head's key (as an engine's own key).
    #[serde(default)]
    pub key: String,
    /// "llama.cpp" (RPC: workers lend memory, the head computes; the default) or "pf-pipe"
    /// (the farm's own engine: each computer computes its own layers in turn).
    #[serde(default)]
    pub engine: String,
    /// pf-pipe: the key the head proves to its workers.
    #[serde(default)]
    pub group_key: String,
}

impl ShardGroup {
    pub fn rpc_port(&self) -> u16 {
        if self.rpc_port == 0 {
            50052
        } else {
            self.rpc_port
        }
    }
    pub fn is_pipe(&self) -> bool {
        self.engine == "pf-pipe"
    }
    pub fn served_name(&self) -> String {
        format!("{}@shard", self.model)
    }
}

impl EngineSettings {
    pub fn port(&self) -> u16 {
        if self.port == 0 {
            DEFAULT_PORT
        } else {
            self.port
        }
    }
}

/// Models offered in the panel: small first. The owner can give any other GGUF link.
pub fn is_live(name: &str) -> bool {
    LIVE_SWITCHES.contains(&name)
}

pub const CATALOG: &[(&str, &str, &str)] = &[
    ("qwen3-0.6b", "https://huggingface.co/unsloth/Qwen3-0.6B-GGUF/resolve/main/Qwen3-0.6B-Q4_K_M.gguf", "0.4 GB · tests, weak computers"),
    ("qwen3-4b", "https://huggingface.co/unsloth/Qwen3-4B-GGUF/resolve/main/Qwen3-4B-Q4_K_M.gguf", "2.5 GB · 8 GB RAM"),
    (
        "llama-3.1-8b",
        "https://huggingface.co/bartowski/Meta-Llama-3.1-8B-Instruct-GGUF/resolve/main/Meta-Llama-3.1-8B-Instruct-Q4_K_M.gguf",
        "4.9 GB · 16 GB RAM",
    ),
];

// ---------- what the computers report ----------

struct Seen {
    report: EngineReport,
    at: u64,
    ip: String,
}

fn live() -> &'static Mutex<HashMap<String, Seen>> {
    static L: OnceLock<Mutex<HashMap<String, Seen>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Requests each computer works on now (counted by the gateway).
fn inflight() -> &'static Mutex<HashMap<String, u32>> {
    static I: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    I.get_or_init(Default::default)
}

/// Downloads in progress: name → plain-words status.
fn downloads() -> &'static Mutex<BTreeMap<String, String>> {
    static D: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    D.get_or_init(Default::default)
}

fn short(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(n).collect()
}

/// With every heartbeat.
pub fn seen(node_id: &str, report: Option<&EngineReport>, ip: &str) {
    let Some(r) = report else { return };
    let mut r = r.clone();
    for s in [&mut r.state, &mut r.engine, &mut r.version, &mut r.model_name, &mut r.backend] {
        *s = short(s, 64);
    }
    r.model_sha256 = short(&r.model_sha256, 64);
    for x in [&mut r.role, &mut r.overlay_ip, &mut r.listen] {
        *x = short(x, 64);
    }
    r.detail = short(&r.detail, 300);
    live().lock().unwrap().insert(node_id.into(), Seen { report: r, at: now(), ip: ip.into() });
}

// ---------- what each computer should run ----------

fn store(st: &AppState) -> std::path::PathBuf {
    files::root(st).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("engines")
}

pub fn hardware(node: &NodeRow) -> pf_engine::HardwareProfile {
    pf_engine::HardwareProfile::from(&node.passport)
}

/// The addresses allowed through the engines' firewall: the farm's computers and this one.
fn farm_addresses(st: &AppState) -> Vec<String> {
    let mut v: Vec<String> = st
        .db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.status == NodeStatus::Active)
        .filter_map(|n| n.last_ip.or(n.address))
        .collect();
    v.extend(lan_ip());
    v.extend(crate::tls::local_ipv4s());
    v.retain(|a| a.parse::<std::net::Ipv4Addr>().is_ok());
    v.sort();
    v.dedup();
    v
}

fn file_of(f: &StoredFile) -> EngineFile {
    EngineFile { name: f.file.clone(), sha256: f.sha256.clone(), size: f.size }
}

/// The heartbeat reply's engine part for a Linux computer of the farm.
pub fn want_for(st: &AppState, node: &NodeRow) -> EngineWant {
    let e = st.settings.read().unwrap().engines.clone();
    let off = EngineWant::default();
    // A computer of a shard group that is on works only for its group.
    // With shard_mode off every group stands, and its computers work as before.
    if let Some(g) = e.groups.iter().find(|g| e.switches.shard_mode && g.on && (g.head == node.node_id || g.workers.contains(&node.node_id))) {
        return shard_want(st, &e, g, node);
    }
    let Some(cfg) = e.nodes.get(&node.node_id) else { return off };
    let model = e.models.iter().find(|m| m.name == cfg.model);
    let (Some(model), Some(build)) = (model, &e.build) else { return off };
    if !cfg.on || cfg.paused || node.status != NodeStatus::Active || cfg.key.is_empty() || !modules::on(st, "engines") {
        return off;
    }
    let rec = pf_engine::recommend(&hardware(node));
    // The engine may take most of the memory, but always leaves room for the system.
    let ram = node.passport.ram_mb;
    let memory_max_mb = (ram * 85 / 100).max(model.size / (1 << 20) + 512).min(ram.saturating_sub(256).max(512));
    let port = if cfg.port > 0 { cfg.port } else { e.port() };
    EngineWant {
        run: true,
        engine: "llama.cpp".into(),
        binary: Some(file_of(build)),
        model: Some(file_of(model)),
        model_name: model.name.clone(),
        port,
        key: cfg.key.clone(),
        ctx: if cfg.ctx > 0 { cfg.ctx } else { rec.ctx },
        parallel: if cfg.parallel > 0 { cfg.parallel } else { rec.parallel },
        threads: if cfg.threads > 0 { cfg.threads.min(node.passport.cpu_threads.max(1)) } else { node.passport.cpu_threads },
        memory_max_mb,
        allow: farm_addresses(st),
        ..Default::default()
    }
}

/// What a computer of a shard group runs.
fn shard_want(st: &AppState, e: &EngineSettings, g: &ShardGroup, node: &NodeRow) -> EngineWant {
    let off = EngineWant::default();
    let build = if g.is_pipe() { &e.pipe } else { &e.build };
    let (Some(build), Some(model)) = (build, e.models.iter().find(|m| m.name == g.model)) else { return off };
    let engine = if g.is_pipe() { "pf-pipe" } else { "llama.cpp" };
    let rows_all = st.db.lock().unwrap().list().unwrap_or_default();
    // pf-pipe: layers split by each computer's memory (stable figures, so no restarts).
    let weights = std::iter::once(&g.head)
        .chain(g.workers.iter())
        .map(|id| rows_all.iter().find(|n| &n.node_id == id).map(|n| n.passport.ram_mb.max(256)).unwrap_or(1024).to_string())
        .collect::<Vec<_>>()
        .join(",");
    let part = |i: usize| if g.is_pipe() { format!("part:{i}:{weights}") } else { String::new() };
    let pipe_model = if g.is_pipe() { Some(file_of(model)) } else { None };
    let group_key = if g.is_pipe() { g.group_key.clone() } else { String::new() };
    if !e.switches.shard_mode || !modules::on(st, "engines") || node.status != NodeStatus::Active {
        return off;
    }
    let ram = node.passport.ram_mb;
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let ip_of = |id: &str| rows.iter().find(|n| n.node_id == id).and_then(|n| n.last_ip.clone().or(n.address.clone()));
    if node.node_id == g.head {
        // The head starts when every worker listens; it reaches them where they listen.
        let l = live().lock().unwrap();
        let mut workers = vec![];
        for w in &g.workers {
            match l.get(w).filter(|x| x.report.state == "ready" && x.report.role == "worker" && !x.report.listen.is_empty()) {
                Some(x) => workers.push(x.report.listen.clone()),
                None => return EngineWant { role: "head".into(), ..off },
            }
        }
        drop(l);
        let rec = pf_engine::recommend(&hardware(node));
        return EngineWant {
            run: true,
            engine: engine.into(),
            binary: Some(file_of(build)),
            model: Some(file_of(model)),
            model_name: g.served_name(),
            layers: part(0),
            group_key: group_key.clone(),
            port: e.nodes.get(&g.head).map(|c| c.port).filter(|p| *p > 0).unwrap_or(e.port()),
            key: g.key.clone(),
            ctx: rec.ctx,
            parallel: 1,
            threads: node.passport.cpu_threads,
            memory_max_mb: ram.saturating_sub(256).max(512),
            allow: farm_addresses(st),
            role: "head".into(),
            rpc_workers: workers,
            ..Default::default()
        };
    }
    // A worker: only the head may reach it, on the farm's encrypted network when there is one.
    let mut allow: Vec<String> = ip_of(&g.head).into_iter().collect();
    if let Some(x) = live().lock().unwrap().get(&g.head) {
        if !x.report.overlay_ip.is_empty() {
            allow.push(x.report.overlay_ip.clone());
        }
    }
    let k = g.workers.iter().position(|w| w == &node.node_id).unwrap_or(0) + 1;
    EngineWant {
        run: true,
        engine: engine.into(),
        binary: Some(file_of(build)),
        model: pipe_model,
        model_name: if g.is_pipe() { g.served_name() } else { String::new() },
        layers: part(k),
        group_key,
        port: e.port(),
        threads: node.passport.cpu_threads,
        memory_max_mb: ram.saturating_sub(256).max(512),
        allow,
        role: "worker".into(),
        rpc_port: g.rpc_port(),
        bind: ip_of(&node.node_id).unwrap_or_default(),
        ..Default::default()
    }
}

/// A shard plan for a model: the computers whose free memory together holds 1.2 × the model,
/// most memory first, in the head's network when the farm spans several.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShardPlan {
    pub model: String,
    pub need_mb: u64,
    pub head: String,
    pub workers: Vec<String>,
    pub total_mb: u64,
    pub fits: bool,
    /// Computers that hold the model alone (then a group is not needed).
    pub alone: Vec<String>,
}

pub fn plan(st: &AppState, model: &str) -> Result<ShardPlan, String> {
    let e = st.settings.read().unwrap().engines.clone();
    let m = e.models.iter().find(|m| m.name == model).ok_or("no such model in the farm's store")?;
    let need_mb = (m.size as f64 * 1.2 / 1048576.0).ceil() as u64;
    let busy: Vec<String> = e.groups.iter().filter(|g| g.on).flat_map(|g| std::iter::once(g.head.clone()).chain(g.workers.clone())).collect();
    let mut rows: Vec<NodeRow> = st
        .db
        .lock()
        .unwrap()
        .list()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|n| n.status == NodeStatus::Active && n.host.is_none() && n.passport.os == "linux" && !busy.contains(&n.node_id))
        .collect();
    let free = |n: &NodeRow| n.mem_available_mb.unwrap_or(n.passport.ram_mb / 2) * 9 / 10;
    let alone: Vec<String> = rows.iter().filter(|n| free(n) >= need_mb).map(|n| n.node_id.clone()).collect();
    rows.sort_by_key(|n| std::cmp::Reverse(free(n)));
    let net = |n: &NodeRow| n.last_ip.clone().unwrap_or_default().rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or_default();
    let head_net = rows.first().map(net).unwrap_or_default();
    // The head's network first: activations cross between them on every token.
    rows.sort_by_key(|n| (net(n) != head_net, std::cmp::Reverse(free(n))));
    let mut total = 0;
    let mut chosen = vec![];
    for n in &rows {
        if total >= need_mb && chosen.len() >= 2 {
            break;
        }
        total += free(n);
        chosen.push(n.node_id.clone());
    }
    let head = chosen.first().cloned().unwrap_or_default();
    Ok(ShardPlan { model: model.into(), need_mb, head, workers: chosen.into_iter().skip(1).collect(), total_mb: total, fits: total >= need_mb, alone })
}

// ---------- the scheduler ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub node_id: String,
    pub url: String,
    pub key: String,
    pub model: String,
    pub tokens_per_sec: f64,
    pub busy: u32,
    /// Requests it takes at once (its engine's parallel slots).
    pub slots: u32,
}

/// Computers able to take a request for `model` now ("" or "pentaframe": any model).
pub fn candidates(st: &AppState, model: &str) -> Vec<Candidate> {
    let passports: HashMap<String, pf_engine::HardwareProfile> =
        st.db.lock().unwrap().list().unwrap_or_default().iter().map(|n| (n.node_id.clone(), hardware(n))).collect();
    let s = st.settings.read().unwrap();
    let now = now();
    let fresh = fresh_secs(st);
    let any = model.is_empty() || model == "pentaframe" || model == "default";
    let l = live().lock().unwrap();
    s.engines
        .nodes
        .iter()
        .filter(|(_, c)| c.on && !c.paused && !c.key.is_empty())
        .filter(|(id, _)| !(s.engines.switches.shard_mode && s.engines.groups.iter().any(|g| g.on && (&g.head == *id || g.workers.contains(id)))))
        .filter_map(|(id, c)| {
            let seen = l.get(id)?;
            let r = &seen.report;
            let ok = r.state == "ready" && !r.paused_here && now.saturating_sub(seen.at) <= fresh && (any || r.model_name == model);
            ok.then(|| Candidate {
                node_id: id.clone(),
                url: format!("http://{}:{}", seen.ip, r.port),
                key: c.key.clone(),
                model: r.model_name.clone(),
                tokens_per_sec: r.tokens_per_sec,
                busy: r.busy,
                slots: if c.parallel > 0 { c.parallel } else { passports.get(id).map(|h| pf_engine::recommend(h).parallel).unwrap_or(1) },
            })
        })
        .chain(s.engines.groups.iter().filter(|g| g.on && s.engines.switches.shard_mode).filter_map(|g| {
            let seen = l.get(&g.head)?;
            let r = &seen.report;
            let ok = r.state == "ready" && r.role == "head" && now.saturating_sub(seen.at) <= fresh && (any || r.model_name == model);
            ok.then(|| Candidate {
                node_id: g.head.clone(),
                url: format!("http://{}:{}", seen.ip, r.port),
                key: g.key.clone(),
                model: r.model_name.clone(),
                tokens_per_sec: r.tokens_per_sec,
                busy: r.busy,
                slots: 1,
            })
        }))
        .chain({
            let ext = ext_live().lock().unwrap();
            s.engines
                .servers
                .iter()
                .filter(|x| x.on)
                .filter_map(|x| ext.get(&x.name).filter(|e| e.ok && now.saturating_sub(e.at) <= 90).map(|e| (x.clone(), e.models.clone())))
                .flat_map(|(x, models)| {
                    models.into_iter().filter(|m| any || m == model).map(move |m| Candidate {
                        node_id: format!("ext:{}", x.name),
                        url: x.base.clone(),
                        key: x.key.clone(),
                        model: m,
                        // Not measured by the farm: counted as a middling computer.
                        tokens_per_sec: 10.0,
                        busy: 0,
                        slots: 4,
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The least busy for its speed: requests in flight (ours and the engine's own count) per
/// token/s; a computer not yet measured counts as 1 token/s.
pub fn pick(c: &[Candidate], inflight: &HashMap<String, u32>, skip: &[String]) -> Option<Candidate> {
    c.iter()
        .filter(|x| !skip.contains(&x.node_id))
        .min_by(|a, b| {
            let load = |x: &Candidate| (inflight.get(&x.node_id).copied().unwrap_or(0).max(x.busy) as f64 + 1.0) / x.tokens_per_sec.max(1.0);
            load(a).partial_cmp(&load(b)).unwrap_or(std::cmp::Ordering::Equal).then(a.node_id.cmp(&b.node_id))
        })
        .cloned()
}

/// Counts a request against a computer until dropped.
struct InFlight(String);
impl InFlight {
    fn new(id: &str) -> Self {
        *inflight().lock().unwrap().entry(id.into()).or_insert(0) += 1;
        InFlight(id.into())
    }
}
impl Drop for InFlight {
    fn drop(&mut self) {
        if let Some(n) = inflight().lock().unwrap().get_mut(&self.0) {
            *n = n.saturating_sub(1);
        }
    }
}

fn adapter() -> &'static pf_engine_llamacpp::LlamaCpp {
    static A: OnceLock<pf_engine_llamacpp::LlamaCpp> = OnceLock::new();
    A.get_or_init(pf_engine_llamacpp::LlamaCpp::remote)
}

/// Free places for requests with `model` now (the farm's jobs fill them, no more).
pub fn free_slots(st: &AppState, model: &str) -> usize {
    let inf = inflight().lock().unwrap().clone();
    candidates(st, model).iter().map(|c| c.slots.saturating_sub(inf.get(&c.node_id).copied().unwrap_or(0)) as usize).sum()
}

/// One whole (not streamed) request for the farm's own jobs: to a computer with the model,
/// skipping the computers in `skip` (and adding the ones that fail to it), waiting in line up
/// to `wait`. Returns the answer and the computer that gave it.
pub async fn ask(
    st: &AppState,
    mut req: serde_json::Value,
    skip: &mut Vec<String>,
    timeout: Duration,
    wait: Duration,
) -> Result<(serde_json::Value, String), String> {
    let model = req["model"].as_str().unwrap_or("").to_string();
    req["stream"] = serde_json::json!(false);
    let until = std::time::Instant::now() + wait;
    let mut tries = 0;
    let mut last = String::new();
    loop {
        let c = candidates(st, &model);
        let node = {
            let inf = inflight().lock().unwrap();
            // A free place first; a busy computer only when no other is left.
            let free: Vec<Candidate> = c.iter().filter(|x| inf.get(&x.node_id).copied().unwrap_or(0) < x.slots).cloned().collect();
            pick(&free, &inf, skip).or_else(|| (std::time::Instant::now() >= until).then(|| pick(&c, &inf, skip)).flatten())
        };
        let Some(node) = node else {
            if std::time::Instant::now() >= until || (!c.is_empty() && c.iter().all(|x| skip.contains(&x.node_id))) {
                return Err(if last.is_empty() { format!("no computer of the farm has {model} ready") } else { last });
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            continue;
        };
        let guard = InFlight::new(&node.node_id);
        let h = EngineHandle { url: node.url.clone(), key: node.key.clone(), pid: None, unit: None };
        let r = tokio::time::timeout(timeout, async {
            let mut s = adapter().infer(&h, req.clone()).await.map_err(|e| e.to_string())?;
            let mut all = Vec::new();
            while let Some(b) = s.next().await {
                all.extend_from_slice(&b.map_err(|e| e.to_string())?);
            }
            serde_json::from_slice::<serde_json::Value>(&all).map_err(|e| format!("not JSON: {e}"))
        })
        .await;
        drop(guard);
        match r {
            Ok(Ok(v)) => return Ok((v, node.node_id)),
            Ok(Err(e)) => last = format!("{}: {e}", node.node_id),
            Err(_) => last = format!("{}: no answer in {} s", node.node_id, timeout.as_secs()),
        }
        tracing::warn!("job request failed, another computer: {last}");
        skip.push(node.node_id);
        tries += 1;
        if tries > RETRIES {
            return Err(last);
        }
    }
}

// ---------- the gateway ----------

fn openai_error(code: StatusCode, msg: &str) -> Response {
    (code, Json(serde_json::json!({"error": {"message": msg, "type": "pentaframe"}}))).into_response()
}

/// Admin, or any of the farm's program keys (Console → Create a key for a program).
pub fn caller(st: &AppState, headers: &HeaderMap) -> Result<String, Response> {
    gateway_caller(st, headers)
}

fn gateway_caller(st: &AppState, headers: &HeaderMap) -> Result<String, Response> {
    let s = st.settings.read().unwrap();
    if !s.engines.switches.gateway || !modules::on(st, "engines") {
        return Err(openai_error(StatusCode::SERVICE_UNAVAILABLE, "the farm's /v1 address is off: Engines → switches → gateway"));
    }
    drop(s);
    if let Some(t) = bearer(headers).filter(|t| t.starts_with("pfk_")) {
        let h = sha256_hex(t);
        let s = st.settings.read().unwrap();
        return s
            .chat_keys
            .iter()
            .find(|k| secret_eq(&k.hash, &h))
            .map(|k| format!("key:{}", k.name))
            .ok_or_else(|| openai_error(StatusCode::UNAUTHORIZED, "unknown key"));
    }
    require_admin(st, headers).map(|_| "admin".to_string()).map_err(|e| openai_error(e.0, &e.1))
}

/// The engines' side of /v1 is on (switch and module).
fn gateway_on(st: &AppState) -> bool {
    st.settings.read().unwrap().engines.switches.gateway && modules::on(st, "engines")
}

/// A request for one of the farm's engine models (the rest of /v1 is the farm's AI chat).
fn is_engine_model(st: &AppState, model: &str) -> bool {
    let base = model.strip_suffix("@shard").unwrap_or(model);
    if base.is_empty() {
        return false;
    }
    if st.settings.read().unwrap().engines.models.iter().any(|m| m.name == base) {
        return true;
    }
    // A model an outside server offers now.
    let servers: Vec<String> = st.settings.read().unwrap().engines.servers.iter().filter(|x| x.on).map(|x| x.name.clone()).collect();
    let l = ext_live().lock().unwrap();
    servers.iter().any(|n| l.get(n).is_some_and(|e| e.models.iter().any(|m| m == model)))
}

/// GET /v1/models: the farm's AI chat models, and the engine models ready now.
pub async fn models(State(st): State<Shared>, headers: HeaderMap) -> Response {
    let mut data: Vec<serde_json::Value> = vec![];
    let chat_err = match crate::chat::models(State(st.clone()), headers.clone()).await {
        Ok(Json(v)) => {
            data.extend(v["data"].as_array().cloned().unwrap_or_default());
            None
        }
        Err(e) => Some(e),
    };
    let engines_ok = gateway_on(&st) && gateway_caller(&st, &headers).is_ok();
    if engines_ok {
        let mut names: Vec<String> = candidates(&st, "").into_iter().map(|c| c.model).collect();
        names.sort();
        names.dedup();
        data.extend(names.iter().map(|n| serde_json::json!({"id": n, "object": "model", "created": 0, "owned_by": "pentaframe-engines"})));
        if !names.is_empty() {
            data.extend(
                crate::reduce::recipes()
                    .iter()
                    .map(|r| serde_json::json!({"id": format!("pf/{}", r.name), "object": "model", "created": 0, "owned_by": "pentaframe-jobs"})),
            );
        }
    }
    if let (Some(e), false) = (chat_err, engines_ok) {
        return e.into_response();
    }
    Json(serde_json::json!({"object": "list", "data": data})).into_response()
}

/// POST /v1/chat/completions: an engine model goes to the farm's computers, anything else to
/// the farm's AI chat (as before).
pub async fn chat(State(st): State<Shared>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let parsed = serde_json::from_slice::<serde_json::Value>(&body).ok();
    let model = parsed.as_ref().and_then(|v| v["model"].as_str().map(str::to_string)).unwrap_or_default();
    // "pf/split-summarize": a job of the farm (map-reduce), answered when done and checked.
    if model.starts_with("pf/") {
        let who = match gateway_caller(&st, &headers) {
            Ok(w) => w,
            Err(r) => return r,
        };
        return crate::reduce::as_chat(st, who, &parsed.unwrap_or_default()).await;
    }
    if !is_engine_model(&st, &model) {
        let req = match serde_json::from_slice::<crate::chat::ChatReq>(&body) {
            Ok(r) => r,
            Err(e) => return openai_error(StatusCode::BAD_REQUEST, &format!("bad request: {e}")),
        };
        return match crate::chat::completions(State(st), headers, Json(req)).await {
            Ok(r) => r,
            Err(e) => e.into_response(),
        };
    }
    engine_chat(st, headers, body).await
}

async fn engine_chat(st: Shared, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let who = match gateway_caller(&st, &headers) {
        Ok(w) => w,
        Err(r) => return r,
    };
    let Ok(req) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return openai_error(StatusCode::BAD_REQUEST, "the body is not JSON");
    };
    if !req["messages"].is_array() {
        return openai_error(StatusCode::BAD_REQUEST, "messages: an array is required");
    }
    let model = req["model"].as_str().unwrap_or("").to_string();
    let stream = req["stream"].as_bool().unwrap_or(false);
    let mut skip: Vec<String> = vec![];
    let mut last_error = String::new();
    let waited_until = now() + QUEUE_SECS;
    loop {
        let c = candidates(&st, &model);
        let next = pick(&c, &inflight().lock().unwrap(), &skip);
        let Some(node) = next else {
            let all_failed = !skip.is_empty() && c.iter().all(|x| skip.contains(&x.node_id));
            if all_failed || now() >= waited_until {
                break;
            }
            // In line: a computer may get free or come back.
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        };
        let guard = InFlight::new(&node.node_id);
        let h = EngineHandle { url: node.url.clone(), key: node.key.clone(), pid: None, unit: None };
        let mut req = req.clone();
        req["model"] = serde_json::json!(node.model);
        let sent = match node.node_id.strip_prefix("ext:") {
            Some(name) => {
                let x = st.settings.read().unwrap().engines.servers.iter().find(|x| x.name == name).cloned();
                match x.map(|x| pf_engine_openai::Endpoint::new(&x.flavor, &x.base)) {
                    Some(Ok(e)) => e.infer(&h, req).await,
                    Some(Err(e)) => Err(e),
                    None => Err(anyhow::anyhow!("the server {name} was removed")),
                }
            }
            None => adapter().infer(&h, req).await,
        };
        match sent {
            Ok(s) if stream => {
                tracing::info!(node = %node.node_id, %who, model = %node.model, "engine request (streamed)");
                // The count drops when the answer is sent whole (or the client goes away).
                let s = s.map(move |b| {
                    let _keep = &guard;
                    b.map_err(std::io::Error::other)
                });
                return Response::builder()
                    .header("content-type", "text/event-stream")
                    .header("cache-control", "no-cache")
                    .header("x-pentaframe-node", node.node_id.as_str())
                    .body(Body::from_stream(s))
                    .unwrap_or_else(|_| openai_error(StatusCode::INTERNAL_SERVER_ERROR, "response"));
            }
            Ok(mut s) => {
                // Whole before it is sent: a computer lost midway means another try, not a cut answer.
                let mut all = Vec::new();
                let mut broke = None;
                while let Some(b) = s.next().await {
                    match b {
                        Ok(b) => all.extend_from_slice(&b),
                        Err(e) => {
                            broke = Some(e);
                            break;
                        }
                    }
                }
                drop(guard);
                match broke {
                    None => {
                        tracing::info!(node = %node.node_id, %who, model = %node.model, "engine request");
                        return Response::builder()
                            .header("content-type", "application/json")
                            .header("x-pentaframe-node", node.node_id.as_str())
                            .body(Body::from(all))
                            .unwrap_or_else(|_| openai_error(StatusCode::INTERNAL_SERVER_ERROR, "response"));
                    }
                    Some(e) => last_error = format!("{}: {e}", node.node_id),
                }
            }
            Err(e) => {
                drop(guard);
                last_error = format!("{}: {e}", node.node_id);
            }
        }
        tracing::warn!("engine request failed, trying another computer: {last_error}");
        skip.push(node.node_id);
        if skip.len() > RETRIES {
            break;
        }
    }
    let msg = if last_error.is_empty() {
        if model.is_empty() {
            "no computer of the farm has an engine ready".to_string()
        } else {
            format!("no computer of the farm has {model} ready")
        }
    } else {
        format!("the farm's computers failed: {last_error}")
    };
    openai_error(StatusCode::SERVICE_UNAVAILABLE, &msg)
}

// ---------- the store ----------

/// Who may fetch the store's files: a computer of the farm (its node key) or the admin.
fn node_or_admin(st: &AppState, headers: &HeaderMap) -> Result<String, AppError> {
    if let Some(k) = bearer(headers) {
        let h = sha256_hex(k);
        let rows = st.db.lock().unwrap().list()?;
        if let Some(n) = rows.iter().find(|n| n.status == NodeStatus::Active && n.node_key_hash.as_deref().is_some_and(|x| secret_eq(x, &h))) {
            return Ok(n.name.clone());
        }
    }
    require_admin(st, headers).map(|_| "admin".into())
}

/// GET /api/v1/engines/files/{file}
pub async fn file(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<Response, AppError> {
    let who = node_or_admin(&st, &headers)?;
    let known = {
        let s = st.settings.read().unwrap();
        s.engines.models.iter().chain(s.engines.build.iter()).chain(s.engines.pipe.iter()).any(|f| f.file == name)
    };
    if !known || files::safe_rel(&name).is_none_or(|p| p.components().count() != 1) {
        return Err(err(StatusCode::NOT_FOUND, "no such file in the farm's store"));
    }
    let path = store(&st).join(&name);
    let f = tokio::fs::File::open(&path).await.map_err(|_| err(StatusCode::NOT_FOUND, "the file is gone from the store"))?;
    let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
    tracing::info!(%who, file = %name, "engine file handed out");
    Ok(Response::builder()
        .header("content-type", "application/octet-stream")
        .header("content-length", len)
        .body(Body::from_stream(tokio_util::io::ReaderStream::new(f)))
        .map_err(|e| anyhow::anyhow!(e))?)
}

#[derive(Serialize)]
struct NodeView {
    id: String,
    name: String,
    status: NodeStatus,
    hardware: pf_engine::HardwareProfile,
    recommendation: pf_engine::Recommendation,
    config: NodeEngine,
    report: Option<EngineReport>,
    heard_secs_ago: Option<u64>,
    inflight: u32,
}

/// GET /api/v1/engines
pub async fn get(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let rows = st.db.lock().unwrap().list()?;
    let s = st.settings.read().unwrap().engines.clone();
    let l = live().lock().unwrap();
    let infl = inflight().lock().unwrap().clone();
    let now = now();
    let nodes: Vec<NodeView> = rows
        .iter()
        .filter(|n| n.host.is_none() && n.status != NodeStatus::Retired && n.passport.os == "linux")
        .map(|n| {
            let mut config = s.nodes.get(&n.node_id).cloned().unwrap_or_default();
            config.key.clear();
            let seen = l.get(&n.node_id);
            NodeView {
                id: n.node_id.clone(),
                name: n.name.clone(),
                status: n.status,
                hardware: hardware(n),
                recommendation: pf_engine::recommend(&hardware(n)),
                config,
                report: seen.map(|x| x.report.clone()),
                heard_secs_ago: seen.map(|x| now.saturating_sub(x.at)),
                inflight: infl.get(&n.node_id).copied().unwrap_or(0),
            }
        })
        .collect();
    let catalog: Vec<_> = CATALOG.iter().map(|(n, u, d)| serde_json::json!({"name": n, "url": u, "about": d})).collect();
    let servers: Vec<serde_json::Value> = {
        let l = ext_live().lock().unwrap();
        s.servers
            .iter()
            .map(|x| serde_json::json!({"name": x.name, "flavor": x.flavor, "base": x.base, "on": x.on, "has_key": !x.key.is_empty(), "seen": l.get(&x.name)}))
            .collect()
    };
    Ok(Json(serde_json::json!({
        "switches": s.switches,
        "live_switches": LIVE_SWITCHES,
        "port": s.port(),
        "build": s.build,
        "models": s.models,
        "groups": s.groups.iter().map(|g| serde_json::json!({"name": g.name, "model": g.model, "served": g.served_name(), "head": g.head, "workers": g.workers, "on": g.on, "rpc_port": g.rpc_port(), "engine": if g.is_pipe() { "pf-pipe" } else { "llama.cpp" }})).collect::<Vec<_>>(),
        "pipe": s.pipe,
        "servers": servers,
        "flavors": pf_engine_openai::FLAVORS.iter().map(|f| serde_json::json!({"id": f.id, "title": f.title, "example": f.example, "license": f.license})).collect::<Vec<_>>(),
        "downloads": downloads().lock().unwrap().clone(),
        "catalog": catalog,
        "nodes": nodes,
        "module_on": modules::on(&st, "engines"),
    })))
}

#[derive(Deserialize)]
pub struct SwitchReq {
    name: String,
    on: bool,
}

/// PUT /api/v1/engines/switches
pub async fn set_switch(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<SwitchReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    switch(&st, &r.name, r.on, "admin").map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// A switch from the panel, the console or Telegram.
pub fn switch(st: &AppState, name: &str, on: bool, who: &str) -> Result<(), String> {
    if on && !LIVE_SWITCHES.contains(&name) {
        return Err("this switch belongs to a later stage of PentaFrame Engines and stays off".into());
    }
    let mut s = st.settings.read().unwrap().clone();
    let sw = &mut s.engines.switches;
    match name {
        "gateway" => sw.gateway = on,
        "allow_downloads" => sw.allow_downloads = on,
        "cloud_fallback" => sw.cloud_fallback = on,
        "external_brain" => sw.external_brain = on,
        "shard_mode" => sw.shard_mode = on,
        "public_swarm" => sw.public_swarm = on,
        _ => return Err("no such switch: gateway, allow_downloads, external_brain, cloud_fallback, shard_mode, public_swarm".to_string()),
    }
    st.save_settings(s).map_err(|e| e.to_string())?;
    tracing::warn!(switch = %name, on, "engines switch");
    crate::forensic::write(st, "", who, "engines switch", &format!("{name} {}", if on { "on" } else { "off" }), None);
    Ok(())
}

#[derive(Deserialize, Default)]
pub struct NodeReq {
    pub on: Option<bool>,
    pub model: Option<String>,
    pub paused: Option<bool>,
    pub ctx: Option<u32>,
    pub parallel: Option<u32>,
    pub port: Option<u16>,
    pub threads: Option<u32>,
}

/// PUT /api/v1/engines/nodes/{id}
pub async fn set_node(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<NodeReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    node(&st, &id, r, "admin").map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// A computer's engine from the panel, the console or Telegram.
pub fn node(st: &AppState, id: &str, r: NodeReq, who: &str) -> Result<(), String> {
    let node = st.db.lock().unwrap().by_id(id).map_err(|e| e.to_string())?.ok_or("unknown computer")?;
    if node.host.is_some() || node.passport.os != "linux" {
        return Err("engines run on the farm's Linux computers (a Windows or Mac host runs a farm VM for that)".into());
    }
    let mut s = st.settings.read().unwrap().clone();
    if let Some(m) = &r.model {
        if !m.is_empty() && !s.engines.models.iter().any(|x| &x.name == m) {
            return Err("no such model in the farm's store".into());
        }
    }
    let first_model = s.engines.models.first().map(|m| m.name.clone()).unwrap_or_default();
    let c = s.engines.nodes.entry(id.to_string()).or_default();
    if let Some(v) = r.on {
        c.on = v;
    }
    if let Some(m) = r.model {
        c.model = m;
    }
    if c.on && c.model.is_empty() {
        c.model = first_model;
    }
    if let Some(p) = r.paused {
        c.paused = p;
    }
    if let Some(x) = r.ctx {
        c.ctx = x.min(131_072);
    }
    if let Some(x) = r.parallel {
        c.parallel = x.min(64);
    }
    if let Some(x) = r.threads {
        c.threads = x.min(512);
    }
    if let Some(x) = r.port {
        if x != 0 && x < 1024 {
            return Err("the engine's port: 1024 or higher".into());
        }
        c.port = x;
    }
    if c.on && c.key.is_empty() {
        c.key = format!("pfe_{}", random_hex(24));
    }
    let what = format!("{}: on={} model={} paused={}", node.name, c.on, c.model, c.paused);
    st.save_settings(s).map_err(|e| e.to_string())?;
    tracing::warn!("engine: {what}");
    crate::forensic::write(st, "", who, "engine of a computer", &what, None);
    Ok(())
}

#[derive(Deserialize)]
pub struct GroupReq {
    pub name: String,
    pub model: String,
    pub head: String,
    pub workers: Vec<String>,
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub rpc_port: u16,
    /// "llama.cpp" (default) or "pf-pipe".
    #[serde(default)]
    pub engine: String,
}

/// POST /api/v1/engines/groups: a shard group made or changed (by its name).
pub async fn set_group(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<GroupReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    group(&st, r, "admin").map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn group(st: &AppState, r: GroupReq, who: &str) -> Result<(), String> {
    if !valid_model_name(&r.name) {
        return Err("group name: lowercase letters, digits, '.', '-', '_'".into());
    }
    if r.workers.is_empty() {
        return Err("a group needs at least one worker besides its head".into());
    }
    let rows = st.db.lock().unwrap().list().map_err(|e| e.to_string())?;
    for id in std::iter::once(&r.head).chain(r.workers.iter()) {
        let n = rows.iter().find(|n| &n.node_id == id).ok_or(format!("unknown computer {id}"))?;
        if n.host.is_some() || n.passport.os != "linux" {
            return Err(format!("{}: shard groups are made of the farm's Linux computers", n.name));
        }
    }
    if r.workers.contains(&r.head) || r.workers.iter().collect::<std::collections::HashSet<_>>().len() != r.workers.len() {
        return Err("each computer once: the head is not a worker".into());
    }
    if r.rpc_port != 0 && r.rpc_port < 1024 {
        return Err("the workers' port: 1024 or higher".into());
    }
    let mut s = st.settings.read().unwrap().clone();
    if !s.engines.models.iter().any(|m| m.name == r.model) {
        return Err("no such model in the farm's store".into());
    }
    let taken: Vec<String> =
        s.engines.groups.iter().filter(|g| g.name != r.name && g.on).flat_map(|g| std::iter::once(g.head.clone()).chain(g.workers.clone())).collect();
    if r.on && std::iter::once(&r.head).chain(r.workers.iter()).any(|id| taken.contains(id)) {
        return Err("a computer is already in another group that is on".into());
    }
    let engine = match r.engine.as_str() {
        "" | "llama.cpp" => String::new(),
        "pf-pipe" => "pf-pipe".to_string(),
        other => return Err(format!("engine {other}: llama.cpp or pf-pipe")),
    };
    let old = s.engines.groups.iter().find(|g| g.name == r.name).cloned();
    let key = old.as_ref().map(|g| g.key.clone()).filter(|k| !k.is_empty()).unwrap_or_else(|| format!("pfe_{}", random_hex(24)));
    let group_key = old.as_ref().map(|g| g.group_key.clone()).filter(|k| !k.is_empty()).unwrap_or_else(|| random_hex(32));
    s.engines.groups.retain(|g| g.name != r.name);
    let what =
        format!("{} {} {} head={} workers={} on={}", r.name, r.model, if engine.is_empty() { "llama.cpp" } else { &engine }, r.head, r.workers.join(","), r.on);
    s.engines.groups.push(ShardGroup {
        name: r.name,
        model: r.model,
        head: r.head,
        workers: r.workers,
        on: r.on,
        rpc_port: r.rpc_port,
        key,
        engine,
        group_key,
    });
    st.save_settings(s).map_err(|e| e.to_string())?;
    tracing::warn!("shard group: {what}");
    crate::forensic::write(st, "", who, "shard group", &what, None);
    Ok(())
}

/// DELETE /api/v1/engines/groups/{name}
pub async fn delete_group(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    s.engines.groups.retain(|g| g.name != name);
    st.save_settings(s)?;
    crate::forensic::write(&st, "", "admin", "shard group removed", &name, None);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ServerReq {
    pub name: String,
    pub flavor: String,
    pub base: String,
    /// Empty: keep the key it has.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub on: bool,
}

/// POST /api/v1/engines/servers: an outside server added or changed (by its name).
pub async fn set_server(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<ServerReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    server(&st, r, "admin").map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn server(st: &AppState, r: ServerReq, who: &str) -> Result<(), String> {
    if !valid_model_name(&r.name) {
        return Err("name: lowercase letters, digits, '.', '-', '_'".into());
    }
    let base = pf_engine_openai::check_base(&r.base).map_err(|e| e.to_string())?;
    if pf_engine_openai::flavor(&r.flavor).is_none() {
        return Err(format!("engine: {}", pf_engine_openai::FLAVORS.iter().map(|f| f.id).collect::<Vec<_>>().join(", ")));
    }
    let mut s = st.settings.read().unwrap().clone();
    let old_key = s.engines.servers.iter().find(|x| x.name == r.name).map(|x| x.key.clone()).unwrap_or_default();
    let key = match r.key {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => old_key,
    };
    if key.len() > 512 || key.contains(char::is_whitespace) {
        return Err("the key: one line without spaces".into());
    }
    s.engines.servers.retain(|x| x.name != r.name);
    let what = format!("{} {} {} on={}", r.name, r.flavor, base, r.on);
    s.engines.servers.push(ExtServer { name: r.name.clone(), flavor: r.flavor, base, key, on: r.on });
    st.save_settings(s).map_err(|e| e.to_string())?;
    ext_live().lock().unwrap().remove(&r.name);
    tracing::warn!("outside engine server: {what}");
    crate::forensic::write(st, "", who, "outside engine server", &what, None);
    Ok(())
}

/// DELETE /api/v1/engines/servers/{name}
pub async fn delete_server(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    s.engines.servers.retain(|x| x.name != name);
    st.save_settings(s)?;
    ext_live().lock().unwrap().remove(&name);
    crate::forensic::write(&st, "", "admin", "outside engine server removed", &name, None);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct PlanReq {
    model: String,
}

/// POST /api/v1/engines/groups/plan: which computers would hold the model together.
pub async fn plan_group(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<PlanReq>) -> ApiResult<ShardPlan> {
    require_admin(&st, &headers)?;
    plan(&st, &r.model).map(Json).map_err(|e| err(StatusCode::BAD_REQUEST, &e))
}

#[derive(Deserialize)]
pub struct FetchReq {
    name: String,
    url: String,
}

fn valid_model_name(n: &str) -> bool {
    (1..=48).contains(&n.len()) && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_')) && !n.starts_with('.')
}

/// POST /api/v1/engines/models: the owner's button "download this model" (allow_downloads on).
pub async fn fetch_model(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<FetchReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if !st.settings.read().unwrap().engines.switches.allow_downloads {
        return Err(err(StatusCode::FORBIDDEN, "downloads from the internet are off: Engines → switches → allow_downloads"));
    }
    let name = r.name.trim().to_lowercase();
    if !valid_model_name(&name) {
        return Err(err(StatusCode::BAD_REQUEST, "model name: lowercase letters, digits, '.', '-', '_' (up to 48)"));
    }
    let url = r.url.trim().to_string();
    if !url.starts_with("https://") || url.len() > 600 {
        return Err(err(StatusCode::BAD_REQUEST, "a model comes by an https:// link to a .gguf file"));
    }
    if downloads().lock().unwrap().get(&name).is_some_and(|v| !v.starts_with("failed")) {
        return Err(err(StatusCode::CONFLICT, "already downloading"));
    }
    downloads().lock().unwrap().insert(name.clone(), "starting".into());
    crate::forensic::write(&st, "", "admin", "engine model download", &format!("{name} {url}"), None);
    tokio::spawn(async move {
        let res = download(&st, &name, &url, 64 << 30).await;
        match res {
            Ok(f) => {
                let mut s = st.settings.read().unwrap().clone();
                s.engines.models.retain(|m| m.name != f.name);
                s.engines.models.push(f);
                let _ = st.save_settings(s);
                downloads().lock().unwrap().remove(&name);
                tracing::info!(model = %name, "engine model in the store");
            }
            Err(e) => {
                tracing::warn!(model = %name, "model download: {e:#}");
                downloads().lock().unwrap().insert(name, format!("failed: {e:#}"));
            }
        }
    });
    Ok(StatusCode::ACCEPTED)
}

async fn download(st: &AppState, name: &str, url: &str, max: u64) -> anyhow::Result<StoredFile> {
    use sha2::Digest;
    use tokio::io::AsyncWriteExt;
    let dir = store(st);
    tokio::fs::create_dir_all(&dir).await?;
    let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(120)).build()?;
    let mut r = http.get(url).send().await?.error_for_status()?;
    let total = r.content_length().unwrap_or(0);
    anyhow::ensure!(total <= max, "too big ({} GB)", total >> 30);
    let tmp = dir.join(format!(".{name}.part"));
    let mut out = tokio::fs::File::create(&tmp).await?;
    let mut h = Sha256::new();
    let mut got = 0u64;
    while let Some(c) = r.chunk().await? {
        got += c.len() as u64;
        anyhow::ensure!(got <= max, "too big");
        h.update(&c);
        out.write_all(&c).await?;
        let pct = match (got * 100).checked_div(total) {
            Some(p) => format!("{p}%"),
            None => format!("{} MB", got >> 20),
        };
        downloads().lock().unwrap().insert(name.into(), pct);
    }
    out.flush().await?;
    drop(out);
    let sha = hex::encode(h.finalize());
    let mut head = [0u8; 4];
    {
        use tokio::io::AsyncReadExt;
        let mut f = tokio::fs::File::open(&tmp).await?;
        let _ = f.read_exact(&mut head).await;
    }
    if &head != b"GGUF" {
        let _ = tokio::fs::remove_file(&tmp).await;
        anyhow::bail!("this is not a GGUF model file");
    }
    let file = format!("{}.gguf", &sha[..16]);
    tokio::fs::rename(&tmp, dir.join(&file)).await?;
    Ok(StoredFile { name: name.into(), file, sha256: sha, size: got, source: url.into(), added: now() })
}

#[derive(Deserialize)]
pub struct LocalReq {
    /// "model" or "build".
    kind: String,
    #[serde(default)]
    name: String,
    /// A file already on the farm (uploaded to the farm's files, /api/v1/brain/files/...).
    path: String,
}

/// POST /api/v1/engines/local: a model or an engine build brought by hand (no internet): the
/// file is moved from the farm's files into the store.
pub async fn add_local(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<LocalReq>) -> ApiResult<StoredFile> {
    require_admin(&st, &headers)?;
    let root = files::root(&st).canonicalize().map_err(|_| err(StatusCode::BAD_REQUEST, "the farm has no files yet"))?;
    let src = std::path::Path::new(&r.path).canonicalize().map_err(|_| err(StatusCode::BAD_REQUEST, "no such file on the farm"))?;
    if !src.starts_with(&root) || !src.is_file() {
        return Err(err(StatusCode::BAD_REQUEST, "only a file from the farm's files can go to the store"));
    }
    let dir = store(&st);
    tokio::fs::create_dir_all(&dir).await.map_err(anyhow::Error::from)?;
    let s2 = src.clone();
    let (sha, size, head) = tokio::task::spawn_blocking(move || -> anyhow::Result<(String, u64, Vec<u8>)> {
        let sha = pf_engine_llamacpp::sha256_file(&s2)?;
        let size = std::fs::metadata(&s2)?.len();
        let mut head = vec![0u8; 4];
        use std::io::Read;
        let _ = std::fs::File::open(&s2)?.read(&mut head)?;
        Ok((sha, size, head))
    })
    .await
    .map_err(anyhow::Error::from)??;
    let f = match r.kind.as_str() {
        "model" => {
            let name = r.name.trim().to_lowercase();
            if !valid_model_name(&name) {
                return Err(err(StatusCode::BAD_REQUEST, "model name: lowercase letters, digits, '.', '-', '_' (up to 48)"));
            }
            if head != b"GGUF" {
                return Err(err(StatusCode::BAD_REQUEST, "this is not a GGUF model file"));
            }
            StoredFile { name, file: format!("{}.gguf", &sha[..16]), sha256: sha, size, source: "brought by hand".into(), added: now() }
        }
        "build" => {
            let list = tokio::process::Command::new("tar").arg("-tzf").arg(&src).output().await.map_err(anyhow::Error::from)?;
            let names = String::from_utf8_lossy(&list.stdout).to_string();
            if !list.status.success() || !names.lines().any(|l| l.trim_start_matches("./") == "llama-server") {
                return Err(err(StatusCode::BAD_REQUEST, "an engine build is a .tar.gz with llama-server in it"));
            }
            let v = tokio::process::Command::new("tar").arg("-xzOf").arg(&src).arg("./VERSION").output().await.ok();
            let version = v
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|v| !v.is_empty() && v.len() < 40)
                .unwrap_or_else(|| "llama.cpp".into());
            StoredFile { name: version, file: format!("llama.cpp-{}.tar.gz", &sha[..16]), sha256: sha, size, source: "brought by hand".into(), added: now() }
        }
        "pipe" => {
            let list = tokio::process::Command::new("tar").arg("-tzf").arg(&src).output().await.map_err(anyhow::Error::from)?;
            let names = String::from_utf8_lossy(&list.stdout).to_string();
            if !list.status.success() || !names.lines().any(|l| l.trim_start_matches("./") == "pf-pipe") {
                return Err(err(StatusCode::BAD_REQUEST, "a pf-pipe build is a .tar.gz with pf-pipe in it"));
            }
            let v = tokio::process::Command::new("tar").arg("-xzOf").arg(&src).arg("./VERSION").output().await.ok();
            let version =
                v.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|v| !v.is_empty() && v.len() < 40).unwrap_or_else(|| "pf-pipe".into());
            StoredFile { name: version, file: format!("pf-pipe-{}.tar.gz", &sha[..16]), sha256: sha, size, source: "brought by hand".into(), added: now() }
        }
        _ => return Err(err(StatusCode::BAD_REQUEST, "kind: model, build or pipe")),
    };
    if tokio::fs::rename(&src, dir.join(&f.file)).await.is_err() {
        tokio::fs::copy(&src, dir.join(&f.file)).await.map_err(anyhow::Error::from)?;
        let _ = tokio::fs::remove_file(&src).await;
    }
    let mut s = st.settings.read().unwrap().clone();
    match r.kind.as_str() {
        "model" => {
            s.engines.models.retain(|m| m.name != f.name);
            s.engines.models.push(f.clone());
        }
        "pipe" => s.engines.pipe = Some(f.clone()),
        _ => s.engines.build = Some(f.clone()),
    }
    st.save_settings(s)?;
    crate::forensic::write(&st, "", "admin", "engine store", &format!("{} {} {}", r.kind, f.name, f.sha256), None);
    Ok(Json(f))
}

/// DELETE /api/v1/engines/models/{name}
pub async fn delete_model(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    if s.engines.nodes.values().any(|n| n.on && n.model == name) {
        return Err(err(StatusCode::CONFLICT, "a computer runs this model: switch its engine off or give it another model first"));
    }
    let Some(f) = s.engines.models.iter().find(|m| m.name == name).cloned() else {
        downloads().lock().unwrap().remove(&name);
        return Ok(StatusCode::NO_CONTENT);
    };
    s.engines.models.retain(|m| m.name != name);
    st.save_settings(s)?;
    let _ = tokio::fs::remove_file(store(&st).join(&f.file)).await;
    Ok(StatusCode::NO_CONTENT)
}

/// The llama.cpp build from the farm's own release, checked against the release's signed
/// SHA256SUMS (the same key as the farm's updates).
/// A file of the farm's signed release into the store: the release's checksums are checked
/// against the farm's own key first, then the file against them.
async fn fetch_build(st: &AppState, asset: &str, prefix: &str) -> anyhow::Result<StoredFile> {
    let dir = store(st);
    tokio::fs::create_dir_all(&dir).await?;
    let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(120)).build()?;
    let sums = http.get(format!("{RELEASE}/SHA256SUMS")).send().await?.error_for_status()?.bytes().await?;
    let sig = http.get(format!("{RELEASE}/SHA256SUMS.sig")).send().await?.error_for_status()?.bytes().await?;
    let t = dir.join(".sig-check");
    tokio::fs::create_dir_all(&t).await?;
    tokio::fs::write(t.join("SUMS"), &sums).await?;
    tokio::fs::write(t.join("SUMS.sig"), &sig).await?;
    tokio::fs::write(t.join("key.pem"), RELEASE_KEY).await?;
    let ok = tokio::process::Command::new("openssl")
        .args(["pkeyutl", "-verify", "-pubin", "-inkey"])
        .arg(t.join("key.pem"))
        .args(["-rawin", "-in"])
        .arg(t.join("SUMS"))
        .arg("-sigfile")
        .arg(t.join("SUMS.sig"))
        .output()
        .await?;
    let _ = tokio::fs::remove_dir_all(&t).await;
    anyhow::ensure!(ok.status.success(), "the release's signature is BAD: nothing taken");
    let want = String::from_utf8_lossy(&sums)
        .lines()
        .find_map(|l| {
            let (h, f) = l.split_once(char::is_whitespace)?;
            (f.trim().trim_start_matches('*') == asset).then(|| h.to_string())
        })
        .ok_or_else(|| anyhow::anyhow!("the release has no {asset} yet"))?;
    let part = dir.join(format!(".{prefix}.part"));
    let mut f = download_raw(&http, &format!("{RELEASE}/{asset}"), &part, 512 << 20).await?;
    anyhow::ensure!(f.sha256 == want, "the engine build does not match the signed checksum");
    let file = format!("{prefix}-{}.tar.gz", &want[..16]);
    tokio::fs::rename(&part, dir.join(&file)).await?;
    let version = tokio::process::Command::new("tar").arg("-xzOf").arg(dir.join(&file)).arg("./VERSION").output().await.ok();
    let version =
        version.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|v| !v.is_empty() && v.len() < 40).unwrap_or_else(|| prefix.into());
    f.name = version;
    f.file = file;
    f.source = format!("{RELEASE}/{asset}");
    f.added = now();
    Ok(f)
}

async fn download_raw(http: &reqwest::Client, url: &str, dest: &std::path::Path, max: u64) -> anyhow::Result<StoredFile> {
    use sha2::Digest;
    use tokio::io::AsyncWriteExt;
    let mut r = http.get(url).send().await?.error_for_status()?;
    let mut out = tokio::fs::File::create(dest).await?;
    let mut h = Sha256::new();
    let mut got = 0u64;
    while let Some(c) = r.chunk().await? {
        got += c.len() as u64;
        anyhow::ensure!(got <= max, "too big");
        h.update(&c);
        out.write_all(&c).await?;
    }
    out.flush().await?;
    Ok(StoredFile { sha256: hex::encode(h.finalize()), size: got, ..Default::default() })
}

/// POST /api/v1/engines/build: the owner's button "get the engine" (allow_downloads on).
pub async fn get_build(State(st): State<Shared>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    get_release_file(st, false, "admin").map_err(|(c, m)| err(c, &m))
}

/// POST /api/v1/engines/pipe: the same for pf-pipe, the farm's own engine for groups.
pub async fn get_pipe(State(st): State<Shared>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    get_release_file(st, true, "admin").map_err(|(c, m)| err(c, &m))
}

/// Download llama.cpp's build (`pipe` false) or pf-pipe's from the farm's signed release.
pub fn get_release_file(st: Shared, pipe: bool, who: &str) -> Result<StatusCode, (StatusCode, String)> {
    if !st.settings.read().unwrap().engines.switches.allow_downloads {
        return Err((StatusCode::FORBIDDEN, "downloads from the internet are off: Engines → switches → allow_downloads".into()));
    }
    let (tag, asset, prefix) = if pipe { ("pf-pipe", PIPE_FILE, "pf-pipe") } else { ("llama.cpp", BUILD_FILE, "llama.cpp") };
    if downloads().lock().unwrap().get(tag).is_some_and(|v| !v.starts_with("failed")) {
        return Err((StatusCode::CONFLICT, "already downloading".into()));
    }
    downloads().lock().unwrap().insert(tag.into(), "starting".into());
    crate::forensic::write(&st, "", who, "engine build download", asset, None);
    tokio::spawn(async move {
        match fetch_build(&st, asset, prefix).await {
            Ok(f) => {
                let mut s = st.settings.read().unwrap().clone();
                let slot = if pipe { &mut s.engines.pipe } else { &mut s.engines.build };
                let old = slot.replace(f.clone());
                let _ = st.save_settings(s);
                if let Some(o) = old.filter(|o| o.file != f.file) {
                    let _ = tokio::fs::remove_file(store(&st).join(&o.file)).await;
                }
                downloads().lock().unwrap().remove(tag);
                tracing::info!(version = %f.name, "{tag} build in the store");
            }
            Err(e) => {
                tracing::warn!("{tag} build: {e:#}");
                downloads().lock().unwrap().insert(tag.into(), format!("failed: {e:#}"));
            }
        }
    });
    Ok(StatusCode::ACCEPTED)
}

/// /engines in the console and Telegram: a short state of the farm's engines.
pub fn summary(st: &AppState, ru: bool) -> String {
    let s = st.settings.read().unwrap().engines.clone();
    let l = live().lock().unwrap();
    let names: HashMap<String, String> = st.db.lock().unwrap().list().unwrap_or_default().into_iter().map(|n| (n.node_id, n.name)).collect();
    let mut out = vec![if ru { "🧠 Движки ИИ:".to_string() } else { "🧠 AI engines:".to_string() }];
    for (id, c) in s.nodes.iter().filter(|(_, c)| c.on) {
        let r = l.get(id).map(|x| x.report.clone()).unwrap_or_default();
        out.push(format!(
            "  {} {} · {} · {}{}",
            match r.state.as_str() {
                "ready" => "✅",
                "error" => "⚠️",
                "paused" => "⏸",
                _ => "⏳",
            },
            names.get(id).cloned().unwrap_or_else(|| id.clone()),
            c.model,
            r.state,
            if r.tokens_per_sec > 0.0 { format!(" · {:.1} tok/s", r.tokens_per_sec) } else { String::new() }
        ));
    }
    if out.len() == 1 {
        out.push(if ru {
            "  ни на одном компьютере не включён (панель → Движки)".into()
        } else {
            "  on no computer yet (panel → Engines)".into()
        });
    }
    out.push(format!(
        "{} /v1: {}",
        if ru { "Адрес" } else { "Address" },
        if s.switches.gateway {
            if ru {
                "включён"
            } else {
                "on"
            }
        } else if ru {
            "выключен"
        } else {
            "off"
        }
    ));
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: &str, tps: f64, busy: u32) -> Candidate {
        Candidate { node_id: id.into(), url: String::new(), key: String::new(), model: "m".into(), tokens_per_sec: tps, busy, slots: 1 }
    }

    #[test]
    fn least_busy_for_its_speed() {
        let all = [c("slow", 5.0, 0), c("fast", 20.0, 0)];
        let mut inf = HashMap::new();
        assert_eq!(pick(&all, &inf, &[]).unwrap().node_id, "fast");
        inf.insert("fast".to_string(), 5);
        assert_eq!(pick(&all, &inf, &[]).unwrap().node_id, "slow", "6/20 > 1/5");
        assert_eq!(pick(&all, &HashMap::new(), &["fast".into()]).unwrap().node_id, "slow", "a failed computer is skipped");
        assert!(pick(&all, &HashMap::new(), &["fast".into(), "slow".into()]).is_none());
        let busy_engine = [c("a", 10.0, 3), c("b", 10.0, 0)];
        assert_eq!(pick(&busy_engine, &HashMap::new(), &[]).unwrap().node_id, "b", "the engine's own count matters too");
    }

    #[test]
    fn spread_over_equal_computers() {
        let all = [c("a", 10.0, 0), c("b", 10.0, 0), c("c", 10.0, 0)];
        let mut inf: HashMap<String, u32> = HashMap::new();
        let mut got = vec![];
        for _ in 0..6 {
            let p = pick(&all, &inf, &[]).unwrap();
            *inf.entry(p.node_id.clone()).or_default() += 1;
            got.push(p.node_id);
        }
        assert_eq!(got, ["a", "b", "c", "a", "b", "c"]);
    }

    #[test]
    fn names_and_switches() {
        assert!(valid_model_name("qwen3-0.6b") && !valid_model_name("../x") && !valid_model_name("Big Model"));
        let s = Switches::default();
        assert!(!s.gateway && !s.allow_downloads && !s.cloud_fallback && !s.shard_mode && !s.public_swarm, "everything off by default");
        assert_eq!(EngineSettings::default().port(), DEFAULT_PORT);
    }

    #[test]
    fn reports_are_trimmed() {
        let r = EngineReport { state: "ready".into(), detail: "x".repeat(5000), model_name: "m\n\u{7}".into(), ..Default::default() };
        seen("n-trim", Some(&r), "10.0.0.5");
        let l = live().lock().unwrap();
        let s = &l["n-trim"];
        assert_eq!(s.report.detail.len(), 300);
        assert_eq!(s.report.model_name, "m");
        assert_eq!(s.ip, "10.0.0.5");
    }
}
