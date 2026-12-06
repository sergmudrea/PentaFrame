use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::net::Ipv4Addr;
use std::path::Path;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalMode {
    /// New nodes wait as `pending` until an admin approves them.
    Strict,
    /// New nodes are approved immediately (only for an isolated, trusted LAN).
    Trusted,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default = "default_db")]
    pub db_path: String,
    #[serde(default = "default_approval")]
    pub approval: ApprovalMode,
    /// Bearer token for admin endpoints (list / approve / retire).
    pub admin_token: String,
    #[serde(default = "default_ticket_ttl")]
    pub ticket_ttl_secs: u64,
    #[serde(default = "default_heartbeat")]
    pub heartbeat_secs: u64,
    #[serde(default = "default_prefix")]
    pub hostname_prefix: String,
    pub k3s: K3sConfig,
    /// Optional static address pool. Without it nodes keep their DHCP lease.
    pub address_pool: Option<AddressPool>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub orchestrator: crate::orchestrator::OrchestratorConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct K3sConfig {
    /// e.g. "https://192.168.1.10:6443"
    pub server_url: String,
    /// File with the k3s cluster join token, on k3s servers:
    /// /var/lib/rancher/k3s/server/node-token
    pub token_file: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AddressPool {
    pub first: Ipv4Addr,
    pub last: Ipv4Addr,
    pub prefix_len: u8,
    pub gateway: Ipv4Addr,
    #[serde(default)]
    pub dns: Vec<Ipv4Addr>,
}

/// udev-style rule: the first rule whose `match` fits the passport decides the node role.
#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub name: String,
    pub role: String,
    #[serde(default, rename = "match")]
    pub matcher: Match,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Match {
    pub min_ram_gb: Option<u64>,
    pub min_disk_gb: Option<u64>,
    pub min_cpu_threads: Option<u32>,
    pub model_contains: Option<String>,
    pub has_hdd: Option<bool>,
}

fn default_listen() -> String {
    "0.0.0.0:7700".into()
}
fn default_db() -> String {
    "/var/lib/pf-registry/registry.db".into()
}
fn default_approval() -> ApprovalMode {
    ApprovalMode::Strict
}
fn default_ticket_ttl() -> u64 {
    600
}
fn default_heartbeat() -> u64 {
    30
}
fn default_prefix() -> String {
    "pf".into()
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading config {}", path.display()))?;
        let cfg: Config = toml::from_str(&text).context("parsing config")?;
        if cfg.admin_token.len() < 16 {
            bail!("admin_token must be at least 16 characters");
        }
        if let Some(p) = &cfg.address_pool {
            if u32::from(p.first) > u32::from(p.last) || p.prefix_len > 32 {
                bail!("address_pool: first must be <= last and prefix_len <= 32");
            }
        }
        Ok(cfg)
    }

    pub fn k3s_token(&self) -> Result<String> {
        let t = std::fs::read_to_string(&self.k3s.token_file)
            .with_context(|| format!("reading k3s token {}", self.k3s.token_file))?;
        Ok(t.trim().to_string())
    }
}
