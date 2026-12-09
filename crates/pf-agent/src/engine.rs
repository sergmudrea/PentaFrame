//! The inference engine on this computer (PentaFrame Engines, stage 1): runs what the farm asks
//! for in its heartbeat reply, through the engine's adapter.
//!
//! - The engine's build and the model come from the farm (never from the internet), each
//!   checked by SHA-256.
//! - The engine runs as its own hardened systemd service (pf-engine) under a user of its own.
//! - Its port is closed by nftables to everyone but the farm's computers, and it answers only
//!   with its own key, which only the farm's gateway knows.
//! - `pf-agent pause` takes it out of work on the spot (memory freed within 10 seconds) and
//!   keeps it out until `pf-agent resume`, whatever the farm asks.

use anyhow::{Context, Result};
use pf_engine::{EngineAdapter, EngineHandle, ModelSpec, ShardRole};
use pf_engine_llamacpp::LlamaCpp;
use pf_proto::{EngineFile, EngineReport, EngineWant};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct EngineCtl {
    /// Where builds and models are kept (/var/lib/pf-engine).
    files: PathBuf,
    /// The agent's own state: the pause flag, the engine's key and pid.
    state: PathBuf,
    http: reqwest::Client,
    /// The engine running now and what it was started with.
    running: Mutex<Option<(EngineHandle, String)>>,
    report: Mutex<EngineReport>,
    /// The firewall's allowed addresses as applied (so it is not rewritten every heartbeat).
    firewall: Mutex<Option<(u16, Vec<String>)>>,
    work: tokio::sync::Mutex<()>,
}

/// Everything that, when changed, means a restart of the engine.
fn signature(w: &EngineWant) -> String {
    let f = |x: &Option<EngineFile>| x.as_ref().map(|f| f.sha256.clone()).unwrap_or_default();
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        w.engine,
        f(&w.binary),
        f(&w.model),
        w.model_name,
        w.port,
        w.key,
        w.ctx,
        w.parallel,
        w.threads,
        w.memory_max_mb,
        w.role,
        w.rpc_workers.join(","),
        w.rpc_port,
        w.bind,
        w.layers,
        w.group_key
    )
}

fn safe_sha(s: &str) -> Result<&str> {
    anyhow::ensure!(s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()), "bad SHA-256 from the farm");
    Ok(s)
}

/// The port the firewall guards: a worker's rpc port, else the engine's.
fn port_of(w: &EngineWant) -> u16 {
    if w.role == "worker" {
        w.rpc_port
    } else {
        w.port
    }
}

/// This computer's address on the farm's encrypted network (k3s flannel over WireGuard).
pub fn overlay_ip() -> String {
    let o = std::process::Command::new("ip").args(["-4", "-o", "addr", "show", "dev", "flannel-wg"]).output();
    o.ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout).split_whitespace().skip_while(|w| *w != "inet").nth(1).map(|a| a.split('/').next().unwrap_or("").to_string())
        })
        .unwrap_or_default()
}

/// The nftables table that keeps the engine's port for the farm alone.
pub fn firewall_rules(port: u16, allow: &[String]) -> String {
    let v4: Vec<&str> = allow.iter().map(|s| s.as_str()).filter(|a| a.parse::<std::net::Ipv4Addr>().is_ok()).collect();
    let set = if v4.is_empty() { String::new() } else { format!("\t\telements = {{ {} }}\n", v4.join(", ")) };
    format!(
        "table inet pf_engine {{\n\tset farm {{\n\t\ttype ipv4_addr\n{set}\t}}\n\tchain input {{\n\t\ttype filter hook input priority -10; policy accept;\n\t\tiif \"lo\" accept\n\t\ttcp dport {port} ip saddr @farm accept\n\t\ttcp dport {port} drop\n\t}}\n}}\n"
    )
}

impl EngineCtl {
    pub fn new(files: PathBuf, state: PathBuf, http: reqwest::Client) -> Self {
        let paused = state.join("engine-paused").exists();
        let report = EngineReport { state: if paused { "paused" } else { "off" }.into(), paused_here: paused, ..Default::default() };
        EngineCtl { files, state, http, running: Mutex::new(None), report: Mutex::new(report), firewall: Mutex::new(None), work: tokio::sync::Mutex::new(()) }
    }

    pub fn report(&self) -> EngineReport {
        self.report.lock().unwrap().clone()
    }

    fn paused_here(&self) -> bool {
        self.state.join("engine-paused").exists()
    }

    fn set(&self, f: impl FnOnce(&mut EngineReport)) {
        f(&mut self.report.lock().unwrap());
    }

    fn adapter(&self, version: &str) -> LlamaCpp {
        LlamaCpp::on_node(self.state.join("engine"), version)
    }

    /// One step toward what the farm wants; called with every heartbeat reply. Returns at once
    /// when the previous step is still at work (a model being fetched).
    pub async fn reconcile(&self, want: EngineWant, base: String, node_key: String) {
        let Ok(_g) = self.work.try_lock() else { return };
        if let Err(e) = self.step(&want, &base, &node_key).await {
            tracing::warn!("engine: {e:#}");
            self.set(|r| {
                r.state = "error".into();
                r.detail = format!("{e:#}");
            });
        }
    }

    async fn step(&self, want: &EngineWant, base: &str, node_key: &str) -> Result<()> {
        let paused = self.paused_here();
        if !want.run || paused {
            self.stop_running().await;
            self.close_firewall().await;
            self.set(|r| {
                *r = EngineReport { state: if paused { "paused" } else { "off" }.into(), paused_here: paused, ..Default::default() };
            });
            return Ok(());
        }
        anyhow::ensure!(matches!(want.engine.as_str(), "llama.cpp" | "pf-pipe"), "engine {} is not known to this agent (update it)", want.engine);
        let sig = signature(want);
        let current = self.running.lock().unwrap().clone();
        if let Some((h, s)) = &current {
            if *s == sig {
                self.open_firewall(port_of(want), &want.allow).await;
                let health = self.adapter("").health(h).await;
                self.set(|r| match health {
                    Ok(x) => {
                        r.state = if x.loaded { "ready" } else { "starting" }.into();
                        // The engine's figure is an average over the last moments (0 when idle):
                        // the last real one is kept for the farm's scheduler.
                        if x.tokens_per_sec > 0.0 {
                            r.tokens_per_sec = x.tokens_per_sec;
                        }
                        r.busy = x.busy;
                        r.rss_mb = x.rss_mb;
                        r.detail.clear();
                    }
                    Err(e) => {
                        r.state = "starting".into();
                        r.detail = format!("not answering yet: {e}");
                    }
                });
                return Ok(());
            }
            self.stop_running().await;
        }
        // Fetch and check the build and the model, then start.
        let overlay = overlay_ip();
        self.set(|r| {
            *r = EngineReport {
                state: "preparing".into(),
                engine: want.engine.clone(),
                model_name: want.model_name.clone(),
                port: want.port,
                role: want.role.clone(),
                overlay_ip: overlay.clone(),
                ..Default::default()
            };
        });
        let bin = want.binary.as_ref().context("the farm has no engine build to give yet")?;
        let engine_dir = self.ensure_build(bin, base, node_key).await?;
        let version = std::fs::read_to_string(engine_dir.join("VERSION")).unwrap_or_default().trim().to_string();
        let adapter = self.adapter(&version);
        if want.engine == "pf-pipe" {
            return self.start_pipe(want, base, node_key, engine_dir, version, overlay, sig).await;
        }
        if want.role == "worker" {
            // A part of a model for the group's head: only the build, no model file here.
            let bind = if overlay.is_empty() { want.bind.clone() } else { overlay.clone() };
            anyhow::ensure!(bind.parse::<std::net::IpAddr>().is_ok(), "no address to listen on for the shard group");
            let avx2 = std::fs::read_to_string("/proc/cpuinfo")
                .unwrap_or_default()
                .lines()
                .any(|l| l.starts_with("flags") && l.split_whitespace().any(|f| f == "avx2"));
            let program = pf_engine_llamacpp::rpc_program(&engine_dir, avx2)?;
            let spec = ModelSpec {
                engine_dir,
                port: want.rpc_port,
                threads: want.threads,
                memory_max_mb: want.memory_max_mb,
                bind: bind.clone(),
                ..Default::default()
            };
            let prepared = pf_engine::PreparedModel { spec, program, backend: if avx2 { "cpu-avx2" } else { "cpu" }.into() };
            self.open_firewall(want.rpc_port, &want.allow).await;
            let h = adapter.start(&prepared, ShardRole::Worker).await?;
            tracing::info!(listen = %format!("{bind}:{}", want.rpc_port), "shard worker started: llama.cpp {version}");
            *self.running.lock().unwrap() = Some((h, sig));
            self.set(|r| {
                r.state = "starting".into();
                r.version = version.clone();
                r.backend = prepared.backend.clone();
                r.listen = format!("{bind}:{}", want.rpc_port);
            });
            return Ok(());
        }
        let model = want.model.as_ref().context("no model chosen for this computer")?;
        let model_path = self.ensure_model(model, base, node_key).await?;
        let spec = ModelSpec {
            name: want.model_name.clone(),
            path: model_path,
            sha256: model.sha256.clone(),
            engine_dir,
            port: want.port,
            key: want.key.clone(),
            ctx: want.ctx,
            parallel: want.parallel,
            threads: want.threads,
            memory_max_mb: want.memory_max_mb,
            ..Default::default()
        };
        let prepared = adapter.prepare(&spec).await?;
        self.open_firewall(want.port, &want.allow).await;
        let role = if want.role == "head" { ShardRole::Head { workers: want.rpc_workers.clone() } } else { ShardRole::Single };
        let h = adapter.start(&prepared, role).await?;
        tracing::info!(model = %want.model_name, backend = %prepared.backend, role = %want.role, "engine started: llama.cpp {version}");
        *self.running.lock().unwrap() = Some((h, sig));
        self.set(|r| {
            r.state = "starting".into();
            r.version = version.clone();
            r.backend = prepared.backend.clone();
            r.model_sha256 = model.sha256.clone();
        });
        Ok(())
    }

    /// pf-pipe (our own engine): every computer of the group holds the model file and loads
    /// only its layers; workers listen for the head alone, the head serves /v1.
    #[allow(clippy::too_many_arguments)]
    async fn start_pipe(
        &self,
        want: &EngineWant,
        base: &str,
        node_key: &str,
        engine_dir: std::path::PathBuf,
        version: String,
        overlay: String,
        sig: String,
    ) -> Result<()> {
        anyhow::ensure!(want.group_key.len() >= 16, "the farm sent no group key");
        let model = want.model.as_ref().context("no model chosen for this group")?;
        let model_path = self.ensure_model(model, base, node_key).await?;
        let avx2 =
            std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default().lines().any(|l| l.starts_with("flags") && l.split_whitespace().any(|f| f == "avx2"));
        let program = pf_engine_llamacpp::pipe_program(&engine_dir, avx2)?;
        let worker = want.role == "worker";
        let bind = if !worker {
            String::new()
        } else if overlay.is_empty() {
            want.bind.clone()
        } else {
            overlay
        };
        if worker {
            anyhow::ensure!(bind.parse::<std::net::IpAddr>().is_ok(), "no address to listen on for the group");
        }
        let port = if worker { want.rpc_port } else { want.port };
        let spec = ModelSpec {
            name: want.model_name.clone(),
            path: model_path,
            sha256: model.sha256.clone(),
            engine_dir,
            port,
            key: want.key.clone(),
            threads: want.threads,
            memory_max_mb: want.memory_max_mb,
            bind: bind.clone(),
            layers: want.layers.clone(),
            group_key: want.group_key.clone(),
            ..Default::default()
        };
        let prepared = pf_engine::PreparedModel { spec, program, backend: if avx2 { "cpu-avx2" } else { "cpu" }.into() };
        self.open_firewall(port, &want.allow).await;
        let role = if worker { ShardRole::Worker } else { ShardRole::Head { workers: want.rpc_workers.clone() } };
        let h = self.adapter(&version).start(&prepared, role).await?;
        tracing::info!(role = %want.role, layers = %want.layers, "pf-pipe started: {version}");
        *self.running.lock().unwrap() = Some((h, sig));
        self.set(|r| {
            r.state = "starting".into();
            r.version = version.clone();
            r.backend = prepared.backend.clone();
            r.model_sha256 = model.sha256.clone();
            if worker {
                r.listen = format!("{bind}:{port}");
            }
        });
        Ok(())
    }

    async fn stop_running(&self) {
        let cur = self.running.lock().unwrap().take();
        if let Some((h, _)) = cur {
            if let Err(e) = self.adapter("").stop(h).await {
                tracing::warn!("engine stop: {e:#}");
            } else {
                tracing::info!("engine stopped: its memory is free");
            }
        }
    }

    /// Fetches a file from the farm into `dest`, checking its SHA-256 on the way.
    async fn fetch(&self, f: &EngineFile, base: &str, node_key: &str, dest: &Path) -> Result<()> {
        use sha2::Digest;
        use tokio::io::AsyncWriteExt;
        let url = format!("{}/api/v1/engines/files/{}", base.trim_end_matches('/'), f.name);
        let mut r = self.http.get(&url).bearer_auth(node_key).send().await?.error_for_status().with_context(|| format!("fetching {} from the farm", f.name))?;
        let tmp = dest.with_extension("part");
        let mut out = tokio::fs::File::create(&tmp).await?;
        let mut h = sha2::Sha256::new();
        let mut got = 0u64;
        while let Some(chunk) = r.chunk().await? {
            h.update(&chunk);
            got += chunk.len() as u64;
            out.write_all(&chunk).await?;
            if let Some(pct) = (got * 100).checked_div(f.size) {
                self.set(|r| r.detail = format!("fetching {} from the farm: {pct}%", f.name));
            }
        }
        out.flush().await?;
        drop(out);
        let sha = hex::encode(h.finalize());
        if sha != f.sha256 {
            let _ = tokio::fs::remove_file(&tmp).await;
            anyhow::bail!("{} came with another SHA-256: thrown away", f.name);
        }
        tokio::fs::rename(&tmp, dest).await?;
        Ok(())
    }

    /// The engine's build, unpacked once per version.
    async fn ensure_build(&self, f: &EngineFile, base: &str, node_key: &str) -> Result<PathBuf> {
        let dir = self.files.join("llama.cpp").join(&safe_sha(&f.sha256)?[..16]);
        if dir.join(".ok").exists() {
            return Ok(dir);
        }
        std::fs::create_dir_all(&dir)?;
        let tgz = dir.join("build.tar.gz");
        self.fetch(f, base, node_key, &tgz).await?;
        let o = tokio::process::Command::new("tar").args(["-xzf"]).arg(&tgz).arg("-C").arg(&dir).arg("--no-same-owner").output().await?;
        anyhow::ensure!(o.status.success(), "unpacking the engine: {}", String::from_utf8_lossy(&o.stderr));
        let _ = std::fs::remove_file(&tgz);
        // Readable by the engine's own user, writable by root only.
        let _ = tokio::process::Command::new("chmod").args(["-R", "go-w,a+rX"]).arg(&dir).status().await;
        std::fs::write(dir.join(".ok"), "")?;
        Ok(dir)
    }

    async fn ensure_model(&self, f: &EngineFile, base: &str, node_key: &str) -> Result<PathBuf> {
        let dir = self.files.join("models");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.gguf", safe_sha(&f.sha256)?));
        if path.metadata().map(|m| m.len() == f.size || f.size == 0).unwrap_or(false) {
            return Ok(path);
        }
        self.fetch(f, base, node_key, &path).await?;
        let _ = tokio::process::Command::new("chmod").arg("644").arg(&path).status().await;
        // Older models are deleted: the disk keeps only what is used.
        for e in std::fs::read_dir(&dir)?.flatten() {
            if e.path() != path && e.path().extension().is_some_and(|x| x == "gguf") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        Ok(path)
    }

    async fn nft(&self, rules: &str) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        let mut c = tokio::process::Command::new("nft").arg("-f").arg("-").stdin(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()?;
        c.stdin.take().context("nft stdin")?.write_all(rules.as_bytes()).await?;
        let o = c.wait_with_output().await?;
        anyhow::ensure!(o.status.success(), "nft: {}", String::from_utf8_lossy(&o.stderr).trim());
        Ok(())
    }

    async fn open_firewall(&self, port: u16, allow: &[String]) {
        let mut want: Vec<String> = allow.to_vec();
        want.sort();
        if self.firewall.lock().unwrap().as_ref() == Some(&(port, want.clone())) {
            return;
        }
        let rules = format!("add table inet pf_engine\ndelete table inet pf_engine\n{}", firewall_rules(port, &want));
        match self.nft(&rules).await {
            Ok(()) => {
                *self.firewall.lock().unwrap() = Some((port, want));
                self.set(|r| r.firewall = true);
            }
            Err(e) => {
                // The engine's own key still keeps strangers out; the panel shows the firewall is off.
                tracing::warn!("engine firewall: {e:#}");
                self.set(|r| r.firewall = false);
            }
        }
    }

    async fn close_firewall(&self) {
        if self.firewall.lock().unwrap().take().is_some() {
            let _ = self.nft("add table inet pf_engine\ndelete table inet pf_engine\n").await;
        }
    }
}

/// `pf-agent pause`: the engine stops now (memory freed within 10 seconds) and stays stopped.
pub async fn pause(state: &Path) -> Result<()> {
    std::fs::create_dir_all(state)?;
    std::fs::write(state.join("engine-paused"), "paused by the computer's owner\n")?;
    let a = LlamaCpp::on_node(state.join("engine"), "");
    let h = if a.systemd {
        EngineHandle { unit: Some(pf_engine_llamacpp::UNIT.into()), ..Default::default() }
    } else {
        EngineHandle { pid: std::fs::read_to_string(state.join("engine").join("engine.pid")).ok().and_then(|s| s.trim().parse().ok()), ..Default::default() }
    };
    let t = std::time::Instant::now();
    if h.unit.is_some() || h.pid.is_some() {
        a.stop(h).await?;
    }
    println!("engine paused: stopped in {:.1} s; the farm gives this computer no work until `pf-agent resume`", t.elapsed().as_secs_f64());
    Ok(())
}

pub fn resume(state: &Path) -> Result<()> {
    let _ = std::fs::remove_file(state.join("engine-paused"));
    println!("engine resumed: it starts again with the next heartbeat");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firewall_keeps_the_port_for_the_farm() {
        let r = firewall_rules(7710, &["192.168.1.121".into(), "192.168.1.50".into(), "fe80::1".into(), "x; drop".into()]);
        assert!(r.contains("elements = { 192.168.1.121, 192.168.1.50 }"), "{r}");
        assert!(r.contains("tcp dport 7710 ip saddr @farm accept") && r.contains("tcp dport 7710 drop"));
        assert!(r.contains("iif \"lo\" accept"));
        assert!(!r.contains("drop;") && !r.contains("fe80"), "only real IPv4 addresses get in the rules");
        assert!(!firewall_rules(7710, &[]).contains("elements"), "an empty set: nobody from outside");
    }

    #[test]
    fn restart_only_on_a_real_change() {
        let w = EngineWant { run: true, engine: "llama.cpp".into(), port: 7710, key: "a".into(), allow: vec!["1.2.3.4".into()], ..Default::default() };
        let mut w2 = w.clone();
        w2.allow.push("5.6.7.8".into());
        assert_eq!(signature(&w), signature(&w2), "a new farm computer only opens the firewall");
        w2.key = "b".into();
        assert_ne!(signature(&w), signature(&w2));
    }

    #[test]
    fn sha_is_checked_before_it_names_a_file() {
        assert!(safe_sha("../../etc/passwd").is_err());
        assert!(safe_sha(&"a".repeat(64)).is_ok());
    }

    #[tokio::test]
    async fn pause_survives_until_resume() {
        let d = std::env::temp_dir().join(format!("pf-agent-pause-{}", std::process::id()));
        let ctl = EngineCtl::new(d.join("files"), d.clone(), reqwest::Client::new());
        pause(&d).await.unwrap();
        ctl.reconcile(EngineWant { run: true, engine: "llama.cpp".into(), ..Default::default() }, String::new(), String::new()).await;
        let r = ctl.report();
        assert_eq!((r.state.as_str(), r.paused_here), ("paused", true), "the farm cannot start a paused engine");
        resume(&d).unwrap();
        ctl.reconcile(EngineWant { run: false, ..Default::default() }, String::new(), String::new()).await;
        assert_eq!(ctl.report().state, "off");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
