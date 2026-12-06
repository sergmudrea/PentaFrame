//! Turns a JoinConfig into a configured node: hostname, address, k3s agent.
//! In dry-run mode files go under a scratch root and commands are only logged.

use crate::passport;
use anyhow::{bail, Context, Result};
use pf_proto::JoinConfig;
use std::collections::BTreeMap;
use std::time::Duration;
use std::fs;
use std::path::{Path, PathBuf};

pub struct System {
    /// "/" normally; a scratch directory in dry-run mode.
    root: PathBuf,
    dry_run: bool,
}

impl System {
    pub fn new(dry_run: bool, dry_root: &Path) -> Self {
        let root = if dry_run { dry_root.to_path_buf() } else { PathBuf::from("/") };
        Self { root, dry_run }
    }

    fn path(&self, p: &str) -> PathBuf {
        self.root.join(p.trim_start_matches('/'))
    }

    pub fn read(&self, p: &str) -> Option<String> {
        fs::read_to_string(self.path(p)).ok()
    }

    pub fn exists(&self, p: &str) -> bool {
        self.path(p).exists()
    }

    pub fn remove_file(&self, p: &str) -> Result<()> {
        match fs::remove_file(self.path(p)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Removes a directory tree on the node (only inside the dry-run root when testing).
    pub fn remove_dir(&self, p: &str) -> Result<()> {
        let path = self.path(p);
        if self.dry_run {
            tracing::info!(dir = %path.display(), "[dry-run] would remove directory");
            return Ok(());
        }
        match fs::remove_dir_all(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    pub fn write(&self, p: &str, content: &str, mode: u32) -> Result<()> {
        let path = self.path(p);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
        }
        tracing::info!(file = %path.display(), "written");
        Ok(())
    }

    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    /// Runs a read-only query and returns its trimmed stdout if it succeeded.
    /// Dry-run: logged, returns None.
    pub async fn output(&self, cmd: &str, args: &[&str]) -> Option<String> {
        if self.dry_run {
            tracing::debug!("[dry-run] would query: {cmd} {}", args.join(" "));
            return None;
        }
        let o = tokio::process::Command::new(cmd).args(args).output().await.ok()?;
        if !o.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        Some(s)
    }

    pub async fn run(&self, cmd: &str, args: &[&str]) -> Result<()> {
        if self.dry_run {
            tracing::info!("[dry-run] would run: {cmd} {}", args.join(" "));
            return Ok(());
        }
        let st = tokio::process::Command::new(cmd).args(args).status().await
            .with_context(|| format!("running {cmd}"))?;
        if !st.success() {
            bail!("{cmd} {} failed: {st}", args.join(" "));
        }
        Ok(())
    }
}

/// k3s (agent or server) reads server / token / node-name / node-label from this file.
fn k3s_yaml(server_url: &str, token: &str, node_name: &str, labels: &BTreeMap<String, String>) -> String {
    let mut s = String::new();
    s.push_str(&format!("server: \"{server_url}\"\n"));
    s.push_str(&format!("token: \"{token}\"\n"));
    s.push_str(&format!("node-name: \"{node_name}\"\n"));
    if let Some((iface, ip)) = farm_iface() {
        // Several NICs (a VM on a Mac has Lima's private one too): pin k3s to the farm network.
        s.push_str(&format!("node-ip: \"{ip}\"\nflannel-iface: \"{iface}\"\n"));
    }
    s.push_str("node-label:\n");
    for (k, v) in labels {
        s.push_str(&format!("  - \"{k}={v}\"\n"));
    }
    s
}

fn k3s_config(jc: &JoinConfig) -> String {
    k3s_yaml(&jc.k3s.server_url, &jc.k3s.token, &jc.hostname, &jc.labels)
}

/// Pulls registry.toml and the farm CA of a new control node from the cluster (POSIX sh).
const FETCH_CONTROL_FILES: &str = r#"set -e; umask 077; mkdir -p /etc/pf
get() { k3s kubectl -n pf-system get secret pf-registry-config -o "jsonpath={.data.$2}" | base64 -d > "/etc/pf/$1.new"
        if [ -s "/etc/pf/$1.new" ]; then mv "/etc/pf/$1.new" "/etc/pf/$1"; else rm -f "/etc/pf/$1.new"; fi; }
get registry.toml 'registry\.toml'; get ca.crt 'ca\.crt'; get ca.key 'ca\.key'
[ -f /etc/pf/ca.crt ] && chmod 644 /etc/pf/ca.crt
test -s /etc/pf/registry.toml"#;

pub const K3S_CONFIG: &str = "/etc/rancher/k3s/config.yaml";

/// PF_IFACE (an interface name or MAC) picks the NIC on the farm network.
/// Returns its name and IPv4 address.
pub fn farm_iface() -> Option<(String, String)> {
    let want = std::env::var("PF_IFACE").ok().filter(|v| !v.is_empty())?.to_lowercase();
    let iface = if want.contains(':') {
        fs::read_dir("/sys/class/net").ok()?.flatten().find_map(|e| {
            let mac = fs::read_to_string(e.path().join("address")).ok()?;
            (mac.trim().to_lowercase() == want).then(|| e.file_name().to_string_lossy().to_string())
        })?
    } else {
        want
    };
    let out = std::process::Command::new("ip").args(["-4", "-o", "addr", "show", "dev", &iface]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let ip = text.split_whitespace().skip_while(|w| *w != "inet").nth(1)?.split('/').next()?.to_string();
    Some((iface, ip))
}

/// systemd-networkd static address bound to the farm NIC (PF_IFACE or the default route).
fn network_unit(jc: &JoinConfig) -> Option<String> {
    let a = jc.address.as_ref()?;
    let iface = farm_iface().map(|(i, _)| i).or_else(passport::default_route_iface)?;
    let mac = fs::read_to_string(format!("/sys/class/net/{iface}/address")).ok()?;
    let mut s = format!(
        "# Managed by pf-agent\n[Match]\nMACAddress={}\n\n[Network]\nAddress={}\nGateway={}\n",
        mac.trim(),
        a.address_cidr,
        a.gateway
    );
    for d in &a.dns {
        s.push_str(&format!("DNS={d}\n"));
    }
    Some(s)
}

pub async fn apply(sys: &System, jc: &JoinConfig, is_control: bool) -> Result<()> {
    // 1. Name
    sys.write("/etc/hostname", &format!("{}\n", jc.hostname), 0o644)?;
    sys.run("hostnamectl", &["set-hostname", &jc.hostname]).await?;

    // 2. Address (optional; otherwise the DHCP lease stays)
    if jc.address.is_some() {
        match network_unit(jc) {
            Some(unit) => {
                sys.write("/etc/systemd/network/10-pf.network", &unit, 0o644)?;
                sys.run("networkctl", &["reload"]).await?;
            }
            None => tracing::warn!("static address assigned but no default-route NIC found; keeping DHCP"),
        }
    }

    // 3. Cluster membership: k3s agent with labels for resources and role.
    //    A control node already runs k3s server; leave it alone.
    if is_control {
        tracing::info!("control node: k3s server already running, skipping k3s agent");
    } else {
        sys.write(K3S_CONFIG, &k3s_config(jc), 0o600)?;
        sys.run("systemctl", &["enable", "--now", "k3s-agent.service"]).await?;
    }
    tracing::info!(hostname = %jc.hostname, role = %jc.role, "node configured");
    Ok(())
}

/// Worker -> control node: k3s server joining the existing control plane
/// (embedded etcd), then a pf-registry replica that joins leader election.
pub async fn promote(
    sys: &System,
    server_url: &str,
    token: &str,
    node_name: &str,
    labels: &BTreeMap<String, String>,
    advertise_url: &str,
) -> Result<()> {
    tracing::info!(node = node_name, "promoting to control node");
    let mut labels = labels.clone();
    labels.insert("pf/control".into(), "true".into());
    sys.write(K3S_CONFIG, &k3s_yaml(server_url, token, node_name, &labels), 0o600)?;
    sys.run("systemctl", &["disable", "--now", "k3s-agent.service"]).await?;
    sys.run("systemctl", &["enable", "--now", "k3s.service"]).await?;

    // Wait until this node's API server answers (etcd joined, control plane up).
    if !sys.dry_run {
        let mut ok = false;
        for _ in 0..60 {
            if sys.run("k3s", &["kubectl", "get", "--raw", "/readyz"]).await.is_ok() {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        if !ok {
            bail!("k3s server did not become ready in 3 minutes");
        }
    }

    // Shared registry config from the cluster; this replica's own id and URL locally.
    sys.run(
        "sh",
        &["-c", FETCH_CONTROL_FILES],
    )
    .await
    .context("fetching registry config from the cluster")?;
    sys.write(
        "/etc/default/pf-registry",
        &format!("PF_REGISTRY_ID={node_name}\nPF_ADVERTISE_URL={advertise_url}\n"),
        0o644,
    )?;
    sys.run("systemctl", &["enable", "--now", "pf-registry.service"]).await?;
    tracing::info!(node = node_name, "now a control node");
    Ok(())
}

/// Control node -> worker: stop registry and k3s server, wipe this node's etcd
/// copy (it was already removed from the cluster), rejoin as k3s agent.
pub async fn demote(
    sys: &System,
    server_url: &str,
    token: &str,
    node_name: &str,
    labels: &BTreeMap<String, String>,
) -> Result<()> {
    tracing::info!(node = node_name, "demoting to worker");
    sys.run("systemctl", &["disable", "--now", "pf-registry.service", "k3s.service"]).await?;
    sys.remove_dir("/var/lib/rancher/k3s/server")?;
    sys.remove_file("/etc/default/pf-registry")?;
    sys.write(K3S_CONFIG, &k3s_yaml(server_url, token, node_name, labels), 0o600)?;
    sys.run("systemctl", &["enable", "--now", "k3s-agent.service"]).await?;
    tracing::info!(node = node_name, "now a worker");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_proto::K3sJoin;
    use std::collections::BTreeMap;

    #[test]
    fn k3s_config_has_labels() {
        let mut labels = BTreeMap::new();
        labels.insert("pf/role".to_string(), "compute".to_string());
        let jc = JoinConfig {
            node_id: "n".into(),
            hostname: "pf-m600-abc".into(),
            address: None,
            role: "compute".into(),
            labels,
            k3s: K3sJoin { server_url: "https://10.0.0.1:6443".into(), token: "T".into() },
            node_key: "k".into(),
            heartbeat_secs: 30,
            registries: vec![],
        };
        let c = k3s_config(&jc);
        assert!(c.contains("node-name: \"pf-m600-abc\""));
        assert!(c.contains("  - \"pf/role=compute\""));
    }
}
