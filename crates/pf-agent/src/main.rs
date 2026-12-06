//! pf-agent — runs on every node at boot.
//!
//! passport -> register -> wait for approval -> one-time ticket -> redeem ->
//! apply hostname/address/k3s -> heartbeat forever. Heartbeat replies can tell
//! the node to become a control node or to step down. The agent knows every
//! registry replica and fails over between them.

mod apply;
mod passport;

use anyhow::{bail, Context, Result};
use clap::Parser;
use pf_proto::*;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Parser)]
#[command(version, about = "PENTAFRAME node agent")]
struct Cli {
    /// Registry URL(s), comma separated. Also from the kernel command line: pf.registry=http://…
    #[arg(long, env = "PF_REGISTRY")]
    registry: Option<String>,
    #[arg(long, default_value = "/var/lib/pf-agent")]
    state_dir: PathBuf,
    /// The farm CA: the only authority trusted for https registries.
    #[arg(long, env = "PF_CA", default_value = "/etc/pf/ca.crt")]
    ca: PathBuf,
    /// Do not touch the system: write files under <state_dir>/dry-run, log commands.
    #[arg(long)]
    dry_run: bool,
    /// Join, send one heartbeat and exit (for tests).
    #[arg(long)]
    once: bool,
    /// Only print the hardware passport as JSON and exit.
    #[arg(long)]
    passport: bool,
    /// Mark this node as an already running control node (used by the bootstrap script).
    #[arg(long)]
    bootstrap_control: bool,
    /// Override the detected machine id (cloned VMs with identical UUIDs, tests).
    #[arg(long, env = "PF_MACHINE_ID")]
    machine_id: Option<String>,
    #[arg(long, default_value_t = 5)]
    poll_secs: u64,
    /// Exit after this many heartbeats (for tests; 0 = run forever).
    #[arg(long, default_value_t = 0)]
    heartbeats: u64,
}

#[derive(Serialize, Deserialize)]
struct State {
    node_id: String,
    node_key: String,
    hostname: String,
    heartbeat_secs: u64,
    #[serde(default)]
    registries: Vec<String>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

/// Loads the node identity key, creating it on first start. It must live on
/// persistent storage: a new key makes the registry ask for approval again.
fn load_identity(sys: &apply::System, path: &str) -> Result<ed25519_dalek::SigningKey> {
    if let Some(hexkey) = sys.read(path) {
        let bytes = hex::decode(hexkey.trim()).context("identity key is not hex")?;
        let seed: [u8; 32] = bytes.as_slice().try_into().context("identity key must be 32 bytes")?;
        return Ok(ed25519_dalek::SigningKey::from_bytes(&seed));
    }
    let key = ed25519_dalek::SigningKey::generate(&mut rand::rngs::OsRng);
    sys.write(path, &hex::encode(key.to_bytes()), 0o600)?;
    tracing::info!("generated new node identity key");
    Ok(key)
}

/// pf.registry=… from /proc/cmdline, set by the iPXE script.
fn registry_from_cmdline() -> Option<String> {
    std::fs::read_to_string("/proc/cmdline")
        .ok()?
        .split_whitespace()
        .find_map(|a| a.strip_prefix("pf.registry=").map(str::to_string))
}

struct Agent {
    http: reqwest::Client,
    /// Node identity, kept on the node's disk in <state_dir>/identity.key.
    key: ed25519_dalek::SigningKey,
    /// Known registry replicas; index of the one in use.
    bases: Mutex<(Vec<String>, usize)>,
    cli: Cli,
    sys: apply::System,
}

impl Agent {
    fn base(&self) -> String {
        let b = self.bases.lock().unwrap();
        b.0[b.1 % b.0.len()].clone()
    }

    /// Switch to the next replica after a connection failure.
    fn rotate(&self) {
        let mut b = self.bases.lock().unwrap();
        if b.0.len() > 1 {
            b.1 = (b.1 + 1) % b.0.len();
            tracing::warn!(registry = %b.0[b.1], "switching to another registry replica");
        }
    }

    /// Learn the current replica list, keeping the one in use if it is still listed.
    fn update_bases(&self, list: &[String]) {
        if list.is_empty() {
            return;
        }
        let mut b = self.bases.lock().unwrap();
        let cur = b.0[b.1 % b.0.len()].clone();
        let mut next: Vec<String> = list.to_vec();
        for old in &b.0 {
            if !next.contains(old) {
                next.push(old.clone()); // keep the bootstrap address as a last resort
            }
        }
        let idx = next.iter().position(|u| *u == cur).unwrap_or(0);
        *b = (next, idx);
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/{API_VERSION}{path}", self.base().trim_end_matches('/'))
    }

    fn sign(&self, msg: &str) -> String {
        use ed25519_dalek::Signer;
        hex::encode(self.key.sign(msg.as_bytes()).to_bytes())
    }

    fn control_marker(&self) -> String {
        self.cli.state_dir.join("control").to_string_lossy().into_owned()
    }

    fn is_control(&self) -> bool {
        self.sys.exists(&self.control_marker())
    }

    async fn register(&self, p: &Passport) -> Result<RegisterResponse> {
        let r = self.http.post(self.url("/nodes/register")).json(p).send().await?;
        if !r.status().is_success() {
            bail!("register: {} {}", r.status(), r.text().await.unwrap_or_default());
        }
        Ok(r.json().await?)
    }

    /// Polls until the node is approved and gets a ticket.
    async fn wait_ticket(&self, node_id: &str, machine_id: &str) -> Result<String> {
        let mut announced = false;
        loop {
            let ts = now_secs();
            let r = self
                .http
                .get(self.url(&format!("/nodes/{node_id}/ticket")))
                .query(&[
                    ("machine_id", machine_id.to_string()),
                    ("ts", ts.to_string()),
                    ("sig", self.sign(&ticket_message(node_id, ts))),
                ])
                .send()
                .await?;
            if !r.status().is_success() {
                bail!("ticket: {} {}", r.status(), r.text().await.unwrap_or_default());
            }
            let t: TicketResponse = r.json().await?;
            match (t.status, t.ticket) {
                (_, Some(ticket)) => return Ok(ticket),
                (NodeStatus::Retired, _) => bail!("this node is retired in the registry"),
                (s, None) => {
                    if !announced {
                        tracing::info!(status = s.as_str(), "waiting for approval in the panel");
                        announced = true;
                    }
                    tokio::time::sleep(Duration::from_secs(self.cli.poll_secs)).await;
                }
            }
        }
    }

    async fn redeem(&self, node_id: &str, ticket: String) -> Result<JoinConfig> {
        let signature = self.sign(&redeem_message(node_id, &ticket));
        let req = RedeemRequest { node_id: node_id.into(), ticket, signature, control: self.is_control() };
        let r = self.http.post(self.url("/join/redeem")).json(&req).send().await?;
        if !r.status().is_success() {
            bail!("redeem: {} {}", r.status(), r.text().await.unwrap_or_default());
        }
        Ok(r.json().await?)
    }

    fn save_state(&self, s: &State) -> Result<()> {
        self.sys.write(
            &self.cli.state_dir.join("state.json").to_string_lossy(),
            &serde_json::to_string_pretty(s)?,
            0o600,
        )
    }

    /// Full join. Returns the state needed for heartbeats.
    async fn join(&self) -> Result<State> {
        let mut p = passport::collect();
        if let Some(id) = &self.cli.machine_id {
            p.machine_id = id.clone();
        }
        p.public_key = Some(hex::encode(self.key.verifying_key().to_bytes()));
        tracing::info!(
            machine_id = %p.machine_id, model = %p.model, cpu = %p.cpu_model,
            threads = p.cpu_threads, ram_mb = p.ram_mb, "passport collected"
        );
        let reg = self.register(&p).await?;
        tracing::info!(node = %reg.name, status = reg.status.as_str(), "registered");
        let ticket = self.wait_ticket(&reg.node_id, &p.machine_id).await?;
        let jc = self.redeem(&reg.node_id, ticket).await?;
        tracing::info!(hostname = %jc.hostname, role = %jc.role,
            address = ?jc.address.as_ref().map(|a| &a.address_cidr),
            registries = jc.registries.len(), "join config received");
        apply::apply(&self.sys, &jc, self.is_control()).await?;
        self.update_bases(&jc.registries);
        let st = State {
            node_id: jc.node_id,
            node_key: jc.node_key,
            hostname: jc.hostname,
            heartbeat_secs: jc.heartbeat_secs,
            registries: jc.registries,
        };
        self.save_state(&st)?;
        Ok(st)
    }

    async fn heartbeat(&self, st: &State) -> Result<(StatusCode, Option<HeartbeatReply>)> {
        let load1 = std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse().ok())
            .unwrap_or(0.0);
        let uptime_secs = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.0) as u64;
        let hb = Heartbeat {
            load1,
            mem_available_mb: passport::meminfo_kb("MemAvailable:") / 1024,
            uptime_secs,
            control: self.is_control(),
            temp_c: passport::max_temp_c(),
        };
        let r = self
            .http
            .post(self.url(&format!("/nodes/{}/heartbeat", st.node_id)))
            .bearer_auth(&st.node_key)
            .json(&hb)
            .send()
            .await?;
        let status = r.status();
        let reply = if status.is_success() { r.json::<HeartbeatReply>().await.ok() } else { None };
        Ok((status, reply))
    }

    async fn obey(&self, d: Directive) -> Result<()> {
        match d {
            Directive::PromoteToControl { server_url, token, node_name, labels, advertise_url } => {
                apply::promote(&self.sys, &server_url, &token, &node_name, &labels, &advertise_url).await?;
                self.sys.write(&self.control_marker(), "1\n", 0o644)?;
            }
            Directive::Reboot => {
                tracing::warn!("reboot requested by the farm (reinstall)");
                self.sys.run("systemctl", &["reboot"]).await?;
            }
            Directive::PowerOff => {
                tracing::warn!("power-off requested by the farm: shutting down");
                self.sys.run("systemctl", &["poweroff"]).await?;
            }
            Directive::DemoteToWorker { server_url, token, node_name, labels } => {
                apply::demote(&self.sys, &server_url, &token, &node_name, &labels).await?;
                self.sys.remove_file(&self.control_marker())?;
            }
        }
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cli = Cli::parse();

    if cli.passport {
        println!("{}", serde_json::to_string_pretty(&passport::collect())?);
        return Ok(());
    }

    let bases: Vec<String> = cli
        .registry
        .clone()
        .or_else(registry_from_cmdline)
        .context("registry URL not set: use --registry, PF_REGISTRY or pf.registry= on the kernel command line")?
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if bases.is_empty() {
        bail!("empty registry list");
    }
    let sys = apply::System::new(cli.dry_run, &cli.state_dir.join("dry-run"));
    let mut http = reqwest::Client::builder().timeout(Duration::from_secs(15));
    if bases.iter().any(|b| b.starts_with("https://")) {
        let pem = std::fs::read(&cli.ca)
            .with_context(|| format!("https registry needs the farm CA at {}", cli.ca.display()))?;
        // Trust only the farm CA: a fake registry on the LAN cannot present a valid certificate.
        http = http.tls_built_in_root_certs(false).add_root_certificate(reqwest::Certificate::from_pem(&pem)?);
    } else {
        tracing::warn!("registry over plain http: tokens travel in clear text");
    }
    let http = http.build()?;
    let key = load_identity(&sys, &cli.state_dir.join("identity.key").to_string_lossy())?;
    // Shown in the panel next to a pending node: compare before approving.
    let pk = hex::encode(key.verifying_key().to_bytes());
    let code = pairing_code(&pk).unwrap_or_default();
    tracing::info!(fingerprint = %&pk[..12], pairing_code = %code, "node identity: enter this code in the panel to approve");
    // Also on the node's own login screen (monitor or serial console).
    let _ = sys.write(
        "/etc/issue.d/pentaframe.issue",
        &format!("PENTAFRAME: код подтверждения узла {} {} (ключ {})\n\n", &code[..3], &code[3..], &pk[..12]),
        0o644,
    );
    let agent = Agent { http, key, bases: Mutex::new((bases, 0)), cli, sys };

    if agent.cli.bootstrap_control {
        agent.sys.write(&agent.control_marker(), "1\n", 0o644)?;
        tracing::info!("marked as bootstrap control node");
    }

    let mut backoff = 2u64;
    loop {
        let st = match agent.join().await {
            Ok(st) => {
                backoff = 2;
                st
            }
            Err(e) => {
                if e.to_string().contains("retired") {
                    return Err(e);
                }
                if e.downcast_ref::<reqwest::Error>().map_or(false, |r| r.is_connect() || r.is_timeout()) {
                    agent.rotate();
                }
                tracing::error!("join failed: {e:#}; retrying in {backoff}s");
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(60);
                continue;
            }
        };

        // Heartbeat loop; leave it only to rejoin.
        let mut sent = 0u64;
        loop {
            match agent.heartbeat(&st).await {
                Ok((s, reply)) if s.is_success() => {
                    if let Some(reply) = reply {
                        agent.update_bases(&reply.registries);
                        if let Some(d) = reply.directive {
                            if let Err(e) = agent.obey(d).await {
                                tracing::error!("directive failed: {e:#}; will retry on next heartbeat");
                            }
                        }
                    }
                }
                Ok((StatusCode::GONE, _)) => bail!("node retired by admin; stopping"),
                Ok((StatusCode::UNAUTHORIZED | StatusCode::NOT_FOUND, _)) => {
                    tracing::warn!("registry no longer knows this node key; rejoining");
                    break;
                }
                Ok((s, _)) => tracing::warn!(status = %s, "heartbeat rejected"),
                Err(e) => {
                    tracing::warn!("heartbeat failed: {e:#}");
                    agent.rotate();
                }
            }
            sent += 1;
            if agent.cli.once || (agent.cli.heartbeats > 0 && sent >= agent.cli.heartbeats) {
                tracing::info!(heartbeats = sent, "test mode: exiting");
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(st.heartbeat_secs)).await;
        }
    }
}
