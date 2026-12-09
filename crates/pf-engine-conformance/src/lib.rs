//! The contract checks every engine adapter passes (PentaFrame Engines, stage 4): the same
//! questions for llama.cpp, pf-pipe, LocalAI, vLLM, GPUStack, exo, distributed-llama, …
//!
//! 1. it names itself, and what it can do here matches that name;
//! 2. it prepares the model (and refuses a model whose SHA-256 differs, when it checks files);
//! 3. started, it answers health as loaded within the time it is given;
//! 4. a whole answer is OpenAI's `chat.completion` with text in it;
//! 5. a streamed answer is server-sent events ending with `[DONE]`;
//! 6. stopped, it is gone within 10 seconds (for engines the farm runs itself).

use futures_util::StreamExt;
use pf_engine::{EngineAdapter, HardwareProfile, ModelSpec, ShardRole};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct Opts {
    /// How long a start may take to answer health.
    pub start_within: Duration,
    /// The farm starts and stops the engine (false: it attaches to a server someone else runs).
    pub owns_process: bool,
    /// The adapter checks the model file's SHA-256.
    pub checks_files: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { start_within: Duration::from_secs(60), owns_process: true, checks_files: true }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub engine: String,
    pub checks: Vec<Check>,
}

impl Report {
    pub fn passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.ok)
    }
    fn add(&mut self, name: &'static str, r: anyhow::Result<String>) -> bool {
        let ok = r.is_ok();
        self.checks.push(Check { name, ok, detail: r.unwrap_or_else(|e| format!("{e:#}")) });
        ok
    }
    pub fn text(&self) -> String {
        let mut s = format!("{}:\n", self.engine);
        for c in &self.checks {
            s.push_str(&format!("  {} {}: {}\n", if c.ok { "PASS" } else { "FAIL" }, c.name, c.detail));
        }
        s
    }
}

async fn body(mut s: pf_engine::ChatStream) -> anyhow::Result<String> {
    let mut out = Vec::new();
    while let Some(b) = s.next().await {
        out.extend_from_slice(&b?);
    }
    Ok(String::from_utf8_lossy(&out).to_string())
}

/// Run every check on `a` with this model. The engine is stopped at the end whatever happens.
pub async fn run(a: &dyn EngineAdapter, spec: &ModelSpec, hw: &HardwareProfile, opts: &Opts) -> Report {
    let id = a.id();
    let mut r = Report { engine: format!("{} {}", id.name, id.version), checks: vec![] };
    r.add("names itself", if id.name.trim().is_empty() { Err(anyhow::anyhow!("no name")) } else { Ok(id.name.clone()) });
    let probe = a.probe(hw).await;
    r.add(
        "says what it can do here",
        probe.and_then(|c| {
            anyhow::ensure!(c.engine == id.name, "probe names {} but the adapter is {}", c.engine, id.name);
            anyhow::ensure!(!c.backends.is_empty(), "no backend");
            anyhow::ensure!(c.api == "openai-chat", "api {}", c.api);
            anyhow::ensure!(!c.license.is_empty(), "no licence named");
            Ok(format!("{} · {} · {}", c.backends.join(","), c.model_formats.join(","), c.license))
        }),
    );
    if opts.checks_files {
        let mut wrong = spec.clone();
        wrong.sha256 = "0".repeat(64);
        let refused = a.prepare(&wrong).await;
        r.add("refuses a model whose SHA-256 differs", if refused.is_err() { Ok("refused".into()) } else { Err(anyhow::anyhow!("took it")) });
    }
    let prepared = match a.prepare(spec).await {
        Ok(p) => {
            r.add("prepares the model", Ok(format!("{} ({})", p.program.display(), p.backend)));
            p
        }
        Err(e) => {
            r.add("prepares the model", Err(e));
            return r;
        }
    };
    let t0 = Instant::now();
    let h = match a.start(&prepared, ShardRole::Single).await {
        Ok(h) => h,
        Err(e) => {
            r.add("starts", Err(e));
            return r;
        }
    };
    let mut loaded = false;
    let mut last = String::new();
    while t0.elapsed() < opts.start_within {
        match a.health(&h).await {
            Ok(x) if x.loaded => {
                loaded = true;
                break;
            }
            Ok(_) => last = "not loaded yet".into(),
            Err(e) => last = format!("{e:#}"),
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let up = r.add(
        "answers health as loaded",
        if loaded { Ok(format!("in {:.1} s", t0.elapsed().as_secs_f32())) } else { Err(anyhow::anyhow!("not within {:?}: {last}", opts.start_within)) },
    );
    if up {
        let ask = |stream: bool| serde_json::json!({"model": spec.name, "messages": [{"role": "user", "content": "2+2? Answer with one number."}], "max_tokens": 16, "temperature": 0, "stream": stream});
        let whole = match a.infer(&h, ask(false)).await {
            Ok(s) => body(s).await,
            Err(e) => Err(e),
        };
        r.add(
            "a whole answer in OpenAI's shape",
            whole.and_then(|b| {
                let v: serde_json::Value =
                    serde_json::from_str(&b).map_err(|e| anyhow::anyhow!("not JSON ({e}): {}", b.chars().take(200).collect::<String>()))?;
                let text = v["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string()
                    + v["choices"][0]["message"]["reasoning_content"].as_str().unwrap_or_default();
                anyhow::ensure!(!text.trim().is_empty(), "no text: {}", b.chars().take(200).collect::<String>());
                Ok(text.trim().chars().take(60).collect())
            }),
        );
        let streamed = match a.infer(&h, ask(true)).await {
            Ok(s) => body(s).await,
            Err(e) => Err(e),
        };
        r.add(
            "a streamed answer (server-sent events)",
            streamed.and_then(|b| {
                let events = b.lines().filter(|l| l.starts_with("data: ")).count();
                anyhow::ensure!(events >= 2 && b.contains("data: [DONE]"), "{} events: {}", events, b.chars().take(200).collect::<String>());
                Ok(format!("{events} events"))
            }),
        );
    }
    let t1 = Instant::now();
    let stopped = a.stop(h.clone()).await;
    if opts.owns_process {
        let mut gone = false;
        while t1.elapsed() < Duration::from_secs(10) {
            match a.health(&h).await {
                Ok(x) if x.loaded => tokio::time::sleep(Duration::from_millis(250)).await,
                _ => {
                    gone = true;
                    break;
                }
            }
        }
        r.add(
            "stops within 10 seconds",
            match stopped {
                Err(e) => Err(e),
                Ok(()) if gone => Ok(format!("in {:.1} s", t1.elapsed().as_secs_f32())),
                Ok(()) => Err(anyhow::anyhow!("still answering after 10 s")),
            },
        );
    } else {
        r.add("lets go of a server it does not own", stopped.map(|_| "detached".into()));
    }
    r
}

#[cfg(test)]
mod tests;
