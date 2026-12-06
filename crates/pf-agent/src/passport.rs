//! Hardware passport from /sys and /proc: no external tools needed,
//! so it works in a minimal live image.

use pf_proto::{Disk, Nic, Passport};
use std::fs;
use std::path::Path;

fn read(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Placeholder UUIDs some BIOSes ship with; useless as identity.
fn is_bogus_uuid(u: &str) -> bool {
    let hex: String = u.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    hex.is_empty()
        || hex.chars().all(|c| c == '0')
        || hex.chars().all(|c| c.eq_ignore_ascii_case(&'f'))
        || u.eq_ignore_ascii_case("03000200-0400-0500-0006-000700080009")
}

pub fn physical_nics() -> Vec<Nic> {
    let mut v = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/net") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            // Physical NICs have a backing device; skips lo, bridges, veth, docker...
            if !e.path().join("device").exists() {
                continue;
            }
            if let Some(mac) = read(e.path().join("address")) {
                if mac != "00:00:00:00:00:00" {
                    v.push(Nic { name, mac });
                }
            }
        }
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

fn disks() -> Vec<Disk> {
    let mut v = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/block") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if ["loop", "ram", "zram", "sr", "dm-", "md", "nbd"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                continue;
            }
            let sectors: u64 = read(e.path().join("size")).and_then(|s| s.parse().ok()).unwrap_or(0);
            if sectors == 0 {
                continue;
            }
            let rotational = read(e.path().join("queue/rotational")).as_deref() == Some("1");
            v.push(Disk { name, size_gb: sectors * 512 / 1_000_000_000, rotational });
        }
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

fn cpu() -> (String, u32) {
    let info = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let threads = info.lines().filter(|l| l.starts_with("processor")).count() as u32;
    let model = info
        .lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    (model, threads.max(1))
}

pub fn meminfo_kb(key: &str) -> u64 {
    fs::read_to_string("/proc/meminfo")
        .unwrap_or_default()
        .lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

pub fn collect() -> Passport {
    let dmi = Path::new("/sys/class/dmi/id");
    let vendor = read(dmi.join("sys_vendor")).unwrap_or_else(|| "unknown".into());
    // Lenovo puts the machine type code in product_name ("10GGS0...") and the
    // human name in product_version ("ThinkCentre M600").
    let product_name = read(dmi.join("product_name"));
    let product_version = read(dmi.join("product_version"));
    let model = if vendor.eq_ignore_ascii_case("lenovo") {
        product_version.clone().or(product_name.clone())
    } else {
        product_name.clone()
    }
    .unwrap_or_else(|| "unknown".into());

    let nics = physical_nics();
    let machine_id = read(dmi.join("product_uuid"))
        .filter(|u| !is_bogus_uuid(u))
        .map(|u| u.to_lowercase())
        .or_else(|| nics.first().map(|n| format!("mac-{}", n.mac.replace(':', ""))))
        .unwrap_or_else(|| "unknown".into());

    let (cpu_model, cpu_threads) = cpu();
    Passport {
        machine_id,
        vendor,
        model,
        cpu_model,
        cpu_threads,
        ram_mb: meminfo_kb("MemTotal:") / 1024,
        disks: disks(),
        nics,
        agent_version: env!("CARGO_PKG_VERSION").into(),
        public_key: None,
        installed: std::path::Path::new("/etc/pf/installed").exists(),
        os: "linux".into(),
        os_version: read("/etc/debian_version").map(|v| format!("Debian {v}")).unwrap_or_default(),
        vm_backend: None,
        usb: crate::usb::list(),
    }
}

/// Hottest thermal sensor in °C (thermal zones and hwmon), if any.
pub fn max_temp_c() -> Option<f64> {
    let mut best: Option<f64> = None;
    let mut consider = |path: std::path::PathBuf| {
        if let Some(v) = read(&path).and_then(|s| s.parse::<f64>().ok()) {
            let c = v / 1000.0;
            if (1.0..130.0).contains(&c) {
                best = Some(best.map_or(c, |b: f64| b.max(c)));
            }
        }
    };
    if let Ok(rd) = fs::read_dir("/sys/class/thermal") {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("thermal_zone") {
                consider(e.path().join("temp"));
            }
        }
    }
    if let Ok(rd) = fs::read_dir("/sys/class/hwmon") {
        for e in rd.flatten() {
            for i in 1..=16 {
                consider(e.path().join(format!("temp{i}_input")));
            }
        }
    }
    best.map(|c| (c * 10.0).round() / 10.0)
}

/// Interface that carries the default route (from /proc/net/route).
pub fn default_route_iface() -> Option<String> {
    let routes = fs::read_to_string("/proc/net/route").ok()?;
    routes.lines().skip(1).find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.len() > 2 && f[1] == "00000000").then(|| f[0].to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bogus_uuids() {
        assert!(is_bogus_uuid("00000000-0000-0000-0000-000000000000"));
        assert!(is_bogus_uuid("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF"));
        assert!(is_bogus_uuid("03000200-0400-0500-0006-000700080009"));
        assert!(!is_bogus_uuid("4c4c4544-0042-3510-8048-b4c04f4e3132"));
    }

    #[test]
    fn collects_something() {
        let p = collect();
        assert!(p.cpu_threads >= 1);
        assert!(!p.machine_id.is_empty());
    }
}
