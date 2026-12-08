//! Channels a device without its own working network card can reach the farm through, and
//! this computer as its gateway.
//!
//! Found from sysfs: a board or phone as a USB network card (cdc_ether, rndis, ncm, ipheth),
//! Thunderbolt networking, Bluetooth (PAN links and adapters), serial adapters (UART, RS-232,
//! RS-485), CAN interfaces, JTAG/SWD probes (by their USB ids) and accelerator/FPGA cards (PCIe).
//! PF_SYSFS points at a fake /sys for tests.

use crate::apply::System;
use pf_proto::{valid_link_id, Gateway, Link};
use std::fs;
use std::path::{Path, PathBuf};

fn read(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn driver_of(dev: &Path) -> String {
    fs::read_link(dev.join("driver")).ok().and_then(|l| l.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_default()
}

/// JTAG/SWD probes by USB vendor:product ("*" = any product of that vendor).
const PROBES: &[(&str, &str)] = &[
    ("0483:3748", "ST-Link V2"),
    ("0483:374b", "ST-Link V2-1"),
    ("0483:374e", "ST-Link V3"),
    ("0483:374f", "ST-Link V3"),
    ("0483:3753", "ST-Link V3"),
    ("1366:*", "SEGGER J-Link"),
    ("0d28:0204", "CMSIS-DAP / DAPLink"),
    ("2e8a:000c", "Raspberry Pi Debug Probe (CMSIS-DAP)"),
    ("1d50:6018", "Black Magic Probe"),
    ("15ba:*", "Olimex ARM-USB-OCD"),
    ("0403:6010", "FTDI FT2232 (JTAG adapter or serial)"),
    ("0403:6014", "FTDI FT232H (JTAG adapter or serial)"),
    ("c251:2723", "Keil ULINK"),
];

fn probe_name(id: &str) -> Option<&'static str> {
    let vendor = id.split(':').next().unwrap_or("");
    PROBES.iter().find(|(p, _)| *p == id || (p.ends_with(":*") && p.starts_with(vendor) && p.len() == vendor.len() + 2)).map(|(_, n)| *n)
}

pub fn list_in(sys: &Path) -> Vec<Link> {
    let mut v = Vec::new();
    // Network interfaces that are really a device on a cable or radio.
    if let Ok(rd) = fs::read_dir(sys.join("class/net")) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !valid_link_id(&id) {
                continue;
            }
            let p = e.path();
            let driver = driver_of(&p.join("device"));
            let kind = match driver.as_str() {
                "cdc_ether" | "rndis_host" | "cdc_ncm" | "cdc_eem" | "ipheth" | "cdc_subset" => Some(("usb-net", "a device as a USB network card")),
                "thunderbolt-net" | "thunderbolt_net" => Some(("thunderbolt", "Thunderbolt / USB4 network")),
                _ if id.starts_with("bnep") => Some(("bluetooth-pan", "Bluetooth network (PAN)")),
                _ if read(&p.join("type")).as_deref() == Some("280") || id.starts_with("can") || id.starts_with("vcan") => Some(("can", "CAN bus")),
                _ => None,
            };
            if let Some((kind, name)) = kind {
                v.push(Link { kind: kind.into(), id, name: name.into(), driver });
            }
        }
    }
    // Serial adapters: UART, RS-232, RS-485 (USB ones and a board's own UART).
    if let Ok(rd) = fs::read_dir(sys.join("class/tty")) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !(id.starts_with("ttyUSB") || id.starts_with("ttyACM") || id.starts_with("ttyAMA") || id.starts_with("ttyCH343")) || !valid_link_id(&id) {
                continue;
            }
            let driver = driver_of(&e.path().join("device"));
            v.push(Link { kind: "serial".into(), id, name: "serial port (UART / RS-232 / RS-485)".into(), driver });
        }
    }
    // Bluetooth adapters: they can serve a PAN network to devices.
    if let Ok(rd) = fs::read_dir(sys.join("class/bluetooth")) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if id.starts_with("hci") && !id.contains(':') && valid_link_id(&id) {
                v.push(Link { kind: "bluetooth".into(), id, name: "Bluetooth adapter".into(), driver: String::new() });
            }
        }
    }
    // JTAG/SWD probes among the USB devices.
    if let Ok(rd) = fs::read_dir(sys.join("bus/usb/devices")) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if id.contains(':') || id.starts_with("usb") {
                continue;
            }
            let p = e.path();
            let (Some(vid), Some(pid)) = (read(&p.join("idVendor")), read(&p.join("idProduct"))) else { continue };
            if let Some(n) = probe_name(&format!("{vid}:{pid}")) {
                v.push(Link { kind: "jtag".into(), id, name: format!("{n} (JTAG/SWD)"), driver: String::new() });
            }
        }
    }
    // Accelerator and FPGA cards inside the computer (PCIe, M.2).
    if let Ok(rd) = fs::read_dir(sys.join("bus/pci/devices")) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            let p = e.path();
            let class = read(&p.join("class")).unwrap_or_default();
            let vendor = read(&p.join("vendor")).unwrap_or_default();
            let name = if class.starts_with("0x1200") {
                Some("accelerator card (PCIe / M.2)")
            } else if class.starts_with("0x0b40") {
                Some("co-processor card (PCIe)")
            } else if vendor == "0x10ee" || vendor == "0x1172" {
                Some("FPGA card (PCIe)")
            } else {
                None
            };
            if let (Some(n), true) = (name, valid_link_id(&id)) {
                v.push(Link { kind: "pcie".into(), id, name: n.into(), driver: driver_of(&p) });
            }
        }
    }
    v.sort_by(|a, b| (a.kind.as_str(), a.id.as_str()).cmp(&(b.kind.as_str(), b.id.as_str())));
    v
}

pub fn list() -> Vec<Link> {
    let root = std::env::var("PF_SYSFS").unwrap_or_else(|_| "/sys".into());
    list_in(&PathBuf::from(root))
}

/// "10.79.3.0/29" → ("10.79.3.1", "10.79.3.2", "29").
fn addrs(subnet: &str) -> Option<(String, String, String)> {
    let (net, prefix) = subnet.split_once('/')?;
    let a: std::net::Ipv4Addr = net.parse().ok()?;
    let p: u8 = prefix.parse().ok()?;
    let o = a.octets();
    if !(o[0] == 10 && o[1] == 79) || !(24..=30).contains(&p) {
        return None;
    }
    let host = |n: u8| format!("{}.{}.{}.{}", o[0], o[1], o[2], o[3] + n);
    Some((host(1), host(2), p.to_string()))
}

const DIR: &str = "/etc/pf/gw";

/// The forwarding rules for every gateway: devices reach the farm's own networks, and the
/// internet only where it was allowed.
fn nft_rules(gws: &[(&Gateway, String)]) -> String {
    let mut s =
        String::from("table ip pf_gw\ndelete table ip pf_gw\ntable ip pf_gw {\n  chain fwd {\n    type filter hook forward priority 0; policy accept;\n");
    for (g, _) in gws {
        if g.internet {
            continue;
        }
        if g.farm {
            s.push_str(&format!("    ip saddr {} ip daddr != {{ 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 100.64.0.0/10 }} drop\n", g.subnet));
        } else {
            // Isolated: only the farm's micro-agent port on its control computers.
            for a in g.allow.iter().filter_map(|a| a.split_once(':')).filter(|(ip, p)| ip.parse::<std::net::Ipv4Addr>().is_ok() && p.parse::<u16>().is_ok()) {
                s.push_str(&format!("    ip saddr {} ip daddr {} tcp dport {} accept\n", g.subnet, a.0, a.1));
            }
            s.push_str(&format!("    ip saddr {} drop\n", g.subnet));
        }
    }
    s.push_str("  }\n  chain post {\n    type nat hook postrouting priority 100; policy accept;\n");
    for (g, iface) in gws {
        s.push_str(&format!("    ip saddr {} oifname != \"{iface}\" masquerade\n", g.subnet));
    }
    s.push_str("  }\n}\n");
    s
}

fn unit(id: &str) -> String {
    format!("pf-gw-{}", id.replace([':', '.'], "-"))
}

/// Makes this computer the gateway of exactly `want` (links that are here); stops the rest.
pub async fn reconcile(sys: &System, want: &[Gateway], present: &[Link]) {
    let mut active: Vec<(&Gateway, String)> = vec![];
    let mut keep_units: Vec<String> = vec![];
    for g in want {
        if !valid_link_id(&g.id) || !present.iter().any(|l| l.id == g.id && l.kind == g.kind) {
            continue;
        }
        let u = unit(&g.id);
        let marker = format!("{DIR}/{}.json", g.id);
        let now = serde_json::to_string(g).unwrap_or_default();
        let same = !sys.is_dry_run() && fs::read_to_string(sys.path(&marker)).ok().as_deref() == Some(now.as_str());
        keep_units.push(u.clone());
        match g.kind.as_str() {
            "usb-net" | "thunderbolt" | "bluetooth-pan" | "bluetooth" | "serial" => {
                let Some((gw, peer, prefix)) = addrs(&g.subnet) else {
                    tracing::warn!(link = %g.id, subnet = %g.subnet, "bad gateway subnet");
                    continue;
                };
                let iface = match g.kind.as_str() {
                    "serial" => format!("ppp-{}", g.id.trim_start_matches("tty").to_lowercase()).chars().take(15).collect(),
                    "bluetooth" => "pf-bt0".to_string(),
                    _ => g.id.clone(),
                };
                active.push((g, iface.clone()));
                if same {
                    continue;
                }
                tracing::info!(link = %g.id, kind = %g.kind, %gw, %peer, internet = g.internet, "becoming the gateway of a device");
                let _ = sys.run("systemctl", &["stop", &u]).await;
                let _ = sys.run("systemctl", &["reset-failed", &u]).await;
                match g.kind.as_str() {
                    "serial" => {
                        // PPP over the serial line: the device runs pppd (or Windows dial-up / lwIP PPP) too.
                        let speed = g.speed.unwrap_or(115200).to_string();
                        let dev = format!("/dev/{}", g.id);
                        let ips = format!("{gw}:{peer}");
                        let _ = sys
                            .run(
                                "systemd-run",
                                &[
                                    "--unit",
                                    &u,
                                    "--property=Restart=always",
                                    "pppd",
                                    &dev,
                                    &speed,
                                    &ips,
                                    "local",
                                    "noauth",
                                    "nodetach",
                                    "persist",
                                    "nocrtscts",
                                    "ifname",
                                    &iface,
                                    "ms-dns",
                                    &gw,
                                ],
                            )
                            .await;
                    }
                    _ => {
                        if g.kind == "bluetooth" {
                            // A small bridge the adapter serves PAN (NAP) on: phones and boards join over Bluetooth.
                            let _ = sys.run("ip", &["link", "add", &iface, "type", "bridge"]).await;
                        }
                        let _ = sys.run("ip", &["addr", "replace", &format!("{gw}/{prefix}"), "dev", &iface]).await;
                        let _ = sys.run("ip", &["link", "set", &iface, "up"]).await;
                        let conf = format!(
                            "# PENTAFRAME: the device on {iface} gets its address from this computer.\ninterface={iface}\nbind-interfaces\nexcept-interface=lo\nport=0\ndhcp-range={peer},{peer},12h\ndhcp-option=option:router,{gw}\ndhcp-option=option:dns-server,{gw}\n"
                        );
                        let _ = sys.write(&format!("{DIR}/{}.dnsmasq", g.id), &conf, 0o644);
                        let conf_path = format!("--conf-file={DIR}/{}.dnsmasq", g.id);
                        let mut args = vec!["--unit", &u, "--property=Restart=always", "dnsmasq", "-k", "--conf-file=/dev/null"];
                        args.push(&conf_path);
                        let _ = sys.run("systemd-run", &args).await;
                        if g.kind == "bluetooth" {
                            let bu = format!("{u}-nap");
                            keep_units.push(bu.clone());
                            let _ = sys.run("systemctl", &["stop", &bu]).await;
                            let _ = sys.run("systemd-run", &["--unit", &bu, "--property=Restart=always", "bt-network", "-a", &g.id, "-s", "nap", &iface]).await;
                        }
                    }
                }
                let _ = sys.write(&marker, &now, 0o644);
            }
            "can" => {
                if same {
                    continue;
                }
                let rate = g.speed.unwrap_or(500_000).to_string();
                tracing::info!(link = %g.id, bitrate = %rate, "bringing up a CAN bus for the farm");
                let _ = sys.run("ip", &["link", "set", &g.id, "down"]).await;
                let _ = sys.run("ip", &["link", "set", &g.id, "type", "can", "bitrate", &rate]).await;
                let _ = sys.run("ip", &["link", "set", &g.id, "up"]).await;
                // socketcand (if installed) lets other farm computers use the bus over TCP 29536.
                let _ = sys.run("systemctl", &["stop", &u]).await;
                let _ = sys.run("systemd-run", &["--unit", &u, "--property=Restart=on-failure", "socketcand", "-i", &g.id, "-p", "29536"]).await;
                let _ = sys.write(&marker, &now, 0o644);
            }
            "jtag" => {
                if same {
                    continue;
                }
                let target = if g.target.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) && !g.target.is_empty() {
                    g.target.clone()
                } else {
                    tracing::warn!(link = %g.id, "JTAG needs a target chip (OpenOCD's target/<name>.cfg)");
                    continue;
                };
                let iface_cfg = "interface/cmsis-dap.cfg";
                let iface_cfg = present
                    .iter()
                    .find(|l| l.id == g.id)
                    .map(|l| {
                        if l.name.contains("ST-Link") {
                            "interface/stlink.cfg"
                        } else if l.name.contains("J-Link") {
                            "interface/jlink.cfg"
                        } else if l.name.contains("FT2232") || l.name.contains("FT232H") {
                            "interface/ftdi/ft232h-module-swd.cfg"
                        } else {
                            iface_cfg
                        }
                    })
                    .unwrap_or(iface_cfg);
                let tcfg = format!("target/{target}.cfg");
                tracing::info!(link = %g.id, %target, "serving a JTAG/SWD probe to the farm (gdb :3333, telnet :4444)");
                let _ = sys.run("systemctl", &["stop", &u]).await;
                let _ = sys.run("systemd-run", &["--unit", &u, "openocd", "-f", iface_cfg, "-f", &tcfg, "-c", "bindto 0.0.0.0"]).await;
                let _ = sys.write(&marker, &now, 0o644);
            }
            _ => {}
        }
    }
    // Forwarding and NAT for the network gateways.
    if !active.is_empty() {
        let _ = sys.run("sysctl", &["-qw", "net.ipv4.ip_forward=1"]).await;
    }
    let rules = nft_rules(&active);
    let rules_path = format!("{DIR}/pf_gw.nft");
    let old = fs::read_to_string(sys.path(&rules_path)).ok();
    if old.as_deref() != Some(rules.as_str()) || sys.is_dry_run() {
        if active.is_empty() {
            if old.is_some() {
                let _ = sys.run("nft", &["delete", "table", "ip", "pf_gw"]).await;
                let _ = sys.write(&rules_path, "", 0o644);
            }
        } else {
            let _ = sys.write(&rules_path, &rules, 0o644);
            let _ = sys.run("nft", &["-f", &sys.path(&rules_path).to_string_lossy()]).await;
        }
    }
    // Gateways no longer wanted: their programs stop and their markers go.
    if let Ok(rd) = fs::read_dir(sys.path(DIR)) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let Some(id) = n.strip_suffix(".json") else { continue };
            if want.iter().any(|g| g.id == id) {
                continue;
            }
            let u = unit(id);
            tracing::info!(link = %id, "no longer the gateway of this link");
            let _ = sys.run("systemctl", &["stop", &u]).await;
            let _ = sys.run("systemctl", &["stop", &format!("{u}-nap")]).await;
            let _ = fs::remove_file(e.path());
            let _ = fs::remove_file(sys.path(&format!("{DIR}/{id}.dnsmasq")));
        }
    }
    let _ = keep_units;
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn finds_every_kind_of_link() {
        let d = std::env::temp_dir().join(format!("pf-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let net = |n: &str, drv: Option<&str>, ty: &str| {
            let p = d.join("class/net").join(n);
            fs::create_dir_all(p.join("device")).unwrap();
            fs::write(p.join("type"), ty).unwrap();
            if let Some(drv) = drv {
                fs::create_dir_all(d.join("drivers").join(drv)).unwrap();
                symlink(d.join("drivers").join(drv), p.join("device/driver")).unwrap();
            }
        };
        net("usb0", Some("cdc_ether"), "1");
        net("enx1a2b", Some("rndis_host"), "1");
        net("eth0", Some("e1000"), "1");
        net("can0", Some("gs_usb"), "280");
        net("thunderbolt0", Some("thunderbolt-net"), "1");
        fs::create_dir_all(d.join("class/tty/ttyUSB0/device")).unwrap();
        fs::create_dir_all(d.join("class/tty/tty1")).unwrap();
        fs::create_dir_all(d.join("class/bluetooth/hci0")).unwrap();
        let u = d.join("bus/usb/devices/1-1.3");
        fs::create_dir_all(&u).unwrap();
        fs::write(u.join("idVendor"), "0483\n").unwrap();
        fs::write(u.join("idProduct"), "3748\n").unwrap();
        let pci = d.join("bus/pci/devices/0000:03:00.0");
        fs::create_dir_all(&pci).unwrap();
        fs::write(pci.join("class"), "0x120000\n").unwrap();
        fs::write(pci.join("vendor"), "0x1e60\n").unwrap();
        let l = list_in(&d);
        let kinds: Vec<(String, String)> = l.iter().map(|x| (x.kind.clone(), x.id.clone())).collect();
        for want in [
            ("usb-net", "usb0"),
            ("usb-net", "enx1a2b"),
            ("can", "can0"),
            ("thunderbolt", "thunderbolt0"),
            ("serial", "ttyUSB0"),
            ("bluetooth", "hci0"),
            ("jtag", "1-1.3"),
            ("pcie", "0000:03:00.0"),
        ] {
            assert!(kinds.contains(&(want.0.to_string(), want.1.to_string())), "{want:?} in {kinds:?}");
        }
        assert!(!kinds.iter().any(|k| k.1 == "eth0" || k.1 == "tty1"), "{kinds:?}");
        assert!(l.iter().any(|x| x.name.contains("ST-Link")));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn subnets_and_rules() {
        assert_eq!(addrs("10.79.3.0/29"), Some(("10.79.3.1".into(), "10.79.3.2".into(), "29".into())));
        assert!(addrs("192.168.1.0/24").is_none(), "only the farm's own gateway range");
        let g = Gateway {
            kind: "usb-net".into(),
            id: "usb0".into(),
            subnet: "10.79.1.0/29".into(),
            internet: false,
            farm: true,
            allow: vec![],
            speed: None,
            target: String::new(),
        };
        let r = nft_rules(&[(&g, "usb0".into())]);
        assert!(r.contains("ip saddr 10.79.1.0/29 ip daddr != { 10.0.0.0/8") && r.contains("drop"), "{r}");
        let g2 = Gateway { internet: true, ..g.clone() };
        assert!(!nft_rules(&[(&g2, "usb0".into())]).contains("drop"));
        let g3 = Gateway { farm: false, allow: vec!["192.168.1.121:7700".into(), "bad".into()], ..g.clone() };
        let r = nft_rules(&[(&g3, "usb0".into())]);
        assert!(r.contains("ip saddr 10.79.1.0/29 ip daddr 192.168.1.121 tcp dport 7700 accept\n    ip saddr 10.79.1.0/29 drop"), "{r}");
    }
}
