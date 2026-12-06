//! Turns a JoinConfig into a configured node: hostname, address, k3s agent.
//! In dry-run mode files go under a scratch root and commands are only logged.

use crate::passport;
use anyhow::{bail, Context, Result};
use pf_proto::JoinConfig;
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

/// k3s reads node-name / node-label / server / token from this file.
fn k3s_config(jc: &JoinConfig) -> String {
    let mut s = String::new();
    s.push_str(&format!("server: \"{}\"\n", jc.k3s.server_url));
    s.push_str(&format!("token: \"{}\"\n", jc.k3s.token));
    s.push_str(&format!("node-name: \"{}\"\n", jc.hostname));
    s.push_str("node-label:\n");
    for (k, v) in &jc.labels {
        s.push_str(&format!("  - \"{k}={v}\"\n"));
    }
    s
}

/// systemd-networkd static address bound to the NIC that carries the default route.
fn network_unit(jc: &JoinConfig) -> Option<String> {
    let a = jc.address.as_ref()?;
    let iface = passport::default_route_iface()?;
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

pub async fn apply(sys: &System, jc: &JoinConfig) -> Result<()> {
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

    // 3. Cluster membership: k3s agent with labels for resources and role
    sys.write("/etc/rancher/k3s/config.yaml", &k3s_config(jc), 0o600)?;
    sys.run("systemctl", &["enable", "--now", "k3s-agent.service"]).await?;
    tracing::info!(hostname = %jc.hostname, role = %jc.role, "node configured");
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
        };
        let c = k3s_config(&jc);
        assert!(c.contains("node-name: \"pf-m600-abc\""));
        assert!(c.contains("  - \"pf/role=compute\""));
    }
}
