//! USB over IP: the node lists its USB devices (from sysfs) and shares the
//! ones the panel asks for with `usbip bind`, served by usbipd on TCP 3240.
//! A laptop on the farm network or the VPN attaches them with `usbip attach`.

use crate::apply::System;
use anyhow::Result;
use pf_proto::{valid_busid, UsbDevice};
use std::fs;
use std::path::Path;

fn read(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// USB devices (not hubs, not root hubs) under `root` (normally /sys/bus/usb/devices).
pub fn list_in(root: &Path) -> Vec<UsbDevice> {
    let mut v = Vec::new();
    let Ok(rd) = fs::read_dir(root) else { return v };
    for e in rd.flatten() {
        let busid = e.file_name().to_string_lossy().to_string();
        // "usb1" are root hubs, "1-1:1.0" are interfaces.
        if busid.starts_with("usb") || busid.contains(':') || !valid_busid(&busid) {
            continue;
        }
        let p = e.path();
        if read(&p.join("bDeviceClass")).as_deref() == Some("09") {
            continue; // hub
        }
        let (Some(vid), Some(pid)) = (read(&p.join("idVendor")), read(&p.join("idProduct"))) else {
            continue;
        };
        let name = [read(&p.join("manufacturer")), read(&p.join("product"))].into_iter().flatten().collect::<Vec<_>>().join(" ");
        v.push(UsbDevice { busid, id: format!("{vid}:{pid}"), name: if name.is_empty() { "USB device".into() } else { name } });
    }
    v.sort_by(|a, b| a.busid.cmp(&b.busid));
    v
}

pub fn list() -> Vec<UsbDevice> {
    // PF_USB_SYSFS: a fake sysfs tree for tests.
    let root = std::env::var("PF_USB_SYSFS").unwrap_or_else(|_| "/sys/bus/usb/devices".into());
    list_in(Path::new(&root))
}

/// Bus ids currently bound to usbip-host (shared).
fn bound() -> Vec<String> {
    fs::read_dir("/sys/bus/usb/drivers/usbip-host")
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| valid_busid(n) && !n.starts_with("usb")).collect())
        .unwrap_or_default()
}

/// Shares exactly `want` (the ones that are plugged in).
pub async fn reconcile(sys: &System, want: &[String], present: &[UsbDevice]) -> Result<()> {
    let now = bound();
    for b in want.iter().filter(|b| valid_busid(b)) {
        if !now.contains(b) && present.iter().any(|d| &d.busid == b) {
            tracing::info!(busid = %b, "sharing USB device over the network");
            sys.run("usbip", &["bind", "-b", b]).await?;
        }
    }
    for b in now.iter().filter(|b| !want.contains(b)) {
        tracing::info!(busid = %b, "no longer sharing USB device");
        sys.run("usbip", &["unbind", "-b", b]).await?;
    }
    Ok(())
}

// ---------- Windows hosts: usbipd-win (winget install usbipd) ----------

/// "usbipd list" → devices with whether each is shared. Only the "Connected:" part counts.
pub fn parse_usbipd(text: &str) -> Vec<(UsbDevice, bool)> {
    let mut out = vec![];
    let mut on = false;
    for l in text.lines() {
        let t = l.trim_end();
        if t.starts_with("Connected:") {
            on = true;
            continue;
        }
        if t.starts_with("Persisted:") {
            break;
        }
        if !on || t.starts_with("BUSID") || t.trim().is_empty() {
            continue;
        }
        let mut cols = t.split_whitespace();
        let (Some(busid), Some(id)) = (cols.next(), cols.next()) else { continue };
        if !valid_busid(busid) || !id.contains(':') {
            continue;
        }
        // DEVICE runs up to the STATE column (two or more spaces before it).
        let rest = t[t.find(id).unwrap_or(0) + id.len()..].trim();
        let (name, state) = match rest.rfind("  ") {
            Some(i) => (rest[..i].trim(), rest[i..].trim()),
            None => (rest, ""),
        };
        let shared = state.starts_with("Shared") || state.starts_with("Attached");
        out.push((UsbDevice { busid: busid.into(), id: id.to_lowercase(), name: name.chars().take(80).collect() }, shared));
    }
    out
}

async fn usbipd_list() -> Option<Vec<(UsbDevice, bool)>> {
    // PF_USBIPD_LIST: a file with "usbipd list" output, for tests.
    if let Ok(f) = std::env::var("PF_USBIPD_LIST") {
        return fs::read_to_string(f).ok().map(|t| parse_usbipd(&t));
    }
    let o = tokio::process::Command::new("usbipd").arg("list").output().await.ok()?;
    o.status.success().then(|| parse_usbipd(&String::from_utf8_lossy(&o.stdout)))
}

/// A Windows host's USB devices (None: usbipd-win is not installed).
pub async fn list_windows() -> Option<Vec<UsbDevice>> {
    usbipd_list().await.map(|v| v.into_iter().map(|(d, _)| d).collect())
}

/// Shares exactly `want` on a Windows host with usbipd-win.
pub async fn reconcile_windows(sys: &System, want: &[String]) -> Result<()> {
    let Some(now) = usbipd_list().await else { return Ok(()) };
    for (d, shared) in &now {
        let wanted = want.contains(&d.busid);
        if wanted == *shared {
            continue;
        }
        let verb = if wanted { "bind" } else { "unbind" };
        tracing::info!(busid = %d.busid, verb, "usbipd");
        sys.run("usbipd", &[verb, "--busid", &d.busid]).await?;
    }
    Ok(())
}

// ---------- a farm VM takes the devices its own host shares ----------

/// "usbip port" → (port, busid) of what is attached from `host`.
pub fn parse_ports(text: &str, host: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut port = String::new();
    for l in text.lines() {
        let t = l.trim();
        if let Some(rest) = t.strip_prefix("Port ") {
            port = rest.split(':').next().unwrap_or("").trim().to_string();
        } else if let Some(i) = t.find("usbip://") {
            let url = &t[i + 8..];
            if let Some((h, b)) = url.split_once('/') {
                if h.split(':').next() == Some(host) {
                    out.push((port.clone(), b.trim().to_string()));
                }
            }
        }
    }
    out
}

/// Attaches exactly `want` (busids shared by `host`) to this computer.
pub async fn attach_from(sys: &System, host: &str, want: &[String]) -> Result<()> {
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-')) {
        return Ok(());
    }
    let _ = sys.run("modprobe", &["vhci-hcd"]).await;
    let text = sys.output("usbip", &["port"]).await.unwrap_or_default();
    let have = parse_ports(&text, host);
    for b in want.iter().filter(|b| valid_busid(b)) {
        if !have.iter().any(|(_, x)| x == b) {
            tracing::info!(busid = %b, host, "attaching the host's USB device");
            if let Err(e) = sys.run("usbip", &["attach", "-r", host, "-b", b]).await {
                tracing::warn!("usbip attach {b}: {e:#}");
            }
        }
    }
    for (port, b) in have.iter().filter(|(_, b)| !want.contains(b)) {
        tracing::info!(busid = %b, "detaching the host's USB device");
        let _ = sys.run("usbip", &["detach", "-p", port]).await;
    }
    Ok(())
}

#[cfg(test)]
mod windows_tests {
    use super::*;

    #[test]
    fn reads_usbipd_and_ports() {
        let t = "Connected:\nBUSID  VID:PID    DEVICE                                                        STATE\n1-4    046d:c52b  Logitech USB Input Device, USB Input Device                  Not shared\n2-1    349C:3301  Generic HD video                                              Shared\n3-2    abcd:1234  UDisk                                                         Attached\n\nPersisted:\nGUID                                  DEVICE\nx\n";
        let v = parse_usbipd(t);
        assert_eq!(v.len(), 3);
        assert_eq!((v[0].0.busid.as_str(), v[0].1), ("1-4", false));
        assert_eq!(v[0].0.name, "Logitech USB Input Device, USB Input Device");
        assert_eq!((v[1].0.id.as_str(), v[1].1), ("349c:3301", true));
        assert!(v[2].1);
        let p = "Imported USB devices\n====================\nPort 00: <Port in Use> at High Speed(480Mbps)\n       unknown vendor : unknown product (349c:3301)\n       1-1 -> usbip://192.168.1.10:3240/2-1\n           -> remote bus/dev 002/001\nPort 01: <Port in Use> at High Speed(480Mbps)\n       1-2 -> usbip://10.0.0.9:3240/1-1\n";
        assert_eq!(parse_ports(p, "192.168.1.10"), vec![("00".to_string(), "2-1".to_string())]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_devices_skips_hubs() {
        let d = std::env::temp_dir().join(format!("pf-usb-{}", std::process::id()));
        let mk = |name: &str, files: &[(&str, &str)]| {
            let p = d.join(name);
            fs::create_dir_all(&p).unwrap();
            for (f, v) in files {
                fs::write(p.join(f), format!("{v}\n")).unwrap();
            }
        };
        mk("usb1", &[("idVendor", "1d6b"), ("idProduct", "0002"), ("bDeviceClass", "09")]);
        mk("1-1", &[("idVendor", "05e3"), ("idProduct", "0610"), ("bDeviceClass", "09")]);
        mk("1-1.2", &[("idVendor", "0781"), ("idProduct", "5583"), ("bDeviceClass", "00"), ("manufacturer", "SanDisk"), ("product", "Ultra Fit")]);
        if cfg!(unix) {
            mk("1-1.2:1.0", &[("bInterfaceClass", "08")]); // ':' is not allowed in Windows file names
        }
        let v = list_in(&d);
        assert_eq!(v, vec![UsbDevice { busid: "1-1.2".into(), id: "0781:5583".into(), name: "SanDisk Ultra Fit".into() }]);
        let _ = fs::remove_dir_all(d);
    }
}
