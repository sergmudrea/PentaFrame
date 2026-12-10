//! Remote access: VPN devices, "farm is online" mail, alerts (moved from main.rs).

use crate::*;

// ---------- remote access: VPN devices and "farm is online" email ----------

#[derive(serde::Serialize)]
pub(crate) struct RemoteView {
    /// The WireGuard entrance exists on this control node (setup-remote.sh ran).
    enabled: bool,
    endpoint: Option<String>,
    listen_port: Option<u16>,
    peers: Vec<RemotePeerView>,
    notify: Option<NotifyView>,
    last_notify: Option<u64>,
    /// The AmneziaWG entrance (for networks that block WireGuard): set up, and its port.
    awg: bool,
    awg_port: Option<u16>,
    /// The Hysteria2 entrance (for networks that block both): set up, and its port.
    hy2: bool,
    hy2_port: Option<u16>,
}

#[derive(serde::Serialize)]
pub(crate) struct RemotePeerView {
    name: String,
    ip: String,
    created_at: u64,
    proto: String,
}

#[derive(serde::Serialize)]
pub(crate) struct NotifyView {
    email: String,
    smtp_host: String,
    smtp_port: u16,
    smtp_user: String,
    smtp_from: String,
    /// The password itself never leaves the registry.
    password_set: bool,
    /// "microsoft" / "yandex" when signed in with OAuth.
    oauth: String,
    daily: bool,
}

pub(crate) async fn get_remote(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<RemoteView> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    let rc = st.remote_cfg();
    let enabled = rc.as_ref().is_some_and(|c| remote::server_public(c).is_some());
    Ok(Json(RemoteView {
        enabled,
        endpoint: s.remote_endpoint,
        listen_port: rc.as_ref().map(|c| c.listen_port),
        peers: s
            .vpn_peers
            .iter()
            .map(|p| RemotePeerView { name: p.name.clone(), ip: p.ip.clone(), created_at: p.created_at, proto: p.proto.clone() })
            .collect(),
        awg: s.awg.is_some() && rc.as_ref().is_some_and(remote::awg_ready),
        awg_port: rc.as_ref().map(|c| c.listen_port + 1),
        hy2: s.hy2.is_some(),
        hy2_port: rc.as_ref().map(|c| hy2::port_for(c.listen_port)),
        notify: s.notify.map(|n| NotifyView {
            password_set: !n.smtp_password.is_empty() || n.oauth.is_some(),
            oauth: n.oauth.as_ref().map(|o| o.provider.clone()).unwrap_or_default(),
            email: n.email,
            smtp_host: n.smtp_host,
            smtp_port: n.smtp_port,
            smtp_user: n.smtp_user,
            smtp_from: n.smtp_from,
            daily: n.daily,
        }),
        last_notify: *st.last_notify.lock().unwrap(),
    }))
}

#[derive(Deserialize)]
pub(crate) struct EndpointReq {
    endpoint: String,
}

pub(crate) async fn set_remote_endpoint(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<EndpointReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let e = r.endpoint.trim();
    // Empty: the address is forgotten (a wrong one can be taken back).
    if !e.is_empty() && !remote::valid_endpoint(e) {
        return Err(err(StatusCode::BAD_REQUEST, "address like home.example.org:51830 or 203.0.113.7:51830"));
    }
    let mut s = st.settings.read().unwrap().clone();
    s.remote_endpoint = (!e.is_empty()).then(|| e.to_string());
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct PeerReq {
    name: String,
    /// "" or "wg": WireGuard; "awg": AmneziaWG; "hy2": Hysteria2.
    #[serde(default)]
    proto: String,
}

/// "Switch on AmneziaWG": a second entrance on the next port, for networks that block WireGuard.
pub(crate) async fn enable_awg(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let base = st.remote_cfg().ok_or_else(|| err(StatusCode::CONFLICT, "switch the WireGuard entrance on first (Access → VPN)"))?;
    let custom = std::env::var("PF_AWG_SETUP").unwrap_or_default();
    let script =
        [custom.as_str(), "/opt/pentaframe/deploy/setup-awg.sh", "deploy/setup-awg.sh"].into_iter().find(|p| !p.is_empty() && std::path::Path::new(p).exists());
    let Some(script) = script else { return Err(err(StatusCode::CONFLICT, "setup-awg.sh is not on this computer: update the farm")) };
    let mut s = st.settings.read().unwrap().clone();
    let p = s.awg.clone().filter(|p| p.ok()).unwrap_or_else(remote::AwgParams::random);
    let cfg = remote::awg_cfg(&base);
    let args = format!(
        "PORT={} VPN_NET={} JC={} JMIN={} JMAX={} S1={} S2={} H1={} H2={} H3={} H4={}",
        cfg.listen_port, cfg.address_prefix, p.jc, p.jmin, p.jmax, p.s1, p.s2, p.h1, p.h2, p.h3, p.h4
    );
    let (code, out) =
        brain::run(&st.cfg.brain, &format!("sh {script} {args} 2>&1"), None).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("AmneziaWG setup failed (exit {code}): {}", brain::tail(&out, 1500))));
    }
    s.awg = Some(p.clone());
    apply_peers(&st, &cfg, &s.vpn_peers, Some(&p)).await?;
    st.save_settings(s)?;
    tracing::warn!(port = cfg.listen_port, "AmneziaWG entrance switched on");
    Ok(Json(serde_json::json!({ "log": brain::tail(&out, 3000), "port": cfg.listen_port })))
}

/// "Switch on Hysteria2": a third entrance (QUIC, looks like HTTP/3) for networks that
/// block WireGuard and AmneziaWG too.
pub(crate) async fn enable_hy2(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let base = st.remote_cfg().ok_or_else(|| err(StatusCode::CONFLICT, "switch the WireGuard entrance on first (Access → VPN)"))?;
    let custom = std::env::var("PF_HY2_SETUP").unwrap_or_default();
    let script =
        [custom.as_str(), "/opt/pentaframe/deploy/setup-hy2.sh", "deploy/setup-hy2.sh"].into_iter().find(|p| !p.is_empty() && std::path::Path::new(p).exists());
    let Some(script) = script else { return Err(err(StatusCode::CONFLICT, "setup-hy2.sh is not on this computer: update the farm")) };
    let (port, dir) = (hy2::port_for(base.listen_port), hy2::dir_for(&base.dir));
    let args = format!("PORT={port} DIR={dir} SBV={}", vpn::SINGBOX_VERSION);
    let (code, out) =
        brain::run(&st.cfg.brain, &format!("sh {script} {args} 2>&1"), None).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    let pin = hy2::pin_of(&out);
    let Some(pin) = pin.filter(|_| code == 0) else {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("Hysteria2 setup failed (exit {code}): {}", brain::tail(&out, 1500))));
    };
    let mut s = st.settings.read().unwrap().clone();
    let obfs = s.hy2.as_ref().map(|h| h.obfs.clone()).unwrap_or_else(hy2::random_secret);
    s.hy2 = Some(hy2::Hy2Settings { port, obfs, pin });
    apply_hy2(&st, &base, &s).await?;
    st.save_settings(s)?;
    tracing::warn!(port, "Hysteria2 entrance switched on");
    Ok(Json(serde_json::json!({ "log": brain::tail(&out, 3000), "port": port })))
}

/// Writes the Hysteria2 server's config (every Hysteria2 device) and restarts it.
pub(crate) async fn apply_hy2(st: &AppState, cfg: &remote::RemoteConfig, s: &settings::Settings) -> Result<(), AppError> {
    let Some(h) = &s.hy2 else { return Ok(()) };
    let dir = hy2::dir_for(&cfg.dir);
    let users: Vec<(String, String)> = s.vpn_peers.iter().filter(|p| p.proto == "hy2").map(|p| (p.name.clone(), p.secret.clone())).collect();
    let conf = serde_json::to_string_pretty(&hy2::server_config(h, &dir, &users, &cfg.routes)).unwrap_or_default();
    // Through the brain runner (root, outside the registry's read-only /etc): the config on stdin.
    let reload = std::env::var("PF_HY2_RELOAD").unwrap_or_else(|_| "systemctl enable pf-hy2 >/dev/null 2>&1; systemctl restart pf-hy2".into());
    let script = format!("set -e; umask 077; mkdir -p '{dir}'; cat > '{dir}/config.json.new'; mv '{dir}/config.json.new' '{dir}/config.json'; {reload}");
    let (code, out) = brain::run(&st.cfg.brain, &script, Some(&conf)).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the Hysteria2 entrance did not restart: {}", brain::tail(&out, 800))));
    }
    Ok(())
}

/// Writes an entrance's peer list and loads it into the running interface. Through the brain
/// runner (root, outside the registry's sandbox, where /etc is read-only apart from
/// /etc/wireguard): the AmneziaWG folder is not writable from the registry itself.
pub(crate) async fn apply_peers(st: &AppState, cfg: &remote::RemoteConfig, peers: &[remote::VpnPeer], awg: Option<&remote::AwgParams>) -> Result<(), AppError> {
    let private = std::fs::read_to_string(remote::key_path(cfg))
        .map_err(|e| AppError(StatusCode::CONFLICT, format!("{}: {e} (run deploy/setup-remote.sh on this control node)", remote::key_path(cfg))))?;
    let conf = remote::server_conf_with(cfg, &private, peers, awg);
    let file = format!("{}/{}.wg", cfg.dir, cfg.interface);
    let wg = cfg.wg.join(" ");
    let script = format!("set -e; umask 077; cat > '{file}.new'; mv '{file}.new' '{file}'; {wg} syncconf {} '{file}'", cfg.interface);
    let (code, out) = brain::run(&st.cfg.brain, &script, Some(&conf)).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the VPN entrance did not take the devices: {}", brain::tail(&out, 600))));
    }
    Ok(())
}

/// The port of an "address:port" moved to the AmneziaWG entrance's.
fn awg_endpoint(endpoint: &str, port: u16) -> String {
    match endpoint.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => format!("{h}:{port}"),
        _ => format!("{endpoint}:{port}"),
    }
}

#[derive(serde::Serialize)]
pub(crate) struct NewPeer {
    name: String,
    ip: String,
    /// Shown once: the device's private key is not kept anywhere on the farm.
    config: String,
    qr_svg: String,
}

/// "Switch VPN on" in the panel: sets up the WireGuard entrance on this control node.
#[derive(Deserialize)]
pub(crate) struct Node2faReq {
    /// "" (the farm's level), "off", "risky" or "all".
    level: String,
}

/// A computer's own level of the 2FA code in Telegram.
pub(crate) async fn set_node_2fa(
    State(st): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<Node2faReq>,
) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if !["", "off", "risky", "all"].contains(&r.level.as_str()) {
        return Err(err(StatusCode::BAD_REQUEST, "level: off, risky, all, or empty for the farm's"));
    }
    let name = st.db.lock().unwrap().by_id(&id)?.map(|n| n.name).ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    let mut s = st.settings.read().unwrap().clone();
    if r.level.is_empty() {
        s.tg_2fa_nodes.remove(&name);
    } else {
        s.tg_2fa_nodes.insert(name.clone(), r.level.clone());
    }
    st.save_settings(s)?;
    tracing::info!(node = %name, level = %r.level, "2FA level in Telegram for one computer");
    Ok(StatusCode::NO_CONTENT)
}

/// The VPN entrance off: its keys and devices are kept, "Switch on" brings it back.
pub(crate) async fn disable_vpn(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let (code, out) = brain::run(
        &st.cfg.brain,
        "systemctl disable --now wg-quick@pf-remote 2>&1 || ip link del pf-remote 2>&1; systemctl disable --now pf-awg 2>/dev/null; systemctl disable --now pf-hy2 2>/dev/null; true",
        None,
    )
    .await
    .map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    tracing::warn!(code, "VPN entrance switched off from the panel");
    Ok(Json(serde_json::json!({ "output": out })))
}

#[derive(Deserialize)]
pub(crate) struct SwitchReq {
    on: bool,
    #[serde(default)]
    value: String,
}

/// One switch for things that are kept but paused: the "farm is online" email, the
/// Telegram bot, shared storage (off: back to local disks), the AI's step approval.
pub(crate) async fn switch_api(
    State(st): State<Shared>,
    Path(what): Path<String>,
    headers: HeaderMap,
    Json(r): Json<SwitchReq>,
) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    match what.as_str() {
        "notify" => {
            let n = s.notify.as_mut().ok_or_else(|| err(StatusCode::CONFLICT, "set the email first: Access → \"Farm is online\" email"))?;
            n.off = !r.on;
        }
        "telegram" => {
            let t = s
                .telegram
                .as_mut()
                .filter(|t| !t.token.is_empty())
                .ok_or_else(|| err(StatusCode::CONFLICT, "connect the bot first: Console → Connect a bot"))?;
            t.off = !r.on;
        }
        "storage" => {
            if r.on {
                return Err(err(StatusCode::CONFLICT, "pick the NAS in Settings → Farm → storage"));
            }
            s.storage_device = None;
        }
        "policy" => {
            if !["safe_auto", "ask_all", "auto_all"].contains(&r.value.as_str()) {
                return Err(err(StatusCode::BAD_REQUEST, "policy: safe_auto, ask_all or auto_all"));
            }
            let mut b = s.brain.clone().unwrap_or_default();
            b.policy = r.value.clone();
            s.brain = Some(b);
        }
        "tg2fa" => {
            if !["all", "risky", "off"].contains(&r.value.as_str()) {
                return Err(err(StatusCode::BAD_REQUEST, "2FA in Telegram: all, risky or off"));
            }
            s.tg_2fa = r.value.clone();
        }
        _ => return Err(err(StatusCode::NOT_FOUND, "switches: notify, telegram, storage, policy, tg2fa")),
    }
    st.save_settings(s)?;
    tracing::info!(what, on = r.on, value = %r.value, "switched from Options");
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn enable_vpn(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let script = ["/opt/pentaframe/deploy/setup-remote.sh", "deploy/setup-remote.sh"].into_iter().find(|p| std::path::Path::new(p).exists());
    let Some(script) = script else { return Err(err(StatusCode::CONFLICT, "setup-remote.sh is not on this computer")) };
    let (code, out) = brain::run(&st.cfg.brain, &format!("sh {script} 2>&1"), None).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("VPN setup failed (exit {code}): {}", brain::tail(&out, 1500))));
    }
    Ok(Json(serde_json::json!({ "log": brain::tail(&out, 3000) })))
}

pub(crate) async fn add_vpn_peer(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<PeerReq>) -> ApiResult<NewPeer> {
    require_admin(&st, &headers)?;
    let rc = st.remote_cfg();
    let cfg = rc.as_ref().ok_or_else(|| err(StatusCode::CONFLICT, "VPN is off: switch it on in Access first"))?;
    let server_pub =
        remote::server_public(cfg).ok_or_else(|| err(StatusCode::CONFLICT, "no WireGuard key on this control node: run deploy/setup-remote.sh"))?;
    if !remote::valid_name(&r.name) {
        return Err(err(StatusCode::BAD_REQUEST, "device name: lowercase letters, digits and '-'"));
    }
    let mut s = st.settings.read().unwrap().clone();
    let endpoint = s.remote_endpoint.clone().ok_or_else(|| err(StatusCode::CONFLICT, "set the farm's internet address first"))?;
    if s.vpn_peers.iter().any(|p| p.name == r.name) {
        return Err(err(StatusCode::CONFLICT, "a device with this name exists"));
    }
    if matches!(r.proto.as_str(), "hy2" | "hysteria2") {
        let h = s.hy2.clone().ok_or_else(|| err(StatusCode::CONFLICT, "switch Hysteria2 on first (Access → VPN)"))?;
        let secret = hy2::random_secret();
        s.vpn_peers.push(remote::VpnPeer {
            name: r.name.clone(),
            public_key: String::new(),
            ip: String::new(),
            created_at: now(),
            proto: "hy2".into(),
            secret: secret.clone(),
        });
        apply_hy2(&st, cfg, &s).await?;
        st.save_settings(s)?;
        let config = hy2::device_link(&h, &endpoint, &secret, &r.name);
        let qr_svg = remote::qr_svg(&config).map_err(AppError::from)?;
        tracing::info!(device = %r.name, "Hysteria2 device added");
        return Ok(Json(NewPeer { name: r.name, ip: String::new(), config, qr_svg }));
    }
    let awg = matches!(r.proto.as_str(), "awg" | "amneziawg");
    let params = if awg { Some(s.awg.clone().ok_or_else(|| err(StatusCode::CONFLICT, "switch AmneziaWG on first (Access → VPN)"))?) } else { None };
    let acfg = remote::awg_cfg(cfg);
    let (cfg, server_pub, endpoint) = if awg {
        let pubk =
            remote::server_public(&acfg).ok_or_else(|| err(StatusCode::CONFLICT, "AmneziaWG is not set up on this computer: switch it on in Access → VPN"))?;
        (&acfg, pubk, awg_endpoint(&endpoint, acfg.listen_port))
    } else {
        (cfg, server_pub, endpoint)
    };
    let proto = if awg { "awg" } else { "" };
    let mine: Vec<remote::VpnPeer> = s.vpn_peers.iter().filter(|p| p.proto == proto).cloned().collect();
    let ip = remote::next_ip(cfg, &mine).ok_or_else(|| err(StatusCode::CONFLICT, "no free VPN addresses"))?;
    let (private, public) = remote::keypair();
    s.vpn_peers.push(remote::VpnPeer {
        name: r.name.clone(),
        public_key: public,
        ip: ip.clone(),
        created_at: now(),
        proto: proto.into(),
        secret: String::new(),
    });
    apply_peers(&st, cfg, &s.vpn_peers, params.as_ref()).await?;
    st.save_settings(s)?;
    let config = remote::client_conf_with(cfg, &endpoint, &server_pub, &private, &ip, params.as_ref());
    let qr_svg = remote::qr_svg(&config).map_err(AppError::from)?;
    tracing::info!(device = %r.name, %ip, "VPN device added");
    Ok(Json(NewPeer { name: r.name, ip, config, qr_svg }))
}

pub(crate) async fn remove_vpn_peer(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let rc = st.remote_cfg();
    let cfg = rc.as_ref().ok_or_else(|| err(StatusCode::CONFLICT, "remote access is off"))?;
    let mut s = st.settings.read().unwrap().clone();
    let Some(gone) = s.vpn_peers.iter().find(|p| p.name == name).cloned() else {
        return Err(err(StatusCode::NOT_FOUND, "no such device"));
    };
    s.vpn_peers.retain(|p| p.name != name);
    if gone.proto == "hy2" {
        apply_hy2(&st, cfg, &s).await?;
    } else if gone.proto == "awg" {
        apply_peers(&st, &remote::awg_cfg(cfg), &s.vpn_peers, s.awg.as_ref()).await?;
    } else {
        apply_peers(&st, cfg, &s.vpn_peers, None).await?;
    }
    st.save_settings(s)?;
    tracing::info!(device = %name, "VPN device removed: it can no longer connect");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct NotifyReq {
    email: String,
    smtp_host: String,
    #[serde(default = "default_smtp_port")]
    smtp_port: u16,
    smtp_user: String,
    /// Empty keeps the stored password.
    #[serde(default)]
    smtp_password: String,
    #[serde(default)]
    smtp_from: String,
    #[serde(default = "yes_default")]
    daily: bool,
    #[serde(default)]
    include_ip: bool,
}
pub(crate) fn default_smtp_port() -> u16 {
    587
}
pub(crate) fn yes_default() -> bool {
    true
}

pub(crate) async fn set_notify(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NotifyReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    if r.email.trim().is_empty() {
        s.notify = None; // turned off
        st.save_settings(s)?;
        return Ok(StatusCode::NO_CONTENT);
    }
    let from_ok = r.smtp_from.is_empty() || remote::valid_email(r.smtp_from.trim());
    if !remote::valid_email(r.email.trim()) || !remote::valid_host(r.smtp_host.trim()) || !from_ok || r.smtp_user.trim().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "check the email, SMTP server and login"));
    }
    let password = if r.smtp_password.is_empty() { s.notify.as_ref().map(|n| n.smtp_password.clone()).unwrap_or_default() } else { r.smtp_password.clone() };
    // A new password replaces the OAuth sign-in; without one the sign-in stays.
    let oauth = if r.smtp_password.is_empty() { s.notify.as_ref().and_then(|n| n.oauth.clone()) } else { None };
    s.notify = Some(remote::Notify {
        email: r.email.trim().into(),
        smtp_host: r.smtp_host.trim().into(),
        smtp_port: r.smtp_port,
        smtp_user: r.smtp_user.trim().into(),
        smtp_password: password,
        smtp_from: r.smtp_from.trim().into(),
        daily: r.daily,
        include_ip: r.include_ip,
        off: false,
        oauth,
        access_token: String::new(),
    });
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn test_notify(State(st): State<Shared>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let n = st.settings.read().unwrap().notify.clone().ok_or_else(|| err(StatusCode::CONFLICT, "set the email first"))?;
    let (subject, body) = status_mail(&st, ("test email", "проверочное письмо")).await;
    mailoauth::send(&st, &n, &subject, &body).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

/// "The farm is online": address, nodes, how to get in — in English and Russian.
pub(crate) async fn status_mail(st: &AppState, reason: (&str, &str)) -> (String, String) {
    let include_ip = st.settings.read().unwrap().notify.as_ref().is_some_and(|n| n.include_ip);
    let ip = if include_ip { remote::public_ip().await } else { None };
    let farm_id = {
        let mut s = st.settings.read().unwrap().clone();
        if s.farm_id.is_empty() {
            s.farm_id = format!("PF-{:08X}", rand::random::<u32>());
            let id = s.farm_id.clone();
            let _ = st.save_settings(s);
            id
        } else {
            s.farm_id
        }
    };
    let rustdesk: Vec<String> = st
        .db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .iter()
        .filter(|n| n.control_actual && !n.passport.rustdesk_id.is_empty())
        .map(|n| format!("{} {}", n.name, n.passport.rustdesk_id))
        .collect();
    let rustdesk = if rustdesk.is_empty() { "—".to_string() } else { rustdesk.join(", ") };
    let (nodes, active, controls) = {
        let rows = st.db.lock().unwrap().list().unwrap_or_default();
        let live: Vec<_> = rows.iter().filter(|n| n.status != NodeStatus::Retired).collect();
        let active = live.iter().filter(|n| n.status == NodeStatus::Active).count();
        let controls: Vec<String> = live.iter().filter(|n| n.control_actual).map(|n| n.name.clone()).collect();
        (live.len(), active, controls)
    };
    let s = st.settings.read().unwrap().clone();
    let endpoint = s.remote_endpoint.unwrap_or_else(|| "—".into());
    let panel = st.election.url.clone().unwrap_or_else(|| format!("{}://<control-node>:{}", st.cfg.scheme(), st.cfg.port()));
    let ip = ip.unwrap_or_else(|| "not sent (Access → email → include the address) / не отправляется".into());
    let controls = if controls.is_empty() { "—".into() } else { controls.join(", ") };
    let peers = s.vpn_peers.len();
    let subject = format!("PENTAFRAME: farm online / ферма в сети ({active}/{nodes})");
    let body = format!(
        "PENTAFRAME farm is online ({en}).\n\n\
         Farm: {farm_id}\n\
         Time (UTC, unix): {t}\n\
         RustDesk ID (control computers): {rustdesk}\n\
         Home public address: {ip}\n\
         VPN entrance (WireGuard): {endpoint}\n\
         Nodes up: {active} of {nodes}\n\
         Control nodes: {controls}\n\
         VPN devices: {peers}\n\n\
         To get in: turn on the PENTAFRAME VPN on your phone or laptop, open {panel}\n\
         and sign in with the token and your 2FA code.\n\n\
         ---\n\n\
         Ферма PENTAFRAME в сети ({ru}).\n\n\
         Ферма: {farm_id}\n\
         Время (UTC, unix): {t}\n\
         RustDesk ID (управляющие компьютеры): {rustdesk}\n\
         Внешний адрес дома: {ip}\n\
         Вход VPN (WireGuard): {endpoint}\n\
         Узлы: {active} работают из {nodes}\n\
         Главные узлы: {controls}\n\
         VPN-устройств: {peers}\n\n\
         Как зайти: включи VPN «PENTAFRAME» на телефоне или ноутбуке, открой {panel}\n\
         и войди с токеном и кодом 2FA.\n",
        en = reason.0,
        ru = reason.1,
        t = now(),
    );
    (subject, body)
}

/// Leader only: one email after start, then once a day if asked.
/// Starts scheduled brain tasks on the leader; the answer goes to Telegram.
pub(crate) async fn schedule_loop(st: Shared) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
    loop {
        tick.tick().await;
        if !st.election.is_leader() {
            continue;
        }
        let mut set = st.settings.read().unwrap().clone();
        let Some(mut b) = set.brain.clone() else { continue };
        let t = now();
        let mut started = vec![];
        for (i, x) in b.schedules.iter_mut().enumerate() {
            let Some(slot) = x.due(t, b.tz_offset_min) else { continue };
            x.last_run = slot.max(if x.every_hours > 0 { t } else { slot });
            started.push((i, x.goal.clone(), if x.lang.is_empty() { "en".to_string() } else { x.lang.clone() }));
        }
        if started.is_empty() {
            continue;
        }
        set.brain = Some(b);
        if let Err(e) = st.save_settings(set) {
            tracing::error!("schedule: {e:#}");
            continue;
        }
        for (i, goal, lang) in started {
            match brain_start(&st, &goal, &lang, &format!("schedule:{}", i + 1), "", false) {
                Ok(id) => {
                    tracing::info!(task = %id, "scheduled task started");
                    let st2 = st.clone();
                    tokio::spawn(async move {
                        if let Some(task) = brain_wait(&st2, &id, 6 * 3600).await {
                            let head = if task.lang == "ru" { "⏰ Задача по расписанию" } else { "⏰ Scheduled task" };
                            alert(st2.clone(), format!("{head}: {}\n\n{}", task.goal, brain_reply(&task))).await;
                        }
                    });
                }
                Err(AppError(_, e)) => tracing::warn!("scheduled task not started: {e}"),
            }
        }
    }
}

/// Laptops are the farm's UPS: say when mains power goes, comes back, or runs low.
pub(crate) fn power_alert(node: &str, prev: Option<Battery>, now: Battery) -> Option<String> {
    let prev = prev?;
    let p = now.percent;
    if prev.on_ac && !now.on_ac {
        Some(format!("🔌 PENTAFRAME: power lost at {node}, on battery {p}% / пропало питание у {node}, батарея {p}%"))
    } else if !prev.on_ac && now.on_ac {
        Some(format!("🔌 PENTAFRAME: power is back at {node} / питание у {node} вернулось"))
    } else if !now.on_ac && p <= 15 && prev.percent > 15 {
        Some(format!("🪫 PENTAFRAME: {node} battery low, {p}% / у {node} садится батарея, {p}%"))
    } else {
        None
    }
}

/// The alert when programs wait because no computer has room: what waits, what is
/// short (memory or processor) and how to get more. None when nothing is short.
pub(crate) fn room_alert(waiting: &[(String, String)]) -> Option<String> {
    if waiting.is_empty() {
        return None;
    }
    let all = waiting.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>().join(" ");
    let mem = all.contains("Insufficient memory");
    let cpu = all.contains("Insufficient cpu");
    let names: Vec<&str> = waiting.iter().map(|(n, _)| n.as_str()).collect();
    let short_ru = match (mem, cpu) {
        (true, true) => "памяти и процессора",
        (true, false) => "оперативной памяти",
        (false, true) => "процессора",
        _ => "",
    };
    let short_en = match (mem, cpu) {
        (true, true) => "memory and processor",
        (true, false) => "memory (RAM)",
        (false, true) => "processor",
        _ => "",
    };
    let (short_ru, short_en) = if short_ru.is_empty() {
        ("нет подходящего компьютера".to_string(), "no computer fits".to_string())
    } else {
        (format!("не хватает {short_ru}"), format!("not enough {short_en}"))
    };
    Some(format!(
        "🧱 PENTAFRAME: {} ждёт: {short_ru}. Нужно больше RAM: добавь память этому компьютеру (виртуалка: выключить → Настройки → Система → Память), подключи ещё компьютер или убери ненужное (/apps, /remove имя).\n{} is waiting: {short_en}. Add RAM (a VM: power off → Settings → System → Memory), plug in another computer or remove something.",
        names.join(", "),
        names.join(", ")
    ))
}

/// Every 2 minutes: programs that cannot start for lack of room → one alert asking for
/// more RAM (again only when the waiting list changes, at most hourly for the same list).
pub(crate) async fn room_loop(st: Shared) {
    let mut last: (Vec<String>, u64) = (vec![], 0);
    let mut seen_since: u64 = 0;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(120)).await;
        if !st.election.is_leader() || st.cfg.standalone || st.kube.dry_run() {
            continue;
        }
        let waiting = st.kube.waiting_for_room().await;
        if waiting.is_empty() {
            seen_since = 0;
            last.0.clear();
            continue;
        }
        // Give the farm a moment (an image downloads, a sleeping computer wakes).
        if seen_since == 0 {
            seen_since = now();
            continue;
        }
        let names: Vec<String> = waiting.iter().map(|(n, _)| n.clone()).collect();
        if names == last.0 && now() < last.1 + 3600 {
            continue;
        }
        if let Some(text) = room_alert(&waiting) {
            tracing::warn!("{text}");
            alert(st.clone(), text).await;
            last = (names, now());
        }
    }
}

/// The advertised address was fixed at install ("https://192.168.1.10:7700"). A laptop or a
/// VM that moved to another network (a hotel, another router) no longer has that address:
/// the other replicas and this one's own panel would forward to nowhere. If the address is
/// not one of this computer's any more, advertise the current one.
pub(crate) fn current_advertise(url: &str, mine: &[String]) -> String {
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else { return url.to_string() };
    let host = rest.split([':', '/']).next().unwrap_or("");
    // A name (DDNS) or loopback stays as written; only a LAN address that left is replaced.
    let is_ip = host.parse::<std::net::Ipv4Addr>().is_ok_and(|a| !a.is_loopback());
    let now = mine.iter().find(|a| *a != "127.0.0.1" && !a.starts_with("10.42.") && !a.starts_with("10.43."));
    match now {
        Some(ip) if is_ip && !mine.iter().any(|a| a == host) => {
            tracing::warn!(old = host, new = %ip, "this computer moved to another network: advertising its current address");
            url.replacen(host, ip, 1)
        }
        _ => url.to_string(),
    }
}

pub(crate) fn reset_2fa_flag(db_path: &str) -> std::path::PathBuf {
    std::path::Path::new(db_path).parent().unwrap_or(std::path::Path::new(".")).join("reset-2fa")
}

/// `pf-registry --reset-2fa` left a flag: two-factor login off (after any settings restore).
pub(crate) fn apply_reset_2fa(st: &AppState) {
    let f = reset_2fa_flag(&st.cfg.db_path);
    if !f.exists() {
        return;
    }
    let mut s = st.settings.read().unwrap().clone();
    s.totp_secret = None;
    match st.save_settings(s) {
        Ok(_) => {
            let _ = std::fs::remove_file(&f);
            tracing::warn!("two-factor login switched off by pf-registry --reset-2fa: sign in with the admin token, set it up again");
        }
        Err(e) => tracing::error!("reset-2fa: {e:#}"),
    }
}

/// The VPN entrance used UDP 51820, which the farm's own network (flannel, WireGuard) needs:
/// with both, k3s's network fails ("flannel-wg: Could not create IPv4 socket") and no app
/// starts. At start: move the entrance to 51830 (flannel retries by itself).
pub(crate) async fn free_flannel_port(st: Shared) {
    // The agent here reached this registry by the install-time LAN address only: on another
    // network the computer showed "offline". Add 127.0.0.1 in front (pf-update does it too).
    let b = "/etc/systemd/system/pf-agent.service.d/bootstrap.conf";
    if std::fs::read_to_string(b).is_ok_and(|c| c.contains("PF_REGISTRY=https://") && !c.contains("PF_REGISTRY=https://127.0.0.1:7700")) {
        let script = format!(
            "sed -i 's#^Environment=PF_REGISTRY=https://#Environment=PF_REGISTRY=https://127.0.0.1:7700,https://#' {b} && systemctl daemon-reload && systemctl try-restart pf-agent 2>&1; true"
        );
        match brain::run(&st.cfg.brain, &script, None).await {
            Ok(_) => tracing::warn!("the agent on this computer now reaches the registry at 127.0.0.1 too (any network)"),
            Err(e) => tracing::warn!("pointing the agent at 127.0.0.1: {e:#}"),
        }
    }
    let w = "/etc/wireguard/pf-remote.wg";
    let Ok(conf) = std::fs::read_to_string(w) else { return };
    if !conf.lines().any(|l| l.trim() == "ListenPort = 51820") {
        return;
    }
    let script = "sed -i 's/^ListenPort = 51820$/ListenPort = 51830/' /etc/wireguard/pf-remote.wg; \
[ -f /etc/pf/remote.nft ] && sed -i 's/udp dport 51820 accept/udp dport 51830 accept/' /etc/pf/remote.nft; \
systemctl try-restart wg-quick@pf-remote 2>&1; true";
    match brain::run(&st.cfg.brain, script, None).await {
        Ok(_) => {
            let text = "🔧 PENTAFRAME: VPN entrance moved from UDP 51820 (the farm's own network needs it) to 51830: change the port forward on the router / \
вход VPN переехал с UDP 51820 (нужен сети самой фермы) на 51830: поправь проброс порта на роутере"
                .to_string();
            tracing::warn!("{text}");
            alert(st, text).await;
        }
        Err(e) => tracing::warn!("moving the VPN entrance off 51820: {e:#}"),
    }
}

/// A short alert to every paired Telegram chat and to the status email.
pub(crate) async fn alert(st: Shared, text: String) {
    // Options → "The farm writes about trouble": off, the logs keep it and nobody is written to.
    if !st.settings.read().unwrap().options.alerts {
        tracing::info!("alert not sent (alerts are off in Options): {text}");
        return;
    }
    if !text.starts_with('🚨') && !text.starts_with('✅') {
        crate::watch_micro::on_alert(&st, &text); // micro alarms speak by their own setting
    }
    let (tg, mail) = {
        let s = st.settings.read().unwrap();
        (s.telegram.clone().filter(|t| !t.off), s.notify.clone().filter(|n| !n.off))
    };
    if let Some(t) = tg.filter(|t| !t.token.is_empty()) {
        telegram::broadcast(&st, &t, &text).await;
    }
    if let Some(n) = mail {
        if let Err(e) = mailoauth::send(&st, &n, &text, &format!("{text}\n\n{}", now())).await {
            tracing::warn!("alert email failed: {e:#}");
        }
    }
}
