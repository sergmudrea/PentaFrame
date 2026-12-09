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
            if ["loop", "ram", "zram", "sr", "dm-", "md", "nbd"].iter().any(|p| name.starts_with(p)) {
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
    let model = if vendor.eq_ignore_ascii_case("lenovo") { product_version.clone().or(product_name.clone()) } else { product_name.clone() }
        .unwrap_or_else(|| "unknown".into());

    // Boards without DMI (Raspberry Pi and other ARM boards): the device tree.
    let dt_model = read("/proc/device-tree/model").map(|m| m.trim_end_matches('\0').to_string());
    let (vendor, model) = match (&dt_model, vendor.as_str()) {
        (Some(m), "unknown") => (m.split_whitespace().take(2).collect::<Vec<_>>().join(" "), m.clone()),
        _ => (vendor, model),
    };
    let nics = physical_nics();
    let board_serial =
        read("/proc/device-tree/serial-number").map(|s| s.trim_end_matches('\0').trim_start_matches('0').to_lowercase()).filter(|s| !s.is_empty());
    let machine_id = read(dmi.join("product_uuid"))
        .filter(|u| !is_bogus_uuid(u))
        .map(|u| u.to_lowercase())
        .or_else(|| board_serial.map(|s| format!("board-{s}")))
        .or_else(|| nics.first().map(|n| format!("mac-{}", n.mac.replace(':', ""))))
        .unwrap_or_else(|| "unknown".into());

    let (mut cpu_model, cpu_threads) = cpu();
    if cpu_model == "unknown" {
        cpu_model = arm_cpu().unwrap_or(cpu_model);
    }
    Passport {
        machine_id,
        vendor,
        model,
        cpu_model,
        cpu_threads,
        ram_mb: meminfo_kb("MemTotal:") / 1024,
        disks: disks(),
        nics,
        agent_version: env!("PF_VERSION").into(),
        public_key: None,
        installed: std::path::Path::new("/etc/pf/installed").exists(),
        os: "linux".into(),
        os_version: read("/etc/debian_version").map(|v| format!("Debian {v}")).unwrap_or_default(),
        vm_backend: None,
        usb: crate::usb::list(),
        links: crate::links::list(),
        form: form(read(dmi.join("chassis_type")).as_deref(), dt_model.is_some(), &product_name.unwrap_or_default()),
        arch: std::env::consts::ARCH.into(),
        gpus: gpus(Path::new("/sys/bus/pci/devices")),
        battery: battery_dir().is_some(),
        gpus_ready: gpus_ready(Path::new("/")),
        rustdesk_id: crate::platform::rustdesk_id().unwrap_or_default(),
        cpu_features: cpu_features(&fs::read_to_string("/proc/cpuinfo").unwrap_or_default()),
        vram_mb: vram_mb(),
    }
}

/// The processor features an engine build cares about, from /proc/cpuinfo.
pub fn cpu_features(cpuinfo: &str) -> Vec<String> {
    let flags: std::collections::BTreeSet<&str> = cpuinfo
        .lines()
        .find(|l| l.starts_with("flags") || l.starts_with("Features"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.split_whitespace().collect())
        .unwrap_or_default();
    let mut out: Vec<String> = ["avx2", "avx512f", "fma", "f16c"].iter().filter(|f| flags.contains(**f)).map(|f| f.to_string()).collect();
    // ARM: NEON is "asimd" on 64 bits.
    if flags.contains("asimd") || flags.contains("neon") {
        out.push("neon".into());
    }
    out
}

/// Memory of NVIDIA cards (nvidia-smi), MB; 0 when there is none.
fn vram_mb() -> u64 {
    std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().parse::<u64>().ok()).max().unwrap_or(0))
        .unwrap_or(0)
}

/// GPU makers whose card containers can use now: NVIDIA needs the driver
/// (/dev/nvidia0) and nvidia-container-runtime; AMD and Intel a render node.
pub fn gpus_ready(root: &Path) -> Vec<String> {
    let mut v = vec![];
    let runtime = ["usr/bin/nvidia-container-runtime", "usr/local/nvidia/toolkit/nvidia-container-runtime"].iter().any(|p| root.join(p).exists());
    if root.join("dev/nvidia0").exists() && runtime {
        v.push("nvidia".to_string());
    }
    if let Ok(rd) = fs::read_dir(root.join("sys/class/drm")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("renderD") || !root.join("dev/dri").join(&name).exists() {
                continue;
            }
            let maker = match read(e.path().join("device/vendor")).as_deref() {
                Some("0x1002") => "amd",
                Some("0x8086") => "intel",
                _ => continue,
            };
            if !v.iter().any(|x| x == maker) {
                v.push(maker.to_string());
            }
        }
    }
    v.sort();
    v
}

/// Kind of machine from the SMBIOS chassis type (DMI), or "sbc" for boards with a device tree.
pub fn form(chassis: Option<&str>, device_tree: bool, product: &str) -> String {
    let p = product.to_lowercase();
    if ["virtual machine", "kvm", "qemu", "vmware", "virtualbox", "bochs"].iter().any(|v| p.contains(v)) {
        return "vm".into();
    }
    match chassis.and_then(|c| c.parse::<u32>().ok()) {
        Some(8 | 9 | 10 | 14 | 30 | 31 | 32) => "laptop",
        Some(17 | 23 | 25 | 28 | 29) => "server",
        Some(3..=7 | 13 | 15 | 16 | 34..=36) => "desktop",
        Some(1) if p.contains("virtual") => "vm",
        _ if device_tree => "sbc",
        _ => "",
    }
    .into()
}

/// GPU makers from PCI display controllers (class 0x03xx).
pub fn gpus(pci: &Path) -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir(pci) {
        for e in rd.flatten() {
            let class = read(e.path().join("class")).unwrap_or_default();
            if !class.starts_with("0x03") {
                continue;
            }
            let maker = match read(e.path().join("vendor")).as_deref() {
                Some("0x10de") => "nvidia",
                Some("0x1002") => "amd",
                Some("0x8086") => "intel",
                _ => continue,
            };
            v.push(maker.to_string());
        }
    }
    v.sort();
    v
}

/// CPU name on ARM boards, where /proc/cpuinfo has no "model name".
fn arm_cpu() -> Option<String> {
    let compat = fs::read("/proc/device-tree/compatible").ok()?;
    let parts: Vec<String> = compat.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).to_string()).collect();
    parts.last().map(|s| s.split(',').next_back().unwrap_or(s).to_uppercase())
}

/// The first battery in /sys/class/power_supply.
pub fn battery_dir() -> Option<std::path::PathBuf> {
    battery_in(Path::new("/sys/class/power_supply"))
}

pub fn battery_in(root: &Path) -> Option<std::path::PathBuf> {
    let mut found: Vec<_> = fs::read_dir(root).ok()?.flatten().map(|e| e.path()).filter(|p| read(p.join("type")).as_deref() == Some("Battery")).collect();
    found.sort();
    found.into_iter().next()
}

/// Charge and mains power, for heartbeats.
pub fn battery_state(root: &Path) -> Option<pf_proto::Battery> {
    let b = battery_in(root)?;
    let percent: u8 = read(b.join("capacity")).and_then(|c| c.parse().ok())?;
    let status = read(b.join("status")).unwrap_or_default();
    let ac_online = fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|e| read(e.path().join("type")).as_deref() == Some("Mains"))
        .any(|e| read(e.path().join("online")).as_deref() == Some("1"));
    Some(pf_proto::Battery { percent: percent.min(100), on_ac: ac_online || status != "Discharging" })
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
    #[test]
    fn cpu_flags() {
        let x86 = "processor\t: 0\nflags\t\t: fpu sse4_2 avx avx2 fma f16c\n";
        assert_eq!(super::cpu_features(x86), vec!["avx2", "fma", "f16c"]);
        assert_eq!(super::cpu_features("Features\t: fp asimd evtstrm\n"), vec!["neon"]);
        assert!(super::cpu_features("flags : fpu sse2\n").is_empty(), "old CPUs: the build for any x86-64");
    }

    use super::*;

    #[test]
    fn bogus_uuids() {
        assert!(is_bogus_uuid("00000000-0000-0000-0000-000000000000"));
        assert!(is_bogus_uuid("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF"));
        assert!(is_bogus_uuid("03000200-0400-0500-0006-000700080009"));
        assert!(!is_bogus_uuid("4c4c4544-0042-3510-8048-b4c04f4e3132"));
    }

    #[test]
    fn forms() {
        assert_eq!(form(Some("10"), false, "ThinkPad T480"), "laptop");
        assert_eq!(form(Some("35"), false, "ThinkCentre M600"), "desktop");
        assert_eq!(form(Some("23"), false, "PowerEdge R730"), "server");
        assert_eq!(form(Some("1"), false, "Virtual Machine"), "vm");
        assert_eq!(form(None, true, ""), "sbc");
        assert_eq!(form(None, false, ""), "");
    }

    #[test]
    fn battery_and_gpus() {
        let d = std::env::temp_dir().join(format!("pf-ps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for (dir, files) in
            [("BAT0", vec![("type", "Battery"), ("capacity", "57"), ("status", "Discharging")]), ("AC", vec![("type", "Mains"), ("online", "0")])]
        {
            fs::create_dir_all(d.join("ps").join(dir)).unwrap();
            for (f, v) in files {
                fs::write(d.join("ps").join(dir).join(f), v).unwrap();
            }
        }
        assert_eq!(battery_state(&d.join("ps")), Some(pf_proto::Battery { percent: 57, on_ac: false }));
        fs::write(d.join("ps/AC/online"), "1").unwrap();
        assert!(battery_state(&d.join("ps")).unwrap().on_ac);
        for (dev, class, vendor) in [("pci-01-00.0", "0x030000", "0x10de"), ("pci-00-02.0", "0x030000", "0x8086"), ("pci-00-1f.0", "0x060100", "0x8086")] {
            fs::create_dir_all(d.join("pci").join(dev)).unwrap();
            fs::write(d.join("pci").join(dev).join("class"), class).unwrap();
            fs::write(d.join("pci").join(dev).join("vendor"), vendor).unwrap();
        }
        assert_eq!(gpus(&d.join("pci")), vec!["intel".to_string(), "nvidia".to_string()]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn gpu_readiness() {
        let d = std::env::temp_dir().join(format!("pf-gpu-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("dev/dri")).unwrap();
        fs::create_dir_all(d.join("sys/class/drm/renderD128/device")).unwrap();
        fs::write(d.join("sys/class/drm/renderD128/device/vendor"), "0x8086").unwrap();
        assert!(gpus_ready(&d).is_empty(), "no device file yet");
        fs::write(d.join("dev/dri/renderD128"), "").unwrap();
        assert_eq!(gpus_ready(&d), vec!["intel".to_string()]);
        fs::write(d.join("dev/nvidia0"), "").unwrap();
        assert_eq!(gpus_ready(&d), vec!["intel".to_string()], "driver without the container runtime");
        fs::create_dir_all(d.join("usr/bin")).unwrap();
        fs::write(d.join("usr/bin/nvidia-container-runtime"), "").unwrap();
        assert_eq!(gpus_ready(&d), vec!["intel".to_string(), "nvidia".to_string()]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn collects_something() {
        let p = collect();
        assert!(p.cpu_threads >= 1);
        assert!(!p.machine_id.is_empty());
    }
}
