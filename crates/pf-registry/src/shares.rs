//! One-time download links: a file or a folder from the farm for someone outside, for a few
//! minutes. The link opens a page of its own (never the panel): a separate small server on
//! 127.0.0.1 that serves only `/s/<token>`, reached from the internet through a temporary
//! Cloudflare tunnel (no account, a random trycloudflare.com name) that closes by itself
//! when the last link runs out. In the farm's network the same link works on the panel's
//! address too.
//!
//! A link works N times (1 by default) until it runs out (10 minutes by default, at most 24 h);
//! a folder comes as a .tar.gz. Each download is in the hidden log with the address and is
//! told to the owner (Telegram, mail). Only the farm's data folders can be shared.

use crate::*;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Share {
    pub id: String,
    pub path: std::path::PathBuf,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub expires: u64,
    pub uses_left: u32,
    pub downloads: u32,
    pub by: String,
    /// Served from the computer that has the data (a share pod there), not from this one.
    pub remote: Option<String>,
}

#[derive(Default)]
struct Store {
    /// sha256(token) -> share
    shares: HashMap<String, Share>,
    /// The small server for links only, and the tunnel to it.
    port: u16,
    tunnel: Option<tokio::process::Child>,
    public: String,
}

fn state() -> &'static tokio::sync::Mutex<Store> {
    static S: OnceLock<tokio::sync::Mutex<Store>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Folders whose contents may be shared: the apps' data (Files, Media…) and the AI's files.
fn roots(st: &AppState) -> Vec<std::path::PathBuf> {
    [std::path::PathBuf::from(st.kube.data_root()), files::root(st)].into_iter().filter_map(|p| p.canonicalize().ok()).collect()
}

/// "files/report.pdf" (in the apps' data) or a full path inside one of the roots.
pub fn resolve(st: &AppState, p: &str) -> Result<std::path::PathBuf, &'static str> {
    let p = p.trim();
    if p.is_empty() || p.contains('\0') {
        return Err("which file or folder");
    }
    let cand = if p.starts_with('/') { std::path::PathBuf::from(p) } else { std::path::Path::new(st.kube.data_root()).join(p) };
    let real = cand.canonicalize().map_err(|_| "no such file or folder")?;
    if !roots(st).iter().any(|r| real.starts_with(r) && &real != r) {
        return Err("only files from the farm's data folders (apps' data, the AI's files) can be shared");
    }
    Ok(real)
}

#[derive(Deserialize, Default)]
pub struct BrowseQ {
    #[serde(default)]
    path: String,
}

/// What can be shared, folder by folder, for the panel's file picker. "" lists the starting
/// places: the apps' data folders here, the AI's files, and apps whose data is on another computer.
pub async fn browse(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<BrowseQ>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let p = q.path.trim().trim_end_matches('/').to_string();
    let entry = |name: String, path: String, m: Option<std::fs::Metadata>| {
        let dir = m.as_ref().is_some_and(|m| m.is_dir());
        let size = m.as_ref().filter(|m| !m.is_dir()).map(|m| m.len()).unwrap_or(0);
        let mtime = m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        serde_json::json!({ "name": name, "path": path, "dir": dir, "size": size, "mtime": mtime })
    };
    let hidden = |n: &str| n.starts_with('.') || n.starts_with("lost+found");
    if p.is_empty() {
        let mut out = vec![];
        let root = std::path::Path::new(st.kube.data_root());
        let mut here: Vec<String> = vec![];
        if let Ok(rd) = std::fs::read_dir(root) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if hidden(&n) || app_and_sub(&n).is_none() {
                    continue;
                }
                here.push(n.clone());
                out.push(entry(n.clone(), n, e.metadata().ok()));
            }
        }
        let ai = files::root(&st);
        if ai.is_dir() {
            out.push(entry("AI files".into(), ai.to_string_lossy().to_string(), std::fs::metadata(&ai).ok()));
        }
        // Apps whose data is on another computer or the NAS: the folder can be shared, not opened here.
        if let Ok(statuses) = st.kube.app_statuses(st.kube.catalog()).await {
            for a in statuses.into_iter().filter(|a| a.installed && a.app.data_path.is_some() && !here.contains(&a.app.name)) {
                if let Some((node, _)) = data_elsewhere(&st, &a.app.name).await {
                    out.push(serde_json::json!({ "name": a.app.name, "path": a.app.name, "dir": true, "size": 0, "mtime": 0, "elsewhere": node.unwrap_or_else(|| "NAS".into()) }));
                }
            }
        }
        out.sort_by_key(|e| e["name"].as_str().unwrap_or("").to_lowercase());
        return Ok(Json(serde_json::json!({ "path": "", "parent": null, "entries": out, "truncated": false })));
    }
    let cand = if p.starts_with('/') { std::path::PathBuf::from(&p) } else { std::path::Path::new(st.kube.data_root()).join(&p) };
    let real = cand.canonicalize().map_err(|_| err(StatusCode::NOT_FOUND, "no such folder"))?;
    if !roots(&st).iter().any(|r| real.starts_with(r)) || !real.is_dir() {
        return Err(err(StatusCode::BAD_REQUEST, "only the farm's data folders can be looked into"));
    }
    let mut out = vec![];
    let mut truncated = false;
    if let Ok(rd) = std::fs::read_dir(&real) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if hidden(&n) {
                continue;
            }
            if out.len() >= 1000 {
                truncated = true;
                break;
            }
            let meta = std::fs::metadata(e.path()).ok();
            out.push(entry(n.clone(), format!("{p}/{n}"), meta));
        }
    }
    out.sort_by_key(|e| (!e["dir"].as_bool().unwrap_or(false), e["name"].as_str().unwrap_or("").to_lowercase()));
    // Going up stops at the starting places.
    let parent =
        if roots(&st).iter().any(|r| r == &real) { Some(String::new()) } else { p.rsplit_once('/').map(|(a, _)| a.to_string()).or(Some(String::new())) };
    Ok(Json(serde_json::json!({ "path": p, "parent": parent, "entries": out, "truncated": truncated })))
}

fn dir_size(p: &std::path::Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if m.is_dir() {
        std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| dir_size(&e.path())).sum()
    } else {
        m.len()
    }
}

/// The small server that only gives files by link: started once, on a free local port.
async fn ensure_server(st: &Shared, s: &mut Store) -> Result<u16, String> {
    if s.port != 0 {
        return Ok(s.port);
    }
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let app = Router::new().route("/s/{token}", get(download)).route("/", get(|| async { (StatusCode::NOT_FOUND, "nothing here") })).with_state(st.clone());
    tokio::spawn(async move {
        let _ = axum::serve(l, app.into_make_service_with_connect_info::<SocketAddr>()).await;
    });
    s.port = port;
    Ok(port)
}

// The download goes on in the background and resumes where it stopped, so a slow line gets
// there in the end: the person is told to try again in a minute rather than waiting here.
const CLOUDFLARED: &str = r#"
command -v cloudflared && exit 0
case "$(uname -m)" in x86_64|amd64) A=amd64 ;; aarch64|arm64) A=arm64 ;; *) echo "unknown CPU"; exit 3 ;; esac
P=/usr/local/bin/cloudflared.part
DL="for i in 1 2 3 4 5 6; do curl -fsSL -C - --max-time 1800 -o $P https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-$A && chmod 755 $P && mv $P /usr/local/bin/cloudflared && exit 0; sleep 5; done"
# Its own unit: it outlives this script (a unit's leftovers are stopped with it).
if command -v systemd-run >/dev/null 2>&1; then
  systemctl is-active --quiet pf-cloudflared-dl 2>/dev/null || systemd-run --quiet --collect --unit=pf-cloudflared-dl sh -c "$DL" >/dev/null 2>&1 || true
elif ! pgrep -f "cloudflared.part" >/dev/null 2>&1; then
  setsid sh -c "$DL" >/dev/null 2>&1 < /dev/null &
fi
for i in $(seq 1 45); do command -v cloudflared && exit 0; sleep 2; done
echo "still downloading the tunnel program: $(du -m $P 2>/dev/null | cut -f1) of ~40 MB; try again in a minute"
exit 4"#;

/// A temporary public address (Cloudflare quick tunnel) to the links server.
/// A new tunnel's name takes some seconds to appear in DNS: the link is handed out once the
/// world can find it (asked through public DNS, so the farm's own resolver does not remember a
/// "no such name" meanwhile). 45 seconds at most.
async fn wait_for_name(st: &AppState, url: &str) {
    let Some(host) = url.strip_prefix("https://").map(|h| h.split('/').next().unwrap_or("").to_string()) else { return };
    for _ in 0..15 {
        let r = st
            .web
            .get("https://cloudflare-dns.com/dns-query")
            .query(&[("name", host.as_str()), ("type", "A")])
            .header("accept", "application/dns-json")
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await;
        if let Ok(r) = r {
            if let Ok(v) = r.json::<serde_json::Value>().await {
                if v["Status"] == 0 && v["Answer"].as_array().is_some_and(|a| !a.is_empty()) {
                    return;
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
}

async fn ensure_tunnel(st: &AppState, s: &mut Store) -> Result<String, String> {
    if let Some(c) = s.tunnel.as_mut() {
        if c.try_wait().ok().flatten().is_none() && !s.public.is_empty() {
            return Ok(s.public.clone());
        }
    }
    let (code, out) = brain::run(&st.cfg.brain, CLOUDFLARED, None).await.unwrap_or_else(|e| (-1, e.to_string()));
    let bin = out.lines().last().unwrap_or("").trim().to_string();
    if code != 0 || bin.is_empty() {
        return Err(format!("cloudflared is not available: {}", brain::tail(out.trim(), 200)));
    }
    let mut child = tokio::process::Command::new(&bin)
        .args(["tunnel", "--no-autoupdate", "--url", &format!("http://127.0.0.1:{}", s.port)])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut err = tokio::io::BufReader::new(child.stderr.take().ok_or("no output")?);
    let found = tokio::time::timeout(std::time::Duration::from_secs(40), async {
        use tokio::io::AsyncBufReadExt;
        let mut line = String::new();
        loop {
            line.clear();
            if err.read_line(&mut line).await.unwrap_or(0) == 0 {
                return None;
            }
            if let Some(i) = line.find("https://") {
                let url: String = line[i..].chars().take_while(|c| !c.is_whitespace() && *c != '|').collect();
                if url.contains(".trycloudflare.com") {
                    return Some(url);
                }
            }
        }
    })
    .await
    .ok()
    .flatten();
    let Some(url) = found else {
        let _ = child.kill().await;
        return Err("the tunnel did not come up (is the internet reachable from the farm?)".into());
    };
    wait_for_name(st, &url).await;
    // Keep reading its output so it never blocks on a full pipe.
    tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt;
        let mut line = String::new();
        while err.read_line(&mut line).await.unwrap_or(0) > 0 {
            line.clear();
        }
    });
    s.tunnel = Some(child);
    s.public = url.clone();
    Ok(url)
}

#[derive(Deserialize)]
pub struct NewReq {
    path: String,
    #[serde(default)]
    minutes: Option<u64>,
    #[serde(default)]
    uses: Option<u32>,
    /// Through the internet (a temporary tunnel); false: only in the farm's network.
    #[serde(default = "yes")]
    public: bool,
}

fn yes() -> bool {
    true
}

#[derive(Serialize)]
pub struct Made {
    pub url: String,
    pub lan_url: String,
    pub name: String,
    pub size: u64,
    pub dir: bool,
    pub expires: u64,
    pub uses: u32,
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub warning: String,
}

/// "files/holiday/1.jpg" -> ("files", "holiday/1.jpg"), each part safe.
pub fn app_and_sub(p: &str) -> Option<(String, String)> {
    let p = p.trim().trim_matches('/');
    let (app, sub) = p.split_once('/').unwrap_or((p, ""));
    let ok_app = !app.is_empty() && app.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let ok_sub = sub.split('/').all(|x| x != ".." && x != "." && !x.chars().any(|c| c.is_control()));
    (ok_app && ok_sub).then(|| (app.to_string(), sub.trim_matches('/').to_string()))
}

/// Is this app's data somewhere else (another computer, a NAS share)? Then the link is served there.
async fn data_elsewhere(st: &AppState, app: &str) -> Option<(Option<String>, orchestrator::Storage)> {
    let statuses = st.kube.app_statuses(st.kube.catalog()).await.ok()?;
    let a = statuses.into_iter().find(|a| a.app.name == app && a.installed)?;
    let storage = st.storage();
    let elsewhere = std::env::var("PF_SHARE_VIA_POD").is_ok_and(|v| v == "1")
        || matches!(storage, orchestrator::Storage::Nfs { .. })
        || a.node.as_deref().is_some_and(|n| !crate::backup::is_here(n));
    elsewhere.then_some((a.node, storage))
}

#[allow(clippy::too_many_arguments)]
async fn make_remote(
    st: &Shared,
    app: &str,
    sub: &str,
    node: Option<String>,
    storage: orchestrator::Storage,
    minutes: u64,
    uses: u32,
    by: &str,
) -> Result<Made, AppError> {
    let mut b = [0u8; 24];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
    let token = data_encoding::BASE64URL_NOPAD.encode(&b);
    let id = random_hex(4);
    let node_for_pod = if matches!(storage, orchestrator::Storage::Local) { node.clone() } else { None };
    st.kube
        .share_pod(&id, node_for_pod.as_deref(), app, &storage, sub, &sha256_hex(&token), minutes * 60, uses)
        .await
        .map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("could not start the link on {}: {e:#}", node.as_deref().unwrap_or("the farm"))))?;
    // Its tunnel's address appears in its output once the pod is up (images download the first time).
    let mut base = String::new();
    for _ in 0..90 {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let logs = st.kube.share_logs(&id, "tunnel").await;
        if let Some(u) = logs.split_whitespace().find(|w| w.starts_with("https://") && w.contains(".trycloudflare.com")) {
            base = u.trim_end_matches('|').to_string();
            break;
        }
    }
    if base.is_empty() {
        st.kube.delete_share(&id).await;
        return Err(err(StatusCode::GATEWAY_TIMEOUT, "the tunnel on that computer did not come up (does it reach the internet?)"));
    }
    wait_for_name(st, &base).await;
    let name = sub.rsplit('/').next().filter(|x| !x.is_empty()).unwrap_or(app).to_string();
    let share = Share {
        id: id.clone(),
        path: std::path::PathBuf::from(format!("{app}/{sub}")),
        name: name.clone(),
        dir: false,
        size: 0,
        expires: now() + minutes * 60,
        uses_left: uses,
        downloads: 0,
        by: by.to_string(),
        remote: Some(node.clone().unwrap_or_else(|| "NAS".into())),
    };
    state().lock().await.shares.insert(sha256_hex(&token), share.clone());
    forensic::write(st, "system", by, "share made", &format!("{app}/{sub} on {} ({minutes} min, {uses}×)", share.remote.as_deref().unwrap_or("")), None);
    Ok(Made { url: format!("{base}/s/{token}"), lan_url: String::new(), name, size: 0, dir: false, expires: share.expires, uses, id, warning: String::new() })
}

pub async fn make(st: &Shared, path: &str, minutes: u64, uses: u32, public: bool, by: &str) -> Result<Made, AppError> {
    let minutes = minutes.clamp(1, 24 * 60);
    let uses = uses.clamp(1, 50);
    if !path.trim().starts_with('/') {
        if let Some((app, sub)) = app_and_sub(path) {
            if let Some((node, storage)) = data_elsewhere(st, &app).await {
                if !public {
                    return Err(err(StatusCode::BAD_REQUEST, "this file is on another computer or the NAS: its link goes through the internet only"));
                }
                return make_remote(st, &app, &sub, node, storage, minutes, uses, by).await;
            }
        }
    }
    let real = resolve(st, path).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let dir = real.is_dir();
    let name = real.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let mut b = [0u8; 24];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
    let token = data_encoding::BASE64URL_NOPAD.encode(&b);
    let share = Share {
        id: random_hex(4),
        path: real.clone(),
        name: name.clone(),
        dir,
        size: dir_size(&real),
        expires: now() + minutes * 60,
        uses_left: uses,
        downloads: 0,
        by: by.to_string(),
        remote: None,
    };
    let mut s = state().lock().await;
    ensure_server(st, &mut s).await.map_err(|e| AppError(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    s.shares.insert(sha256_hex(&token), share.clone());
    let lan_url = format!("{}/s/{token}", st.election.url.as_deref().unwrap_or("https://127.0.0.1:7700").trim_end_matches('/'));
    let (url, warning) = if public {
        match ensure_tunnel(st, &mut s).await {
            Ok(base) => (format!("{base}/s/{token}"), String::new()),
            Err(e) => (lan_url.clone(), format!("{e}: the link works only in the farm's network")),
        }
    } else {
        (lan_url.clone(), String::new())
    };
    forensic::write(st, "system", by, "share made", &format!("{} ({} min, {uses}×)", real.display(), minutes), None);
    Ok(Made { url, lan_url, name, size: share.size, dir, expires: share.expires, uses, id: share.id, warning })
}

pub async fn create(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NewReq>) -> ApiResult<Made> {
    require_admin(&st, &headers)?;
    let by = accounts::who(&st, &headers).map(|(n, _)| n).unwrap_or_else(|| "owner".into());
    Ok(Json(make(&st, &r.path, r.minutes.unwrap_or(10), r.uses.unwrap_or(1), r.public, &by).await?))
}

pub async fn list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let s = state().lock().await;
    let n = now();
    let v: Vec<_> = s
        .shares
        .values()
        .filter(|x| x.expires > n && x.uses_left > 0)
        .map(|x| serde_json::json!({ "id": x.id, "name": x.name, "dir": x.dir, "size": x.size, "expires": x.expires, "uses_left": x.uses_left, "downloads": x.downloads, "by": x.by, "on": x.remote }))
        .collect();
    Ok(Json(serde_json::json!({ "shares": v, "tunnel": s.public })))
}

pub async fn revoke(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = state().lock().await;
    let gone: Vec<Share> = s.shares.values().filter(|x| x.id == id).cloned().collect();
    if gone.is_empty() {
        return Err(err(StatusCode::NOT_FOUND, "no such link"));
    }
    s.shares.retain(|_, x| x.id != id);
    if gone.iter().any(|x| x.remote.is_some()) {
        st.kube.delete_share(&id).await;
    }
    close_if_idle(&mut s).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn close_if_idle(s: &mut Store) {
    let n = now();
    // Links served elsewhere are followed by the sweeper; only local ones end here.
    s.shares.retain(|_, x| x.remote.is_some() || (x.expires > n && x.uses_left > 0));
    if !s.shares.values().any(|x| x.remote.is_none()) {
        if let Some(mut c) = s.tunnel.take() {
            let _ = c.kill().await;
        }
        s.public.clear();
    }
}

/// Every 10 s: links that ran out go (and the tunnel with the last of them); downloads from
/// links served on other computers are read from their output, logged and told to the owner.
pub async fn sweeper(st: Shared) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        let remote: Vec<(String, Share)> =
            state().lock().await.shares.iter().filter(|(_, x)| x.remote.is_some()).map(|(k, x)| (k.clone(), x.clone())).collect();
        for (key, sh) in remote {
            let logs = st.kube.share_logs(&sh.id, "serve").await;
            let got: Vec<&str> = logs.lines().filter(|l| l.starts_with("DOWNLOAD ")).collect();
            for l in got.iter().skip(sh.downloads as usize) {
                let ip = l.split_whitespace().nth(1).unwrap_or("?").to_string();
                forensic::write(
                    &st,
                    &ip,
                    "anonymous",
                    "share download",
                    &format!("{} on {}", sh.path.display(), sh.remote.as_deref().unwrap_or("")),
                    Some(200),
                );
                tokio::spawn(alert(st.clone(), format!("📤 PENTAFRAME: «{}» downloaded by the link from {ip} / скачано по ссылке с {ip}", sh.name)));
            }
            let done = now() > sh.expires || st.kube.share_done(&sh.id).await;
            let mut s = state().lock().await;
            if done {
                s.shares.remove(&key);
                drop(s);
                st.kube.delete_share(&sh.id).await;
            } else if let Some(x) = s.shares.get_mut(&key) {
                x.downloads = got.len() as u32;
                x.uses_left = sh.uses_left.saturating_sub(got.len() as u32 - sh.downloads.min(got.len() as u32));
            }
        }
        let mut s = state().lock().await;
        close_if_idle(&mut s).await;
    }
}

fn page(code: StatusCode, text: &str) -> Response {
    (code, [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")], format!("<!doctype html><meta name=viewport content='width=device-width'><title>PENTAFRAME</title><p style='font:16px system-ui;margin:3em auto;max-width:30em'>{text}</p>")).into_response()
}

/// GET /s/<token>: the file (or the folder as .tar.gz), once.
pub async fn download(State(st): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Path(token): Path<String>, headers: HeaderMap) -> Response {
    let ip = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()).map(String::from).unwrap_or_else(|| client_ip(&st, &headers, peer));
    let key = sha256_hex(&token);
    let share = {
        let mut s = state().lock().await;
        let n = now();
        match s.shares.get_mut(&key) {
            Some(x) if x.expires > n && x.uses_left > 0 => {
                x.uses_left -= 1;
                x.downloads += 1;
                Some(x.clone())
            }
            _ => None,
        }
    };
    let Some(sh) = share else {
        forensic::write(&st, &ip, "anonymous", "share refused", "unknown, used or expired link", Some(410));
        return page(StatusCode::GONE, "This link has expired or was already used. / Ссылка истекла или уже использована.");
    };
    forensic::write(&st, &ip, "anonymous", "share download", &sh.path.display().to_string(), Some(200));
    tokio::spawn(alert(
        st.clone(),
        format!("📤 PENTAFRAME: «{}» downloaded by the link from {ip} ({} left) / скачано по ссылке с {ip} (осталось {})", sh.name, sh.uses_left, sh.uses_left),
    ));
    let disp = |n: &str| format!("attachment; filename=\"{}\"; filename*=UTF-8''{}", n.replace(['"', '\\'], "_"), urlencode(n));
    if sh.dir {
        let parent = sh.path.parent().unwrap_or(std::path::Path::new("/")).to_path_buf();
        let child = tokio::process::Command::new("tar")
            .args(["-czf", "-", "-C"])
            .arg(&parent)
            .arg(&sh.name)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn();
        let Ok(mut c) = child else { return page(StatusCode::INTERNAL_SERVER_ERROR, "Could not pack the folder.") };
        let Some(out) = c.stdout.take() else { return page(StatusCode::INTERNAL_SERVER_ERROR, "Could not pack the folder.") };
        tokio::spawn(async move {
            let _ = c.wait().await;
        });
        let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(out));
        return (
            [
                (axum::http::header::CONTENT_TYPE, "application/gzip".to_string()),
                (axum::http::header::CONTENT_DISPOSITION, disp(&format!("{}.tar.gz", sh.name))),
            ],
            body,
        )
            .into_response();
    }
    match tokio::fs::File::open(&sh.path).await {
        Ok(f) => {
            let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(f));
            (
                [
                    (axum::http::header::CONTENT_TYPE, "application/octet-stream".to_string()),
                    (axum::http::header::CONTENT_DISPOSITION, disp(&sh.name)),
                    (axum::http::header::CONTENT_LENGTH, sh.size.to_string()),
                ],
                body,
            )
                .into_response()
        }
        Err(_) => page(StatusCode::NOT_FOUND, "The file is gone. / Файла больше нет."),
    }
}

fn urlencode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_paths() {
        assert_eq!(app_and_sub("files/holiday/1.jpg"), Some(("files".into(), "holiday/1.jpg".into())));
        assert_eq!(app_and_sub("files"), Some(("files".into(), String::new())));
        assert_eq!(app_and_sub("files/../etc"), None);
        assert_eq!(app_and_sub("Files/x"), None);
    }

    #[test]
    fn names_in_headers() {
        assert_eq!(urlencode("отчёт 1.pdf"), "%D0%BE%D1%82%D1%87%D1%91%D1%82%201.pdf");
    }
}
