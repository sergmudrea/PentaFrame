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
        let (Some(vid), Some(pid)) = (read(&p.join("idVendor")), read(&p.join("idProduct"))) else { continue };
        let name = [read(&p.join("manufacturer")), read(&p.join("product"))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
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
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| valid_busid(n) && !n.starts_with("usb"))
                .collect()
        })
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
