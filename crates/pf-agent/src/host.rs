//! Host mode: a Windows, macOS or FreeBSD computer cannot run k3s itself, so
//! it runs one small Debian VM that joins the farm as an ordinary node.
//!
//! | OS      | Hypervisor        | How the VM gets Debian                           |
//! |---------|-------------------|--------------------------------------------------|
//! | Windows | Hyper-V (Gen 2)   | boots over the network like a Tiny PC (PXE)      |
//! | FreeBSD | bhyve (vm-bhyve)  | boots over the network (UEFI PXE)                |
//! | macOS   | Lima (Apple VZ)   | stock Debian image + the farm's install-node.sh  |
//!
//! The VM gets a fixed MAC from the farm; by that MAC the farm links the new
//! node to its host and gives it the role chosen in the panel.

use crate::apply::System;
use anyhow::{bail, Context, Result};
use pf_proto::{VmReport, VmSpec, VmState};
use std::path::{Path, PathBuf};

pub enum Backend {
    HyperV,
    /// Lima runs as an ordinary user, never as root: the agent calls it as `user`.
    Lima {
        user: String,
        limactl: String,
    },
    Bhyve,
    /// Tests: keeps the VM state in a file.
    Fake {
        dir: PathBuf,
    },
}

const LIMACTL_PATHS: [&str; 2] = ["/opt/homebrew/bin/limactl", "/usr/local/bin/limactl"];

impl Backend {
    /// Picks the hypervisor for this OS, or the one forced with --vm-backend.
    pub fn detect(forced: Option<&str>, state_dir: &Path) -> Result<Backend, String> {
        let name = forced.map(str::to_string).unwrap_or_else(|| {
            match crate::platform::os() {
                "windows" => "hyperv",
                "macos" => "lima",
                "freebsd" => "bhyve",
                _ => "none",
            }
            .into()
        });
        match name.as_str() {
            "fake" => Ok(Backend::Fake { dir: state_dir.join("fake-vm") }),
            "hyperv" => {
                let ok = crate::platform::powershell("if (Get-Command New-VM -ErrorAction SilentlyContinue) { 'yes' }");
                if ok.as_deref() == Some("yes") {
                    Ok(Backend::HyperV)
                } else {
                    Err("Hyper-V is not enabled (needs Windows Pro/Enterprise: enable the Hyper-V feature and reboot)".into())
                }
            }
            "lima" => {
                let user = std::env::var("PF_VM_USER").unwrap_or_default();
                if user.is_empty() {
                    return Err("PF_VM_USER is not set (the user Lima runs as)".into());
                }
                let limactl =
                    LIMACTL_PATHS.iter().find(|p| Path::new(p).exists()).map(|p| p.to_string()).ok_or("Lima not found: brew install lima socket_vmnet")?;
                Ok(Backend::Lima { user, limactl })
            }
            "bhyve" => {
                if Path::new("/usr/local/sbin/vm").exists() {
                    Ok(Backend::Bhyve)
                } else {
                    Err("vm-bhyve not found: pkg install vm-bhyve bhyve-firmware".into())
                }
            }
            other => Err(format!("no hypervisor for this OS ({other})")),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Backend::HyperV => "hyperv",
            Backend::Lima { .. } => "lima",
            Backend::Bhyve => "bhyve",
            Backend::Fake { .. } => "fake",
        }
    }

    pub async fn status(&self, sys: &System, name: &str) -> VmReport {
        let state = match self {
            Backend::HyperV => {
                let out = sys.output("powershell.exe", &ps_args(&hyperv_status(name))).await;
                parse_hyperv_state(out.as_deref())
            }
            Backend::Lima { user, limactl } => {
                let out = sys.output("sudo", &["-u", user, "-H", limactl, "list", "--format", "{{.Status}}", name]).await;
                parse_lima_state(out.as_deref())
            }
            Backend::Bhyve => {
                let out = sys.output("/usr/local/sbin/vm", &["list"]).await;
                parse_bhyve_state(out.as_deref(), name)
            }
            Backend::Fake { dir } => match std::fs::read_to_string(dir.join(format!("{name}.state"))) {
                Ok(s) if s.trim() == "running" => VmState::Running,
                Ok(_) => VmState::Stopped,
                Err(_) => VmState::Absent,
            },
        };
        VmReport { state, detail: self.name().into() }
    }

    pub async fn ensure(&self, sys: &System, spec: &VmSpec) -> Result<()> {
        validate(spec)?;
        match self {
            Backend::HyperV => sys.run("powershell.exe", &ps_args(&hyperv_ensure(spec))).await,
            Backend::Lima { user, limactl } => {
                let st = self.status(sys, &spec.name).await.state;
                if st == VmState::Absent {
                    let url = spec.join_url.as_deref().context("the farm sent no installer URL (set [pxe] image_url)")?;
                    let file = format!("/tmp/{}.yaml", spec.name);
                    sys.write(&file, &lima_yaml(spec, url), 0o644)?;
                    sys.run("sudo", &["-u", user, "-H", limactl, "create", "--tty=false", "--name", &spec.name, &file]).await?;
                }
                if st != VmState::Running {
                    sys.run("sudo", &["-u", user, "-H", limactl, "start", "--tty=false", &spec.name]).await?;
                }
                Ok(())
            }
            Backend::Bhyve => {
                let st = self.status(sys, &spec.name).await.state;
                if st == VmState::Absent {
                    let dir = bhyve_dir(sys).await?;
                    sys.write(&format!("{dir}/.templates/{}.conf", spec.name), &bhyve_conf(spec), 0o644)?;
                    let size = format!("{}G", spec.disk_gb);
                    sys.run("/usr/local/sbin/vm", &["create", "-t", &spec.name, "-s", &size, &spec.name]).await?;
                    // Start with the host.
                    sys.run("sysrc", &[&format!("vm_list+={}", spec.name)]).await?;
                }
                if st != VmState::Running {
                    sys.run("/usr/local/sbin/vm", &["start", &spec.name]).await?;
                }
                Ok(())
            }
            Backend::Fake { dir } => {
                std::fs::create_dir_all(dir)?;
                std::fs::write(dir.join(format!("{}.state", spec.name)), "running")?;
                std::fs::write(dir.join(format!("{}.spec.json", spec.name)), serde_json::to_string_pretty(spec)?)?;
                tracing::info!(vm = %spec.name, mac = %spec.mac, "[fake] VM running");
                Ok(())
            }
        }
    }

    pub async fn stop(&self, sys: &System, name: &str) -> Result<()> {
        check_name(name)?;
        match self {
            Backend::HyperV => {
                sys.run(
                    "powershell.exe",
                    &ps_args(&format!(
                        "$ErrorActionPreference='Stop'; $v=Get-VM -Name '{name}' -ErrorAction SilentlyContinue; \
                     if ($v -and $v.State -ne 'Off') {{ Stop-VM -Name '{name}' -Force }}"
                    )),
                )
                .await
            }
            Backend::Lima { user, limactl } => sys.run("sudo", &["-u", user, "-H", limactl, "stop", name]).await,
            Backend::Bhyve => sys.run("/usr/local/sbin/vm", &["stop", name]).await,
            Backend::Fake { dir } => {
                let f = dir.join(format!("{name}.state"));
                if f.exists() {
                    std::fs::write(f, "stopped")?;
                }
                Ok(())
            }
        }
    }

    pub async fn remove(&self, sys: &System, name: &str) -> Result<()> {
        check_name(name)?;
        match self {
            Backend::HyperV => {
                sys.run(
                    "powershell.exe",
                    &ps_args(&format!(
                        "$v=Get-VM -Name '{name}' -ErrorAction SilentlyContinue; if ($v) {{ \
                       Stop-VM -Name '{name}' -TurnOff -Force -ErrorAction SilentlyContinue; \
                       $d=(Get-VMHardDiskDrive -VMName '{name}').Path; Remove-VM -Name '{name}' -Force; \
                       foreach ($p in $d) {{ Remove-Item -Force $p -ErrorAction SilentlyContinue }} }}"
                    )),
                )
                .await
            }
            Backend::Lima { user, limactl } => sys.run("sudo", &["-u", user, "-H", limactl, "delete", "--force", name]).await,
            Backend::Bhyve => {
                let _ = sys.run("/usr/local/sbin/vm", &["poweroff", "-f", name]).await;
                let _ = sys.run("sysrc", &[&format!("vm_list-={name}")]).await;
                sys.run("/usr/local/sbin/vm", &["destroy", "-f", name]).await
            }
            Backend::Fake { dir } => {
                let _ = std::fs::remove_file(dir.join(format!("{name}.state")));
                Ok(())
            }
        }
    }
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("bad VM name {name:?}");
    }
    Ok(())
}

/// The spec comes from the farm, but it ends up in scripts: allow only plain values.
fn validate(spec: &VmSpec) -> Result<()> {
    check_name(&spec.name)?;
    let mac_ok =
        spec.mac.len() == 17 && spec.mac.split(':').count() == 6 && spec.mac.split(':').all(|b| b.len() == 2 && b.chars().all(|c| c.is_ascii_hexdigit()));
    if !mac_ok {
        bail!("bad VM MAC {:?}", spec.mac);
    }
    if spec.cpus == 0 || spec.cpus > 256 || spec.mem_mb < 1024 || spec.disk_gb < 32 || spec.disk_gb > 4096 {
        bail!("bad VM size");
    }
    if let Some(u) = &spec.join_url {
        let ok = u.starts_with("http") && u.chars().all(|c| c.is_ascii_alphanumeric() || ":/.-_~%".contains(c));
        if !ok {
            bail!("bad installer URL");
        }
    }
    Ok(())
}

fn ps_args(script: &str) -> Vec<&str> {
    vec!["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]
}

fn hyperv_status(name: &str) -> String {
    format!("$v=Get-VM -Name '{name}' -ErrorAction SilentlyContinue; if ($v) {{ [string]$v.State }} else {{ 'Absent' }}")
}

fn parse_hyperv_state(out: Option<&str>) -> VmState {
    match out.map(str::trim) {
        Some("Absent") => VmState::Absent,
        Some("Running") => VmState::Running,
        Some(s) if s.starts_with("Off") || s == "Saved" || s == "Paused" => VmState::Stopped,
        Some(_) => VmState::Running, // Starting, Stopping...
        None => VmState::Error,
    }
}

/// Hyper-V Gen 2 VM on an external switch, network boot first: it installs
/// itself from the farm exactly like a Tiny PC, then boots from its own disk.
fn hyperv_ensure(spec: &VmSpec) -> String {
    let VmSpec { name, cpus, mem_mb, disk_gb, mac, .. } = spec;
    let mac = mac.replace(':', "").to_uppercase();
    format!(
        r#"$ErrorActionPreference='Stop'
$sw = Get-VMSwitch -SwitchType External -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $sw) {{
  $idx = (Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object RouteMetric | Select-Object -First 1).InterfaceIndex
  $nic = Get-NetAdapter -InterfaceIndex $idx
  $sw = New-VMSwitch -Name 'PF-Farm' -NetAdapterName $nic.Name -AllowManagementOS $true
}}
if (-not (Get-VM -Name '{name}' -ErrorAction SilentlyContinue)) {{
  $dir = Join-Path $env:ProgramData 'Pentaframe\vm'
  New-Item -ItemType Directory -Force -Path $dir | Out-Null
  New-VM -Name '{name}' -Generation 2 -MemoryStartupBytes {mem_mb}MB -NewVHDPath (Join-Path $dir '{name}.vhdx') -NewVHDSizeBytes {disk_gb}GB -SwitchName $sw.Name | Out-Null
  Set-VMProcessor -VMName '{name}' -Count {cpus}
  Set-VMMemory -VMName '{name}' -DynamicMemoryEnabled $false
  Set-VMNetworkAdapter -VMName '{name}' -StaticMacAddress '{mac}'
  Set-VMFirmware -VMName '{name}' -EnableSecureBoot Off -FirstBootDevice (Get-VMNetworkAdapter -VMName '{name}')
  try {{ Set-VMKeyProtector -VMName '{name}' -NewLocalKeyProtector; Enable-VMTPM -VMName '{name}' }} catch {{ Write-Warning "no virtual TPM: $_" }}
  Set-VM -Name '{name}' -AutomaticStartAction Start -AutomaticStopAction ShutDown -CheckpointType Disabled
}}
if ((Get-VM -Name '{name}').State -ne 'Running') {{ Start-VM -Name '{name}' }}"#
    )
}

fn parse_lima_state(out: Option<&str>) -> VmState {
    match out.map(str::trim) {
        Some("Running") => VmState::Running,
        Some("Stopped") => VmState::Stopped,
        Some("") | None => VmState::Absent,
        Some(_) => VmState::Error, // Broken
    }
}

/// Lima VM on the Mac's LAN (bridged through socket_vmnet), no shared folders:
/// a stock Debian image that runs the farm's installer once.
fn lima_yaml(spec: &VmSpec, join_url: &str) -> String {
    let VmSpec { cpus, mem_mb, disk_gb, mac, .. } = spec;
    format!(
        r#"# Managed by pf-agent: the PENTAFRAME farm VM on this Mac.
base: template://debian
cpus: {cpus}
memory: "{mem_mb}MiB"
disk: "{disk_gb}GiB"
mounts: []
containerd:
  system: false
  user: false
networks:
  - lima: bridged
    macAddress: "{mac}"
provision:
  - mode: system
    script: |
      #!/bin/sh
      set -eu
      [ -f /etc/pf/installed ] && exit 0
      # k3s must use the bridged farm network, not Lima's private one.
      export PF_IFACE="{mac}"
      curl -sfL "{join_url}" | sh
"#
    )
}

fn parse_bhyve_state(out: Option<&str>, name: &str) -> VmState {
    let Some(out) = out else {
        return VmState::Error;
    };
    // NAME  DATASTORE  LOADER  CPU  MEMORY  VNC  AUTO  STATE
    for l in out.lines().skip(1) {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.first() == Some(&name) {
            return if l.contains("Running") { VmState::Running } else { VmState::Stopped };
        }
    }
    VmState::Absent
}

/// vm-bhyve template: UEFI firmware boots over the network (empty disk first time).
fn bhyve_conf(spec: &VmSpec) -> String {
    format!(
        "# Managed by pf-agent\nloader=\"uefi\"\ncpu={}\nmemory={}M\nnetwork0_type=\"virtio-net\"\nnetwork0_switch=\"public\"\nnetwork0_mac=\"{}\"\ndisk0_type=\"virtio-blk\"\ndisk0_name=\"disk0.img\"\n",
        spec.cpus, spec.mem_mb, spec.mac
    )
}

async fn bhyve_dir(sys: &System) -> Result<String> {
    // NAME  TYPE  PATH  ZFS_DATASET
    let out = sys.output("/usr/local/sbin/vm", &["datastore", "list"]).await.unwrap_or_default();
    out.lines()
        .skip(1)
        .find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.first() == Some(&"default")).then(|| f.get(2).map(|s| s.to_string())).flatten()
        })
        .or_else(|| sys.is_dry_run().then(|| "/vm".to_string()))
        .context("vm-bhyve has no default datastore: run `vm init` (see install-host.sh)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> VmSpec {
        VmSpec {
            name: "pf-node".into(),
            cpus: 4,
            mem_mb: 8192,
            disk_gb: 64,
            mac: "02:50:46:ab:cd:ef".into(),
            join_url: Some("http://10.77.0.1:8080/install-node.sh".into()),
        }
    }

    #[test]
    fn hyperv_script() {
        let s = hyperv_ensure(&spec());
        assert!(s.contains("-Generation 2"));
        assert!(s.contains("-StaticMacAddress '025046ABCDEF'"));
        assert!(s.contains("-EnableSecureBoot Off"));
        assert!(s.contains("8192MB") && s.contains("64GB") && s.contains("-Count 4"));
    }

    #[test]
    fn lima_template() {
        let y = lima_yaml(&spec(), "http://10.77.0.1:8080/install-node.sh");
        assert!(y.contains("mounts: []"), "no host folders inside the farm VM");
        assert!(y.contains("macAddress: \"02:50:46:ab:cd:ef\""));
        assert!(y.contains("curl -sfL \"http://10.77.0.1:8080/install-node.sh\" | sh"));
    }

    #[test]
    fn bhyve_template() {
        let c = bhyve_conf(&spec());
        assert!(c.contains("loader=\"uefi\"") && c.contains("network0_mac=\"02:50:46:ab:cd:ef\""));
    }

    #[test]
    fn states() {
        assert_eq!(parse_hyperv_state(Some("Running")), VmState::Running);
        assert_eq!(parse_hyperv_state(Some("Off")), VmState::Stopped);
        assert_eq!(parse_hyperv_state(Some("Absent")), VmState::Absent);
        assert_eq!(parse_hyperv_state(None), VmState::Error);
        assert_eq!(parse_lima_state(Some("Running")), VmState::Running);
        assert_eq!(parse_lima_state(None), VmState::Absent);
        let list = "NAME     DATASTORE  LOADER  CPU  MEMORY  VNC  AUTO  STATE\npf-node  default    uefi    4    8192M   -    Yes   Running (1234)\n";
        assert_eq!(parse_bhyve_state(Some(list), "pf-node"), VmState::Running);
        assert_eq!(parse_bhyve_state(Some(list), "other"), VmState::Absent);
    }

    #[test]
    fn rejects_injection() {
        let mut s = spec();
        s.name = "x'; rm -rf /".into();
        assert!(validate(&s).is_err());
        let mut s = spec();
        s.mac = "02:50:46:ab:cd:ef'".into();
        assert!(validate(&s).is_err());
        let mut s = spec();
        s.join_url = Some("http://a/b\"; reboot".into());
        assert!(validate(&s).is_err());
        assert!(validate(&spec()).is_ok());
    }

    #[tokio::test]
    async fn fake_backend_cycle() {
        let dir = std::env::temp_dir().join(format!("pf-fake-{}", std::process::id()));
        let b = Backend::Fake { dir: dir.clone() };
        let sys = System::new(true, &dir.join("root"));
        assert_eq!(b.status(&sys, "pf-node").await.state, VmState::Absent);
        b.ensure(&sys, &spec()).await.unwrap();
        assert_eq!(b.status(&sys, "pf-node").await.state, VmState::Running);
        b.stop(&sys, "pf-node").await.unwrap();
        assert_eq!(b.status(&sys, "pf-node").await.state, VmState::Stopped);
        b.remove(&sys, "pf-node").await.unwrap();
        assert_eq!(b.status(&sys, "pf-node").await.state, VmState::Absent);
        let _ = std::fs::remove_dir_all(dir);
    }
}
