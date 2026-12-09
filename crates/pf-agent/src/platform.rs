//! What differs between operating systems: default paths, the passport of a
//! non-Linux computer, load metrics and power commands.
//!
//! Everything here compiles on every OS (the OS is chosen at run time), so the
//! Windows/macOS/FreeBSD code paths are unit-tested on Linux too.

use pf_proto::{Disk, Nic, Passport};
use std::path::PathBuf;

/// "linux", "windows", "macos", "freebsd", ...
pub fn os() -> &'static str {
    std::env::consts::OS
}

pub fn default_state_dir() -> PathBuf {
    match os() {
        "windows" => PathBuf::from(r"C:\ProgramData\Pentaframe\agent"),
        "macos" => PathBuf::from("/Library/Application Support/Pentaframe/agent"),
        "freebsd" => PathBuf::from("/var/db/pentaframe/agent"),
        _ => PathBuf::from("/var/lib/pf-agent"),
    }
}

pub fn default_ca() -> PathBuf {
    match os() {
        "windows" => PathBuf::from(r"C:\ProgramData\Pentaframe\ca.crt"),
        "macos" => PathBuf::from("/Library/Application Support/Pentaframe/ca.crt"),
        "freebsd" => PathBuf::from("/usr/local/etc/pentaframe/ca.crt"),
        _ => PathBuf::from("/etc/pf/ca.crt"),
    }
}

/// Runs a command and returns its trimmed stdout if it succeeded.
pub fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new(cmd).args(args).output().ok()?;
    if !o.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn powershell(script: &str) -> Option<String> {
    output("powershell.exe", &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
}

/// Machine UUID, vendor and model of a non-Linux computer.
fn identity() -> (Option<String>, Option<String>, Option<String>) {
    match os() {
        "windows" => {
            let s = powershell(
                "$p=Get-CimInstance Win32_ComputerSystemProduct; $c=Get-CimInstance Win32_ComputerSystem; \
                 \"$($p.UUID)|$($c.Manufacturer)|$($c.Model)\"",
            )
            .unwrap_or_default();
            let mut f = s.split('|').map(|x| Some(x.trim().to_string()).filter(|x| !x.is_empty()));
            (f.next().flatten(), f.next().flatten(), f.next().flatten())
        }
        "macos" => {
            let uuid = output("ioreg", &["-rd1", "-c", "IOPlatformExpertDevice"]).and_then(|s| parse_ioreg_uuid(&s));
            (uuid, Some("Apple".into()), output("sysctl", &["-n", "hw.model"]))
        }
        "freebsd" => {
            (output("kenv", &["-q", "smbios.system.uuid"]), output("kenv", &["-q", "smbios.system.maker"]), output("kenv", &["-q", "smbios.system.product"]))
        }
        _ => (None, None, None),
    }
}

fn parse_ioreg_uuid(s: &str) -> Option<String> {
    let line = s.lines().find(|l| l.contains("\"IOPlatformUUID\""))?;
    let v = line.split('=').nth(1)?.trim().trim_matches('"');
    (!v.is_empty()).then(|| v.to_string())
}

/// Network cards with a real MAC; skips loopback and obvious virtual ones.
fn nics() -> Vec<Nic> {
    let nets = sysinfo::Networks::new_with_refreshed_list();
    let mut v: Vec<Nic> = nets
        .list()
        .iter()
        .filter_map(|(name, data)| {
            let mac = data.mac_address().to_string().to_lowercase();
            let lname = name.to_lowercase();
            let virtual_name = ["lo", "loopback", "vethernet", "bridge", "utun", "awdl", "llw", "vm-", "tap", "docker", "veth", "cni", "flannel"]
                .iter()
                .any(|p| lname.starts_with(p));
            (mac != "00:00:00:00:00:00" && !virtual_name).then(|| Nic { name: name.clone(), mac })
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

fn disks() -> Vec<Disk> {
    let d = sysinfo::Disks::new_with_refreshed_list();
    let mut seen = std::collections::BTreeSet::new();
    let mut v = Vec::new();
    for disk in d.list() {
        let name = disk.name().to_string_lossy().to_string();
        let size_gb = disk.total_space() / 1_000_000_000;
        // Several mounts of one device (APFS volumes) show the same name.
        if size_gb == 0 || !seen.insert(name.clone()) {
            continue;
        }
        v.push(Disk { name, size_gb, rotational: matches!(disk.kind(), sysinfo::DiskKind::HDD) });
    }
    v
}

/// Passport of a computer that is not a Linux node (Windows, macOS, FreeBSD).
pub fn host_passport(vm_backend: Option<String>) -> Passport {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let (uuid, vendor, model) = identity();
    let nics = nics();
    let machine_id = uuid
        .map(|u| u.to_lowercase())
        .filter(|u| u.chars().any(|c| c.is_ascii_hexdigit() && c != '0' && c != 'f'))
        .or_else(|| nics.first().map(|n| format!("mac-{}", n.mac.replace(':', ""))))
        .unwrap_or_else(|| "unknown".into());
    let cpus = sys.cpus();
    Passport {
        machine_id,
        vendor: vendor.unwrap_or_else(|| "unknown".into()),
        model: model.unwrap_or_else(|| "unknown".into()),
        cpu_model: cpus.first().map(|c| c.brand().trim().to_string()).filter(|b| !b.is_empty()).unwrap_or_else(|| "unknown".into()),
        cpu_threads: (cpus.len() as u32).max(1),
        ram_mb: sys.total_memory() / 1024 / 1024,
        disks: disks(),
        nics,
        agent_version: env!("PF_VERSION").into(),
        public_key: None,
        installed: true,
        os: os().into(),
        os_version: sysinfo::System::long_os_version().unwrap_or_default(),
        vm_backend,
        usb: vec![],
        links: vec![],
        form: String::new(),
        arch: std::env::consts::ARCH.into(),
        gpus: vec![],
        battery: false,
        gpus_ready: vec![],
        rustdesk_id: String::new(),
        cpu_features: vec![],
        vram_mb: 0,
    }
}

/// Load, free memory and uptime for heartbeats.
pub struct Metrics {
    sys: sysinfo::System,
}

impl Metrics {
    pub fn new() -> Self {
        Self { sys: sysinfo::System::new() }
    }

    /// (load1, available memory MB, uptime seconds).
    pub fn sample(&mut self) -> (f64, u64, u64) {
        self.sys.refresh_memory();
        let load = if os() == "windows" {
            // No load average on Windows: CPU busy share times threads is close enough.
            self.sys.refresh_cpu_usage();
            let threads = self.sys.cpus().len().max(1) as f64;
            (self.sys.global_cpu_usage() as f64 / 100.0 * threads * 100.0).round() / 100.0
        } else {
            sysinfo::System::load_average().one
        };
        (load, self.sys.available_memory() / 1024 / 1024, sysinfo::System::uptime())
    }
}

/// Command that powers the computer off (or reboots it).
pub fn power_command(reboot: bool) -> (&'static str, Vec<&'static str>) {
    match (os(), reboot) {
        ("linux", false) => ("systemctl", vec!["poweroff"]),
        ("linux", true) => ("systemctl", vec!["reboot"]),
        ("windows", false) => ("shutdown.exe", vec!["/s", "/t", "0"]),
        ("windows", true) => ("shutdown.exe", vec!["/r", "/t", "0"]),
        (_, false) => ("shutdown", vec!["-p", "now"]),
        (_, true) => ("shutdown", vec!["-r", "now"]),
    }
}

/// The RustDesk ID of this computer (RustDesk client installed), checked every 5 minutes.
pub fn rustdesk_id() -> Option<String> {
    use std::sync::Mutex;
    static CACHE: Mutex<Option<(std::time::Instant, Option<String>)>> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap();
    if let Some((at, id)) = c.as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(300) {
            return id.clone();
        }
    }
    let candidates: &[&str] = if cfg!(windows) {
        &[r"C:\Program Files\RustDesk\rustdesk.exe"]
    } else if cfg!(target_os = "macos") {
        &["/Applications/RustDesk.app/Contents/MacOS/RustDesk"]
    } else {
        &["/usr/bin/rustdesk", "/usr/local/bin/rustdesk"]
    };
    let id = candidates
        .iter()
        .filter(|p| std::path::Path::new(p).exists())
        .find_map(|p| std::process::Command::new(p).arg("--get-id").output().ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| valid_rustdesk_id(s));
    *c = Some((std::time::Instant::now(), id.clone()));
    id
}

/// Digits (the usual 9-10) or a custom ID: letters, digits, - _; up to 32.
pub fn valid_rustdesk_id(s: &str) -> bool {
    (6..=32).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_passport_on_this_machine() {
        let p = host_passport(Some("fake".into()));
        assert!(p.cpu_threads >= 1);
        assert!(p.ram_mb > 0);
        assert!(!p.machine_id.is_empty());
        assert_eq!(p.vm_backend.as_deref(), Some("fake"));
    }

    #[test]
    fn metrics_sample() {
        let mut m = Metrics::new();
        let (load, mem, _) = m.sample();
        assert!(load >= 0.0);
        assert!(mem > 0);
    }

    #[test]
    fn ioreg_uuid() {
        let s = r#"    "IOPlatformSerialNumber" = "C02X"
    "IOPlatformUUID" = "564D1B2A-3C4D-5E6F-7A8B-9C0D1E2F3A4B""#;
        assert_eq!(parse_ioreg_uuid(s).as_deref(), Some("564D1B2A-3C4D-5E6F-7A8B-9C0D1E2F3A4B"));
    }
}
