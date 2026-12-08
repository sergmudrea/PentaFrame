//! A way into the farm over VLESS, for networks where only VLESS gets through (Russia:
//! VPNs are blocked, mobile networks may only let whitelisted addresses through).
//!
//! The farm keeps an outgoing VLESS connection (Xray "VLESS Reverse") to an Xray server on a
//! VPS of the owner's — the *entry*. Each phone or laptop gets its own `vless://` link
//! (Hiddify, v2rayNG, Streisand, Happ): through it the device has the internet via the VPS,
//! and the farm at the fixed address **10.77.77.77** (the panel :7700, SSH :22 with the
//! farm's 2FA, RustDesk, every app port). One VPN on the phone does both; no public IP at home, no Tailscale.
//!
//! *Chain*: for whitelisted networks the entry is a VPS whose address is whitelisted (a
//! Russian cloud) looking like a whitelisted site, and it sends the internet traffic on to an
//! *exit* VPS abroad. The farm sets both up over SSH; afterwards it manages the entry with its
//! own SSH key (adding a device rewrites the entry's config), passwords are not kept.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The farm, as devices see it through the entry.
pub const FARM_ADDR: &str = "10.77.77.77";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct EntryDevice {
    pub name: String,
    pub uuid: String,
    /// The family member it belongs to, if any.
    #[serde(default)]
    pub user: String,
    pub since: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct EntrySettings {
    /// The entry VPS (empty: off).
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub ssh_port: u16,
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub vless_port: u16,
    #[serde(default)]
    pub sni: String,
    /// Reality keys of the entry (the private one only goes to the entry's config).
    #[serde(default)]
    pub private_key: String,
    #[serde(default)]
    pub public_key: String,
    #[serde(default)]
    pub short_id: String,
    /// The farm's own id at the entry (the reverse connection).
    #[serde(default)]
    pub farm_uuid: String,
    /// Chain: the exit VPS's link; empty = the entry goes out to the internet itself.
    #[serde(default)]
    pub exit_link: String,
    #[serde(default)]
    pub devices: Vec<EntryDevice>,
    #[serde(default)]
    pub since: u64,
}

pub fn uuid4() -> String {
    let b: [u8; 16] = rand::random();
    let mut b = b;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex::encode(b);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// Reality key pair: (private, public), base64url without padding, as Xray writes them.
pub fn reality_keys() -> (String, String) {
    use base64::Engine;
    let e = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let secret = x25519_dalek::StaticSecret::random_from_rng(rand::rngs::OsRng);
    let public = x25519_dalek::PublicKey::from(&secret);
    (e.encode(secret.to_bytes()), e.encode(public.as_bytes()))
}

pub fn short_id() -> String {
    hex::encode(rand::random::<[u8; 8]>())
}

/// Sites to look like, by where the entry stands. Whitelisted networks only pass sites from
/// their list: pick a big Russian one there.
pub const SNI_ABROAD: &[&str] = &["www.microsoft.com", "www.apple.com", "dl.google.com", "www.amazon.com"];
pub const SNI_RUSSIA: &[&str] = &["ya.ru", "vk.com", "www.ozon.ru", "www.wildberries.ru", "mail.ru"];

/// A device's link.
pub fn device_link(e: &EntrySettings, d: &EntryDevice) -> String {
    format!(
        "vless://{}@{}:{}?encryption=none&flow=xtls-rprx-vision&security=reality&sni={}&fp=chrome&pbk={}&sid={}&type=tcp#{}",
        d.uuid,
        e.host,
        e.vless_port,
        e.sni,
        e.public_key,
        e.short_id,
        d.name.replace(' ', "%20")
    )
}

fn reality_server(e: &EntrySettings) -> Value {
    json!({
        "network": "tcp",
        "security": "reality",
        "realitySettings": { "dest": format!("{}:443", e.sni), "serverNames": [e.sni], "privateKey": e.private_key, "shortIds": [e.short_id] }
    })
}

fn reality_client(sni: &str, pbk: &str, sid: &str) -> Value {
    json!({
        "network": "tcp",
        "security": "reality",
        "realitySettings": { "serverName": sni, "fingerprint": "chrome", "publicKey": pbk, "shortId": sid }
    })
}

/// A `vless://` link (Reality/TCP, what the farm's servers use) as an Xray outbound.
pub fn xray_outbound(link: &str, tag: &str) -> Result<Value, String> {
    let o = crate::vpn::outbound_of(link)?;
    if o["transport"].is_object() {
        return Err("the exit server's link must be Reality over TCP (the farm's own servers are)".into());
    }
    let tls = &o["tls"];
    let mut out = json!({
        "tag": tag,
        "protocol": "vless",
        "settings": { "address": o["server"], "port": o["server_port"], "id": o["uuid"], "encryption": "none", "flow": o["flow"].as_str().unwrap_or("") },
    });
    if tls["reality"]["enabled"] == true {
        out["streamSettings"] = reality_client(
            tls["server_name"].as_str().unwrap_or(""),
            tls["reality"]["public_key"].as_str().unwrap_or(""),
            tls["reality"]["short_id"].as_str().unwrap_or(""),
        );
    } else if tls["enabled"] == true {
        out["streamSettings"] = json!({ "network": "tcp", "security": "tls", "tlsSettings": { "serverName": tls["server_name"], "fingerprint": "chrome" } });
    }
    Ok(out)
}

/// The entry's Xray config: the farm's reverse connection, the devices, the internet (the
/// entry itself, or the exit server in a chain).
pub fn portal_config(e: &EntrySettings) -> Result<Value, String> {
    let mut clients = vec![json!({ "id": e.farm_uuid, "flow": "xtls-rprx-vision", "reverse": { "tag": "reverse-out" } })];
    for d in &e.devices {
        clients.push(json!({ "id": d.uuid, "flow": "xtls-rprx-vision", "email": format!("d-{}", d.uuid) }));
    }
    let internet = if e.exit_link.is_empty() { json!({ "tag": "direct", "protocol": "freedom" }) } else { xray_outbound(&e.exit_link, "exit")? };
    let mut rules = vec![];
    if !e.devices.is_empty() {
        rules.push(json!({
            "user": e.devices.iter().map(|d| format!("d-{}", d.uuid)).collect::<Vec<_>>(),
            "ip": [format!("{FARM_ADDR}/32")],
            "outboundTag": "reverse-out"
        }));
    }
    Ok(json!({
        "log": { "loglevel": "warning" },
        "inbounds": [{
            "tag": "in", "listen": "0.0.0.0", "port": e.vless_port, "protocol": "vless",
            "settings": { "clients": clients, "decryption": "none" },
            "streamSettings": reality_server(e),
            "sniffing": { "enabled": true, "destOverride": ["http", "tls", "quic"], "routeOnly": true }
        }],
        "outbounds": [internet, { "tag": "block", "protocol": "blackhole" }],
        "routing": { "rules": rules }
    }))
}

/// The farm's side: the reverse connection to the entry; what comes through it reaches this
/// computer (10.77.77.77 → 127.0.0.1, app ports → its LAN address, `__LANIP__` is put in when
/// it starts) or the farm's network.
pub fn bridge_config(e: &EntrySettings) -> Value {
    json!({
        "log": { "loglevel": "warning" },
        "outbounds": [
            { "tag": "direct", "protocol": "freedom" },
            { "tag": "to-farm", "protocol": "freedom",
              "settings": { "redirect": "127.0.0.1:0", "finalRules": [{ "action": "allow", "ip": ["127.0.0.1/32"] }] } },
            { "tag": "to-farm-apps", "protocol": "freedom",
              "settings": { "redirect": "__LANIP__:0", "finalRules": [{ "action": "allow", "ip": ["__LANIP__/32"] }] } },
            { "tag": "to-lan", "protocol": "freedom",
              "settings": { "finalRules": [
                  { "action": "allow", "ip": ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"] },
                  { "action": "block" }
              ] } },
            { "tag": "entry", "protocol": "vless",
              "settings": { "address": e.host, "port": e.vless_port, "id": e.farm_uuid, "encryption": "none", "flow": "xtls-rprx-vision", "reverse": { "tag": "reverse-in" } },
              "streamSettings": reality_client(&e.sni, &e.public_key, &e.short_id) }
        ],
        "routing": { "rules": [
            { "inboundTag": ["reverse-in"], "ip": [format!("{FARM_ADDR}/32")], "port": "30000-32767", "outboundTag": "to-farm-apps" },
            { "inboundTag": ["reverse-in"], "ip": [format!("{FARM_ADDR}/32")], "outboundTag": "to-farm" },
            { "inboundTag": ["reverse-in"], "outboundTag": "to-lan" }
        ] }
    })
}

/// The script that installs or updates Xray on a server with `config` (run there as root,
/// through [`OVER_SSH`]); it also authorizes the farm's SSH key ($PUBKEY) for later changes.
pub fn portal_script(config: &Value, vless_port: u16) -> String {
    format!(
        "VPORT='{vless_port}'\ncat > /tmp/pf-xray.json <<'PFCFGEOF'\n{}\nPFCFGEOF\n{PORTAL_APPLY}",
        serde_json::to_string_pretty(config).unwrap_or_default()
    )
}

const PORTAL_APPLY: &str = r#"
set -e
export DEBIAN_FRONTEND=noninteractive
command -v curl >/dev/null || { apt-get update -qq && apt-get install -y -qq curl; } || yum install -y -q curl
[ -x /usr/local/bin/xray ] || bash -c "$(curl -fsSL https://github.com/XTLS/Xray-install/raw/main/install-release.sh)" @ install >/dev/null
mkdir -p /usr/local/etc/xray
/usr/local/bin/xray run -test -c /tmp/pf-xray.json >/dev/null || { /usr/local/bin/xray run -test -c /tmp/pf-xray.json; exit 5; }
mv /tmp/pf-xray.json /usr/local/etc/xray/config.json
if [ -n "$PUBKEY" ]; then mkdir -p ~/.ssh; chmod 700 ~/.ssh; grep -qF "$PUBKEY" ~/.ssh/authorized_keys 2>/dev/null || echo "$PUBKEY" >> ~/.ssh/authorized_keys; chmod 600 ~/.ssh/authorized_keys; fi
systemctl enable xray >/dev/null 2>&1 || true
systemctl restart xray
sleep 2; systemctl is-active --quiet xray || { journalctl -u xray -n 20 --no-pager; exit 4; }
command -v ufw >/dev/null && ufw allow "$VPORT/tcp" >/dev/null 2>&1 || true
echo "ENTRY OK"
"#;

/// Runs a script on a server over SSH from the main computer: with a password the first time,
/// then with the farm's own key (made here, authorized there by the script through $PUBKEY).
/// Env: HOST, PORT, LOGIN, USEKEY (1 = the key); stdin: the password line (not with the key),
/// then the script.
pub const OVER_SSH: &str = r#"
set -e
K=/etc/pf/vpn/vps_key; mkdir -p /etc/pf/vpn; chmod 700 /etc/pf/vpn
command -v ssh >/dev/null || apt-get -o DPkg::Lock::Timeout=180 install -y -qq openssh-client >/dev/null
[ -f $K ] || ssh-keygen -q -t ed25519 -N '' -C pentaframe-farm -f $K
if [ "$USEKEY" != 1 ]; then
  command -v sshpass >/dev/null || apt-get -o DPkg::Lock::Timeout=180 install -y -qq sshpass >/dev/null
  IFS= read -r SSHPASS; export SSHPASS
fi
R="sh -c 'if [ \"\$(id -u)\" = 0 ]; then exec bash -s; else exec sudo -n bash -s; fi'"
O="-o StrictHostKeyChecking=accept-new -o ConnectTimeout=20 -p $PORT"
{ echo "PUBKEY='$(cat $K.pub)'"; cat; } > /tmp/pf-remote.sh.$$
trap 'rm -f /tmp/pf-remote.sh.$$' EXIT
if [ "$USEKEY" = 1 ]; then
  ssh -i $K -o BatchMode=yes $O "$LOGIN@$HOST" "$R" < /tmp/pf-remote.sh.$$
else
  sshpass -e ssh $O "$LOGIN@$HOST" "$R" < /tmp/pf-remote.sh.$$
fi
"#;

/// Xray on the farm's main computer with the bridge config (stdin), kept running.
pub const BRIDGE_UP: &str = r#"
set -e
D=/etc/pf/vpn; mkdir -p $D; chmod 700 $D
[ -x /usr/local/bin/xray ] || bash -c "$(curl -fsSL https://github.com/XTLS/Xray-install/raw/main/install-release.sh)" @ install --without-geodata >/dev/null 2>&1 || bash -c "$(curl -fsSL https://github.com/XTLS/Xray-install/raw/main/install-release.sh)" @ install >/dev/null
systemctl disable --now xray >/dev/null 2>&1 || true
LANIP=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for(i=1;i<=NF;i++) if($i=="src"){print $(i+1); exit}}')
[ -n "$LANIP" ] || LANIP=127.0.0.1
(umask 077; sed "s/__LANIP__/$LANIP/g" > $D/bridge.json)
echo "$LANIP" > /run/pf-bridge.ip
/usr/local/bin/xray run -test -c $D/bridge.json >/dev/null || { /usr/local/bin/xray run -test -c $D/bridge.json; exit 5; }
systemctl stop pf-vless-bridge 2>/dev/null || true; systemctl reset-failed pf-vless-bridge 2>/dev/null || true
systemd-run --unit=pf-vless-bridge --property=Restart=always --property=RestartSec=3 /usr/local/bin/xray run -c $D/bridge.json >/dev/null
sleep 2; systemctl is-active --quiet pf-vless-bridge || { journalctl -u pf-vless-bridge -n 20 --no-pager; exit 4; }
echo "BRIDGE OK $LANIP"
"#;

/// "up" when the bridge runs and the computer's address has not changed since it started.
pub const BRIDGE_ALIVE: &str = r#"
LANIP=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for(i=1;i<=NF;i++) if($i=="src"){print $(i+1); exit}}')
systemctl is-active --quiet pf-vless-bridge && [ "$LANIP" = "$(cat /run/pf-bridge.ip 2>/dev/null)" ] && echo up || echo down
"#;

pub const BRIDGE_DOWN: &str = r#"systemctl stop pf-vless-bridge 2>/dev/null || true; rm -f /etc/pf/vpn/bridge.json; echo down"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> EntrySettings {
        let (p, k) = reality_keys();
        EntrySettings {
            host: "198.51.100.7".into(),
            ssh_port: 22,
            login: "root".into(),
            vless_port: 443,
            sni: "ya.ru".into(),
            private_key: p,
            public_key: k,
            short_id: short_id(),
            farm_uuid: uuid4(),
            devices: vec![EntryDevice { name: "phone".into(), uuid: uuid4(), user: "anna".into(), since: 0 }],
            ..Default::default()
        }
    }

    #[test]
    fn keys_ids_and_links() {
        let u = uuid4();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
        let (p, k) = reality_keys();
        assert_eq!((p.len(), k.len()), (43, 43));
        let e = sample();
        let link = device_link(&e, &e.devices[0]);
        let o = crate::vpn::outbound_of(&link).unwrap();
        assert_eq!(o["tls"]["reality"]["public_key"], e.public_key.as_str());
        assert_eq!(o["tls"]["server_name"], "ya.ru");
    }

    #[test]
    fn portal_and_bridge() {
        let mut e = sample();
        let p = portal_config(&e).unwrap();
        assert_eq!(p["inbounds"][0]["settings"]["clients"][0]["reverse"]["tag"], "reverse-out");
        assert_eq!(p["routing"]["rules"][0]["outboundTag"], "reverse-out");
        assert_eq!(p["outbounds"][0]["protocol"], "freedom");
        let b = bridge_config(&e);
        assert_eq!(b["outbounds"][4]["settings"]["reverse"]["tag"], "reverse-in");
        assert_eq!(b["outbounds"][4]["settings"]["id"], e.farm_uuid.as_str());
        // A chain: the internet goes on to the exit server.
        e.exit_link = crate::vpn::tests::REALITY.into();
        let p = portal_config(&e).unwrap();
        assert_eq!(p["outbounds"][0]["tag"], "exit");
        assert_eq!(p["outbounds"][0]["settings"]["address"], "203.0.113.5");
        e.exit_link = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@x.org:443?type=ws&security=tls".into();
        assert!(portal_config(&e).is_err());
    }
}
