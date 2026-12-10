//! Outside VPN (farm point, pentest point) and two-factor SSH (moved from main.rs).

use crate::*;

// ---------- outside VPN (farm point, pentest point) and two-factor SSH ----------

/// The main computer: where the VPN points live.
pub(crate) fn vpn_node(st: &AppState) -> String {
    std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).unwrap_or_default().chars().take(64).collect::<String>().or_default_node(st)
}

pub(crate) trait OrDefaultNode {
    fn or_default_node(self, st: &AppState) -> String;
}
impl OrDefaultNode for String {
    fn or_default_node(self, st: &AppState) -> String {
        if self.is_empty() {
            sessions::default_node(st)
        } else {
            self
        }
    }
}

pub(crate) fn safe_env(v: &str) -> bool {
    v.chars().all(|c| c.is_ascii_alphanumeric() || " .:/,_-".contains(c))
}

pub(crate) async fn get_vpn(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    s.vpn.secrets.clear();
    Ok(Json(serde_json::json!({
        "vpn": s.vpn,
        "ssh_2fa": s.ssh_2fa,
        "ssh_2fa_nodes": s.ssh_2fa_nodes,
        "twofa": st.totp_secret().is_some(),
        "clients": vpn::CLIENTS.iter().map(|c| c.0).collect::<Vec<_>>(),
    })))
}

pub(crate) async fn detect_vpn(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let (_, out) = brain_exec(&st, None, vpn::DETECT, None).await;
    let mut found = vec![];
    for l in out.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        match f.as_slice() {
            ["config", kind, path] => found.push(serde_json::json!({"type": "config", "kind": kind, "path": path})),
            ["client", name] => found.push(serde_json::json!({"type": "client", "kind": "client", "name": name})),
            ["running", kind, iface] => found.push(serde_json::json!({"type": "running", "kind": kind, "name": iface})),
            _ => {}
        }
    }
    Ok(Json(serde_json::json!({ "found": found })))
}

#[derive(Deserialize, Default)]
pub(crate) struct VpnReq {
    /// The config text (WireGuard, AmneziaWG, OpenVPN).
    #[serde(default)]
    pub(crate) config: String,
    /// Or a config file found on the main computer.
    #[serde(default)]
    pub(crate) path: String,
    /// Or an installed VPN client (nordvpn, mullvad…), farm point only.
    #[serde(default)]
    pub(crate) client: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) kill_switch: bool,
    /// OpenVPN login (NordVPN service credentials and the like).
    #[serde(default)]
    pub(crate) user: String,
    #[serde(default)]
    pub(crate) password: String,
}

/// Turns a VPN point on; returns what the computer said.
pub(crate) async fn vpn_up(st: &AppState, scope: &str, r: VpnReq) -> Result<String, AppError> {
    if scope != "farm" && scope != "pentest" {
        return Err(err(StatusCode::NOT_FOUND, "the VPN points are farm and pentest"));
    }
    let node = vpn_node(st);
    let (kind, stdin, name, mut env) = if !r.client.is_empty() {
        if scope != "farm" {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "a VPN client (NordVPN app and the like) can carry the whole farm only; the pentest point takes a WireGuard or AmneziaWG config",
            ));
        }
        let c = vpn::CLIENTS.iter().find(|c| c.0 == r.client).ok_or_else(|| err(StatusCode::BAD_REQUEST, "unknown VPN client"))?;
        ("client", format!("{}\n", c.1), c.0.to_string(), String::new())
    } else {
        let text = if !r.path.is_empty() {
            let ok = ["/etc/wireguard/", "/etc/amnezia/amneziawg/", "/etc/openvpn/", "/root/"].iter().any(|p| r.path.starts_with(p))
                && !r.path.contains("..")
                && safe_env(&r.path);
            if !ok {
                return Err(err(StatusCode::BAD_REQUEST, "pick a config from the list the farm found"));
            }
            let (code, out) = brain_exec(st, None, &format!("cat -- '{}'", r.path), None).await;
            if code != 0 {
                return Err(err(StatusCode::BAD_REQUEST, &format!("could not read {}: {out}", r.path)));
            }
            out
        } else {
            r.config.clone()
        };
        let kind = vpn::validate(&text, scope).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
        if kind == "vless" || kind == "singbox" {
            return vless_up(st, scope, &text, kind, &r, node).await;
        }
        let mut conf = vpn::clean(&text, kind);
        let mut env = String::new();
        if kind != "openvpn" {
            let addrs = vpn::iface_values(&conf, "Address").join(" ");
            let dns = vpn::iface_values(&conf, "DNS").into_iter().find(|d| d.parse::<std::net::IpAddr>().is_ok()).unwrap_or_default();
            let mtu = vpn::iface_values(&conf, "MTU").into_iter().find(|m| m.parse::<u16>().is_ok()).unwrap_or_default();
            env = format!("ADDRS='{addrs}' DNS='{dns}' MTU='{mtu}' ");
            // wg-quick needs resolvconf for DNS=: the farm keeps its own DNS.
            if scope == "farm" {
                conf = conf.lines().filter(|l| !l.trim().to_lowercase().starts_with("dns")).collect::<Vec<_>>().join("\n") + "\n";
            }
        } else if !r.user.is_empty() {
            if r.user.contains('\n') || r.password.contains('\n') {
                return Err(err(StatusCode::BAD_REQUEST, "login and password: one line each"));
            }
            let auth = format!("{}\n{}\n", r.user, r.password);
            let (code, out) = brain_exec(st, None, "mkdir -p /etc/pf/vpn && umask 077 && cat > /etc/pf/vpn/pfvpn.auth", Some(&auth)).await;
            if code != 0 {
                return Err(err(StatusCode::BAD_GATEWAY, &out));
            }
        }
        let name = if !r.name.is_empty() && safe_env(&r.name) {
            r.name.clone()
        } else if !r.path.is_empty() {
            r.path.rsplit('/').next().unwrap_or("vpn").to_string()
        } else {
            kind.to_string()
        };
        (kind, conf, name, env)
    };
    let conf_text = if kind == "client" { String::new() } else { stdin.clone() };
    env.push_str(&format!("KIND={kind} KILL={} ", if r.kill_switch { 1 } else { 0 }));
    let script = if scope == "farm" { vpn::FARM_UP } else { vpn::PENTEST_UP };
    let (code, out) = brain_exec(st, None, &format!("export {env}\n{script}"), Some(&stdin)).await;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the VPN did not come up (exit {code}): {}", brain::tail(&out, 800))));
    }
    let mut s = st.settings.read().unwrap().clone();
    let used = vpn::VpnUse { kind: kind.into(), name, node, kill_switch: r.kill_switch && scope == "farm", since: now() };
    if kind != "client" {
        s.vpn.secrets.insert(scope.to_string(), vpn::VpnSecret { config: conf_text.clone(), user: r.user.clone(), password: r.password.clone() });
    }
    if scope == "farm" {
        s.vpn.farm = Some(used);
    } else {
        s.vpn.pentest = Some(used);
    }
    st.save_settings(s)?;
    tracing::warn!(scope, kind, "outside VPN on");
    Ok(out)
}

/// A VLESS link (or sing-box outbound) as a VPN point, through sing-box.
pub(crate) async fn vless_up(st: &AppState, scope: &str, text: &str, kind: &str, r: &VpnReq, node: String) -> Result<String, AppError> {
    let outbound = vpn::outbound_of(text).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    let kill = r.kill_switch && scope == "farm";
    let conf = vpn::singbox_config(&outbound, scope, kill);
    let stdin = format!("{}\n---\n{}\n", text.trim().replace('\n', " "), serde_json::to_string_pretty(&conf).unwrap_or_default());
    let env = format!("SCOPE={scope} KILL={} SBV={}", if kill { 1 } else { 0 }, vpn::SINGBOX_VERSION);
    let (code, out) = brain_exec(st, None, &format!("export {env}\n{}", vpn::SINGBOX_UP), Some(&stdin)).await;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the VPN did not come up (exit {code}): {}", brain::tail(&out, 800))));
    }
    let name = if !r.name.is_empty() && safe_env(&r.name) {
        r.name.clone()
    } else {
        outbound["server"].as_str().map(|h| format!("{kind} {h}")).unwrap_or_else(|| kind.to_string())
    };
    let mut s = st.settings.read().unwrap().clone();
    let used = vpn::VpnUse { kind: kind.into(), name, node, kill_switch: kill, since: now() };
    s.vpn.secrets.insert(scope.to_string(), vpn::VpnSecret { config: text.trim().to_string(), ..Default::default() });
    if scope == "farm" {
        s.vpn.farm = Some(used);
    } else {
        s.vpn.pentest = Some(used);
    }
    st.save_settings(s)?;
    tracing::warn!(scope, kind, "outside VPN on (sing-box)");
    Ok(out)
}

#[derive(Deserialize)]
pub(crate) struct XrayServerReq {
    host: String,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    login: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    vless_port: Option<u16>,
    #[serde(default)]
    sni: String,
}

/// Sets up an Xray VLESS + Reality server on the owner's VPS over SSH and returns its link.
/// The password is used once and not kept.
pub(crate) async fn xray_server(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<XrayServerReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let login = if r.login.is_empty() { "root".to_string() } else { r.login.clone() };
    let sni = if r.sni.is_empty() { "www.microsoft.com".to_string() } else { r.sni.clone() };
    let host_ok = !r.host.is_empty() && r.host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c));
    let login_ok = login.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    let sni_ok = sni.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c));
    if !host_ok || !login_ok || !sni_ok || r.password.contains('\n') {
        return Err(err(StatusCode::BAD_REQUEST, "server address, login and site name: letters, digits, dots and dashes only"));
    }
    let env = format!("HOST='{}' PORT='{}' LOGIN='{login}' VPORT='{}' SNI='{sni}'", r.host, r.port.unwrap_or(22), r.vless_port.unwrap_or(443));
    let stdin = format!("{}\n{}", r.password, vpn::XRAY_SERVER);
    let (code, out) = brain_exec(&st, None, &format!("export {env}\n{}", vpn::XRAY_OVER_SSH), Some(&stdin)).await;
    let link = out.lines().find_map(|l| l.strip_prefix("LINK ")).map(str::trim).map(String::from);
    match (code, link) {
        (0, Some(link)) => {
            tracing::warn!(host = %r.host, "VLESS server set up on the owner's VPS");
            Ok(Json(serde_json::json!({ "link": link })))
        }
        _ => Err(AppError(StatusCode::BAD_GATEWAY, format!("the server was not set up (exit {code}): {}", brain::tail(&out, 900)))),
    }
}

/// The computers a tunnel runs on: the main one, and with `all` every working Linux one.
pub(crate) fn tunnel_targets(st: &AppState, all: bool) -> Vec<(Option<String>, String)> {
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let labels = st.settings.read().unwrap().node_labels.clone();
    let main = rows.iter().find(|n| n.control_actual).map(|n| n.name.clone()).unwrap_or_else(|| sessions::default_node(st));
    // The tailnet name follows the short name (@pc → pentaframe-pc) when there is one.
    let shown = |n: &str| rows.iter().find(|r| r.name == n).and_then(|r| labels.get(&r.node_id).cloned()).unwrap_or_else(|| n.to_string());
    let mut out = vec![(None, shown(&main))];
    if all {
        for n in rows.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none() && !n.asleep && n.name != main) {
            out.push((Some(n.name.clone()), shown(&n.name)));
        }
    }
    out
}

#[derive(Deserialize, Default)]
pub(crate) struct TunnelReq {
    /// tailscale | headscale | cloudflare
    #[serde(default)]
    pub(crate) kind: String,
    /// Tailscale/Headscale auth key, or the Cloudflare tunnel token. Not kept.
    #[serde(default)]
    pub(crate) key: String,
    #[serde(default)]
    pub(crate) login_server: String,
    #[serde(default)]
    pub(crate) all_nodes: bool,
}

/// Brings the tunnel up; returns the sign-in links (Tailscale without a key) and what each
/// computer got.
pub(crate) async fn tunnel_up(st: &AppState, r: TunnelReq) -> Result<serde_json::Value, AppError> {
    let kind = if r.kind.is_empty() { "tailscale".to_string() } else { r.kind.to_lowercase() };
    if !["tailscale", "headscale", "cloudflare"].contains(&kind.as_str()) {
        return Err(err(StatusCode::BAD_REQUEST, "the tunnel is tailscale, headscale or cloudflare"));
    }
    if r.key.contains('\n') || !safe_env(&r.login_server) {
        return Err(err(StatusCode::BAD_REQUEST, "the key is one line; the server address: letters, digits, dots, slashes"));
    }
    if kind == "headscale" && !r.login_server.starts_with("https://") && !r.login_server.starts_with("http://") {
        return Err(err(StatusCode::BAD_REQUEST, "Headscale needs its address: https://headscale.example.org"));
    }
    if kind == "cloudflare" && r.key.len() < 20 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Cloudflare Tunnel needs the token from the dashboard (Zero Trust → Networks → Tunnels → your tunnel → install)",
        ));
    }
    let mut s = st.settings.read().unwrap().clone();
    // Switching kind: the old one goes away first.
    if !s.tunnel.kind.is_empty() && s.tunnel.kind != kind {
        let _ = tunnel_down(st).await;
        s = st.settings.read().unwrap().clone();
    }
    let mut links = vec![];
    let mut results = vec![];
    let mut nodes = std::collections::BTreeMap::new();
    if kind == "cloudflare" {
        let (code, out) = brain_exec(st, None, tunnel::CF_UP, Some(&format!("{}\n", r.key))).await;
        if code != 0 {
            return Err(AppError(StatusCode::BAD_GATEWAY, format!("Cloudflare Tunnel did not start (exit {code}): {}", brain::tail(&out, 600))));
        }
        let (n, _) = tunnel::parse_status(&out);
        nodes.insert(tunnel_targets(st, false)[0].1.clone(), n);
    } else {
        let login = if kind == "headscale" { r.login_server.trim_end_matches('/').to_string() } else { String::new() };
        for (target, name) in tunnel_targets(st, r.all_nodes) {
            let hn = tunnel::ts_hostname(&name);
            let env = format!("HN='{hn}' LOGIN='{login}'");
            let (code, out) = brain_exec(st, target.as_deref(), &format!("export {env}\n{}", tunnel::TS_UP), Some(&format!("{}\n", r.key))).await;
            let (_, st_out) = brain_exec(st, target.as_deref(), tunnel::TS_STATUS, None).await;
            let (n, url) = tunnel::parse_status(&format!("{out}\n{st_out}"));
            if let Some(u) = url {
                links.push(serde_json::json!({ "node": name, "url": u }));
            }
            results.push(format!(
                "{name}: {}",
                if code != 0 {
                    brain::tail(out.trim(), 200)
                } else if n.ip.is_empty() {
                    n.state.clone()
                } else {
                    format!("{} {}", n.ip, n.name)
                }
            ));
            nodes.insert(name, n);
        }
    }
    s.tunnel = tunnel::TunnelSettings { kind: kind.clone(), login_server: r.login_server.clone(), all_nodes: r.all_nodes, since: now(), nodes };
    st.save_settings(s.clone())?;
    tracing::warn!(kind = %kind, all = r.all_nodes, "tunnel on");
    Ok(serde_json::json!({ "tunnel": s.tunnel, "links": links, "results": results }))
}

pub(crate) async fn tunnel_down(st: &AppState) -> Result<String, AppError> {
    let mut s = st.settings.read().unwrap().clone();
    let kind = s.tunnel.kind.clone();
    let mut out = String::new();
    if kind == "cloudflare" {
        out = brain_exec(st, None, tunnel::CF_DOWN, None).await.1;
    } else if !kind.is_empty() {
        for (target, _) in tunnel_targets(st, s.tunnel.all_nodes) {
            out.push_str(&brain_exec(st, target.as_deref(), tunnel::TS_DOWN, None).await.1);
        }
    }
    s.tunnel = tunnel::TunnelSettings::default();
    st.save_settings(s)?;
    tracing::warn!("tunnel off");
    Ok(out)
}

/// The tunnel as it is now on each computer (asked there), saved.
pub(crate) async fn tunnel_refresh(st: &AppState) -> (tunnel::TunnelSettings, Vec<serde_json::Value>) {
    let mut s = st.settings.read().unwrap().clone();
    let mut links = vec![];
    if s.tunnel.kind.is_empty() {
        return (s.tunnel, links);
    }
    let mut nodes = std::collections::BTreeMap::new();
    if s.tunnel.kind == "cloudflare" {
        let (_, out) = brain_exec(st, None, tunnel::CF_STATUS, None).await;
        nodes.insert(tunnel_targets(st, false)[0].1.clone(), tunnel::parse_status(&out).0);
    } else {
        for (target, name) in tunnel_targets(st, s.tunnel.all_nodes) {
            let (_, out) = brain_exec(st, target.as_deref(), tunnel::TS_STATUS, None).await;
            let (n, url) = tunnel::parse_status(&out);
            if let Some(u) = url {
                links.push(serde_json::json!({ "node": name, "url": u }));
            }
            nodes.insert(name, n);
        }
    }
    if nodes != s.tunnel.nodes {
        s.tunnel.nodes = nodes;
        let _ = st.save_settings(s.clone());
    }
    (s.tunnel, links)
}

#[derive(Deserialize, Default)]
pub(crate) struct TunnelQ {
    /// Only what is saved, without asking the computers (fast, for links in lists).
    #[serde(default)]
    cached: bool,
}

pub(crate) async fn get_tunnel(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<TunnelQ>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    if q.cached {
        return Ok(Json(serde_json::json!({ "tunnel": st.settings.read().unwrap().tunnel, "links": [] })));
    }
    let (t, links) = tunnel_refresh(&st).await;
    Ok(Json(serde_json::json!({ "tunnel": t, "links": links })))
}

pub(crate) async fn set_tunnel(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<TunnelReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(tunnel_up(&st, r).await?))
}

pub(crate) async fn stop_tunnel(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = tunnel_down(&st).await?;
    Ok(Json(serde_json::json!({ "output": out })))
}

#[derive(Deserialize, Default, Clone)]
pub(crate) struct VpsReq {
    host: String,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    login: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    vless_port: Option<u16>,
    #[serde(default)]
    sni: String,
}

impl VpsReq {
    fn checked(&self, default_sni: &str) -> Result<(String, u16, String, u16, String), AppError> {
        let login = if self.login.is_empty() { "root".to_string() } else { self.login.clone() };
        let sni = if self.sni.is_empty() { default_sni.to_string() } else { self.sni.clone() };
        let host_ok = !self.host.is_empty() && self.host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c));
        let login_ok = login.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        let sni_ok = sni.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c));
        if !host_ok || !login_ok || !sni_ok || self.password.contains('\n') {
            return Err(err(StatusCode::BAD_REQUEST, "server address, login and site name: letters, digits, dots and dashes only"));
        }
        Ok((self.host.clone(), self.port.unwrap_or(22), login, self.vless_port.unwrap_or(443), sni))
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct EntryReq {
    #[serde(flatten)]
    entry: VpsReq,
    /// A chain: the exit server abroad (the entry sends the internet traffic on to it).
    #[serde(default)]
    exit: Option<VpsReq>,
}

/// Runs a script on the owner's server over SSH (password the first time, then the farm's key).
pub(crate) async fn on_vps(st: &AppState, host: &str, port: u16, login: &str, password: Option<&str>, script: &str) -> (i32, String) {
    let env = format!("HOST='{host}' PORT='{port}' LOGIN='{login}' USEKEY='{}'", if password.is_some() { 0 } else { 1 });
    let stdin = match password {
        Some(p) => format!("{p}\n{script}"),
        None => script.to_string(),
    };
    brain_exec(st, None, &format!("export {env}\n{}", entry::OVER_SSH), Some(&stdin)).await
}

/// Puts the entry's config on the entry server (with the farm's key) and restarts the bridge.
pub(crate) async fn entry_push(st: &AppState, e: &entry::EntrySettings, password: Option<&str>) -> Result<(), AppError> {
    let conf = entry::portal_config(e).map_err(|x| err(StatusCode::BAD_REQUEST, &x))?;
    let (code, out) = on_vps(st, &e.host, e.ssh_port, &e.login, password, &entry::portal_script(&conf, e.vless_port)).await;
    if code != 0 || !out.contains("ENTRY OK") {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the entry server was not set up (exit {code}): {}", brain::tail(&out, 900))));
    }
    Ok(())
}

pub(crate) async fn bridge_up(st: &AppState, e: &entry::EntrySettings) -> Result<String, AppError> {
    let conf = serde_json::to_string_pretty(&entry::bridge_config(e)).unwrap_or_default();
    let (code, out) = brain_exec(st, None, entry::BRIDGE_UP, Some(&conf)).await;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the farm's side did not start (exit {code}): {}", brain::tail(&out, 600))));
    }
    Ok(out)
}

pub(crate) fn entry_view(e: &entry::EntrySettings) -> serde_json::Value {
    let devices: Vec<_> = e
        .devices
        .iter()
        .map(|d| {
            let link = entry::device_link(e, d);
            serde_json::json!({ "name": d.name, "uuid": d.uuid, "user": d.user, "since": d.since, "link": link, "qr": remote::qr_svg(&link).unwrap_or_default() })
        })
        .collect();
    serde_json::json!({
        "on": !e.host.is_empty(),
        "host": e.host, "vless_port": e.vless_port, "sni": e.sni,
        "chain": !e.exit_link.is_empty(),
        "farm_addr": entry::FARM_ADDR,
        "devices": devices,
        "sni_abroad": entry::SNI_ABROAD, "sni_russia": entry::SNI_RUSSIA,
    })
}

pub(crate) async fn get_entry(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let e = st.settings.read().unwrap().entry.clone();
    Ok(Json(entry_view(&e)))
}

/// Sets up the entry (and in a chain the exit first), the farm's side, and a first device.
pub(crate) async fn set_entry(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<EntryReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let (host, port, login, vport, sni) = r.entry.checked("www.microsoft.com")?;
    let mut exit_link = String::new();
    if let Some(x) = &r.exit {
        let (xh, xp, xl, xv, xs) = x.checked("www.microsoft.com")?;
        let env = format!("HOST='{xh}' PORT='{xp}' LOGIN='{xl}' VPORT='{xv}' SNI='{xs}'");
        let (code, out) = brain_exec(&st, None, &format!("export {env}\n{}", vpn::XRAY_OVER_SSH), Some(&format!("{}\n{}", x.password, vpn::XRAY_SERVER))).await;
        exit_link = out
            .lines()
            .find_map(|l| l.strip_prefix("LINK "))
            .map(|l| l.trim().to_string())
            .ok_or_else(|| AppError(StatusCode::BAD_GATEWAY, format!("the exit server was not set up (exit {code}): {}", brain::tail(&out, 900))))?;
    }
    let (private_key, public_key) = entry::reality_keys();
    let old = st.settings.read().unwrap().entry.clone();
    let e = entry::EntrySettings {
        host,
        ssh_port: port,
        login,
        vless_port: vport,
        sni,
        private_key,
        public_key,
        short_id: entry::short_id(),
        farm_uuid: entry::uuid4(),
        exit_link,
        // Devices made before keep their ids (their links change with the new keys).
        devices: if old.devices.is_empty() {
            vec![entry::EntryDevice { name: "owner".into(), uuid: entry::uuid4(), user: String::new(), since: now() }]
        } else {
            old.devices
        },
        since: now(),
    };
    entry_push(&st, &e, Some(&r.entry.password)).await?;
    bridge_up(&st, &e).await?;
    let mut s = st.settings.read().unwrap().clone();
    s.entry = e.clone();
    st.save_settings(s)?;
    tracing::warn!(host = %e.host, chain = !e.exit_link.is_empty(), "VLESS entrance on");
    Ok(Json(entry_view(&e)))
}

#[derive(Deserialize)]
pub(crate) struct EntryDeviceReq {
    name: String,
    #[serde(default)]
    user: String,
}

/// A device (or a family member's) link into the farm.
pub(crate) async fn entry_add_device(st: &AppState, name: &str, user: &str) -> Result<entry::EntryDevice, AppError> {
    let mut e = st.settings.read().unwrap().entry.clone();
    if e.host.is_empty() {
        return Err(err(StatusCode::CONFLICT, "set up the VLESS entrance first (Access → Way in over VLESS)"));
    }
    let name: String = name.trim().chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(32).collect();
    if name.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "name the device"));
    }
    let d = entry::EntryDevice { name, uuid: entry::uuid4(), user: user.to_string(), since: now() };
    e.devices.push(d.clone());
    entry_push(st, &e, None).await?;
    let mut s = st.settings.read().unwrap().clone();
    s.entry = e;
    st.save_settings(s)?;
    Ok(d)
}

pub(crate) async fn add_entry_device(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<EntryDeviceReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    entry_add_device(&st, &r.name, &r.user).await?;
    let e = st.settings.read().unwrap().entry.clone();
    Ok(Json(entry_view(&e)))
}

pub(crate) async fn del_entry_device(State(st): State<Shared>, Path(uuid): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let mut e = st.settings.read().unwrap().entry.clone();
    e.devices.retain(|d| d.uuid != uuid);
    entry_push(&st, &e, None).await?;
    let mut s = st.settings.read().unwrap().clone();
    s.entry = e.clone();
    st.save_settings(s)?;
    Ok(Json(entry_view(&e)))
}

pub(crate) async fn stop_entry(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let (_, out) = brain_exec(&st, None, entry::BRIDGE_DOWN, None).await;
    let mut s = st.settings.read().unwrap().clone();
    s.entry = entry::EntrySettings::default();
    st.save_settings(s)?;
    tracing::warn!("VLESS entrance off (the server keeps Xray; remove it there if not needed)");
    Ok(Json(serde_json::json!({ "output": out })))
}

pub(crate) async fn vpn_down(st: &AppState, scope: &str) -> Result<String, AppError> {
    let mut s = st.settings.read().unwrap().clone();
    let (script, client) = match scope {
        "farm" => {
            let client =
                s.vpn.farm.as_ref().filter(|v| v.kind == "client").and_then(|v| vpn::CLIENTS.iter().find(|c| c.0 == v.name)).map(|c| c.2).unwrap_or("");
            s.vpn.farm = None;
            s.vpn.secrets.remove("farm");
            (vpn::FARM_DOWN, client)
        }
        "pentest" => {
            s.vpn.pentest = None;
            s.vpn.secrets.remove("pentest");
            // The other computers' bridges lead nowhere now: their namespaces go too.
            for node in std::mem::take(&mut s.vpn.bridge).into_keys() {
                let _ = brain_exec(st, Some(&node), &vpn::bridge_script("unclient", &[]), None).await;
            }
            (vpn::PENTEST_DOWN, "")
        }
        _ => return Err(err(StatusCode::NOT_FOUND, "the VPN points are farm and pentest")),
    };
    let (_, out) = brain_exec(st, None, &format!("export CLIENT_DOWN='{client}'\n{script}"), None).await;
    st.save_settings(s)?;
    tracing::warn!(scope, "outside VPN off");
    Ok(out)
}

/// Bridges the farm's working Linux computers to the pentest point, so a /split with
/// Kali/Parrot can run on all of them and still go out only through it. A computer whose
/// bridge does not come up is left out (its parts run elsewhere).
pub(crate) async fn pentest_bridge(st: &AppState) -> Result<vpn::PentestNet, AppError> {
    let Some(point) = st.settings.read().unwrap().vpn.pentest.clone() else {
        return Err(err(StatusCode::CONFLICT, "the pentest VPN is off"));
    };
    let port = vpn::BRIDGE_PORT.to_string();
    let (code, out) = brain_exec(st, None, &vpn::bridge_script("server", &[("PORT", &port)]), None).await;
    let field = |k: &str| out.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string()).unwrap_or_default();
    let (spub, dns) = (field("PUB "), field("DNS "));
    if code != 0 || spub.is_empty() {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the bridge to the pentest VPN did not come up: {}", brain::tail(&out, 600))));
    }
    let main = point.node.clone();
    let mut nodes = vec![main.clone()];
    let Some(ip) = nodes::lan_ip() else {
        return Ok(vpn::PentestNet { nodes, dns });
    };
    let ep = format!("{ip}:{port}");
    let workers: Vec<String> = st
        .db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.status == NodeStatus::Active && n.host.is_none() && !n.asleep && n.name != main && n.name != resolve_node(st, &main))
        .map(|n| n.name)
        .collect();
    let mut s = st.settings.read().unwrap().clone();
    let mut todo = vec![];
    for w in &workers {
        if let Some(n) = vpn::bridge_addr(&mut s.vpn.bridge, w) {
            todo.push((w.clone(), format!("10.76.0.{n}")));
        }
    }
    st.save_settings(s)?;
    let runs = todo.iter().map(|(w, addr)| {
        let script = vpn::bridge_script("client", &[("ADDR", addr), ("EP", &ep), ("SPUB", &spub), ("DNS", &dns)]);
        async move { (w.clone(), addr.clone(), brain_exec(st, Some(w), &script, None).await) }
    });
    let mut peers = String::new();
    for (w, addr, (code, out)) in futures_util::future::join_all(runs).await {
        match out.lines().find_map(|l| l.strip_prefix("PUB ")).map(str::trim) {
            Some(pubkey) if code == 0 && !pubkey.is_empty() && !pubkey.contains('\'') => {
                peers.push_str(&format!("{pubkey} {addr}\n"));
                nodes.push(w);
            }
            _ => tracing::warn!(node = %w, out = %brain::tail(&out, 300), "pentest bridge: this computer is left out"),
        }
    }
    if !peers.is_empty() {
        let (code, out) = brain_exec(st, None, &vpn::bridge_script("peer", &[]), Some(&peers)).await;
        if code != 0 {
            tracing::warn!(out = %brain::tail(&out, 300), "pentest bridge: peers not added; only the main computer runs the parts");
            nodes.truncate(1);
        }
    }
    Ok(vpn::PentestNet { nodes, dns })
}

pub(crate) async fn set_vpn(State(st): State<Shared>, Path(scope): Path<String>, headers: HeaderMap, Json(r): Json<VpnReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = vpn_up(&st, &scope, r).await?;
    Ok(Json(serde_json::json!({ "output": out })))
}

pub(crate) async fn stop_vpn(State(st): State<Shared>, Path(scope): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = vpn_down(&st, &scope).await?;
    Ok(Json(serde_json::json!({ "output": out })))
}

#[derive(Deserialize)]
pub(crate) struct Ssh2faReq {
    on: bool,
}

pub(crate) async fn set_ssh_2fa(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<Ssh2faReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = ssh_2fa_switch(&st, r.on).await?;
    Ok(Json(serde_json::json!({ "results": out })))
}

/// Turns two-factor SSH on or off on every working Linux computer of the farm.
pub(crate) async fn ssh_2fa_switch(st: &AppState, on: bool) -> Result<Vec<String>, AppError> {
    let secret = st.totp_secret();
    if on && secret.is_none() {
        return Err(err(StatusCode::CONFLICT, "turn on two-factor sign-in for the panel first (Settings → Panel sign-in): SSH uses the same code"));
    }
    let mut s = st.settings.read().unwrap().clone();
    s.ssh_2fa = on;
    if !on {
        s.ssh_2fa_nodes.clear();
        s.ssh_2fa_key.clear();
    }
    st.save_settings(s)?;
    let results = ssh_2fa_apply(st, !on).await;
    tracing::warn!(on, "two-factor SSH switched");
    Ok(results)
}

/// Brings every working Linux computer in line with the switch; returns "computer: result".
pub(crate) async fn ssh_2fa_apply(st: &AppState, off: bool) -> Vec<String> {
    let secret = st.totp_secret().map(|b| data_encoding::BASE32_NOPAD.encode(&b));
    let key = secret.as_deref().map(|s| hex::encode(&sha2::Sha256::digest(s.as_bytes())[..8])).unwrap_or_default();
    let (done, saved_key) = {
        let s = st.settings.read().unwrap();
        (s.ssh_2fa_nodes.clone(), s.ssh_2fa_key.clone())
    };
    let done = if saved_key == key { done } else { vec![] };
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let mut results = vec![];
    let mut now_done = vec![];
    for n in rows.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none() && !n.asleep) {
        if !off && done.contains(&n.name) {
            now_done.push(n.name.clone());
            continue;
        }
        let (code, out) = if off {
            brain_exec(st, Some(&n.name), vpn::SSH_2FA_OFF, None).await
        } else {
            brain_exec(st, Some(&n.name), vpn::SSH_2FA_ON, secret.as_deref().map(|s| format!("{s}\n")).as_deref()).await
        };
        if code == 0 && !off {
            now_done.push(n.name.clone());
        }
        results.push(format!("{}: {}", n.name, brain::tail(out.trim(), 200)));
    }
    if !off {
        let mut s = st.settings.read().unwrap().clone();
        if s.ssh_2fa {
            s.ssh_2fa_nodes = now_done;
            s.ssh_2fa_key = key;
            let _ = st.save_settings(s);
        }
    }
    results
}

/// Keeps the VPN points up (after a reboot, a dropped connection) and two-factor SSH on new computers.
pub(crate) async fn vpn_loop(st: Shared) {
    tokio::time::sleep(std::time::Duration::from_secs(45)).await;
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
    let mut round = 0u64;
    loop {
        tick.tick().await;
        round += 1;
        if st.cfg.standalone || st.kube.dry_run() {
            continue;
        }
        let s = st.settings.read().unwrap().clone();
        if !st.election.is_leader() {
            // Another computer leads now and runs the points: ours go down if they are still up.
            let me = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
            for (scope, used, alive, down) in
                [("farm", &s.vpn.farm, vpn::FARM_ALIVE, vpn::FARM_DOWN), ("pentest", &s.vpn.pentest, vpn::PENTEST_ALIVE, vpn::PENTEST_DOWN)]
            {
                let Some(u) = used else { continue };
                if u.kind == "client" || u.node.is_empty() || u.node == me {
                    continue;
                }
                let (_, a) = brain_exec(&st, None, &format!("export CLIENT_IF=''\n{alive}"), None).await;
                if a.trim() == "up" {
                    let _ = brain_exec(&st, None, &format!("export CLIENT_DOWN=''\n{down}"), None).await;
                    tracing::info!(scope, "outside VPN: {} runs it now, stopped here", u.node);
                }
            }
            continue;
        }
        if let Some(f) = &s.vpn.farm {
            let client_if = if f.kind == "client" { "nordlynx|wg-mullvad|proton|tun" } else { "" };
            let (_, alive) = brain_exec(&st, None, &format!("export CLIENT_IF='{client_if}'\n{}", vpn::FARM_ALIVE), None).await;
            if alive.trim() != "up" {
                let saved = match f.kind.as_str() {
                    "vless" | "singbox" => "/etc/pf/vpn/pfvpn.vless",
                    "openvpn" => "/etc/pf/vpn/pfvpn.ovpn",
                    "amneziawg" => "/etc/amnezia/amneziawg/pfvpn.conf",
                    _ => "/etc/wireguard/pfvpn.conf",
                };
                // The saved config (it moves with the main computer), else the local file.
                let sec = s.vpn.secrets.get("farm").cloned().unwrap_or_default();
                let r = if f.kind == "client" {
                    VpnReq { client: f.name.clone(), ..Default::default() }
                } else {
                    VpnReq {
                        config: if sec.config.is_empty() { std::fs::read_to_string(saved).unwrap_or_default() } else { sec.config },
                        name: f.name.clone(),
                        kill_switch: f.kill_switch,
                        user: sec.user,
                        password: sec.password,
                        ..Default::default()
                    }
                };
                match vpn_up(&st, "farm", r).await {
                    Ok(_) => tracing::info!("farm VPN was down: brought back up"),
                    Err(AppError(_, e)) => tracing::warn!("farm VPN is down and did not come back: {e}"),
                }
            }
        }
        if let Some(p) = &s.vpn.pentest {
            let (_, alive) = brain_exec(&st, None, vpn::PENTEST_ALIVE, None).await;
            if alive.trim() != "up" {
                let saved = if p.kind == "vless" || p.kind == "singbox" { "/etc/pf/vpn/pfpt.vless" } else { "/etc/pf/vpn/pfpt.conf" };
                let conf = s
                    .vpn
                    .secrets
                    .get("pentest")
                    .map(|x| x.config.clone())
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| std::fs::read_to_string(saved).unwrap_or_default());
                if let Err(AppError(_, e)) = vpn_up(&st, "pentest", VpnReq { config: conf, name: p.name.clone(), ..Default::default() }).await {
                    tracing::warn!("pentest VPN is down and did not come back (Kali/Parrot stay cut off): {e}");
                }
            }
        }
        if !s.entry.host.is_empty() {
            let (_, alive) = brain_exec(&st, None, entry::BRIDGE_ALIVE, None).await;
            if alive.trim() != "up" {
                match bridge_up(&st, &s.entry).await {
                    Ok(_) => tracing::info!("VLESS entrance: the farm's side was down or the address changed, restarted"),
                    Err(AppError(_, e)) => tracing::warn!("VLESS entrance is down: {e}"),
                }
            }
        }
        if s.ssh_2fa && round % 10 == 1 {
            let _ = ssh_2fa_apply(&st, false).await;
        }
        if round % 5 == 2 {
            shared::refresh(&st).await;
        }
    }
}

/// After an update new texts appear: languages the AI translated are brought back
/// to 100% by the AI itself (only the new texts), shortly after start and then daily.
pub(crate) async fn lang_topup_loop(st: Shared) {
    tokio::time::sleep(std::time::Duration::from_secs(120)).await;
    loop {
        let ai = {
            let b = brain_settings(&st);
            b.api_key.len() > 3 || !b.planner_chain.is_empty() || b.local_only
        };
        if ai && st.election.is_leader() && st.settings.read().unwrap().options.lang_topup {
            for l in lang::list() {
                if !l.builtin && !l.translating && l.done < 100 && l.author.contains("AI") {
                    match lang::start_ai(st.clone(), l.code.clone(), l.name.clone()) {
                        Ok(n) => tracing::info!(lang = %l.code, texts = n, "the AI translates the texts added by an update"),
                        Err(e) => tracing::warn!(lang = %l.code, "language top-up: {e}"),
                    }
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(24 * 3600)).await;
    }
}

/// Finds devices plugged into the farm network and tells the owner about new ones.
pub(crate) async fn discovery_loop(st: Shared) {
    let cfg = st.cfg.discovery.clone();
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(cfg.interval_secs.max(2)));
    let mut known: std::collections::HashMap<String, discovery::Found> = Default::default();
    // Makers by MAC prefix, asked once each.
    let mut vendors: std::collections::HashMap<String, String> = Default::default();
    let mut first = true;
    loop {
        tick.tick().await;
        let (on, hidden, devices) = {
            let s = st.settings.read().unwrap();
            (s.options.discover_allowed, s.hidden_devices.clone(), s.devices.iter().map(|d| d.address.clone()).collect::<Vec<_>>())
        };
        if !on || st.cfg.standalone || !st.election.is_leader() {
            st.found.lock().unwrap().clear();
            continue;
        }
        let lookup = st.settings.read().unwrap().options.mac_lookup;
        // Farm computers are not "devices": their addresses and network cards.
        let rows = st.db.lock().unwrap().list().unwrap_or_default();
        let mut farm_ips: std::collections::HashSet<String> = Default::default();
        let mut farm_macs: std::collections::HashSet<String> = Default::default();
        for r in &rows {
            farm_ips.extend(r.last_ip.iter().cloned());
            farm_ips.extend(r.address.iter().map(|a| a.split('/').next().unwrap_or(a).to_string()));
            farm_macs.extend(r.passport.nics.iter().map(|n| n.mac.to_lowercase()));
            if let Some(h) = &r.host {
                farm_macs.insert(h.vm_mac.to_lowercase());
            }
        }
        let mut seen: Vec<(String, String, String)> = vec![];
        for (mac, ip, host) in discovery::parse_leases(&std::fs::read_to_string(&cfg.leases).unwrap_or_default()) {
            seen.push((mac, ip, host));
        }
        let arp = discovery::parse_arp(&std::fs::read_to_string(&cfg.arp).unwrap_or_default());
        for (mac, ip) in &arp {
            if !seen.iter().any(|x| &x.1 == ip) {
                seen.push((mac.clone(), ip.clone(), String::new()));
            }
        }
        let onvif = if cfg.onvif { discovery::onvif_probe().await } else { Default::default() };
        for ip in onvif.keys() {
            if !seen.iter().any(|x| &x.1 == ip) {
                let mac = arp.iter().find(|x| &x.1 == ip).map(|x| x.0.clone()).unwrap_or_default();
                seen.push((mac, ip.clone(), String::new()));
            }
        }
        let now_s = now();
        let mut current = vec![];
        for (mac, ip, host) in seen {
            let key = if mac.is_empty() { format!("ip:{ip}") } else { mac.clone() };
            if farm_ips.contains(&ip)
                || (!mac.is_empty() && farm_macs.contains(&mac))
                || devices.contains(&ip)
                || hidden.contains(&key)
                || hidden.contains(&format!("ip:{ip}"))
            {
                continue;
            }
            let on = onvif.get(&ip).cloned();
            // Known and recently looked at: keep what we know, refresh the address.
            let stale = known.get(&key).is_none_or(|k| {
                k.ip != ip || k.ports.is_empty() || now_s.saturating_sub(k.last_seen.max(k.first_seen)) > 1800 || (on.is_some() && k.onvif.is_none())
            });
            let f = if !stale {
                let mut k = known[&key].clone();
                k.hostname = if host.is_empty() { k.hostname } else { host };
                k
            } else {
                let ports = discovery::open_ports(&ip, crate::weak::ot_allowed(&st)).await;
                let hint = {
                    let w = discovery::fetch_hint(&st.web, &ip, &ports).await;
                    match &on {
                        Some(o) if w.is_empty() => o.clone(),
                        Some(o) => format!("{o} · {w}"),
                        None => w,
                    }
                };
                let vendor = if mac.is_empty() {
                    String::new()
                } else if discovery::mac_is_random(&mac) {
                    "random".to_string()
                } else if let Some(v) = discovery::oui(&mac).and_then(|o| vendors.get(&o).cloned()) {
                    v
                } else if lookup {
                    let o = discovery::oui(&mac).unwrap_or_default();
                    let v = discovery::lookup_vendor(&st.web, &o).await.unwrap_or_default();
                    vendors.insert(o, v.clone());
                    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                    v
                } else {
                    String::new()
                };
                let (kind, reason) = discovery::classify(&ports, &format!("{host} {hint} {vendor}"), on.is_some());
                let first_seen = known.get(&key).map(|k| k.first_seen).unwrap_or(now_s);
                let f = discovery::Found {
                    key: key.clone(),
                    mac,
                    ip: ip.clone(),
                    hostname: host,
                    kind: kind.into(),
                    reason_ru: discovery::reason_ru(&reason),
                    reason,
                    ports,
                    hint,
                    onvif: on,
                    vendor,
                    first_seen,
                    last_seen: now_s,
                };
                if !first && !known.contains_key(&key) {
                    let what = format!(
                        "{} {}{} — {}{}",
                        f.ip,
                        found_kind_word(&f.kind, false),
                        if f.hostname.is_empty() { String::new() } else { format!(" «{}»", f.hostname) },
                        f.reason,
                        if f.hint.is_empty() { String::new() } else { format!(" ({})", f.hint) }
                    );
                    let what_ru = format!(
                        "{} {}{} — {}",
                        f.ip,
                        found_kind_word(&f.kind, true),
                        if f.hostname.is_empty() { String::new() } else { format!(" «{}»", f.hostname) },
                        f.reason_ru
                    );
                    tracing::info!(ip = %f.ip, kind = %f.kind, "new device on the farm network");
                    tokio::spawn(alert(
                        st.clone(),
                        format!("🔌 PENTAFRAME: new device on the farm network: {what}. Connect: /adopt {ip} / новое устройство в сети фермы: {what_ru}. Подключить: /adopt {ip}"),
                    ));
                }
                f
            };
            known.insert(key, f.clone());
            current.push(f);
        }
        first = false;
        current.sort_by_key(|a| a.ip.parse::<std::net::Ipv4Addr>().ok());
        *st.found.lock().unwrap() = current;
    }
}

/// Finding devices goes on only with the owner's confirmation that the network is
/// theirs (or that they have permission); off at any time.
pub fn set_discovery(o: &mut settings::FarmOptions, on: bool, my_network: bool, via: &str) -> Result<(), &'static str> {
    if on && !my_network {
        return Err("finding devices looks at every device on this network: confirm it is your network or that you have permission (my_network: true)");
    }
    o.discover_allowed = on;
    o.discover_allowed_at = if on { now() } else { 0 };
    o.discover_allowed_via = if on { via.to_string() } else { String::new() };
    if on {
        tracing::warn!(via, "finding devices on the network turned on: the owner confirmed it is their network");
    } else {
        tracing::info!(via, "finding devices on the network turned off");
    }
    Ok(())
}

pub fn found_kind_word(kind: &str, ru: bool) -> &'static str {
    let (r, e) = match kind {
        "camera" => ("камера или видеорегистратор", "camera or video recorder"),
        "nas" => ("сетевое хранилище (NAS)", "network storage (NAS)"),
        "printer" => ("принтер", "printer"),
        "ot" => ("промышленный контроллер", "industrial controller"),
        "router" => ("роутер", "router"),
        "computer" => ("компьютер", "computer"),
        _ => ("устройство", "device"),
    };
    if ru {
        r
    } else {
        e
    }
}

pub(crate) fn find_found(st: &AppState, key: &str) -> Option<discovery::Found> {
    let k = key.to_lowercase();
    st.found.lock().unwrap().iter().find(|f| f.key == k || f.ip == k || (!f.mac.is_empty() && f.mac == k)).cloned()
}

/// Connect a found device: it becomes an external device farm apps reach by name.
/// Returns the device and what to do next.
pub(crate) async fn adopt_found(
    st: &AppState,
    key: &str,
    name: Option<String>,
    kind: Option<String>,
    ru: bool,
) -> Result<(settings::ExternalDevice, String), AppError> {
    let f = find_found(st, key).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such found device: see /found"))?;
    let taken: Vec<String> = st.settings.read().unwrap().devices.iter().map(|d| d.name.clone()).collect();
    let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| discovery::suggest_name(&f, &taken));
    let kind = kind.filter(|k| !k.is_empty()).unwrap_or_else(|| discovery::device_kind(&f.kind).to_string());
    let mut ports: Vec<u16> = f.ports.iter().copied().filter(|p| ![502u16, 102, 44818].contains(p) || f.kind == "ot").take(16).collect();
    if ports.is_empty() {
        ports.push(80);
    }
    let d = settings::ExternalDevice {
        name: name.clone(),
        kind,
        address: f.ip.clone(),
        ports,
        nfs_path: None,
        note: [f.hostname.as_str(), f.hint.as_str(), f.reason.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · "),
    };
    settings::validate_device(&d).map_err(bad_request)?;
    st.kube.apply_device(&d).await.map_err(kube_error)?;
    let mut s = st.settings.read().unwrap().clone();
    s.devices.retain(|x| x.name != d.name);
    s.devices.push(d.clone());
    st.save_settings(s)?;
    st.found.lock().unwrap().retain(|x| x.key != f.key);
    tracing::info!(device = %d.name, address = %d.address, "found device connected");
    Ok((d, discovery::next_step(&f.kind, &name, &f.ip, ru)))
}

pub(crate) fn hide_found(st: &AppState, key: &str) -> Result<String, AppError> {
    let f = find_found(st, key).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such found device: see /found"))?;
    let mut s = st.settings.read().unwrap().clone();
    if !s.hidden_devices.contains(&f.key) {
        s.hidden_devices.push(f.key.clone());
    }
    st.save_settings(s)?;
    st.found.lock().unwrap().retain(|x| x.key != f.key);
    Ok(f.ip)
}

pub(crate) async fn list_found(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let list = st.found.lock().unwrap().clone();
    let on = st.settings.read().unwrap().options.discover_allowed;
    let hidden = st.settings.read().unwrap().hidden_devices.len();
    let ports: std::collections::HashMap<u16, &str> = discovery::PORTS.iter().copied().collect();
    Ok(Json(serde_json::json!({ "enabled": on, "hidden": hidden, "found": list, "port_names": ports })))
}

#[derive(Deserialize, Default)]
pub(crate) struct AdoptReq {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    lang: Option<String>,
}

pub(crate) async fn adopt_found_api(
    State(st): State<Shared>,
    Path(key): Path<String>,
    headers: HeaderMap,
    body: Option<Json<AdoptReq>>,
) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let r = body.map(|b| b.0).unwrap_or_default();
    let ru = r.lang.as_deref().unwrap_or("ru") == "ru";
    let (d, next) = adopt_found(&st, &key, r.name, r.kind, ru).await?;
    Ok(Json(serde_json::json!({ "device": d, "next": next })))
}

/// Who made this device: one look-up on the owner's request (even with the automatic look-up off).
pub(crate) async fn found_vendor_api(State(st): State<Shared>, Path(key): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let f = find_found(&st, &key).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such found device: see /found"))?;
    if f.mac.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "this device's MAC address is not known (it is on another network segment)"));
    }
    let vendor = if discovery::mac_is_random(&f.mac) {
        "random".to_string()
    } else {
        let o = discovery::oui(&f.mac).ok_or_else(|| err(StatusCode::BAD_REQUEST, "bad MAC"))?;
        discovery::lookup_vendor(&st.web, &o).await.ok_or_else(|| err(StatusCode::BAD_GATEWAY, "maclookup.app does not know this maker (or is unreachable)"))?
    };
    let mut list = st.found.lock().unwrap();
    if let Some(x) = list.iter_mut().find(|x| x.key == f.key) {
        x.vendor = vendor.clone();
        let (kind, reason) = discovery::classify(&x.ports, &format!("{} {} {}", x.hostname, x.hint, vendor), x.onvif.is_some());
        x.kind = kind.into();
        x.reason_ru = discovery::reason_ru(&reason);
        x.reason = reason;
    }
    Ok(Json(serde_json::json!({ "vendor": vendor })))
}

pub(crate) async fn hide_found_api(State(st): State<Shared>, Path(key): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    hide_found(&st, &key)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The camera recorder in "ask" mode: tells the owner once when its space is full.
pub(crate) async fn recorder_watch(st: Shared) {
    let mut full = false;
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(120));
    loop {
        tick.tick().await;
        if !st.election.is_leader() || st.cfg.standalone {
            continue;
        }
        let Ok(status) = tgcmd::recorder_exec(&st, "cat /data/STATUS 2>/dev/null").await else { continue };
        let now_full = status.starts_with("FULL");
        if now_full && !full {
            alert(
                st.clone(),
                format!("📹 Видеорегистратор: место кончилось, запись остановлена ({}). Продолжить с перезаписью старых записей: /recorder ok, или /recorder limit N.\n📹 Camera recorder: the space is full, recording paused. Go on overwriting: /recorder ok", status.trim()),
            )
            .await;
        }
        full = now_full;
    }
}
