//! Options: what the farm does by itself (moved from main.rs).

use crate::*;

// ---------- options: what the farm does by itself ----------

/// Kept where the panel's service may write (/etc is read-only for it); pf-update also
/// honours the old /etc/pf/no-auto-update.
pub(crate) const NO_AUTO_UPDATE: &str = "/var/lib/pf-registry/no-auto-update";

pub(crate) async fn get_options(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    let rc = st.remote_cfg();
    Ok(Json(serde_json::json!({
        "options": s.options,
        "auto_update": !std::path::Path::new(NO_AUTO_UPDATE).exists() && !std::path::Path::new("/etc/pf/no-auto-update").exists(),
        "approval": settings::approval_str(st.approval()),
        "storage": match st.storage() { orchestrator::Storage::Local => "local", orchestrator::Storage::Nfs { .. } => "nfs" },
        "notify": s.notify.as_ref().is_some_and(|n| !n.email.is_empty() && !n.off),
        "notify_set": s.notify.as_ref().is_some_and(|n| !n.email.is_empty()),
        "vpn": rc.as_ref().is_some_and(|c| remote::server_public(c).is_some()) && std::path::Path::new("/sys/class/net/pf-remote").exists(),
        "twofa": st.totp_secret().is_some(),
        "telegram": s.telegram.as_ref().is_some_and(|t| !t.token.is_empty() && !t.off),
        "telegram_set": s.telegram.as_ref().is_some_and(|t| !t.token.is_empty()),
        "vpn_set": rc.as_ref().is_some_and(|c| remote::server_public(c).is_some()),
        "ai": brain_settings(&st).api_key.len() > 3 || brain_settings(&st).local_only,
        "step_approval": brain_settings(&st).policy,
        "languages": lang::list().len(),
        "ssh_2fa": s.ssh_2fa,
        "tg_2fa": s.tg_2fa,
        "vpn_farm": s.vpn.farm,
        "vpn_pentest": s.vpn.pentest,
    })))
}

#[derive(Deserialize)]
pub(crate) struct OptionsReq {
    autosleep: Option<bool>,
    sleep_after_min: Option<u32>,
    auto_lite: Option<bool>,
    split_by_default: Option<bool>,
    auto_update: Option<bool>,
    discover_devices: Option<bool>,
    /// Any automatic action by its key (settings::AUTOMATIONS): {"auto_place": false}.
    #[serde(flatten)]
    switches: std::collections::HashMap<String, serde_json::Value>,
    /// Everything by hand: every automatic action off, joining with approval, no device finding.
    #[serde(default)]
    all_manual: bool,
    /// Turning finding on needs the owner's word: "this is my network or I have permission".
    #[serde(default)]
    my_network: bool,
}

pub(crate) async fn set_options(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<OptionsReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let o = &mut s.options;
    if let Some(v) = r.autosleep {
        o.autosleep = v;
    }
    if let Some(v) = r.sleep_after_min {
        o.sleep_after_min = v.clamp(1, 1440);
    }
    if let Some(v) = r.auto_lite {
        o.auto_lite = v;
    }
    if let Some(v) = r.split_by_default {
        o.split_by_default = v;
    }
    if let Some(v) = r.discover_devices {
        set_discovery(o, v, r.my_network, "panel").map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    }
    for (k, v) in &r.switches {
        if let Some(b) = v.as_bool() {
            if !o.set(k, b) {
                return Err(err(StatusCode::BAD_REQUEST, &format!("no such option: {k}")));
            }
            tracing::info!(option = %k, on = b, "farm option changed");
        }
    }
    let mut manual = false;
    if r.all_manual {
        for (k, _, _) in settings::AUTOMATIONS {
            o.set(k, false);
        }
        let _ = set_discovery(o, false, false, "panel");
        s.approval = Some(ApprovalMode::Strict);
        manual = true;
        tracing::warn!("everything by hand: every automatic action switched off from the panel");
    }
    st.save_settings(s)?;
    let auto_update = if manual { Some(false) } else { r.auto_update };
    if let Some(v) = auto_update {
        if v {
            let _ = std::fs::remove_file(NO_AUTO_UPDATE);
        } else {
            let _ = std::fs::create_dir_all("/var/lib/pf-registry");
            std::fs::write(NO_AUTO_UPDATE, "off from the panel (Options)\n")
                .map_err(|e| AppError(StatusCode::INTERNAL_SERVER_ERROR, format!("{NO_AUTO_UPDATE}: {e}")))?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Can this computer sleep and be woken? A wired Linux worker of the farm, not a VM,
/// not a laptop, not where the farm itself runs.
pub(crate) fn may_sleep(n: &NodeRow) -> bool {
    let p = &n.passport;
    let vm = format!("{} {}", p.vendor, p.model).to_lowercase();
    let wired = p.nics.iter().any(|x| !x.name.starts_with("wl") && !x.name.starts_with("ww") && pxe::normalize_mac(&x.mac).is_some());
    n.status == NodeStatus::Active
        && !n.asleep
        && !n.control_desired
        && !n.control_actual
        && n.host.is_none()
        && n.parent.is_none()
        && p.form != "laptop"
        && wired
        && !["virtualbox", "vmware", "qemu", "kvm", "hyper-v", "virtual machine", "bochs"].iter().any(|v| vm.contains(v))
}

/// Autosleep (Options): workers with nothing to do for a while power off; when apps or
/// computations wait for room, the biggest sleeping one is woken by Wake-on-LAN.
pub(crate) async fn autosleep_loop(st: Shared) {
    let mut idle_since: std::collections::HashMap<String, u64> = Default::default();
    let mut last_wake = 0u64;
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
    loop {
        tick.tick().await;
        let opt = st.settings.read().unwrap().options.clone();
        if !opt.autosleep || !st.election.is_leader() || st.cfg.standalone || st.kube.dry_run() {
            idle_since.clear();
            continue;
        }
        let rows = st.db.lock().unwrap().list().unwrap_or_default();
        let busy = st.kube.pods_per_node().await.unwrap_or_default();
        // Work waiting for room: wake the biggest sleeper (at most one every 3 minutes).
        if st.kube.unschedulable_pods().await.unwrap_or(0) > 0 && now() > last_wake + 180 {
            if let Some(z) = rows.iter().filter(|n| n.asleep && n.status == NodeStatus::Active).max_by_key(|n| n.passport.ram_mb) {
                if do_wake(&st, &z.node_id).await.is_ok() {
                    last_wake = now();
                    tracing::info!(node = %z.name, "autosleep: work is waiting, woke a sleeping computer");
                }
            }
        }
        let windows: std::collections::HashSet<String> = sessions::list(&st).await.into_iter().map(|s| s.node).collect();
        for n in rows.iter() {
            let idle = may_sleep(n) && busy.get(&n.name).copied().unwrap_or(0) == 0 && !windows.contains(&n.name);
            if !idle {
                idle_since.remove(&n.node_id);
                continue;
            }
            let since = *idle_since.entry(n.node_id.clone()).or_insert_with(now);
            if now() >= since + opt.sleep_after_min as u64 * 60 {
                idle_since.remove(&n.node_id);
                match do_sleep(&st, &n.node_id).await {
                    Ok(_) => tracing::info!(node = %n.name, minutes = opt.sleep_after_min, "autosleep: idle, powering off"),
                    Err(AppError(_, e)) => tracing::warn!(node = %n.name, "autosleep: {e}"),
                }
            }
        }
    }
}

pub(crate) async fn notify_loop(st: Shared) {
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(300));
    loop {
        tick.tick().await;
        if !st.election.is_leader() {
            continue;
        }
        let Some(n) = st.settings.read().unwrap().notify.clone().filter(|n| !n.off) else {
            continue;
        };
        let last = *st.last_notify.lock().unwrap();
        let reason = match last {
            None => ("the farm started or the control node changed", "ферма включилась или сменился главный узел"),
            Some(t) if n.daily && now().saturating_sub(t) >= 86_400 => ("daily check", "ежедневная проверка"),
            _ => continue,
        };
        let (subject, body) = status_mail(&st, reason).await;
        match mailoauth::send(&st, &n, &subject, &body).await {
            Ok(()) => {
                *st.last_notify.lock().unwrap() = Some(now());
                tracing::info!(to = %n.email, "status email sent");
            }
            Err(e) => tracing::warn!("status email failed: {e:#}"),
        }
    }
}

pub(crate) async fn leader_info(State(st): State<Shared>) -> Json<LeaderInfo> {
    let s = st.election.snapshot();
    Json(LeaderInfo { ha: st.election.ha, self_id: st.election.id.clone(), is_leader: s.is_leader, leader_id: s.leader_id, leader_url: s.leader_url })
}

pub(crate) const FWD_AUTH: &str = "x-pf-forward-auth";
pub(crate) const FWD_CLIENT: &str = "x-pf-client-ip";

/// Proof that a request was forwarded by another replica of this registry
/// (all replicas share admin_token). Lets the leader trust the client IP header.
pub(crate) fn forward_proof(st: &AppState) -> String {
    sha256_hex(&format!("pf-forward:{}", st.cfg.admin_token))
}

/// Real client IP: the forwarding replica's header if the forward is authentic.
pub(crate) fn client_ip(st: &AppState, headers: &HeaderMap, peer: SocketAddr) -> String {
    let authentic = headers.get(FWD_AUTH).and_then(|v| v.to_str().ok()).is_some_and(|v| secret_eq(v, &forward_proof(st)));
    if authentic {
        if let Some(ip) = headers.get(FWD_CLIENT).and_then(|v| v.to_str().ok()) {
            if ip.parse::<std::net::IpAddr>().is_ok() {
                return ip.to_string();
            }
        }
    }
    peer.ip().to_string()
}

/// Followers transparently proxy every request to the leader. A redirect would
/// not do: browsers and HTTP clients drop the Authorization header when a
/// redirect goes to another host or port.
/// Admin actions outside the console (app installs, settings, node buttons) go to the history
/// too, in words: what was asked, for what, with the request's details and, on failure, why.
pub(crate) async fn audit_actions(State(st): State<Shared>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let method = req.method().clone();
    let skip = method == axum::http::Method::GET
        || method == axum::http::Method::HEAD
        || !path.starts_with("/api/v1/")
        || ["/heartbeat", "/register", "/redeem", "/login", "/logout", "/console", "/brain/files", "/sessions/"].iter().any(|x| path.contains(x))
        || (path.starts_with("/api/v1/nodes/") && path.ends_with("/passport"));
    let admin = req.headers().get(axum::http::header::AUTHORIZATION).is_some();
    if skip || !admin {
        return next.run(req).await;
    }
    let who = accounts::who(&st, req.headers()).map(|(n, _)| n);
    // Small JSON bodies are kept (masked) so the log says what exactly was asked.
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, 64 * 1024).await.unwrap_or_default();
    let detail = audit::body_summary(&bytes);
    let req = Request::from_parts(parts, axum::body::Body::from(bytes));
    let res = next.run(req).await;
    let code = res.status();
    if code == StatusCode::UNAUTHORIZED {
        return res;
    }
    let what = audit::describe(&st, method.as_str(), path.trim_start_matches("/api/v1"));
    let via = match who.as_deref() {
        Some("owner") | None => "panel".to_string(),
        Some(u) => format!("panel:{u}"),
    };
    audit::log(&st, &via, "in", "farm", &if detail.is_empty() { what } else { format!("{what}\n{detail}") }, None, None);
    let (parts, body) = res.into_parts();
    let bytes = axum::body::to_bytes(body, 256 * 1024).await.unwrap_or_default();
    let answer = if code.is_success() {
        format!("✅ {} ({})", audit::ok_word(code), code.as_u16())
    } else {
        let why = serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .and_then(|v| v["error"].as_str().map(String::from))
            .unwrap_or_else(|| String::from_utf8_lossy(&bytes).chars().take(400).collect());
        format!("⚠️ {} ({}): {}", audit::fail_word(code), code.as_u16(), if why.trim().is_empty() { "—".into() } else { why })
    };
    audit::log(&st, &via, "out", "farm", &answer, Some(code.is_success()), None);
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

pub(crate) async fn follow_leader(State(st): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    if !st.election.ha || st.election.is_leader() || path == "/healthz" || path == "/api/v1/leader" || path == "/" {
        return next.run(req).await;
    }
    if req.headers().contains_key(FWD_AUTH) {
        // Already forwarded once and we are not leader either: stale view, don't loop.
        return err(StatusCode::SERVICE_UNAVAILABLE, "leader is changing, retry in a few seconds").into_response();
    }
    let Some(leader) = st.election.snapshot().leader_url else {
        // No leader known: usually the cluster (k3s) is not answering. Answer here anyway so
        // the panel works and shows why: everything when this is the only control computer
        // (nobody else could be writing), otherwise reading and signing in only.
        let only_control = st.db.lock().unwrap().list().unwrap_or_default().iter().filter(|n| n.control_desired || n.control_actual).count() <= 1;
        let read = req.method() == axum::http::Method::GET || path == "/api/v1/login" || path == "/api/v1/logout";
        if only_control || read {
            return next.run(req).await;
        }
        return err(
            StatusCode::SERVICE_UNAVAILABLE,
            "the farm's cluster is not answering yet, so changes wait (reading works): after power-on 1-3 minutes; longer: /status, journalctl -u k3s",
        )
        .into_response();
    };
    let pq = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or(path);
    let url = format!("{}{}", leader.trim_end_matches('/'), pq);
    let ip = client_ip(&st, req.headers(), peer);
    let (parts, body) = req.into_parts();
    let Ok(body) = axum::body::to_bytes(body, 1 << 20).await else {
        return err(StatusCode::PAYLOAD_TOO_LARGE, "request too large").into_response();
    };
    let mut fwd = st.http.request(parts.method.clone(), &url).body(body);
    for (k, v) in parts.headers.iter() {
        let n = k.as_str();
        if n != "host" && n != "content-length" && n != "connection" && n != FWD_CLIENT {
            fwd = fwd.header(k, v);
        }
    }
    fwd = fwd.header(FWD_AUTH, forward_proof(&st)).header(FWD_CLIENT, ip);
    match fwd.send().await {
        Ok(resp) => {
            let status = resp.status();
            let ctype = resp.headers().get("content-type").cloned();
            let bytes = resp.bytes().await.unwrap_or_default();
            let mut out = Response::new(axum::body::Body::from(bytes));
            *out.status_mut() = status;
            if let Some(c) = ctype {
                out.headers_mut().insert("content-type", c);
            }
            out
        }
        Err(e) => {
            tracing::warn!(%leader, "forward to leader failed: {e}");
            err(StatusCode::BAD_GATEWAY, "leader unreachable, retry in a few seconds").into_response()
        }
    }
}

/// The panel page: never from a browser's cache, so an update shows at once.
pub(crate) async fn panel() -> axum::response::Response {
    use axum::response::IntoResponse;
    ([(axum::http::header::CACHE_CONTROL, "no-cache, must-revalidate")], axum::response::Html(include_str!("panel.html"))).into_response()
}

/// Every answer says which version answers: an open panel reloads itself after an update.
pub(crate) async fn version_header(mut res: axum::response::Response) -> axum::response::Response {
    res.headers_mut().insert("x-pf-version", axum::http::HeaderValue::from_static(env!("PF_VERSION")));
    res
}

pub(crate) async fn health() -> &'static str {
    "ok"
}
