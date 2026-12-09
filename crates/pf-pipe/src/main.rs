//! pf-pipe: PentaFrame's own engine for one model over several computers.
//!
//! The layers of a GGUF model are split into ranges, one per computer, in order. The head holds
//! the first range plus the token embedding and the output; each worker holds a later range.
//! A token's hidden state goes from the head through every worker in turn and back to the head,
//! which picks the next token. The head serves an OpenAI-style `/v1` address like llama-server.
//!
//!   pf-pipe worker --model M --layers 14..28 --host 10.42.1.0 --port 50061 --key-file K
//!   pf-pipe head   --model M --layers 0..14 --workers 10.42.1.0:50061 --key-file K \
//!                  --port 8080 --api-key-file A --alias qwen3-8b
//!   pf-pipe run    --model M --split 3 --prompt "2+2?"     (all parts in one process: checks)

pub mod model;
mod tok;
mod wire;

use anyhow::{bail, Context, Result};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser, Subcommand};
use model::{from_bytes, to_bytes, Part, Sampler};
use serde_json::json;
use std::net::TcpListener;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tok::{Msg, Tok};

#[derive(Parser)]
#[command(name = "pf-pipe", version, about = "One GGUF model over several computers (PentaFrame Engines)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Hold a range of layers for a head.
    Worker {
        #[arg(long)]
        model: PathBuf,
        #[arg(long, value_parser = range)]
        layers: Layers,
        #[arg(long)]
        host: String,
        #[arg(long)]
        port: u16,
        /// The group's key (the head proves it knows it).
        #[arg(long)]
        key_file: PathBuf,
        #[arg(long, default_value_t = 0)]
        threads: usize,
    },
    /// Hold the first layers, the embedding and the output; serve /v1.
    Head {
        #[arg(long)]
        model: PathBuf,
        #[arg(long, value_parser = range)]
        layers: Layers,
        /// Workers in layer order: host:port,host:port
        #[arg(long, value_delimiter = ',')]
        workers: Vec<String>,
        #[arg(long)]
        key_file: PathBuf,
        #[arg(long, default_value = "0.0.0.0")]
        host: String,
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// The key programs must send (Authorization: Bearer …); /health stays open.
        #[arg(long)]
        api_key_file: Option<PathBuf>,
        #[arg(long, default_value = "model")]
        alias: String,
        #[arg(long, default_value_t = 0)]
        threads: usize,
    },
    /// Answer one prompt with every part in this process (for checks and comparisons).
    Run {
        #[arg(long)]
        model: PathBuf,
        #[arg(long)]
        prompt: String,
        /// Split the layers into this many parts, as over that many computers.
        #[arg(long, default_value_t = 1)]
        split: usize,
        #[arg(short = 'n', long, default_value_t = 32)]
        max_tokens: usize,
        #[arg(long, default_value_t = 0.0)]
        temp: f32,
        /// Chat with the model's template (default) or the raw prompt.
        #[arg(long)]
        raw: bool,
        #[arg(long)]
        think: bool,
        /// Print the token ids too.
        #[arg(long)]
        ids: bool,
        #[arg(long, default_value_t = 0)]
        threads: usize,
    },
}

/// Which layers: `A..B`, or `part:I:W0,W1,…` — part I of the model's layers split in
/// proportion to the weights (the farm sends the computers' memory, not knowing the model's
/// layer count).
#[derive(Clone, Debug)]
enum Layers {
    Range(Range<usize>),
    Part(usize, Vec<f64>),
}

impl Layers {
    fn resolve(&self, total: usize) -> Result<Range<usize>> {
        match self {
            Layers::Range(r) => Ok(r.clone()),
            Layers::Part(i, w) => {
                let parts = model::split_layers(total, w);
                parts.get(*i).cloned().with_context(|| format!("part {i} of {} parts", parts.len()))
            }
        }
    }
}

fn range(s: &str) -> Result<Layers, String> {
    if let Some(rest) = s.strip_prefix("part:") {
        let (i, w) = rest.split_once(':').ok_or("part:I:W0,W1,…")?;
        let w: Vec<f64> = w.split(',').map(|x| x.parse::<f64>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
        let i: usize = i.parse().map_err(|e: std::num::ParseIntError| e.to_string())?;
        if i >= w.len() || w.iter().any(|x| !x.is_finite() || *x <= 0.0) {
            return Err("part:I:W0,W1,… with I below the number of positive weights".into());
        }
        return Ok(Layers::Part(i, w));
    }
    let (a, b) = s.split_once("..").ok_or("layers as A..B or part:I:W0,W1,…")?;
    Ok(Layers::Range(a.parse::<usize>().map_err(|e| e.to_string())?..b.parse::<usize>().map_err(|e| e.to_string())?))
}

fn layer_count(model: &std::path::Path) -> Result<usize> {
    Ok(model::Config::from_gguf(&model::Gguf::open(model)?.ct)?.layers)
}

fn threads(n: usize) {
    if n > 0 {
        let _ = rayon::ThreadPoolBuilder::new().num_threads(n).build_global();
    }
}

fn read_key(p: &PathBuf) -> Result<Vec<u8>> {
    let k = std::fs::read_to_string(p).with_context(|| format!("key file {}", p.display()))?;
    let k = k.trim();
    anyhow::ensure!(k.len() >= 16, "the key in {} is too short (16 characters at least)", p.display());
    Ok(k.as_bytes().to_vec())
}

/// Where a model's layers go next: in this process, or over the network.
enum Next {
    Local(Box<Part>),
    Remote(wire::Link),
}

/// The head with everything behind it.
struct Pipe {
    head: Part,
    next: Vec<Next>,
    tok: Tok,
    /// Tokens whose keys and values are held, in order.
    fed: Vec<u32>,
}

impl Pipe {
    fn step(&mut self, ids: &[u32], pos: usize) -> Result<Vec<f32>> {
        self.head.truncate(pos)?;
        let mut x = self.head.embed(ids)?;
        x = self.head.forward(&x, pos)?;
        for n in &mut self.next {
            x = match n {
                Next::Local(p) => {
                    p.truncate(pos)?;
                    p.forward(&x, pos)?
                }
                Next::Remote(l) => {
                    let (t, h, b) = to_bytes(&x)?;
                    from_bytes(t, h, &l.forward(pos, t, h, &b)?)?
                }
            };
        }
        self.head.logits(&x)
    }

    /// Answer a prompt (token ids); `out` gets the text as it grows. Returns the answer, the
    /// prompt's length, the answer's length and why it stopped.
    fn generate(&mut self, ids: &[u32], max: usize, s: &mut Sampler, mut out: impl FnMut(&str) -> bool) -> Result<(String, usize, usize, &'static str)> {
        anyhow::ensure!(!ids.is_empty(), "an empty prompt");
        // Reuse what the last turn left: the common start, all but the last prompt token.
        let common = self.fed.iter().zip(ids).take_while(|(a, b)| a == b).count().min(ids.len() - 1);
        self.fed.truncate(common);
        let mut logits = self.step(&ids[common..], common)?;
        self.fed.extend_from_slice(&ids[common..]);
        let mut got: Vec<u32> = vec![];
        let mut shown = 0;
        let mut why = "length";
        for _ in 0..max {
            let next = s.pick(&logits);
            if self.tok.eos.contains(&next) {
                why = "stop";
                break;
            }
            got.push(next);
            let text = self.tok.decode(&got);
            // Hold back a half-made character until its other bytes come.
            if !text.ends_with('\u{FFFD}') && text.len() > shown {
                let keep = out(&text[shown..]);
                shown = text.len();
                if !keep {
                    why = "stop";
                    break;
                }
            }
            let pos = self.fed.len();
            logits = self.step(&[next], pos)?;
            self.fed.push(next);
        }
        Ok((self.tok.decode(&got), ids.len(), got.len(), why))
    }
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Worker { model, layers, host, port, key_file, threads: n } => {
            let layers = layers.resolve(layer_count(&model)?)?;
            worker(model, layers, &host, port, &read_key(&key_file)?, n)
        }
        Cmd::Run { model, prompt, split, max_tokens, temp, raw, think, ids, threads: n } => {
            threads(n);
            let layers = layer_count(&model)?;
            let parts = model::split_layers(layers, &vec![1.0; split.max(1)]);
            let t0 = Instant::now();
            let head = Part::load(&model, parts[0].clone(), true)?;
            let tok = Tok::from_gguf(head.metadata())?;
            let next = parts[1..].iter().map(|r| Part::load(&model, r.clone(), false).map(|p| Next::Local(Box::new(p)))).collect::<Result<Vec<_>>>()?;
            eprintln!("loaded {} layers as {:?} in {:.1} s", layers, parts, t0.elapsed().as_secs_f32());
            let mut p = Pipe { head, next, tok, fed: vec![] };
            let prompt_ids = if raw { p.tok.encode(&prompt)? } else { p.tok.chat(&[Msg { role: "user".into(), content: prompt }], think)? };
            let t1 = Instant::now();
            let mut all = vec![];
            let (text, np, ng, why) = p.generate(&prompt_ids, max_tokens, &mut Sampler::new(temp, 0.95, 42), |s| {
                all.push(s.to_string());
                true
            })?;
            let secs = t1.elapsed().as_secs_f32();
            println!("{text}");
            if ids {
                let gen = &p.fed[prompt_ids.len()..];
                eprintln!("ids: {gen:?}");
            }
            eprintln!("prompt {np} tokens, answer {ng} tokens ({why}), {:.1} tok/s overall", ng as f32 / secs.max(1e-3));
            Ok(())
        }
        Cmd::Head { model, layers, workers, key_file, host, port, api_key_file, alias, threads: n } => {
            threads(n);
            let key = read_key(&key_file)?;
            let layers = layers.resolve(layer_count(&model)?)?;
            let head = Part::load(&model, layers.clone(), true)?;
            let total = head.cfg.layers;
            let tok = Tok::from_gguf(head.metadata())?;
            let mut next = vec![];
            for w in &workers {
                next.push(Next::Remote(wire::Link::connect(w, &key)?));
            }
            if workers.is_empty() && layers.end != total {
                bail!("the head holds layers {}..{} of {total} and has no workers for the rest", layers.start, layers.end);
            }
            let api_key = match api_key_file {
                Some(p) => Some(std::fs::read_to_string(&p).with_context(|| format!("{}", p.display()))?.trim().to_string()),
                None => None,
            };
            eprintln!("pf-pipe head: layers {}..{} of {total} here, {} worker(s), /v1 on {host}:{port} as {alias}", layers.start, layers.end, workers.len());
            let st = Arc::new(Srv {
                pipe: Mutex::new(Pipe { head, next, tok, fed: vec![] }),
                alias,
                api_key,
                busy: AtomicUsize::new(0),
                tps_milli: AtomicU64::new(0),
            });
            serve(st, &host, port)
        }
    }
}

// ---------- the worker ----------

fn worker(model: PathBuf, layers: Range<usize>, host: &str, port: u16, key: &[u8], n: usize) -> Result<()> {
    threads(n);
    let mut part = Part::load(&model, layers.clone(), false)?;
    let l = TcpListener::bind((host, port)).with_context(|| format!("listen on {host}:{port}"))?;
    eprintln!("pf-pipe worker: layers {}..{} of {}, listening on {host}:{port}", layers.start, layers.end, part.cfg.layers);
    // One head at a time: the next connection waits until this one ends.
    for s in l.incoming() {
        let mut s = match s {
            Ok(s) => s,
            Err(_) => continue,
        };
        let _ = s.set_nodelay(true);
        let peer = s.peer_addr().map(|a| a.to_string()).unwrap_or_default();
        match wire::accept(&mut s, key) {
            Ok(true) => eprintln!("head connected from {peer}"),
            _ => {
                eprintln!("refused {peer}: no group key");
                continue;
            }
        }
        loop {
            let b = match wire::read_frame(&mut s) {
                Ok(b) => b,
                Err(_) => break,
            };
            let r = match wire::parse(&b) {
                Ok(wire::Req::Ping) => wire::write_frame(&mut s, b"K"),
                Ok(wire::Req::Forward { pos, t, h, states }) => {
                    let r = (|| -> Result<(usize, usize, Vec<u8>)> {
                        part.truncate(pos)?;
                        anyhow::ensure!(part.cached() == pos, "the head asked for position {pos}, this worker holds {}", part.cached());
                        let x = part.forward(&from_bytes(t, h, &states)?, pos)?;
                        to_bytes(&x)
                    })();
                    match r {
                        Ok((t, h, b)) => wire::answer(&mut s, t, h, &b),
                        Err(e) => wire::error(&mut s, &format!("{e:#}")),
                    }
                }
                Err(e) => wire::error(&mut s, &format!("{e:#}")),
            };
            if r.is_err() {
                break;
            }
        }
        eprintln!("head {peer} went away");
        part.truncate(0)?;
    }
    Ok(())
}

// ---------- the head's /v1 ----------

struct Srv {
    pipe: Mutex<Pipe>,
    alias: String,
    api_key: Option<String>,
    busy: AtomicUsize,
    tps_milli: AtomicU64,
}

fn serve(st: Arc<Srv>, host: &str, port: u16) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    rt.block_on(async move {
        let app = Router::new()
            .route("/health", get(|| async { Json(json!({"status": "ok"})) }))
            .route("/metrics", get(metrics))
            .route("/v1/models", get(models))
            .route("/v1/chat/completions", post(chat))
            .with_state(st);
        let l = tokio::net::TcpListener::bind((host, port)).await?;
        axum::serve(l, app).await?;
        Ok(())
    })
}

fn authorized(st: &Srv, h: &HeaderMap) -> bool {
    match &st.api_key {
        None => true,
        Some(k) => h.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(|v| v.trim() == k).unwrap_or(false),
    }
}

fn denied() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({"error": {"message": "Invalid API Key", "type": "authentication_error"}}))).into_response()
}

async fn metrics(State(st): State<Arc<Srv>>, h: HeaderMap) -> Response {
    if !authorized(&st, &h) {
        return denied();
    }
    // The same names as llama-server, so the farm reads both alike.
    format!(
        "llamacpp:predicted_tokens_seconds {:.3}\nllamacpp:requests_processing {}\n",
        st.tps_milli.load(Ordering::Relaxed) as f64 / 1000.0,
        st.busy.load(Ordering::Relaxed)
    )
    .into_response()
}

async fn models(State(st): State<Arc<Srv>>, h: HeaderMap) -> Response {
    if !authorized(&st, &h) {
        return denied();
    }
    Json(json!({"object": "list", "data": [{"id": st.alias, "object": "model", "created": 0, "owned_by": "pf-pipe"}]})).into_response()
}

#[derive(serde::Deserialize)]
struct ChatReq {
    #[serde(default)]
    messages: Vec<Msg>,
    #[serde(default)]
    stream: bool,
    max_tokens: Option<usize>,
    max_completion_tokens: Option<usize>,
    temperature: Option<f32>,
    top_p: Option<f32>,
    seed: Option<u64>,
    #[serde(default)]
    chat_template_kwargs: serde_json::Value,
}

async fn chat(State(st): State<Arc<Srv>>, h: HeaderMap, Json(r): Json<ChatReq>) -> Response {
    if !authorized(&st, &h) {
        return denied();
    }
    let think = r.chat_template_kwargs.get("enable_thinking").and_then(|v| v.as_bool()).unwrap_or(true);
    let max = r.max_completion_tokens.or(r.max_tokens).unwrap_or(1024).min(8192);
    let mut sampler = Sampler::new(
        r.temperature.unwrap_or(0.8),
        r.top_p.unwrap_or(0.95),
        r.seed.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)),
    );
    let id = format!("chatcmpl-{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or(0));
    let alias = st.alias.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let st2 = st.clone();
    let stream = r.stream;
    let msgs = r.messages;
    let job = tokio::task::spawn_blocking(move || -> Result<(String, usize, usize, &'static str)> {
        st2.busy.fetch_add(1, Ordering::Relaxed);
        let res = (|| {
            let mut p = st2.pipe.lock().map_err(|_| anyhow::anyhow!("the engine broke on an earlier request"))?;
            let ids = p.tok.chat(&msgs, think)?;
            let t0 = Instant::now();
            let r = p.generate(&ids, max, &mut sampler, |s| !stream || tx.send(s.to_string()).is_ok())?;
            if r.2 > 0 {
                st2.tps_milli.store((r.2 as f64 / t0.elapsed().as_secs_f64().max(1e-3) * 1000.0) as u64, Ordering::Relaxed);
            }
            Ok(r)
        })();
        st2.busy.fetch_sub(1, Ordering::Relaxed);
        res
    });
    if !stream {
        return match job.await {
            Ok(Ok((text, np, ng, why))) => Json(json!({
                "id": id, "object": "chat.completion", "created": 0, "model": alias,
                "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": why}],
                "usage": {"prompt_tokens": np, "completion_tokens": ng, "total_tokens": np + ng}
            }))
            .into_response(),
            Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"message": format!("{e:#}")}}))).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"message": e.to_string()}}))).into_response(),
        };
    }
    let (btx, brx) = tokio::sync::mpsc::unbounded_channel::<Result<String, std::io::Error>>();
    tokio::spawn(async move {
        let chunk = |delta: serde_json::Value, why: Option<&str>| {
            format!(
                "data: {}\n\n",
                json!({"id": id, "object": "chat.completion.chunk", "created": 0, "model": alias, "choices": [{"index": 0, "delta": delta, "finish_reason": why}]})
            )
        };
        let _ = btx.send(Ok(chunk(json!({"role": "assistant", "content": ""}), None)));
        while let Some(s) = rx.recv().await {
            let _ = btx.send(Ok(chunk(json!({"content": s}), None)));
        }
        let why = match job.await {
            Ok(Ok(r)) => r.3,
            Ok(Err(e)) => {
                let _ = btx.send(Ok(format!("data: {}\n\n", json!({"error": {"message": format!("{e:#}")}}))));
                "stop"
            }
            Err(_) => "stop",
        };
        let _ = btx.send(Ok(chunk(json!({}), Some(why))));
        let _ = btx.send(Ok("data: [DONE]\n\n".into()));
    });
    let body = axum::body::Body::from_stream(tokio_stream::wrappers::UnboundedReceiverStream::new(brx));
    Response::builder().header("content-type", "text/event-stream").header("cache-control", "no-cache").body(body).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_specs() {
        assert_eq!(range("3..9").unwrap().resolve(28).unwrap(), 3..9);
        assert_eq!(range("part:0:1,1").unwrap().resolve(28).unwrap(), 0..14);
        assert_eq!(range("part:1:3,1").unwrap().resolve(28).unwrap(), 21..28);
        assert!(range("part:2:1,1").is_err() && range("part:0:1,-1").is_err() && range("x").is_err());
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// A worker over TCP gives the same answer as the same layers in this process; a head
    /// without the group's key is turned away.
    #[test]
    fn over_the_network_as_in_one_process() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("pf-pipe-net-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let m = dir.join("tiny.gguf");
        model::tests::tiny(&m, "qwen3", 4)?;
        let key = b"group-key-0123456789".to_vec();
        let port = free_port();
        let (m2, k2) = (m.clone(), key.clone());
        std::thread::spawn(move || worker(m2, 2..4, "127.0.0.1", port, &k2, 0));
        let addr = format!("127.0.0.1:{port}");
        let mut link = None;
        for _ in 0..50 {
            if std::net::TcpStream::connect(&addr).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(wire::Link::connect(&addr, b"a-wrong-key-0123456").is_err(), "a wrong key must be refused");
        for _ in 0..20 {
            if let Ok(l) = wire::Link::connect(&addr, &key) {
                link = Some(l);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let load = |remote: Option<wire::Link>| -> Result<Pipe> {
            let head = Part::load(&m, 0..2, true)?;
            let tok = Tok::from_gguf(head.metadata())?;
            let next = vec![match remote {
                Some(l) => Next::Remote(l),
                None => Next::Local(Box::new(Part::load(&m, 2..4, false)?)),
            }];
            Ok(Pipe { head, next, tok, fed: vec![] })
        };
        let mut net = load(Some(link.expect("the worker answers")))?;
        let mut local = load(None)?;
        let ids = net.tok.chat(&[Msg { role: "user".into(), content: "abc".into() }], false)?;
        let a = net.generate(&ids, 8, &mut Sampler::new(0.0, 1.0, 1), |_| true)?;
        let b = local.generate(&ids, 8, &mut Sampler::new(0.0, 1.0, 1), |_| true)?;
        assert_eq!(a, b);
        assert_eq!(net.fed, local.fed);
        // A second turn that shares the start reuses the cache on both sides.
        let a2 = net.generate(&ids, 4, &mut Sampler::new(0.0, 1.0, 1), |_| true)?;
        let b2 = local.generate(&ids, 4, &mut Sampler::new(0.0, 1.0, 1), |_| true)?;
        assert_eq!(a2, b2);
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }
}
