//! TCP/IP tuned for the farm's own network (Options → "Fast network between farm computers").
//! BBR with fq (steady throughput on a busy or lossy link), bigger buffers for gigabit and
//! faster, keepalives that notice a dead computer in minutes rather than hours. Off: the file
//! goes and the kernel's defaults come back.

use crate::apply::System;

const FILE: &str = "/etc/sysctl.d/90-pf-net.conf";

const TUNED: &str = "# PENTAFRAME: TCP/IP for the farm's network (Options → net_tune). Removed when switched off.
net.core.default_qdisc = fq
net.ipv4.tcp_congestion_control = bbr
net.core.rmem_max = 16777216
net.core.wmem_max = 16777216
net.ipv4.tcp_rmem = 4096 131072 16777216
net.ipv4.tcp_wmem = 4096 65536 16777216
net.ipv4.tcp_mtu_probing = 1
net.ipv4.tcp_fastopen = 3
net.ipv4.tcp_slow_start_after_idle = 0
net.ipv4.tcp_keepalive_time = 120
net.ipv4.tcp_keepalive_intvl = 15
net.ipv4.tcp_keepalive_probes = 5
net.core.netdev_max_backlog = 16384
net.core.somaxconn = 8192
";

/// The kernel's own values for what TUNED changes (Linux 6.x defaults).
const DEFAULTS: &[(&str, &str)] = &[
    ("net.core.default_qdisc", "fq_codel"),
    ("net.ipv4.tcp_congestion_control", "cubic"),
    ("net.core.rmem_max", "212992"),
    ("net.core.wmem_max", "212992"),
    ("net.ipv4.tcp_rmem", "4096 131072 6291456"),
    ("net.ipv4.tcp_wmem", "4096 16384 4194304"),
    ("net.ipv4.tcp_mtu_probing", "0"),
    ("net.ipv4.tcp_fastopen", "1"),
    ("net.ipv4.tcp_slow_start_after_idle", "1"),
    ("net.ipv4.tcp_keepalive_time", "7200"),
    ("net.ipv4.tcp_keepalive_intvl", "75"),
    ("net.ipv4.tcp_keepalive_probes", "9"),
    ("net.core.netdev_max_backlog", "1000"),
    ("net.core.somaxconn", "4096"),
];

/// The tuning without BBR, for a kernel that has no tcp_bbr module.
fn without_bbr() -> String {
    TUNED.lines().filter(|l| !l.contains("tcp_congestion_control")).collect::<Vec<_>>().join("\n") + "\n"
}

static LAST: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);

/// Applies the farm's choice when it changed (and once after the agent starts).
pub async fn apply(sys: &System, on: bool) {
    if *LAST.lock().unwrap() == Some(on) {
        return;
    }
    let res = if on { tune(sys).await } else { untune(sys).await };
    match res {
        Ok(()) => {
            *LAST.lock().unwrap() = Some(on);
            tracing::info!(on, "TCP/IP tuning applied");
        }
        Err(e) => tracing::warn!("TCP/IP tuning: {e:#}"),
    }
}

async fn tune(sys: &System) -> anyhow::Result<()> {
    let bbr = sys.run("modprobe", &["tcp_bbr"]).await.is_ok() || sys.is_dry_run();
    let body = if bbr { TUNED.to_string() } else { without_bbr() };
    if sys.read(FILE).as_deref() != Some(body.as_str()) {
        sys.write(FILE, &body, 0o644)?;
    }
    if bbr {
        sys.write("/etc/modules-load.d/pf-bbr.conf", "tcp_bbr\n", 0o644)?;
    }
    sys.run("sysctl", &["-q", "-p", FILE]).await
}

async fn untune(sys: &System) -> anyhow::Result<()> {
    if !sys.exists(FILE) {
        return Ok(());
    }
    sys.remove_file(FILE)?;
    sys.remove_file("/etc/modules-load.d/pf-bbr.conf")?;
    for (k, v) in DEFAULTS {
        let _ = sys.run("sysctl", &["-q", "-w", &format!("{k}={v}")]).await;
    }
    // Anything the computer's own files set comes back on top.
    let _ = sys.run("sysctl", &["-q", "--system"]).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tuned_key_has_a_default() {
        for l in TUNED.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let k = l.split('=').next().unwrap().trim();
            assert!(DEFAULTS.iter().any(|(d, _)| *d == k), "{k} has no default to go back to");
        }
        assert!(!without_bbr().contains("bbr"));
    }

    #[tokio::test]
    async fn on_and_off_in_a_dry_run() {
        let dir = std::env::temp_dir().join(format!("pf-net-{}", std::process::id()));
        let sys = System::new(true, &dir);
        apply(&sys, true).await;
        assert!(sys.read(FILE).unwrap().contains("tcp_congestion_control = bbr"));
        apply(&sys, false).await;
        assert!(!sys.exists(FILE));
        let _ = std::fs::remove_dir_all(dir);
    }
}
