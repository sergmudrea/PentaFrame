//! Alerts for what quietly goes wrong: a disk filling up, an app that keeps crashing, a
//! certificate about to run out. Each is said once (Telegram and mail, like every alert) and
//! again only when it gets worse or after it was fixed and came back.

use crate::*;
use std::collections::HashMap;

static DISK: Mutex<Option<HashMap<String, u8>>> = Mutex::new(None);

/// The level a disk is at: 0 fine, 1 at 90%, 2 at 97%. Back to 0 only under 85% (no flapping).
pub fn disk_level(prev: u8, used_percent: u64) -> u8 {
    match used_percent {
        97.. => 2,
        90.. => prev.max(1),
        85.. => prev.min(1),
        _ => 0,
    }
}

/// From a heartbeat: says it when a computer's disk passes 90% or 97%.
pub fn disk(st: &Shared, node: &str, d: &pf_proto::DiskUse) {
    if d.total_mb == 0 {
        return;
    }
    let pct = d.used_percent();
    let mut g = DISK.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    let prev = m.get(node).copied().unwrap_or(0);
    let now_level = disk_level(prev, pct);
    m.insert(node.to_string(), now_level);
    if now_level > prev {
        let free = d.free_mb / 1024;
        let text = if now_level == 2 {
            format!("🛑 PENTAFRAME: the disk of {node} is {pct}% full, {free} GB left: apps will stop writing. Panel → Apps → Free space now / диск {node} заполнен на {pct}%, осталось {free} ГБ: приложения перестанут писать. Панель → Приложения → Освободить место")
        } else {
            format!("💽 PENTAFRAME: the disk of {node} is {pct}% full, {free} GB left / диск {node} заполнен на {pct}%, осталось {free} ГБ")
        };
        tracing::warn!("{text}");
        tokio::spawn(alert(st.clone(), text));
    }
}

/// Seconds until a PEM certificate runs out (negative: already out).
pub fn expires_in(pem: &str) -> Option<i64> {
    let p = rcgen::CertificateParams::from_ca_cert_pem(pem).ok()?;
    Some(p.not_after.unix_timestamp() - now() as i64)
}

/// Every 5 minutes on the main computer: apps in a crash loop, certificates near their end.
pub async fn watch_loop(st: Shared) {
    let mut said: HashMap<String, u64> = HashMap::new();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(300)).await;
        if !st.election.is_leader() || st.cfg.standalone {
            continue;
        }
        let n = now();
        let mut crashing = vec![];
        for (app, restarts, why) in st.kube.crashing_apps().await {
            crashing.push(app.clone());
            // Once, then again after 6 hours if it still crashes.
            if said.get(&format!("app:{app}")).is_some_and(|t| n < t + 6 * 3600) {
                continue;
            }
            said.insert(format!("app:{app}"), n);
            let text = format!(
                "💥 PENTAFRAME: the app {app} keeps crashing ({restarts} restarts{}). Its log: /logs {app} / приложение {app} падает снова и снова ({restarts} перезапусков). Журнал: /logs {app}",
                if why.is_empty() { String::new() } else { format!(", {why}") }
            );
            tracing::warn!("{text}");
            tokio::spawn(alert(st.clone(), text));
        }
        said.retain(|k, _| !k.starts_with("app:") || crashing.iter().any(|a| k == &format!("app:{a}")));
        // Video memory nearly full: apps on the card start failing (once a day per card).
        for (node, c, pct) in crate::gpu::nearly_full(&st).await {
            let key = format!("gpu:{node}:{}", c.index);
            if said.get(&key).is_some_and(|t| n < t + 24 * 3600) {
                continue;
            }
            said.insert(key, n);
            let who = c.users.iter().map(|(a, mb)| format!("{a} {mb} MB")).collect::<Vec<_>>().join(", ");
            let text = format!(
                "🎮 PENTAFRAME: video memory of @{node} #{} is {pct}% full ({}/{} MB: {who}). Apps on it may fail: move one with /gpu app number or stop one. / видеопамять @{node} #{} занята на {pct}%",
                c.index, c.used_mb, c.total_mb, c.index
            );
            tokio::spawn(alert(st.clone(), text));
        }
        for (what, path) in [("the public certificate (Let's Encrypt)", acme::CERT), ("the farm's certificate authority", st.cfg.tls.ca_cert.as_str())] {
            let Some(left) = std::fs::read_to_string(path).ok().and_then(|p| expires_in(&p)) else { continue };
            let days = left / 86400;
            if days > 14 || said.get(path).is_some_and(|t| n < t + 24 * 3600) {
                continue;
            }
            said.insert(path.to_string(), n);
            let text = if days < 0 {
                format!("🔒 PENTAFRAME: {what} has run out ({path}): browsers will warn / {what} истёк ({path}): браузеры будут предупреждать")
            } else {
                format!("🔒 PENTAFRAME: {what} runs out in {days} days ({path}); it should have renewed itself / {what} истекает через {days} дн. ({path}); он должен был обновиться сам")
            };
            tracing::warn!("{text}");
            tokio::spawn(alert(st.clone(), text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_levels_do_not_flap() {
        assert_eq!(disk_level(0, 50), 0);
        assert_eq!(disk_level(0, 91), 1);
        assert_eq!(disk_level(1, 88), 1);
        assert_eq!(disk_level(1, 84), 0);
        assert_eq!(disk_level(1, 98), 2);
        assert_eq!(disk_level(2, 92), 2);
        assert_eq!(disk_level(2, 86), 1);
    }

    #[test]
    fn crash_loops_and_certificates() {
        let pods = serde_json::json!({"items": [
            {"metadata": {"labels": {"app.kubernetes.io/name": "files"}}, "status": {"containerStatuses": [{"restartCount": 7, "state": {"waiting": {"reason": "CrashLoopBackOff"}}, "lastState": {"terminated": {"reason": "Error"}}}]}},
            {"metadata": {"labels": {"app.kubernetes.io/name": "media"}}, "status": {"containerStatuses": [{"restartCount": 1, "state": {"running": {}}}]}}
        ]});
        let c = orchestrator::crashing_from(&pods);
        assert_eq!(c, vec![("files".to_string(), 7, "CrashLoopBackOff, Error".to_string())]);
        let mut p = rcgen::CertificateParams::new(vec!["x".into()]).unwrap();
        p.not_after = rcgen::date_time_ymd(2099, 1, 1);
        let k = rcgen::KeyPair::generate().unwrap();
        let pem = p.self_signed(&k).unwrap().pem();
        assert!(expires_in(&pem).unwrap() > 60 * 365 * 86400);
    }
}
