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

/// What `wg syncconf` loads: the server key and every allowed device.
pub fn server_conf(cfg: &RemoteConfig, server_private: &str, peers: &[VpnPeer]) -> String {
    let mut s = format!(
        "# Managed by pf-registry (panel: Remote access). Do not edit.\n[Interface]\nPrivateKey = {}\nListenPort = {}\n",
        server_private.trim(),
        cfg.listen_port
    );
    for p in peers {
        s.push_str(&format!("\n# {}\n[Peer]\nPublicKey = {}\nAllowedIPs = {}/32\n", p.name, p.public_key, p.ip));
    }
    s
}

/// Config for the device: import the file or scan the QR code in the WireGuard app.
pub fn client_conf(cfg: &RemoteConfig, endpoint: &str, server_public: &str, private: &str, ip: &str) -> String {
    let mut allowed = vec![format!("{}.0/24", cfg.address_prefix)];
    allowed.extend(cfg.routes.iter().cloned());
    format!(
        "[Interface]\nPrivateKey = {private}\nAddress = {ip}/32\n\n[Peer]\nPublicKey = {server_public}\nEndpoint = {endpoint}\nAllowedIPs = {}\nPersistentKeepalive = 25\n",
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
    let private =
        std::fs::read_to_string(key_path(cfg)).with_context(|| format!("{} missing: run deploy/setup-remote.sh on this control node", key_path(cfg)))?;
    let file = format!("{}/{}.wg", cfg.dir, cfg.interface);
    let tmp = format!("{file}.new");
    std::fs::write(&tmp, server_conf(cfg, &private, peers))?;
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
        let peers = vec![VpnPeer { name: "phone".into(), public_key: "PUB=".into(), ip: "10.78.0.2".into(), created_at: 0 }];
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
}
