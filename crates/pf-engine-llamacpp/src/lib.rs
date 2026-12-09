//! llama.cpp as an engine of the farm: `llama-server` runs as its own program (a systemd
//! service under a user of its own, or a plain child process where there is no systemd) and
//! is spoken to over HTTP only. Nothing of llama.cpp is compiled into PentaFrame.
//!
//! The build the farm hands out (see docs/engines/llama.cpp.md) is a folder with:
//! `llama-server-avx2` (processors with AVX2), `llama-server` (any x86-64), `VERSION`, `LICENSE`.

use async_trait::async_trait;
use pf_engine::*;
use sha2::Digest;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The systemd service the engine runs as.
pub const UNIT: &str = "pf-engine";
pub const LICENSE: &str = "MIT";

pub struct LlamaCpp {
    /// Where its state lives on the node (pid file, the key for the child process).
    pub run_dir: PathBuf,
    /// Run under systemd (hardened service) or as a child process.
    pub systemd: bool,
    pub version: String,
    http: reqwest::Client,
}

impl LlamaCpp {
    /// On a node: systemd when the computer runs it and we are root.
    pub fn on_node(run_dir: PathBuf, version: &str) -> Self {
        let systemd = Path::new("/run/systemd/system").exists() && is_root();
        Self::with(run_dir, systemd, version)
    }

    pub fn with(run_dir: PathBuf, systemd: bool, version: &str) -> Self {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(3)).build().expect("http client");
        LlamaCpp { run_dir, systemd, version: version.into(), http }
    }

    /// On the control node: only `infer` and `health` are used (over the network).
    pub fn remote() -> Self {
        Self::with(PathBuf::new(), false, "")
    }

    fn pid_file(&self) -> PathBuf {
        self.run_dir.join("engine.pid")
    }
}

fn is_root() -> bool {
    std::process::Command::new("id").arg("-u").output().map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0").unwrap_or(false)
}

/// The build for this processor: AVX2 when it has it.
pub fn pick_program(dir: &Path, hw_avx2: bool) -> anyhow::Result<(PathBuf, String)> {
    let fast = dir.join("llama-server-avx2");
    let any = dir.join("llama-server");
    if hw_avx2 && fast.is_file() {
        return Ok((fast, "cpu-avx2".into()));
    }
    anyhow::ensure!(any.is_file(), "no llama-server in {}", dir.display());
    Ok((any, "cpu".into()))
}

pub fn sha256_file(path: &Path) -> anyhow::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// The engine's command line (the key is read from a file, never shown in `ps`).
pub fn args(m: &PreparedModel, key_file: &str) -> Vec<String> {
    let s = &m.spec;
    let mut a = vec![
        "-m".into(),
        s.path.display().to_string(),
        "--alias".into(),
        s.name.clone(),
        "--host".into(),
        "0.0.0.0".into(),
        "--port".into(),
        s.port.to_string(),
        "--api-key-file".into(),
        key_file.into(),
        "--metrics".into(),
        "-c".into(),
        s.ctx.max(512).to_string(),
        "-np".into(),
        s.parallel.max(1).to_string(),
    ];
    if s.threads > 0 {
        a.push("-t".into());
        a.push(s.threads.to_string());
    }
    a
}

/// The hardened systemd service: a user of its own (DynamicUser), the system read-only, its own
/// /tmp, memory and processor limits, stopped (or killed) within 10 seconds.
pub fn unit_text(m: &PreparedModel, key_path: &Path) -> String {
    let exec = std::iter::once(m.program.display().to_string())
        .chain(args(m, "${CREDENTIALS_DIRECTORY}/key"))
        .map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a })
        .collect::<Vec<_>>()
        .join(" ");
    let mem = if m.spec.memory_max_mb > 0 { format!("MemoryMax={}M\nMemorySwapMax=0\n", m.spec.memory_max_mb) } else { String::new() };
    format!(
        "# Written by pf-agent: the farm's inference engine. Stop it: pf-agent pause\n\
[Unit]\nDescription=PENTAFRAME engine: llama.cpp ({name})\nAfter=network-online.target\n\n\
[Service]\nExecStart={exec}\nLoadCredential=key:{key}\nDynamicUser=yes\nProtectSystem=strict\nProtectHome=yes\nPrivateTmp=yes\nPrivateDevices=yes\nNoNewPrivileges=yes\nProtectKernelTunables=yes\nProtectKernelModules=yes\nProtectControlGroups=yes\nRestrictSUIDSGID=yes\nLockPersonality=yes\nRestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX\nCapabilityBoundingSet=\n{mem}CPUWeight=50\nNice=10\nIOSchedulingClass=idle\nTimeoutStopSec=8\nKillMode=mixed\nRestart=on-failure\nRestartSec=5\n",
        name = m.spec.name,
        key = key_path.display(),
    )
}

/// `llamacpp:predicted_tokens_seconds` and `llamacpp:requests_processing` from /metrics.
pub fn parse_metrics(text: &str) -> (f64, u32) {
    let val = |name: &str| {
        text.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
            let (k, v) = l.split_once(' ')?;
            (k == name).then(|| v.trim().parse::<f64>().ok()).flatten()
        })
    };
    (val("llamacpp:predicted_tokens_seconds").unwrap_or(0.0), val("llamacpp:requests_processing").unwrap_or(0.0) as u32)
}

fn rss_mb(pid: u32) -> u64 {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()))
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

async fn run(cmd: &str, args: &[&str]) -> anyhow::Result<String> {
    let o = tokio::process::Command::new(cmd).args(args).output().await?;
    anyhow::ensure!(o.status.success(), "{cmd} {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim());
    Ok(String::from_utf8_lossy(&o.stdout).to_string())
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
        && !std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default().lines().any(|l| l.starts_with("State:") && l.contains('Z'))
}

#[async_trait]
impl EngineAdapter for LlamaCpp {
    fn id(&self) -> EngineId {
        EngineId { name: "llama.cpp".into(), version: self.version.clone() }
    }

    async fn probe(&self, hw: &HardwareProfile) -> anyhow::Result<Capabilities> {
        let mut backends = vec![];
        if hw.arch == "x86_64" || hw.arch.is_empty() {
            if hw.has("avx2") {
                backends.push("cpu-avx2".to_string());
            }
            backends.push("cpu".to_string());
        }
        anyhow::ensure!(!backends.is_empty(), "no llama.cpp build for {} yet", hw.arch);
        Ok(Capabilities {
            engine: "llama.cpp".into(),
            version: self.version.clone(),
            modes: vec![Mode::Federated],
            backends,
            model_formats: vec!["gguf".into()],
            max_model_gb: ((hw.ram_mb as f64 / 1024.0 - 1.0).max(0.0) * 0.8 * 10.0).round() / 10.0,
            api: "openai-chat".into(),
            license: LICENSE.into(),
        })
    }

    async fn prepare(&self, spec: &ModelSpec) -> anyhow::Result<PreparedModel> {
        anyhow::ensure!(spec.path.is_file(), "the model is not on this computer: {}", spec.path.display());
        if !spec.sha256.is_empty() {
            let p = spec.path.clone();
            let got = tokio::task::spawn_blocking(move || sha256_file(&p)).await??;
            anyhow::ensure!(got == spec.sha256, "the model's SHA-256 does not match ({got})");
        }
        let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let avx2 = cpuinfo.lines().any(|l| l.starts_with("flags") && l.split_whitespace().any(|f| f == "avx2"));
        let (program, backend) = pick_program(&spec.engine_dir, avx2)?;
        Ok(PreparedModel { spec: spec.clone(), program, backend })
    }

    async fn start(&self, m: &PreparedModel, role: ShardRole) -> anyhow::Result<EngineHandle> {
        anyhow::ensure!(role == ShardRole::Single, "shard mode comes in stage 3");
        std::fs::create_dir_all(&self.run_dir)?;
        let key_path = self.run_dir.join("engine.key");
        write_private(&key_path, &m.spec.key)?;
        let url = format!("http://127.0.0.1:{}", m.spec.port);
        if self.systemd {
            let unit = format!("/etc/systemd/system/{UNIT}.service");
            std::fs::write(&unit, unit_text(m, &key_path))?;
            run("systemctl", &["daemon-reload"]).await?;
            run("systemctl", &["restart", UNIT]).await?;
            return Ok(EngineHandle { url, key: m.spec.key.clone(), pid: None, unit: Some(UNIT.into()) });
        }
        // No systemd (containers, tests): a child process of its own session, lowest priority.
        let log = std::fs::File::create(self.run_dir.join("engine.log"))?;
        let mut cmd = tokio::process::Command::new(&m.program);
        cmd.args(args(m, &key_path.display().to_string())).stdout(log.try_clone()?).stderr(log).stdin(std::process::Stdio::null()).kill_on_drop(false);
        #[cfg(unix)]
        cmd.process_group(0);
        let child = cmd.spawn()?;
        let pid = child.id().unwrap_or(0);
        std::fs::write(self.pid_file(), pid.to_string())?;
        // Reaped in the background so it does not linger as a zombie.
        tokio::spawn(async move {
            let mut child = child;
            let _ = child.wait().await;
        });
        Ok(EngineHandle { url, key: m.spec.key.clone(), pid: Some(pid), unit: None })
    }

    async fn health(&self, h: &EngineHandle) -> anyhow::Result<EngineHealth> {
        let r = self.http.get(format!("{}/health", h.url)).bearer_auth(&h.key).timeout(Duration::from_secs(3)).send().await?;
        let loaded = r.status().is_success();
        let (tokens_per_sec, busy) = match self.http.get(format!("{}/metrics", h.url)).bearer_auth(&h.key).timeout(Duration::from_secs(3)).send().await {
            Ok(r) if r.status().is_success() => parse_metrics(&r.text().await.unwrap_or_default()),
            _ => (0.0, 0),
        };
        let pid = match (&h.unit, h.pid) {
            (Some(u), _) => run("systemctl", &["show", "-p", "MainPID", "--value", u]).await.ok().and_then(|s| s.trim().parse().ok()),
            (None, p) => p,
        };
        Ok(EngineHealth { loaded, busy, tokens_per_sec, rss_mb: pid.map(rss_mb).unwrap_or(0) })
    }

    async fn infer(&self, h: &EngineHandle, req: ChatRequest) -> anyhow::Result<ChatStream> {
        use futures_util::StreamExt;
        let r = self.http.post(format!("{}/v1/chat/completions", h.url)).bearer_auth(&h.key).json(&req).send().await?;
        let status = r.status();
        if !status.is_success() {
            let body = r.text().await.unwrap_or_default();
            anyhow::bail!("engine answered {status}: {}", body.chars().take(300).collect::<String>());
        }
        Ok(Box::pin(r.bytes_stream().map(|b| b.map_err(anyhow::Error::from))))
    }

    async fn stop(&self, h: EngineHandle) -> anyhow::Result<()> {
        if let Some(u) = &h.unit {
            // TimeoutStopSec=8, then systemd kills it.
            run("systemctl", &["stop", u]).await?;
            return Ok(());
        }
        let pid = h.pid.or_else(|| std::fs::read_to_string(self.pid_file()).ok()?.trim().parse().ok());
        if let Some(pid) = pid.filter(|p| *p > 1) {
            let _ = run("kill", &["-TERM", &format!("-{pid}")]).await.or(run("kill", &["-TERM", &pid.to_string()]).await);
            for _ in 0..16 {
                if !alive(pid) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            if alive(pid) {
                let _ = run("kill", &["-KILL", &format!("-{pid}")]).await.or(run("kill", &["-KILL", &pid.to_string()]).await);
            }
        }
        let _ = std::fs::remove_file(self.pid_file());
        Ok(())
    }
}

fn write_private(path: &Path, text: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)?.write_all(text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests;
