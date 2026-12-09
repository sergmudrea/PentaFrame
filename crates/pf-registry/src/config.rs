use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::net::Ipv4Addr;
use std::path::Path;

#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize, PartialEq, Eq)]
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
    /// One computer, no farm: only the brain, chat and remote access (a personal agent).
    #[serde(default)]
    pub standalone: bool,
    /// "simple": a fresh farm starts with the core and the apps; other modules are switched on
    /// in Options → Modules. Empty: everything on.
    #[serde(default)]
    pub first_modules: String,
    #[serde(default)]
    pub k3s: K3sConfig,
    /// Optional static address pool. Without it nodes keep their DHCP lease.
    pub address_pool: Option<AddressPool>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub orchestrator: crate::orchestrator::OrchestratorConfig,
    #[serde(default)]
    pub ha: HaConfig,
    #[serde(default)]
    pub tls: TlsConfig,
    #[serde(default)]
    pub admin: AdminConfig,
    /// Network boot decisions (install to disk or boot locally), see pxe.rs.
    pub pxe: Option<crate::pxe::PxeConfig>,
    /// Remote access: WireGuard entrance managed from the panel (deploy/setup-remote.sh).
    pub remote: Option<crate::remote::RemoteConfig>,
    /// The farm brain: how its commands run on this control node.
    #[serde(default)]
    pub brain: crate::brain::BrainConfig,
    /// Finding devices plugged into the farm network (DHCP leases, ARP, ONVIF).
    #[serde(default)]
    pub discovery: crate::discovery::DiscoveryConfig,
}

/// Two-factor login for the panel/API (see `pf-registry --init-totp`).
#[derive(Debug, Clone, Deserialize)]
pub struct AdminConfig {
    /// Base32 TOTP secret. Set -> admin token + 6-digit code required.
    pub totp_secret: Option<String>,
    /// Approving a node requires the 6-digit code shown on that node.
    #[serde(default = "yes")]
    pub require_pairing_code: bool,
    /// Read-only token for Prometheus scraping /metrics.
    pub metrics_token: Option<String>,
}

// Without an [admin] section the safe defaults apply too (pairing code on).
impl Default for AdminConfig {
    fn default() -> Self {
        Self { totp_secret: None, require_pairing_code: true, metrics_token: None }
    }
}

/// HTTPS with the farm's own CA (see `pf-registry --init-ca`).
#[derive(Debug, Clone, Deserialize)]
pub struct TlsConfig {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "default_ca_cert")]
    pub ca_cert: String,
    #[serde(default = "default_ca_key")]
    pub ca_key: String,
    /// Extra names/IPs for this replica's certificate (e.g. a virtual IP).
    #[serde(default)]
    pub extra_sans: Vec<String>,
}

impl Default for TlsConfig {
    fn default() -> Self {
        Self { enabled: true, ca_cert: default_ca_cert(), ca_key: default_ca_key(), extra_sans: vec![] }
    }
}

fn yes() -> bool {
    true
}
fn default_ca_cert() -> String {
    "/etc/pf/ca.crt".into()
}
fn default_ca_key() -> String {
    "/etc/pf/ca.key".into()
}

/// Several control nodes. Each replica overrides `id` and `advertise_url` for
/// itself (PF_REGISTRY_ID / PF_ADVERTISE_URL), the rest of the file is shared.
#[derive(Debug, Clone, Deserialize)]
pub struct HaConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Replica identity; defaults to the hostname.
    pub id: Option<String>,
    /// How other machines reach this replica, e.g. "http://192.168.1.10:7700".
    pub advertise_url: Option<String>,
    #[serde(default = "default_lease")]
    pub lease_secs: u64,
}

impl Default for HaConfig {
    fn default() -> Self {
        Self { enabled: false, id: None, advertise_url: None, lease_secs: default_lease() }
    }
}

fn default_lease() -> u64 {
    15
}

#[derive(Debug, Clone, Deserialize, Default)]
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
    // Plug and play by default; use strict when the farm shares a network with untrusted devices.
    ApprovalMode::Trusted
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
    /// Returns the parsed config and its raw text (published to new control nodes).
    pub fn load(path: &Path) -> Result<(Self, String)> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading config {}", path.display()))?;
        let cfg: Config = toml::from_str(&text).context("parsing config")?;
        if cfg.admin_token.len() < 16 {
            bail!("admin_token must be at least 16 characters");
        }
        if let Some(p) = &cfg.address_pool {
            if u32::from(p.first) > u32::from(p.last) || p.prefix_len > 32 {
                bail!("address_pool: first must be <= last and prefix_len <= 32");
            }
        }
        if let Some(sec) = &cfg.admin.totp_secret {
            if crate::auth::decode_secret(sec).is_none() {
                bail!("admin.totp_secret is not valid base32 (create one with --init-totp)");
            }
        }
        if cfg.ha.enabled && cfg.orchestrator.dry_run_dir.is_some() {
            bail!("ha.enabled needs a real k3s: remove orchestrator.dry_run_dir");
        }
        Ok((cfg, text))
    }

    pub fn scheme(&self) -> &'static str {
        if self.tls.enabled {
            "https"
        } else {
            "http"
        }
    }

    /// Port from `listen`, for building other replicas' URLs.
    pub fn port(&self) -> u16 {
        self.listen.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(7700)
    }

    pub fn k3s_token(&self) -> Result<String> {
        let t = std::fs::read_to_string(&self.k3s.token_file).with_context(|| format!("reading k3s token {}", self.k3s.token_file))?;
        Ok(t.trim().to_string())
    }
}
