//! Remote access from outside the home: a WireGuard entrance on the control
//! node (devices added from the panel, a QR code for phones) and an email
//! "the farm is online" when it starts and once a day.
//!
//! The WireGuard interface itself is created once by deploy/setup-remote.sh;
//! the registry only manages its peers: it writes `<dir>/<iface>.wg` and runs
//! `wg syncconf`, so adding a device never drops connected ones.

use anyhow::{bail, Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub struct RemoteConfig {
    #[serde(default = "default_iface")]
    pub interface: String,
    #[serde(default = "default_dir")]
    pub dir: String,
    /// VPN addresses: <prefix>.1 is the control node, devices get .2, .3, ...
    #[serde(default = "default_prefix")]
    pub address_prefix: String,
    #[serde(default = "default_port")]
    pub listen_port: u16,
    /// Networks a connected device reaches through the farm.
    #[serde(default = "default_routes")]
    pub routes: Vec<String>,
    /// Command that loads the peers (tests replace it with ["true"]).
    #[serde(default = "default_wg")]
    pub wg: Vec<String>,
}

fn default_iface() -> String {
    "pf-remote".into()
}
fn default_dir() -> String {
    "/etc/wireguard".into()
}
fn default_prefix() -> String {
    "10.78.0".into()
}
fn default_port() -> u16 {
    51830
}
fn default_routes() -> Vec<String> {
    vec!["10.77.0.0/24".into()]
}
fn default_wg() -> Vec<String> {
    vec!["wg".into()]
}

/// A phone or laptop allowed in through the VPN. Its private key is shown
/// once, in the QR code, and never stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VpnPeer {
    pub name: String,
    pub public_key: String,
    pub ip: String,
    pub created_at: u64,
    /// "" — WireGuard; "awg" — AmneziaWG (its own entrance, for networks that block WireGuard);
    /// "hy2" — Hysteria2.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proto: String,
    /// Hysteria2: the device's password (the server needs it; never shown again).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
}

/// AmneziaWG's disguise: junk packets before the handshake (Jc, Jmin, Jmax), junk bytes in the
/// handshake (S1, S2) and changed message types (H1–H4). The same on the farm and every device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AwgParams {
    pub jc: u32,
    pub jmin: u32,
    pub jmax: u32,
    pub s1: u32,
    pub s2: u32,
    pub h1: u32,
    pub h2: u32,
    pub h3: u32,
    pub h4: u32,
}

impl AwgParams {
    pub fn random() -> Self {
        use rand::Rng;
        let mut r = rand::thread_rng();
        let s1 = r.gen_range(15..=150);
        let mut s2 = r.gen_range(15..=150);
        if s1 + 56 == s2 {
            s2 += 1; // the two handshake messages must not end up the same length
        }
        let mut h: Vec<u32> = vec![];
        while h.len() < 4 {
            let x = r.gen_range(5..=0x7fff_ffffu32);
            if !h.contains(&x) {
                h.push(x);
            }
        }
        AwgParams { jc: r.gen_range(3..=10), jmin: 50, jmax: 1000, s1, s2, h1: h[0], h2: h[1], h3: h[2], h4: h[3] }
    }

    pub fn ok(&self) -> bool {
        let h = [self.h1, self.h2, self.h3, self.h4];
        (1..=128).contains(&self.jc)
            && self.jmin < self.jmax
            && self.jmax <= 1280
            && self.s1 + 56 != self.s2
            && h.iter().all(|x| *x >= 5)
            && h.iter().enumerate().all(|(i, x)| !h[i + 1..].contains(x))
    }

    pub fn lines(&self) -> String {
        format!(
            "Jc = {}\nJmin = {}\nJmax = {}\nS1 = {}\nS2 = {}\nH1 = {}\nH2 = {}\nH3 = {}\nH4 = {}\n",
            self.jc, self.jmin, self.jmax, self.s1, self.s2, self.h1, self.h2, self.h3, self.h4
        )
    }
}

/// The AmneziaWG entrance next to the WireGuard one: its own interface, port and addresses.
pub fn awg_cfg(wg: &RemoteConfig) -> RemoteConfig {
    RemoteConfig {
        interface: "pf-awg".into(),
        dir: if wg.dir == "/etc/wireguard" { "/etc/amnezia/amneziawg".into() } else { format!("{}/awg", wg.dir) },
        address_prefix: "10.78.1".into(),
        listen_port: wg.listen_port + 1,
        routes: wg.routes.clone(),
        wg: if wg.wg.first().is_some_and(|c| c == "wg") { vec!["awg".into()] } else { wg.wg.clone() },
    }
}

/// Is the AmneziaWG entrance set up on this computer (its key is there)?
pub fn awg_ready(wg: &RemoteConfig) -> bool {
    std::path::Path::new(&key_path(&awg_cfg(wg))).exists()
}

/// Where and how to send "the farm is online".
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Notify {
    pub email: String,
    pub smtp_host: String,
    #[serde(default = "default_smtp_port")]
    pub smtp_port: u16,
    pub smtp_user: String,
    #[serde(default)]
    pub smtp_password: String,
    /// Sender; empty means smtp_user.
    #[serde(default)]
    pub smtp_from: String,
    /// Also once a day, not only at start.
    #[serde(default = "yes")]
    pub daily: bool,
    /// Put the home's public IP address into the email (off: the farm does not even look it up).
    #[serde(default)]
    pub include_ip: bool,
    /// Switched off in Options: no emails, the settings are kept.
    #[serde(default)]
    pub off: bool,
    /// Signed in with Microsoft / Yandex instead of an app password (never shown).
    #[serde(default)]
    pub oauth: Option<crate::mailoauth::MailOAuth>,
    /// A fresh OAuth access token for this one sending (never saved).
    #[serde(skip)]
    pub access_token: String,
}

fn default_smtp_port() -> u16 {
    587
}
fn yes() -> bool {
    true
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 32 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// "home.example.org:51830" or "203.0.113.7:51830".
pub fn valid_endpoint(e: &str) -> bool {
    let Some((host, port)) = e.rsplit_once(':') else {
        return false;
    };
    !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') && port.parse::<u16>().is_ok_and(|p| p > 0)
}

pub fn valid_email(e: &str) -> bool {
    let Some((user, domain)) = e.split_once('@') else {
        return false;
    };
    !user.is_empty() && domain.contains('.') && e.len() <= 254 && !e.chars().any(|c| c.is_whitespace() || c == '<' || c == '>' || c == ',' || c == ';')
}

pub fn valid_host(h: &str) -> bool {
    !h.is_empty() && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// New X25519 key pair as WireGuard writes it: (private, public), base64.
pub fn keypair() -> (String, String) {
    let secret = x25519_dalek::StaticSecret::random_from_rng(rand::rngs::OsRng);
    let public = x25519_dalek::PublicKey::from(&secret);
    let b64 = base64::engine::general_purpose::STANDARD;
    (b64.encode(secret.to_bytes()), b64.encode(public.as_bytes()))
}

/// Public key for a WireGuard private key (base64).
pub fn public_of(private_b64: &str) -> Result<String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let raw: [u8; 32] = b64.decode(private_b64.trim())?.try_into().map_err(|_| anyhow::anyhow!("key must be 32 bytes"))?;
    let secret = x25519_dalek::StaticSecret::from(raw);
    Ok(b64.encode(x25519_dalek::PublicKey::from(&secret).as_bytes()))
}

pub fn next_ip(cfg: &RemoteConfig, peers: &[VpnPeer]) -> Option<String> {
    (2..=254u8).map(|n| format!("{}.{n}", cfg.address_prefix)).find(|ip| !peers.iter().any(|p| &p.ip == ip))
}

/// What `wg syncconf` (or `awg syncconf`) loads: the server key and every allowed device of this
/// entrance.
#[cfg(test)]
pub fn server_conf(cfg: &RemoteConfig, server_private: &str, peers: &[VpnPeer]) -> String {
    server_conf_with(cfg, server_private, peers, None)
}

pub fn server_conf_with(cfg: &RemoteConfig, server_private: &str, peers: &[VpnPeer], awg: Option<&AwgParams>) -> String {
    let mut s = format!(
        "# Managed by pf-registry (panel: Remote access). Do not edit.\n[Interface]\nPrivateKey = {}\nListenPort = {}\n{}",
        server_private.trim(),
        cfg.listen_port,
        awg.map(|a| a.lines()).unwrap_or_default()
    );
    let want = if awg.is_some() { "awg" } else { "" };
    for p in peers.iter().filter(|p| p.proto == want) {
        s.push_str(&format!("\n# {}\n[Peer]\nPublicKey = {}\nAllowedIPs = {}/32\n", p.name, p.public_key, p.ip));
    }
    s
}

/// Config for the device: import the file or scan the QR code in the WireGuard app.
#[cfg(test)]
pub fn client_conf(cfg: &RemoteConfig, endpoint: &str, server_public: &str, private: &str, ip: &str) -> String {
    client_conf_with(cfg, endpoint, server_public, private, ip, None)
}

/// With AmneziaWG's lines: the AmneziaVPN or AmneziaWG app imports the file or the QR code.
pub fn client_conf_with(cfg: &RemoteConfig, endpoint: &str, server_public: &str, private: &str, ip: &str, awg: Option<&AwgParams>) -> String {
    let mut allowed = vec![format!("{}.0/24", cfg.address_prefix)];
    allowed.extend(cfg.routes.iter().cloned());
    format!(
        "[Interface]\nPrivateKey = {private}\nAddress = {ip}/32\n{}\n[Peer]\nPublicKey = {server_public}\nEndpoint = {endpoint}\nAllowedIPs = {}\nPersistentKeepalive = 25\n",
        awg.map(|a| a.lines()).unwrap_or_default(),
        allowed.join(", ")
    )
}

pub fn qr_svg(text: &str) -> Result<String> {
    let code = qrcode::QrCode::new(text.as_bytes())?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .dark_color(qrcode::render::svg::Color("#000000"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .build())
}

fn key_path(cfg: &RemoteConfig) -> String {
    format!("{}/{}.key", cfg.dir, cfg.interface)
}

/// The control node's WireGuard public key, if setup-remote.sh has run.
pub fn server_public(cfg: &RemoteConfig) -> Option<String> {
    let k = std::fs::read_to_string(key_path(cfg)).ok()?;
    public_of(&k).ok()
}

/// Writes the peer list and loads it into the running interface.
pub async fn apply(cfg: &RemoteConfig, peers: &[VpnPeer]) -> Result<()> {
    apply_with(cfg, peers, None).await
}

pub async fn apply_with(cfg: &RemoteConfig, peers: &[VpnPeer], awg: Option<&AwgParams>) -> Result<()> {
    let private =
        std::fs::read_to_string(key_path(cfg)).with_context(|| format!("{} missing: run deploy/setup-remote.sh on this control node", key_path(cfg)))?;
    let file = format!("{}/{}.wg", cfg.dir, cfg.interface);
    let tmp = format!("{file}.new");
    std::fs::write(&tmp, server_conf_with(cfg, &private, peers, awg))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, &file)?;
    let (cmd, pre) = cfg.wg.split_first().context("remote.wg is empty")?;
    let st = tokio::process::Command::new(cmd).args(pre).args(["syncconf", &cfg.interface, &file]).status().await.with_context(|| format!("running {cmd}"))?;
    if !st.success() {
        bail!("wg syncconf failed: {st}");
    }
    Ok(())
}

/// Sends one email. Port 465: TLS from the start; anything else: STARTTLS.
pub async fn send_mail(n: &Notify, subject: &str, body: &str) -> Result<()> {
    use lettre::message::header::ContentType;
    use lettre::transport::smtp::authentication::Credentials;
    use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
    if n.smtp_password.is_empty() && n.access_token.is_empty() {
        anyhow::bail!("no mailbox password saved: enter the app password (not your normal password) and save the mail settings");
    }
    let from = if n.smtp_from.is_empty() { &n.smtp_user } else { &n.smtp_from };
    let msg = Message::builder()
        .from(format!("PENTAFRAME <{from}>").parse().context("sender address")?)
        .to(n.email.parse().context("recipient address")?)
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(body.to_string())?;
    let builder = if n.smtp_port == 465 {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&n.smtp_host)?
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&n.smtp_host)?
    };
    let builder = if n.access_token.is_empty() {
        builder.credentials(Credentials::new(n.smtp_user.clone(), n.smtp_password.clone()))
    } else {
        builder
            .credentials(Credentials::new(n.smtp_user.clone(), n.access_token.clone()))
            .authentication(vec![lettre::transport::smtp::authentication::Mechanism::Xoauth2])
    };
    let mailer = builder.port(n.smtp_port).timeout(Some(std::time::Duration::from_secs(30))).build();
    if let Err(e) = mailer.send(msg).await {
        let m = format!("{e:#}");
        // Gmail, Yandex, Mail.ru and others refuse the normal password over SMTP.
        if m.contains("534") || m.contains("535") || m.contains("Application-specific") {
            anyhow::bail!(
                "the mail service refused the password: it needs an app password, not your normal one. Gmail: myaccount.google.com/apppasswords (two-step sign-in on); Yandex: id.yandex.ru → Security → App passwords → Mail; Mail.ru: Security → Passwords for apps. Login: the full address / сервис почты не принял пароль: нужен пароль приложения, а не обычный. Gmail: myaccount.google.com/apppasswords (с включённой двухэтапной проверкой); Яндекс: id.yandex.ru → Безопасность → Пароли приложений → Почта; Mail.ru: Безопасность → Пароли для внешних приложений. Логин — адрес целиком. ({m})"
            );
        }
        return Err(e).context("SMTP");
    }
    Ok(())
}

/// The farm's address on the internet (for the email), via a public echo service.
pub async fn public_ip() -> Option<String> {
    let c = reqwest::Client::builder().timeout(std::time::Duration::from_secs(10)).build().ok()?;
    let ip = c.get("https://api.ipify.org").send().await.ok()?.text().await.ok()?;
    let ip = ip.trim().to_string();
    ip.parse::<std::net::IpAddr>().is_ok().then_some(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> RemoteConfig {
        toml::from_str("").unwrap()
    }

    #[test]
    fn keys_match() {
        let (private, public) = keypair();
        assert_eq!(public_of(&private).unwrap(), public);
        assert_eq!(public.len(), 44);
    }

    #[test]
    fn configs() {
        let c = cfg();
        let peers = vec![VpnPeer {
            name: "phone".into(),
            public_key: "PUB=".into(),
            ip: "10.78.0.2".into(),
            created_at: 0,
            proto: String::new(),
            secret: String::new(),
        }];
        let s = server_conf(&c, "PRIV=\n", &peers);
        assert!(s.contains("PrivateKey = PRIV=\nListenPort = 51830"));
        assert!(s.contains("PublicKey = PUB=\nAllowedIPs = 10.78.0.2/32"));
        assert_eq!(next_ip(&c, &peers).as_deref(), Some("10.78.0.3"));
        let cl = client_conf(&c, "home.example.org:51830", "SRV=", "CLI=", "10.78.0.3");
        assert!(cl.contains("Endpoint = home.example.org:51830"));
        assert!(cl.contains("AllowedIPs = 10.78.0.0/24, 10.77.0.0/24"));
        assert!(qr_svg(&cl).unwrap().starts_with("<?xml"));
    }

    #[test]
    fn validation() {
        assert!(valid_endpoint("home.example.org:51830"));
        assert!(valid_endpoint("203.0.113.7:51830"));
        assert!(!valid_endpoint("evil\nEndpoint = x:1"));
        assert!(!valid_endpoint("host"));
        assert!(valid_email("me@example.org"));
        assert!(!valid_email("a@b.c, other@x.y"));
        assert!(valid_name("my-phone"));
        assert!(!valid_name("My Phone"));
    }

    #[test]
    fn amneziawg_lines() {
        for _ in 0..200 {
            assert!(AwgParams::random().ok());
        }
        let p = AwgParams { jc: 4, jmin: 50, jmax: 1000, s1: 20, s2: 76, h1: 5, h2: 6, h3: 7, h4: 8 };
        assert!(!p.ok(), "S1 + 56 = S2 makes the two handshakes the same length");
        let p = AwgParams { s2: 77, ..p };
        assert!(p.ok());
        let c = toml::from_str::<RemoteConfig>("").unwrap();
        let a = awg_cfg(&c);
        assert_eq!((a.interface.as_str(), a.listen_port, a.address_prefix.as_str()), ("pf-awg", 51831, "10.78.1"));
        let peers = vec![
            VpnPeer { name: "phone".into(), public_key: "P1=".into(), ip: "10.78.0.2".into(), created_at: 0, proto: String::new(), secret: String::new() },
            VpnPeer { name: "laptop".into(), public_key: "P2=".into(), ip: "10.78.1.2".into(), created_at: 0, proto: "awg".into(), secret: String::new() },
        ];
        let srv = server_conf_with(&a, "K=", &peers, Some(&p));
        assert!(srv.contains("Jc = 4\nJmin = 50") && srv.contains("H4 = 8") && srv.contains("P2=") && !srv.contains("P1="), "{srv}");
        let wg = server_conf_with(&c, "K=", &peers, None);
        assert!(wg.contains("P1=") && !wg.contains("P2=") && !wg.contains("Jc"), "{wg}");
        let cl = client_conf_with(&a, "home.example.org:51831", "S=", "C=", "10.78.1.2", Some(&p));
        assert!(cl.contains("Address = 10.78.1.2/32\nJc = 4") && cl.contains("Endpoint = home.example.org:51831"), "{cl}");
    }
}
