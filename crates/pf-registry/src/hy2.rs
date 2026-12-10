//! The Hysteria2 entrance: a third way into the farm next to WireGuard and AmneziaWG, for
//! networks where both are blocked. Hysteria2 runs over QUIC (UDP), looks like HTTP/3, and
//! with the Salamander disguise its packets carry no pattern at all; it also keeps its speed
//! on lossy mobile links.
//!
//! sing-box on the main computer serves it (deploy/setup-hy2.sh installs it, makes the
//! self-signed certificate and the systemd unit `pf-hy2`). The farm writes its config: one
//! password per device, and a connected device reaches the farm's networks and nothing else,
//! as through the WireGuard entrance. A device gets a `hysteria2://` link and its QR code
//! (Hiddify, v2rayNG, Streisand, NekoBox, the Hysteria app), shown once.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Hy2Settings {
    pub port: u16,
    /// The Salamander password (the same for every device: it only hides the packets).
    pub obfs: String,
    /// SHA-256 of the server certificate (hex): devices pin it.
    pub pin: String,
}

/// Where the config lives, by the WireGuard entrance's folder (tests use their own).
pub fn dir_for(wg_dir: &str) -> String {
    if wg_dir == "/etc/wireguard" {
        "/etc/pf/hy2".into()
    } else {
        format!("{wg_dir}/hy2")
    }
}

/// The port: two after the WireGuard entrance's (AmneziaWG has the next one).
pub fn port_for(wg_port: u16) -> u16 {
    wg_port.saturating_add(2)
}

pub fn random_secret() -> String {
    hex::encode(rand::random::<[u8; 16]>())
}

/// The server's sing-box config. `users`: (device name, password). Devices reach `nets`
/// (the farm's networks) and nothing else.
pub fn server_config(h: &Hy2Settings, dir: &str, users: &[(String, String)], nets: &[String]) -> Value {
    let mut users: Vec<Value> = users.iter().map(|(n, p)| json!({ "name": n, "password": p })).collect();
    if users.is_empty() {
        // No device yet: a password nobody has, so the entrance stays shut.
        users.push(json!({ "name": "pf-nobody", "password": random_secret() }));
    }
    json!({
        "log": { "level": "warn" },
        "inbounds": [{
            "type": "hysteria2",
            "tag": "hy2",
            "listen": "::",
            "listen_port": h.port,
            "users": users,
            "obfs": { "type": "salamander", "password": h.obfs },
            "tls": {
                "enabled": true,
                "alpn": ["h3"],
                "certificate_path": format!("{dir}/cert.pem"),
                "key_path": format!("{dir}/key.pem")
            }
        }],
        "outbounds": [{ "type": "direct", "tag": "direct" }],
        "route": {
            "rules": [
                { "ip_cidr": nets, "action": "route", "outbound": "direct" },
                { "action": "reject" }
            ],
            "final": "direct"
        }
    })
}

/// A device's link. `endpoint` is the farm's address ("host:port" of the WireGuard
/// entrance): the host is kept, the port becomes the Hysteria2 one.
pub fn device_link(h: &Hy2Settings, endpoint: &str, password: &str, name: &str) -> String {
    let host = match endpoint.rsplit_once(':') {
        Some((host, p)) if p.parse::<u16>().is_ok() => host,
        _ => endpoint,
    };
    format!(
        "hysteria2://{password}@{host}:{}/?obfs=salamander&obfs-password={}&sni=pentaframe&insecure=1&pinSHA256={}#{}",
        h.port,
        h.obfs,
        h.pin,
        name.replace(' ', "%20")
    )
}

/// What setup-hy2.sh printed: "PIN <hex>".
pub fn pin_of(out: &str) -> Option<String> {
    out.lines().find_map(|l| l.strip_prefix("PIN ")).map(|p| p.trim().to_lowercase()).filter(|p| p.len() == 64 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h() -> Hy2Settings {
        Hy2Settings { port: 51832, obfs: "0b5".into(), pin: "ab".repeat(32) }
    }

    #[test]
    fn devices_reach_the_farm_and_nothing_else() {
        let c = server_config(&h(), "/etc/pf/hy2", &[("phone".into(), "pw1".into())], &["10.77.0.0/24".into(), "192.168.1.0/24".into()]);
        let i = &c["inbounds"][0];
        assert_eq!((i["type"].as_str(), i["listen_port"].as_u64(), i["obfs"]["type"].as_str()), (Some("hysteria2"), Some(51832), Some("salamander")));
        assert_eq!(i["users"][0]["password"], "pw1");
        assert_eq!(c["route"]["rules"][0]["ip_cidr"][1], "192.168.1.0/24");
        assert_eq!(c["route"]["rules"][1]["action"], "reject");
        // No device: still a valid config, with a password nobody has.
        let empty = server_config(&h(), "/d", &[], &[]);
        assert_eq!(empty["inbounds"][0]["users"][0]["name"], "pf-nobody");
    }

    #[test]
    fn links_and_pins() {
        let l = device_link(&h(), "home.example.org:51830", "pw1", "my phone");
        assert!(l.starts_with("hysteria2://pw1@home.example.org:51832/?obfs=salamander&obfs-password=0b5&sni=pentaframe&insecure=1&pinSHA256=abab"), "{l}");
        assert!(l.ends_with("#my%20phone"));
        assert!(device_link(&h(), "203.0.113.7", "p", "x").contains("@203.0.113.7:51832/"));
        assert_eq!(pin_of(&format!("x\nPIN {}\n", "AB".repeat(32))), Some("ab".repeat(32)));
        assert_eq!(pin_of("PIN nope"), None);
        assert_eq!((port_for(51830), dir_for("/etc/wireguard").as_str(), dir_for("/tmp/w").as_str()), (51832, "/etc/pf/hy2", "/tmp/w/hy2"));
    }
}
