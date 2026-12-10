//! An app's folder shared with its workers on the other computers (a render farm's shared
//! storage, Flamenco). With the farm's own NFS storage the workers mount it from there; with
//! local storage the computer that runs the app exports the folder over NFS, to the farm's
//! computers only (each by its address), and the list follows the farm as computers come
//! and go.

use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SharedExport {
    /// The computer that runs the app and exports the folder.
    pub node: String,
    /// The folder on it.
    pub dir: String,
    /// The addresses it is exported to now.
    #[serde(default)]
    pub clients: Vec<String>,
}

/// Exports DIR to CLIENTS (space separated addresses), and only to them. Env: DIR, CLIENTS.
pub const EXPORT: &str = r#"
set -e
command -v exportfs >/dev/null || { apt-get -o DPkg::Lock::Timeout=180 update -qq >/dev/null 2>&1 || true; apt-get -o DPkg::Lock::Timeout=180 install -y -qq nfs-kernel-server >/dev/null; }
mkdir -p "$DIR"
F=/etc/exports.d/pentaframe-$(echo "$DIR" | tr '/' '_').exports
mkdir -p /etc/exports.d
L="$DIR"
for c in $CLIENTS; do L="$L $c(rw,sync,no_subtree_check,no_root_squash)"; done
echo "$L" > "$F"
systemctl enable --now nfs-kernel-server >/dev/null 2>&1 || systemctl enable --now nfs-server >/dev/null 2>&1 || true
exportfs -ra
echo "exported $DIR to: $CLIENTS"
"#;

/// Env: DIR.
pub const UNEXPORT: &str =
    r#"rm -f "/etc/exports.d/pentaframe-$(echo "$DIR" | tr '/' '_').exports"; command -v exportfs >/dev/null && exportfs -ra; echo unexported"#;

/// The working Linux computers' addresses, sorted.
pub fn farm_addresses(rows: &[NodeRow]) -> Vec<String> {
    let mut v: Vec<String> = rows
        .iter()
        .filter(|n| n.status == NodeStatus::Active && n.host.is_none())
        .filter_map(|n| n.last_ip.clone().or_else(|| n.address.clone()))
        .filter(|ip| ip.parse::<std::net::IpAddr>().is_ok())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Before an app with a shared folder is installed on local storage: pins it to a computer,
/// exports the folder from there and tells the workers where it is.
pub async fn prepare(st: &AppState, app: &mut orchestrator::App) -> Result<(), AppError> {
    let Some(w) = app.every_node.clone().filter(|w| !w.shared.is_empty()) else { return Ok(()) };
    if !matches!(st.storage(), orchestrator::Storage::Local) {
        return Ok(());
    }
    let dir = orchestrator::data_dir_of(app, &w.shared).ok_or_else(|| err(StatusCode::BAD_REQUEST, "the shared folder is not one of the app's folders"))?;
    if app.pin_node.is_empty() {
        app.pin_node = sessions::default_node(st);
    }
    let rows = st.db.lock().unwrap().list()?;
    let mut ip = rows.iter().find(|n| n.name == app.pin_node).and_then(|n| n.last_ip.clone().or_else(|| n.address.clone()));
    if app.pin_node.is_empty() || ip.is_none() {
        // No working computer known by name: the one this farm runs on (k3s names it by its hostname).
        let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
        if host.is_empty() {
            return Ok(());
        }
        app.pin_node = host;
        ip = nodes::lan_ip();
    }
    let Some(ip) = ip else {
        tracing::warn!(app = %app.name, "no address for the computer that runs it: only its own worker sees the shared folder");
        return Ok(());
    };
    let mut clients = farm_addresses(&rows);
    if !clients.contains(&ip) {
        clients.push(ip.clone());
        clients.sort();
    }
    let e = SharedExport { node: app.pin_node.clone(), dir: format!("{}/{dir}", st.kube.data_root()), clients };
    export(st, &e).await?;
    let mut s = st.settings.read().unwrap().clone();
    s.shared_exports.insert(app.name.clone(), e);
    st.save_settings(s)?;
    app.share_from = Some(ip);
    Ok(())
}

async fn export(st: &AppState, e: &SharedExport) -> Result<(), AppError> {
    let script = format!("export DIR='{}' CLIENTS='{}'\n{EXPORT}", e.dir, e.clients.join(" "));
    let (code, out) = st.kube.exec_on_node(&e.node, &script, None, 300).await.unwrap_or_else(|x| (-1, format!("{x:#}")));
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("could not share the folder from {} over NFS: {}", e.node, brain::tail(&out, 600))));
    }
    Ok(())
}

/// After an app is removed: the folder is no longer exported.
pub async fn forget(st: &AppState, app: &str) {
    let mut s = st.settings.read().unwrap().clone();
    if let Some(e) = s.shared_exports.remove(app) {
        let _ = st.kube.exec_on_node(&e.node, &format!("export DIR='{}'\n{UNEXPORT}", e.dir), None, 120).await;
        let _ = st.save_settings(s);
    }
}

/// A computer joined or left: the exports follow the farm's addresses.
pub async fn refresh(st: &AppState) {
    let exports = st.settings.read().unwrap().shared_exports.clone();
    if exports.is_empty() {
        return;
    }
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    for (app, mut e) in exports {
        let own = rows.iter().find(|n| n.name == e.node).and_then(|n| n.last_ip.clone().or_else(|| n.address.clone())).or_else(nodes::lan_ip);
        let mut now = farm_addresses(&rows);
        if let Some(ip) = own.filter(|ip| !now.contains(ip)) {
            now.push(ip);
            now.sort();
        }
        if e.clients == now {
            continue;
        }
        e.clients = now;
        match export(st, &e).await {
            Ok(()) => {
                let mut s = st.settings.read().unwrap().clone();
                s.shared_exports.insert(app, e);
                let _ = st.save_settings(s);
            }
            Err(AppError(_, m)) => tracing::warn!(%app, "{m}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_to_the_farms_computers_only() {
        let row = |name: &str, ip: Option<&str>, active: bool| -> NodeRow {
            let mut r: NodeRow = serde_json::from_value(serde_json::json!({
                "node_id": name, "machine_id": name, "name": name, "status": (if active { "active" } else { "pending" }),
                "role": null, "address": null, "node_key_hash": null, "last_seen": null, "load1": null,
                "mem_available_mb": null, "last_ip": null, "passport": serde_json::to_value(pf_proto::Passport::default()).unwrap()
            }))
            .unwrap();
            r.last_ip = ip.map(String::from);
            r
        };
        let rows =
            vec![row("b", Some("192.168.1.12"), true), row("a", Some("192.168.1.11"), true), row("c", Some("192.168.1.13"), false), row("d", None, true)];
        assert_eq!(farm_addresses(&rows), vec!["192.168.1.11", "192.168.1.12"]);
        assert!(EXPORT.contains("no_root_squash") && EXPORT.contains("for c in $CLIENTS"));
    }
}
