//! Laptops as farm nodes: keep working with the lid closed, never sleep, and
//! hold the battery at a charge limit so it lasts years as a built-in UPS.

use crate::apply::System;

const LOGIND: &str = "/etc/systemd/logind.conf.d/pentaframe-lid.conf";
const LID: &str = "[Login]\n# PENTAFRAME node: keep working with the lid closed.\nHandleLidSwitch=ignore\nHandleLidSwitchExternalPower=ignore\nHandleLidSwitchDocked=ignore\nIdleAction=ignore\n";
const SLEEP_TARGETS: [&str; 4] = ["sleep.target", "suspend.target", "hibernate.target", "hybrid-sleep.target"];

/// Battery charge limit, percent (PF_BATTERY_LIMIT; 0 or 100 leaves the firmware default).
pub fn limit_from_env() -> u8 {
    std::env::var("PF_BATTERY_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(80).min(100)
}

/// Options → laptop power off: the laptop's own lid and sleep settings come back, no charge limit.
pub async fn release_laptop(sys: &System, battery: Option<&std::path::Path>) {
    if sys.read(LOGIND).is_some() {
        let _ = sys.run("rm", &["-f", LOGIND]).await;
        let _ = sys.run("systemctl", &["kill", "-s", "HUP", "systemd-logind"]).await;
    }
    let mut args = vec!["unmask"];
    args.extend(SLEEP_TARGETS);
    let _ = sys.run("systemctl", &args).await;
    if let Some(b) = battery {
        let end = b.join("charge_control_end_threshold");
        if end.exists() {
            let _ = sys.write(&end.to_string_lossy(), "100\n", 0o644);
        }
    }
    tracing::info!("laptop: its own lid, sleep and charge settings are back (Options → laptop power off)");
}

/// Lid, sleep and charge limit. Idempotent: run on every start.
pub async fn prepare_laptop(sys: &System, battery: Option<&std::path::Path>, limit: u8) {
    if sys.read(LOGIND).as_deref() != Some(LID) {
        if let Err(e) = sys.write(LOGIND, LID, 0o644) {
            tracing::warn!("lid setting: {e:#}");
        } else {
            // logind rereads its config on SIGHUP; running sessions stay.
            let _ = sys.run("systemctl", &["kill", "-s", "HUP", "systemd-logind"]).await;
            tracing::info!("laptop: the lid no longer puts this node to sleep");
        }
    }
    let mut args = vec!["mask"];
    args.extend(SLEEP_TARGETS);
    let _ = sys.run("systemctl", &args).await;
    let Some(bat) = battery else { return };
    if limit == 0 || limit >= 100 {
        return;
    }
    // Supported by ThinkPads, many Dell/ASUS/HP and others; silently skipped elsewhere.
    let end = bat.join("charge_control_end_threshold");
    let start = bat.join("charge_control_start_threshold");
    if !end.exists() {
        tracing::info!("laptop: this battery has no charge limit control; it charges to 100%");
        return;
    }
    let lo = limit.saturating_sub(10).max(5);
    // Lower start first: the kernel refuses start >= end.
    if start.exists() {
        let _ = sys.write(&start.to_string_lossy(), &lo.to_string(), 0o644);
    }
    match sys.write(&end.to_string_lossy(), &limit.to_string(), 0o644) {
        Ok(()) => tracing::info!(limit, "laptop: battery held at the charge limit"),
        Err(e) => tracing::warn!("battery charge limit: {e:#}"),
    }
}
