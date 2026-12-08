//! Devices that appear on the farm network by themselves: anything plugged into
//! the switch (a camera, a video recorder, a NAS, a printer, a PLC, a router).
//!
//! Sources: the DHCP leases the control node hands out, the ARP table, and
//! ONVIF WS-Discovery answers from cameras. Each new address is identified by
//! its open TCP ports (connect only, nothing is sent to industrial ports), its
//! web page title and server header, and its ONVIF name. The owner then
//! connects it with one button or `/adopt`; the farm makes it reachable by
//! name for its apps (an external device).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::time::Duration;

#[derive(Debug, Clone, Deserialize)]
pub struct DiscoveryConfig {
    /// DHCP leases of the farm network (dnsmasq).
    #[serde(default = "default_leases")]
    pub leases: String,
    /// The kernel's neighbour table.
    #[serde(default = "default_arp")]
    pub arp: String,
    /// Ask cameras on the network to answer (ONVIF WS-Discovery, multicast).
    #[serde(default = "yes")]
    pub onvif: bool,
    #[serde(default = "default_interval")]
    pub interval_secs: u64,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        toml::from_str("").unwrap()
    }
}

fn default_leases() -> String {
    "/var/lib/misc/dnsmasq.leases".into()
}
fn default_arp() -> String {
    "/proc/net/arp".into()
}
fn yes() -> bool {
    true
}
fn default_interval() -> u64 {
    60
}

/// Ports knocked on (TCP connect only) and what they say about a device.
pub const PORTS: &[(u16, &str)] = &[
    (21, "FTP"),
    (22, "SSH"),
    (23, "Telnet"),
    (53, "DNS"),
    (80, "web"),
    (102, "Siemens S7"),
    (443, "web (https)"),
    (445, "Windows shares (SMB)"),
    (502, "Modbus"),
    (515, "printing (LPD)"),
    (548, "Apple shares (AFP)"),
    (554, "video stream (RTSP)"),
    (631, "printing (IPP)"),
    (1883, "MQTT"),
    (2049, "NFS"),
    (3389, "remote desktop (RDP)"),
    (5000, "web 5000"),
    (5001, "web 5001"),
    (5900, "VNC"),
    (8000, "camera service 8000"),
    (8080, "web 8080"),
    (8123, "Home Assistant"),
    (9100, "printing (JetDirect)"),
    (37777, "Dahua service"),
    (44818, "EtherNet/IP"),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Found {
    /// MAC, or "ip:<address>" when the MAC is not known.
    pub key: String,
    pub mac: String,
    pub ip: String,
    pub hostname: String,
    /// camera | nas | printer | ot | router | computer | other
    pub kind: String,
    /// Why the farm thinks so, in words.
    pub reason: String,
    #[serde(default)]
    pub reason_ru: String,
    pub ports: Vec<u16>,
    /// Web page title / server header, ONVIF name and model.
    pub hint: String,
    pub onvif: Option<String>,
    /// Maker from the MAC address (maclookup.app, when allowed), or "random" for private addresses.
    #[serde(default)]
    pub vendor: String,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// k3s pod and service networks (10.42.0.0/16, 10.43.0.0/16): the farm's containers.
pub fn in_cluster_net(ip: &str) -> bool {
    ip.starts_with("10.42.") || ip.starts_with("10.43.")
}

/// "expiry mac ip hostname clientid" per line.
pub fn parse_leases(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 4 || f[2].parse::<Ipv4Addr>().is_err() {
                return None;
            }
            let host = if f[3] == "*" { "" } else { f[3] };
            Some((f[1].to_lowercase(), f[2].to_string(), host.to_string()))
        })
        .collect()
}

/// /proc/net/arp: "IP HWtype Flags HWaddress Mask Device", complete entries only.
pub fn parse_arp(text: &str) -> Vec<(String, String)> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 4 || f[2] == "0x0" || f[3] == "00:00:00:00:00:00" || f[0].parse::<Ipv4Addr>().is_err() {
                return None;
            }
            // The farm's own containers (k3s pods on cni0/flannel, Docker) are not devices.
            let dev = f.get(5).copied().unwrap_or("");
            if ["cni", "flannel", "veth", "docker", "br-", "kube", "vxlan", "cali", "tunl", "pf-remote", "pfvpn"].iter().any(|p| dev.starts_with(p))
                || in_cluster_net(f[0])
            {
                return None;
            }
            Some((f[3].to_lowercase(), f[0].to_string()))
        })
        .collect()
}

fn has(ports: &[u16], p: u16) -> bool {
    ports.contains(&p)
}

/// What a device most likely is, and why.
pub fn classify(ports: &[u16], hint: &str, onvif: bool) -> (&'static str, String) {
    let h = hint.to_lowercase();
    let any = |words: &[&'static str]| -> Option<&'static str> { words.iter().find(|w| h.contains(**w)).copied() };
    let ot: Vec<&str> = [(502, "Modbus"), (102, "Siemens S7"), (44818, "EtherNet/IP")].iter().filter(|(p, _)| has(ports, *p)).map(|x| x.1).collect();
    if !ot.is_empty() {
        return ("ot", format!("industrial controller ({}): watched only, the farm never writes to it", ot.join(", ")));
    }
    if onvif {
        return ("camera", "answered as an ONVIF camera".into());
    }
    if let Some(w) = any(&["nvr", "dvr", "hikvision", "dahua", "ipcam", "ip camera", "reolink", "axis", "webcam", "dnvrs", "uniview", "amcrest"]) {
        return ("camera", format!("its web page says \"{w}\""));
    }
    if has(ports, 554) || has(ports, 37777) {
        return ("camera", "has a video stream (RTSP)".into());
    }
    if let Some(w) = any(&["printer", "laserjet", "officejet", "epson", "brother", "canon", "kyocera", "xerox", "ricoh", "lexmark"]) {
        return ("printer", format!("its web page says \"{w}\""));
    }
    if has(ports, 9100) || has(ports, 631) || has(ports, 515) {
        return ("printer", "takes print jobs".into());
    }
    if let Some(w) = any(&["synology", "diskstation", "qnap", "truenas", "openmediavault", "unraid", "nas"]) {
        return ("nas", format!("its web page says \"{w}\""));
    }
    if has(ports, 2049) || has(ports, 548) || (has(ports, 445) && (has(ports, 5000) || has(ports, 5001))) {
        return ("nas", "shares folders (NFS/SMB/AFP)".into());
    }
    if has(ports, 8123) {
        return ("other", "Home Assistant".into());
    }
    if let Some(w) = any(&["router", "openwrt", "mikrotik", "routeros", "keenetic", "tp-link", "asus", "fritz", "ubiquiti", "unifi"]) {
        return ("router", format!("its web page says \"{w}\""));
    }
    if has(ports, 53) {
        return ("router", "answers DNS".into());
    }
    if has(ports, 22) || has(ports, 3389) || has(ports, 5900) || has(ports, 445) {
        return ("computer", "a computer (SSH / remote desktop / shares)".into());
    }
    if ports.is_empty() {
        return ("other", "no open ports (it may still be starting)".into());
    }
    ("other", "unknown device".into())
}

/// The same reason in Russian.
pub fn reason_ru(en: &str) -> String {
    // Both languages side by side, so language packs get these texts too.
    let ru = true;
    if let Some(r) = en.strip_prefix("industrial controller (") {
        let what = r.split(')').next().unwrap_or("");
        return if ru {
            format!("промышленный контроллер ({what}): ферма только смотрит, ничего в него не пишет")
        } else {
            format!("industrial controller ({what}): watched only, the farm never writes to it")
        };
    }
    if let Some(w) = en.strip_prefix("its web page says \"") {
        let w = w.trim_end_matches('"');
        return if ru { format!("на его веб-странице: «{w}»") } else { format!("its web page says \"{w}\"") };
    }
    REASONS.iter().find(|x| x.1 == en).map(|x| x.0).unwrap_or(en).to_string()
}

/// Reasons as (Russian, English): language packs translate them too.
const REASONS: &[(&str, &str)] = &[
    ("ответила как камера ONVIF", "answered as an ONVIF camera"),
    ("отдаёт видеопоток (RTSP)", "has a video stream (RTSP)"),
    ("принимает задания печати", "takes print jobs"),
    ("раздаёт папки (NFS/SMB/AFP)", "shares folders (NFS/SMB/AFP)"),
    ("отвечает на запросы DNS", "answers DNS"),
    ("компьютер (SSH / удалённый стол / общие папки)", "a computer (SSH / remote desktop / shares)"),
    ("открытых портов нет (может, ещё загружается)", "no open ports (it may still be starting)"),
    ("неизвестное устройство", "unknown device"),
];

/// A MAC the device made up (phones and laptops with private addresses): no maker to look up.
pub fn mac_is_random(mac: &str) -> bool {
    u8::from_str_radix(mac.get(0..2).unwrap_or("00"), 16).is_ok_and(|b| b & 0x02 != 0)
}

/// The vendor part of a MAC ("aa:bb:cc:11:22:33" -> "AABBCC"); only this leaves the farm.
pub fn oui(mac: &str) -> Option<String> {
    let h: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).take(6).collect();
    (h.len() == 6).then(|| h.to_uppercase())
}

/// Maker of a MAC prefix from api.maclookup.app; None when unknown or unreachable.
pub async fn lookup_vendor(web: &reqwest::Client, oui: &str) -> Option<String> {
    let r = web.get(format!("https://api.maclookup.app/v2/macs/{oui}")).timeout(Duration::from_secs(8)).send().await.ok()?;
    let v: serde_json::Value = r.json().await.ok()?;
    let c = v["company"].as_str().unwrap_or("").trim();
    (v["found"].as_bool() == Some(true) && !c.is_empty()).then(|| c.chars().take(80).collect())
}

/// The kind the farm stores for an external device.
pub fn device_kind(kind: &str) -> &'static str {
    match kind {
        "camera" => "camera",
        "nas" => "nas",
        "printer" => "printer",
        "computer" => "server",
        _ => "other",
    }
}

/// A stable short name: from the hostname or ONVIF name, else kind + last octet.
pub fn suggest_name(f: &Found, taken: &[String]) -> String {
    let src = if !f.hostname.is_empty() { f.hostname.clone() } else { f.onvif.clone().unwrap_or_default() };
    let mut n: String = src
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    n.truncate(30);
    let n = n.trim_matches('-').to_string();
    let base =
        if n.is_empty() || !n.starts_with(|c: char| c.is_ascii_lowercase()) { format!("{}-{}", f.kind, f.ip.rsplit('.').next().unwrap_or("0")) } else { n };
    let mut name = base.clone();
    let mut i = 2;
    while taken.contains(&name) {
        name = format!("{base}-{i}");
        i += 1;
    }
    name
}

/// Server header and <title> of the device's web page.
pub fn web_hint(server: &str, body: &str) -> String {
    let lower = body.to_lowercase();
    let title = lower
        .find("<title")
        .and_then(|i| lower[i..].find('>').map(|j| i + j + 1))
        .and_then(|s| lower[s..].find("</title>").map(|e| body[s..s + e].trim().to_string()))
        .unwrap_or_default();
    let mut parts = vec![];
    if !title.is_empty() {
        parts.push(title.chars().take(80).collect::<String>());
    }
    if !server.is_empty() {
        parts.push(server.chars().take(60).collect::<String>());
    }
    parts.join(" · ")
}

/// ONVIF ProbeMatch: the replying address's name and hardware from its scopes.
pub fn parse_onvif(xml: &str) -> Option<String> {
    let mut name = String::new();
    let mut hw = String::new();
    for scope in xml.split(|c: char| c.is_whitespace() || c == '<' || c == '>') {
        let dec = |s: &str| {
            let mut out = Vec::new();
            let b = s.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'%' && i + 2 < b.len() {
                    if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                }
                out.push(b[i]);
                i += 1;
            }
            String::from_utf8_lossy(&out).to_string()
        };
        if let Some(v) = scope.strip_prefix("onvif://www.onvif.org/name/") {
            name = dec(v);
        } else if let Some(v) = scope.strip_prefix("onvif://www.onvif.org/hardware/") {
            hw = dec(v);
        }
    }
    if !xml.contains("ProbeMatch") {
        return None;
    }
    Some(match (name.is_empty(), hw.is_empty()) {
        (false, false) if name != hw => format!("{name} ({hw})"),
        (false, _) => name,
        (true, false) => hw,
        _ => "ONVIF camera".into(),
    })
}

const ONVIF_PROBE: &str = r#"<?xml version="1.0" encoding="UTF-8"?><e:Envelope xmlns:e="http://www.w3.org/2003/05/soap-envelope" xmlns:w="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:dn="http://www.onvif.org/ver10/network/wsdl"><e:Header><w:MessageID>uuid:MSGID</w:MessageID><w:To e:mustUnderstand="true">urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To><w:Action e:mustUnderstand="true">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action></e:Header><e:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></e:Body></e:Envelope>"#;

/// Ask every ONVIF camera on the network to answer; ip -> its name.
pub async fn onvif_probe() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(sock) = tokio::net::UdpSocket::bind("0.0.0.0:0").await else { return out };
    let msg = ONVIF_PROBE.replace("MSGID", &format!("{:032x}", rand::random::<u128>()));
    if sock.send_to(msg.as_bytes(), "239.255.255.250:3702").await.is_err() {
        return out;
    }
    let mut buf = vec![0u8; 16 * 1024];
    let until = tokio::time::Instant::now() + Duration::from_secs(2);
    while let Ok(Ok((n, from))) = tokio::time::timeout_at(until, sock.recv_from(&mut buf)).await {
        if let Some(name) = parse_onvif(&String::from_utf8_lossy(&buf[..n])) {
            out.insert(from.ip().to_string(), name);
        }
    }
    out
}

/// TCP connect to every known port, at most 0.8 s each, all at once.
pub async fn open_ports(ip: &str, ot: bool) -> Vec<u16> {
    let Ok(addr) = ip.parse::<Ipv4Addr>() else { return vec![] };
    // Industrial ports only with the owner's consent (weak::OT_PORTS): a PLC is not knocked on otherwise.
    let tries = PORTS.iter().filter(|(p, _)| ot || !crate::weak::OT_PORTS.contains(p)).map(|(p, _)| async move {
        let ok = tokio::time::timeout(Duration::from_millis(800), tokio::net::TcpStream::connect((addr, *p))).await;
        matches!(ok, Ok(Ok(_))).then_some(*p)
    });
    futures_util::future::join_all(tries).await.into_iter().flatten().collect()
}

/// The device's web page, if it has one.
pub async fn fetch_hint(web: &reqwest::Client, ip: &str, ports: &[u16]) -> String {
    let Some(port) = [80u16, 8080, 5000].into_iter().find(|p| ports.contains(p)) else { return String::new() };
    let url = format!("http://{ip}:{port}/");
    let Ok(Ok(r)) = tokio::time::timeout(Duration::from_secs(3), web.get(&url).send()).await else { return String::new() };
    let server = r.headers().get("server").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let body = tokio::time::timeout(Duration::from_secs(2), r.text()).await.ok().and_then(|x| x.ok()).unwrap_or_default();
    web_hint(&server, &body[..body.len().min(64 * 1024)])
}

/// Port names in words, for messages.
pub fn port_words(ports: &[u16]) -> String {
    ports.iter().map(|p| PORTS.iter().find(|x| x.0 == *p).map(|x| format!("{p} {}", x.1)).unwrap_or_else(|| p.to_string())).collect::<Vec<_>>().join(", ")
}

/// What to do after connecting it, by kind.
pub fn next_step(kind: &str, name: &str, ip: &str, ru: bool) -> String {
    match kind {
        "camera" => {
            if ru {
                format!("Дальше: /install cameras (просмотр) или /install cctv (регистратор), поток — rtsp://логин:пароль@{ip}:554/…; запись по кругу: /recorder add {name} rtsp://логин:пароль@{ip}:554/…")
            } else {
                format!("Next: /install cameras (live view) or /install cctv (recorder); the stream is rtsp://user:password@{ip}:554/…; loop recording: /recorder add {name} rtsp://user:password@{ip}:554/…")
            }
        }
        "nas" => {
            if ru {
                format!("Дальше: хранилище данных приложений на нём — Настройки → Ферма → Хранилище (нужна папка NFS). Приложения видят его как {name}.pf-ext.svc.cluster.local")
            } else {
                format!("Next: keep app data on it — Settings → Farm → Storage (needs an NFS folder). Apps reach it as {name}.pf-ext.svc.cluster.local")
            }
        }
        "ot" => {
            if ru {
                format!("Промышленное устройство: ферма только смотрит, ничего в него не пишет. Приложения видят его как {name}.pf-ext.svc.cluster.local")
            } else {
                format!("An industrial device: the farm only watches and never writes to it. Apps reach it as {name}.pf-ext.svc.cluster.local")
            }
        }
        _ => {
            if ru {
                format!("Приложения фермы видят его как {name}.pf-ext.svc.cluster.local")
            } else {
                format!("Farm apps reach it as {name}.pf-ext.svc.cluster.local")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leases_and_arp() {
        let l = parse_leases("1765000000 AA:bb:cc:00:11:22 10.77.0.23 IPC-cam 01:aa\n1765000000 de:ad:00:00:00:01 10.77.0.24 * *\nbad line\n");
        assert_eq!(l, vec![("aa:bb:cc:00:11:22".into(), "10.77.0.23".into(), "IPC-cam".into()), ("de:ad:00:00:00:01".into(), "10.77.0.24".into(), "".into())]);
        let a = parse_arp("IP address       HW type     Flags       HW address            Mask     Device\n10.77.0.30 0x1 0x2 11:22:33:44:55:66 * eth1\n10.77.0.31 0x1 0x0 00:00:00:00:00:00 * eth1\n");
        assert_eq!(a, vec![("11:22:33:44:55:66".into(), "10.77.0.30".into())]);
        let pods = parse_arp(
            "IP address HW type Flags HW address Mask Device\n10.42.0.11 0x1 0x2 aa:aa:aa:aa:aa:11 * cni0\n10.77.0.31 0x1 0x2 aa:aa:aa:aa:aa:12 * veth1234\n",
        );
        assert!(pods.is_empty());
    }

    #[test]
    fn kinds() {
        assert_eq!(classify(&[80, 554, 8000], "", false).0, "camera");
        assert_eq!(classify(&[80], "DS-7608NI · DNVRS-Webs", false).0, "camera");
        assert_eq!(classify(&[80, 502], "Hikvision", false).0, "ot");
        assert_eq!(classify(&[80, 9100, 631], "", false).0, "printer");
        assert_eq!(classify(&[80, 445, 5000, 5001], "", false).0, "nas");
        assert_eq!(classify(&[22], "", false).0, "computer");
        assert_eq!(classify(&[53, 80], "", false).0, "router");
        assert_eq!(classify(&[], "", true).0, "camera");
        assert_eq!(device_kind("computer"), "server");
        assert!(mac_is_random("da:a1:19:00:00:01") && !mac_is_random("00:1a:2b:00:00:01"));
        assert_eq!(oui("aa:bb:cc:11:22:33").unwrap(), "AABBCC");
        assert_eq!(classify(&[80], "Hangzhou Hikvision Digital Technology", false).0, "camera");
        assert_eq!(device_kind("ot"), "other");
        assert_eq!(reason_ru(&classify(&[80, 502], "", false).1), "промышленный контроллер (Modbus): ферма только смотрит, ничего в него не пишет");
        assert_eq!(reason_ru("its web page says \"nvr\""), "на его веб-странице: «nvr»");
        for p in [&[554u16][..], &[9100], &[2049], &[53], &[22], &[], &[1883]] {
            let en = classify(p, "", false).1;
            assert!(reason_ru(&en).chars().any(|c| ('а'..='я').contains(&c)), "{en}");
        }
    }

    #[test]
    fn hints_names_onvif() {
        assert_eq!(web_hint("App-webs/", "<html><head><TITLE> NVR Login </TITLE>"), "NVR Login · App-webs/");
        let x = "<d:ProbeMatch><d:Scopes>onvif://www.onvif.org/type/video onvif://www.onvif.org/name/IPC%20Bullet onvif://www.onvif.org/hardware/DS-2CD2043</d:Scopes></d:ProbeMatch>";
        assert_eq!(parse_onvif(x).unwrap(), "IPC Bullet (DS-2CD2043)");
        assert!(parse_onvif("<Hello/>").is_none());
        let f = Found {
            key: "k".into(),
            mac: String::new(),
            ip: "10.77.0.23".into(),
            hostname: "IPC_Cam 1".into(),
            kind: "camera".into(),
            reason: String::new(),
            reason_ru: String::new(),
            ports: vec![],
            hint: String::new(),
            onvif: None,
            vendor: String::new(),
            first_seen: 0,
            last_seen: 0,
        };
        assert_eq!(suggest_name(&f, &[]), "ipc-cam-1");
        assert_eq!(suggest_name(&f, &["ipc-cam-1".into()]), "ipc-cam-1-2");
        let g = Found { hostname: String::new(), ..f };
        assert_eq!(suggest_name(&g, &[]), "camera-23");
    }
}
