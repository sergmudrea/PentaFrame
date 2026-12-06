//! pf-agent — runs on every node at boot.
//!
//! passport -> register -> wait for approval -> one-time ticket -> redeem ->
//! apply hostname/address/k3s -> heartbeat forever (rejoin if the key is rejected).

mod apply;
mod passport;

use anyhow::{bail, Context, Result};
use clap::Parser;
use pf_proto::*;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(version, about = "PENTAFRAME node agent")]
struct Cli {
    /// Registry URL. Can also come from the kernel command line: pf.registry=http://…
    #[arg(long, env = "PF_REGISTRY")]
    registry: Option<String>,
    #[arg(long, default_value = "/var/lib/pf-agent")]
    state_dir: PathBuf,
    /// Do not touch the system: write files under <state_dir>/dry-run, log commands.
    #[arg(long)]
    dry_run: bool,
    /// Join, send one heartbeat and exit (for tests).
    #[arg(long)]
    once: bool,
    /// Only print the hardware passport as JSON and exit.
    #[arg(long)]
    passport: bool,
    #[arg(long, default_value_t = 5)]
    poll_secs: u64,
}

#[derive(Serialize, Deserialize)]
struct State {
    node_id: String,
    node_key: String,
    hostname: String,
    heartbeat_secs: u64,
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
    base: String,
    cli: Cli,
    sys: apply::System,
}

impl Agent {
    fn url(&self, path: &str) -> String {
        format!("{}/api/{API_VERSION}{path}", self.base.trim_end_matches('/'))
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
            let r = self
                .http
                .get(self.url(&format!("/nodes/{node_id}/ticket")))
                .query(&[("machine_id", machine_id)])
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
        let req = RedeemRequest { node_id: node_id.into(), ticket };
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
        let p = passport::collect();
        tracing::info!(
            machine_id = %p.machine_id, model = %p.model, cpu = %p.cpu_model,
            threads = p.cpu_threads, ram_mb = p.ram_mb, "passport collected"
        );
        let reg = self.register(&p).await?;
        tracing::info!(node = %reg.name, status = reg.status.as_str(), "registered");
        let ticket = self.wait_ticket(&reg.node_id, &p.machine_id).await?;
        let jc = self.redeem(&reg.node_id, ticket).await?;
        tracing::info!(hostname = %jc.hostname, role = %jc.role,
            address = ?jc.address.as_ref().map(|a| &a.address_cidr), "join config received");
        apply::apply(&self.sys, &jc).await?;
        let st = State {
            node_id: jc.node_id,
            node_key: jc.node_key,
            hostname: jc.hostname,
            heartbeat_secs: jc.heartbeat_secs,
        };
        self.save_state(&st)?;
        Ok(st)
    }

    async fn heartbeat(&self, st: &State) -> Result<StatusCode> {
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
        };
        let r = self
            .http
            .post(self.url(&format!("/nodes/{}/heartbeat", st.node_id)))
            .bearer_auth(&st.node_key)
            .json(&hb)
            .send()
            .await?;
        Ok(r.status())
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

    let base = cli
        .registry
        .clone()
        .or_else(registry_from_cmdline)
        .context("registry URL not set: use --registry, PF_REGISTRY or pf.registry= on the kernel command line")?;
    let sys = apply::System::new(cli.dry_run, &cli.state_dir.join("dry-run"));
    let http = reqwest::Client::builder().timeout(Duration::from_secs(15)).build()?;
    let agent = Agent { http, base, cli, sys };

    let mut backoff = 2u64;
    loop {
        let st = match agent.join().await {
            Ok(st) => {
                backoff = 2;
                st
            }
            Err(e) => {
                tracing::error!("join failed: {e:#}; retrying in {backoff}s");
                if e.to_string().contains("retired") {
                    return Err(e);
                }
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(60);
                continue;
            }
        };

        // Heartbeat loop; leave it only to rejoin.
        loop {
            match agent.heartbeat(&st).await {
                Ok(s) if s.is_success() => tracing::debug!("heartbeat ok"),
                Ok(StatusCode::GONE) => bail!("node retired by admin; stopping"),
                Ok(StatusCode::UNAUTHORIZED | StatusCode::NOT_FOUND) => {
                    tracing::warn!("registry no longer knows this node key; rejoining");
                    break;
                }
                Ok(s) => tracing::warn!(status = %s, "heartbeat rejected"),
                Err(e) => tracing::warn!("heartbeat failed: {e:#}"),
            }
            if agent.cli.once {
                tracing::info!("--once: joined and sent a heartbeat, exiting");
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(st.heartbeat_secs)).await;
        }
    }
}
