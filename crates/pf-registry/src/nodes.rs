//! Node endpoints: registration, heartbeats, passports (moved from main.rs).

use crate::*;

// ---------- node endpoints ----------

/// A node whose NIC carries a host's VM MAC is that host's farm VM: link it,
/// and if the host was chosen as a control node, make the VM one.
pub(crate) fn link_vm_node(db: &db::Db, node_id: &str, p: &Passport) -> anyhow::Result<()> {
    if p.is_host() {
        return Ok(());
    }
    for h in db.list()? {
        let Some(hs) = &h.host else { continue };
        if h.status == NodeStatus::Retired || !p.nics.iter().any(|n| n.mac.eq_ignore_ascii_case(&hs.vm_mac)) {
            continue;
        }
        let me = db.by_id(node_id)?;
        if me.as_ref().and_then(|m| m.parent.as_deref()) != Some(&h.node_id) {
            db.set_parent(node_id, &h.node_id)?;
            tracing::info!(host = %h.name, "farm VM of a host registered");
        }
        if hs.role == HostRole::Control && !me.is_some_and(|m| m.control_desired) {
            db.set_control_desired(node_id, true)?;
        }
    }
    Ok(())
}

pub(crate) async fn register(State(st): State<Shared>, Json(p): Json<Passport>) -> ApiResult<RegisterResponse> {
    valid_passport(&p)?;
    let db = st.db.lock().unwrap();
    if let Some(existing) = db.by_machine(&p.machine_id)? {
        link_vm_node(&db, &existing.node_id, &p)?;
        // Known machine (reboot / came back): keep its identity and status...
        let old_key = existing.passport.public_key.clone();
        db.update_passport(&existing.node_id, &p)?;
        // ...unless it shows up with a different identity key: reinstall or impostor.
        // Trusted mode (plug and play) accepts the new key; strict mode asks again.
        if old_key.is_some() && old_key != p.public_key && st.approval() == ApprovalMode::Trusted {
            tracing::warn!(node = %existing.name, "identity key changed (reinstall?): accepted in trusted mode");
        }
        if existing.status == NodeStatus::Pending && st.approval() == ApprovalMode::Trusted {
            db.set_status(&existing.node_id, NodeStatus::Approved)?;
            return Ok(Json(RegisterResponse { node_id: existing.node_id, name: existing.name, status: NodeStatus::Approved }));
        }
        if old_key.is_some() && old_key != p.public_key && existing.status != NodeStatus::Retired && st.approval() == ApprovalMode::Strict {
            db.set_status(&existing.node_id, NodeStatus::Pending)?;
            tracing::warn!(node = %existing.name, "identity key changed: node needs approval again");
            return Ok(Json(RegisterResponse { node_id: existing.node_id, name: existing.name, status: NodeStatus::Pending }));
        }
        tracing::info!(node = %existing.name, status = existing.status.as_str(), "node re-registered");
        return Ok(Json(RegisterResponse { node_id: existing.node_id, name: existing.name, status: existing.status }));
    }
    let node_id = random_hex(8);
    let name = rules::hostname_for(&st.cfg.hostname_prefix, &p, &node_id);
    let status = match st.approval() {
        ApprovalMode::Strict => NodeStatus::Pending,
        ApprovalMode::Trusted => NodeStatus::Approved,
    };
    let row = NodeRow {
        node_id: node_id.clone(),
        machine_id: p.machine_id.clone(),
        name: name.clone(),
        status,
        role: None,
        address: None,
        node_key_hash: None,
        last_seen: None,
        load1: None,
        mem_available_mb: None,
        control_desired: false,
        control_actual: false,
        last_ip: None,
        temp_c: None,
        power_off_requested: false,
        asleep: false,
        reinstall_requested: false,
        created_at: now(),
        host: p.is_host().then(|| db::HostState { role: HostRole::None, vm: None, vm_mac: vm_mac(&node_id) }),
        parent: None,
        passport: p,
    };
    db.insert(&row)?;
    link_vm_node(&db, &node_id, &row.passport)?;
    tracing::info!(node = %name, status = status.as_str(), "new node discovered");
    Ok(Json(RegisterResponse { node_id, name, status }))
}

#[derive(Deserialize)]
pub(crate) struct TicketQuery {
    machine_id: String,
    /// Unix seconds, signed together with the node id.
    #[serde(default)]
    ts: u64,
    /// Ed25519 signature (hex) of `ticket_message(node_id, ts)`.
    #[serde(default)]
    sig: String,
}

/// How far a signed timestamp may be from the registry clock.
pub(crate) const SIG_WINDOW_SECS: u64 = 300;

pub(crate) async fn ticket(State(st): State<Shared>, Path(node_id): Path<String>, Query(q): Query<TicketQuery>) -> ApiResult<TicketResponse> {
    let db = st.db.lock().unwrap();
    let node = db.by_id(&node_id)?.filter(|n| n.machine_id == q.machine_id).ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    // Knowing the node id and machine id is not enough: prove possession of the node's key.
    let Some(pk) = node.passport.public_key.as_deref() else {
        return Err(err(StatusCode::FORBIDDEN, "node has no identity key: update pf-agent"));
    };
    if now().abs_diff(q.ts) > SIG_WINDOW_SECS || !verify_sig(pk, &ticket_message(&node_id, q.ts), &q.sig) {
        return Err(err(StatusCode::FORBIDDEN, "bad signature or clock skew"));
    }
    if !node.status.may_join() {
        return Ok(Json(TicketResponse { status: node.status, ticket: None, expires_at: None }));
    }
    let ticket = random_hex(32);
    let expires_at = now() + st.cfg.ticket_ttl_secs;
    db.add_ticket(&sha256_hex(&ticket), &node_id, expires_at)?;
    Ok(Json(TicketResponse { status: node.status, ticket: Some(ticket), expires_at: Some(expires_at) }))
}

pub(crate) async fn redeem(State(st): State<Shared>, Json(req): Json<RedeemRequest>) -> ApiResult<JoinConfig> {
    let db = st.db.lock().unwrap();
    let t = now();
    let node = db.by_id(&req.node_id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    if !node.status.may_join() {
        return Err(err(StatusCode::FORBIDDEN, "node may not join"));
    }
    // Check the signature before touching the ticket, so a sniffed ticket
    // cannot even be burned by someone without the node's key.
    let signed = node.passport.public_key.as_deref().is_some_and(|pk| verify_sig(pk, &redeem_message(&req.node_id, &req.ticket), &req.signature));
    if !signed {
        return Err(err(StatusCode::FORBIDDEN, "redeem must be signed by the node's identity key"));
    }
    if !db.consume_ticket(&sha256_hex(&req.ticket), &req.node_id, t)? {
        return Err(err(StatusCode::FORBIDDEN, "invalid, used or expired ticket"));
    }
    if node.passport.is_host() {
        // A Windows/macOS/FreeBSD computer never runs k3s: it gets no cluster token
        // and no farm address, only a heartbeat key. Its VM joins on its own.
        let node_key = random_hex(32);
        db.activate(&node.node_id, "host", None, &sha256_hex(&node_key), t)?;
        tracing::info!(node = %node.name, os = %node.passport.os, "host computer joined");
        return Ok(Json(JoinConfig {
            node_id: node.node_id,
            hostname: node.name,
            address: None,
            role: "host".into(),
            labels: Default::default(),
            k3s: K3sJoin { server_url: String::new(), token: String::new() },
            node_key,
            heartbeat_secs: st.cfg.heartbeat_secs,
            registries: registry_urls(&st, &db.list()?),
        }));
    }
    let k3s_token = st.cfg.k3s_token().map_err(AppError::from)?;

    let role = rules::role_for(&node.passport, &st.cfg.rules);
    let labels = rules::labels_for(&node.passport, &role);
    let address = match &node.address {
        // Keep the address the node already had.
        Some(a) => {
            let pool = st.cfg.address_pool.as_ref();
            pool.map(|p| AddressAssignment { address_cidr: a.clone(), gateway: p.gateway.to_string(), dns: p.dns.iter().map(|d| d.to_string()).collect() })
        }
        None => allocate_address(&st.cfg, &db.used_addresses()?)?,
    };
    if req.control && !node.control_desired && node.node_key_hash.is_none() {
        // A node that is already a control node on its very first join (the bootstrap one)
        // is adopted as such. Later joins never override an admin's demotion.
        db.set_control_desired(&node.node_id, true)?;
    }
    let registries = registry_urls(&st, &db.list()?);
    let node_key = random_hex(32);
    db.activate(&node.node_id, &role, address.as_ref().map(|a| a.address_cidr.as_str()), &sha256_hex(&node_key), t)?;
    tracing::info!(node = %node.name, role = %role, "node joined");
    Ok(Json(JoinConfig {
        node_id: node.node_id,
        hostname: node.name,
        address,
        role,
        labels,
        k3s: K3sJoin { server_url: st.cfg.k3s.server_url.clone(), token: k3s_token },
        node_key,
        heartbeat_secs: st.cfg.heartbeat_secs,
        registries,
    }))
}

/// What a host computer should do with its farm VM.
pub(crate) fn host_directive(st: &AppState, db: &db::Db, node: &NodeRow, hs: &db::HostState, vm: Option<&VmReport>) -> anyhow::Result<Option<Directive>> {
    let state = vm.map(|v| v.state);
    match hs.role {
        HostRole::Worker | HostRole::Control => {
            if matches!(state, Some(VmState::Running) | Some(VmState::Error)) {
                return Ok(None); // running, or no hypervisor (shown in the panel)
            }
            let Some((cpus, mem_mb)) = vm_size(&node.passport) else {
                return Ok(None); // too little memory (shown in the panel)
            };
            let join_url = st.cfg.pxe.as_ref().map(|p| format!("{}/install-node.sh", p.image_url.trim_end_matches('/')));
            tracing::info!(node = %node.name, cpus, mem_mb, "sending: start the farm VM");
            Ok(Some(Directive::EnsureVm { spec: VmSpec { name: "pf-node".into(), cpus, mem_mb, disk_gb: 64, mac: hs.vm_mac.clone(), join_url } }))
        }
        HostRole::None => {
            // A control VM steps down first (quorum), then stops.
            let child_control = db.child_of(&node.node_id)?.is_some_and(|c| c.control_actual);
            if state == Some(VmState::Running) && !child_control {
                tracing::info!(node = %node.name, "sending: stop the farm VM");
                return Ok(Some(Directive::StopVm { name: "pf-node".into() }));
            }
            Ok(None)
        }
    }
}

/// URLs of every registry replica: the leader plus all control nodes.
pub(crate) fn registry_urls(st: &AppState, nodes: &[NodeRow]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let ls = st.election.snapshot();
    if let Some(u) = ls.leader_url.or_else(|| st.election.url.clone()) {
        v.push(u);
    }
    for n in nodes.iter().filter(|n| n.control_actual && n.status != NodeStatus::Retired) {
        if let Some(ip) = &n.last_ip {
            let u = format!("{}://{ip}:{}", st.cfg.scheme(), st.cfg.port());
            if !v.contains(&u) {
                v.push(u);
            }
        }
    }
    v
}

pub(crate) async fn heartbeat(
    State(st): State<Shared>,
    Path(node_id): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(hb): Json<Heartbeat>,
) -> ApiResult<HeartbeatReply> {
    let key = bearer(&headers).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "node key required"))?;
    let db = st.db.lock().unwrap();
    let node = db.by_id(&node_id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    match &node.node_key_hash {
        Some(h) if secret_eq(&sha256_hex(key), h) => {}
        _ => return Err(err(StatusCode::UNAUTHORIZED, "bad node key")),
    }
    if node.status == NodeStatus::Retired {
        return Err(err(StatusCode::GONE, "node retired"));
    }
    let ip = client_ip(&st, &headers, peer);
    // The computer the farm runs on talks to it over 127.0.0.1: its address for people is its
    // own address in the network (SSH to a VM, /status, links for other farms).
    let ip = if ip.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback()) { lan_ip().unwrap_or(ip) } else { ip };
    let was_asleep = node.asleep;
    db.touch(&node_id, now(), hb.load1, hb.mem_available_mb, hb.control, &ip, hb.temp_c)?;
    if let Some(usb) = &hb.usb {
        if usb.len() <= 64 && usb.iter().all(|u| valid_busid(&u.busid) && u.name.len() <= 128 && u.id.len() <= 16) && *usb != node.passport.usb {
            let mut p = node.passport.clone();
            p.usb = usb.clone();
            db.update_passport(&node_id, &p)?;
        }
    }
    if let Some(links) = &hb.links {
        let ok = links.len() <= 64 && links.iter().all(|l| pf_proto::valid_link_id(&l.id) && l.kind.len() <= 16 && l.name.len() <= 128 && l.driver.len() <= 32);
        if ok && *links != node.passport.links {
            let mut p = node.passport.clone();
            p.links = links.clone();
            db.update_passport(&node_id, &p)?;
        }
    }
    if let Some(ready) = &hb.gpus_ready {
        if ready.len() <= 3 && ready.iter().all(|g| ["nvidia", "amd", "intel"].contains(&g.as_str())) && *ready != node.passport.gpus_ready {
            let mut p = node.passport.clone();
            p.gpus_ready = ready.clone();
            db.update_passport(&node_id, &p)?;
            tracing::info!(node = %node.name, gpus = ?ready, "GPUs ready for containers changed");
            tokio::spawn(label_gpus(st.clone(), node.name.clone(), ready.clone()));
        }
    }
    if let Some(id) = hb.rustdesk_id.as_ref().filter(|i| (6..=32).contains(&i.len()) && i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
        if *id != node.passport.rustdesk_id {
            let mut p = node.passport.clone();
            p.rustdesk_id = id.clone();
            db.update_passport(&node_id, &p)?;
        }
    }
    if let Some(hs) = &node.host {
        if hs.vm != hb.vm {
            db.set_host(&node_id, &db::HostState { vm: hb.vm.clone(), ..hs.clone() })?;
        }
    }
    tracing::debug!(node = %node.name, load1 = hb.load1, mem_mb = hb.mem_available_mb, "heartbeat");
    st.live.lock().unwrap().insert(node_id.clone(), (hb.disk, hb.accepts_commands));
    crate::engines::seen(&node_id, hb.engine.as_ref(), &ip);
    if !hb.exec_results.is_empty() {
        let mut done = st.exec_done.lock().unwrap();
        for r in hb.exec_results.iter().take(32) {
            let mut r = r.clone();
            r.output = brain::tail(&r.output, 20_000).to_string();
            done.insert(r.id.clone(), r);
        }
        if done.len() > 256 {
            done.clear();
        }
    }
    if let Some(d) = &hb.disk {
        watch::disk(&st, &shown_name(&st, &node_id, &node.name), d);
    }
    if let Some(b) = hb.battery {
        let prev = st.batteries.lock().unwrap().insert(node_id.clone(), b);
        if let Some(text) = power_alert(&shown_name(&st, &node_id, &node.name), prev, b) {
            tracing::warn!("{text}");
            tokio::spawn(alert(st.clone(), text));
        }
    }

    let directive = if node.reinstall_requested && !hb.control && node.passport.installed {
        tracing::info!(node = %node.name, "sending: reboot for reinstall");
        Some(Directive::Reboot)
    } else if node.power_off_requested && !hb.control {
        db.power_off_sent(&node_id)?;
        tracing::info!(node = %node.name, "sending: power off");
        Some(Directive::PowerOff)
    } else if let Some(hs) = &node.host {
        host_directive(&st, &db, &node, hs, hb.vm.as_ref())?
    } else if node.control_desired != hb.control {
        let token = st.cfg.k3s_token().map_err(AppError::from)?;
        let role = node.role.clone().unwrap_or_else(|| rules::DEFAULT_ROLE.into());
        let labels = rules::labels_for(&node.passport, &role);
        let server_url = st.cfg.k3s.server_url.clone();
        if node.control_desired && k3s_on_sqlite() {
            // The ready VM runs k3s on SQLite; a second control node needs etcd first.
            if !ETCD_CONVERTING.swap(true, std::sync::atomic::Ordering::SeqCst) {
                tokio::spawn(async {
                    match convert_to_etcd().await {
                        Ok(()) => tracing::info!("k3s now runs on embedded etcd: more control nodes can join"),
                        Err(e) => tracing::error!("k3s: switching from SQLite to etcd failed: {e:#}"),
                    }
                    ETCD_CONVERTING.store(false, std::sync::atomic::Ordering::SeqCst);
                });
            }
            None
        } else if node.control_desired {
            tracing::info!(node = %node.name, "sending: promote to control node");
            Some(Directive::PromoteToControl {
                server_url,
                token,
                node_name: node.name.clone(),
                labels,
                advertise_url: format!("{}://{ip}:{}", st.cfg.scheme(), st.cfg.port()),
            })
        } else {
            tracing::info!(node = %node.name, "sending: demote to worker");
            Some(Directive::DemoteToWorker { server_url, token, node_name: node.name.clone(), labels })
        }
    } else {
        None
    };
    let registries = registry_urls(&st, &db.list()?);
    drop(db);
    if was_asleep && directive.is_none() {
        // Woke up: let k3s schedule work on it again.
        let st2 = st.clone();
        let name = node.name.clone();
        tokio::spawn(async move {
            if let Err(e) = st2.kube.uncordon(&name).await {
                tracing::warn!(node = %name, "uncordon failed: {e:#}");
            }
        });
    }
    // Linux computers share with usbip; Windows hosts with usbipd-win.
    let windows_host = node.host.is_some() && node.passport.os.to_lowercase().contains("windows");
    let usb_share = (node.host.is_none() || windows_host)
        .then(|| st.settings.read().unwrap().usb_shares.iter().filter(|u| u.node_id == node_id).map(|u| u.busid.clone()).collect());
    // A host's farm VM takes what its host shares.
    let usb_attach = node.parent.as_ref().and_then(|p| {
        let rows = st.db.lock().unwrap().list().unwrap_or_default();
        // The VM names its host (by name; an id works too).
        let host = rows.into_iter().find(|r| &r.name == p || &r.node_id == p)?;
        let ip = host.last_ip.clone().or(host.address.clone())?;
        let busids = st.settings.read().unwrap().usb_shares.iter().filter(|u| u.node_id == host.node_id).map(|u| u.busid.clone()).collect();
        Some(pf_proto::UsbAttach { host: ip, busids })
    });
    let exec = if hb.accepts_commands { st.exec_queue.lock().unwrap().remove(&node_id).unwrap_or_default() } else { vec![] };
    let net_tune = Some(st.settings.read().unwrap().options.net_tune);
    // Linux computers: the links they are the gateway of (an empty list lets them all go).
    let gateways = node.host.is_none().then(|| crate::links::for_node(&st, &node_id));
    // Only an agent that reports an engine gets told what to run (old agents: nothing changes).
    let engine = (node.host.is_none() && hb.engine.is_some()).then(|| crate::engines::want_for(&st, &node));
    let options = {
        let o = &st.settings.read().unwrap().options;
        Some(pf_proto::NodeOptions { auto_packages: o.auto_packages, laptop_power: o.laptop_power })
    };
    Ok(Json(HeartbeatReply { directive, registries, usb_share, exec, net_tune, usb_attach, gateways, engine, options }))
}

/// This computer's address in its network: a private IPv4 that is not the cluster's own
/// (10.42/10.43), not a VPN or tunnel (10.77, 10.78, 100.64/10) and not loopback.
pub(crate) fn lan_ip() -> Option<String> {
    let ips = crate::tls::local_ipv4s();
    let usable = |ip: &&String| {
        let Ok(a) = ip.parse::<std::net::Ipv4Addr>() else { return false };
        let o = a.octets();
        !a.is_loopback() && !(o[0] == 10 && matches!(o[1], 42 | 43 | 77 | 78 | 79)) && !(o[0] == 100 && (64..128).contains(&o[1])) && a.is_private()
    };
    ips.iter().find(usable).cloned()
}
