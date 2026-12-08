//! pf-registry — runs on the control node.
//!
//! Accepts node passports, keeps the node list in SQLite, hands out one-time
//! join tickets to approved nodes and exchanges them for a full [`JoinConfig`]
//! (hostname, address, role, labels, k3s join data).

mod accounts;
mod acme;
mod audit;
mod auth;
mod backup;
mod brain;
mod chat;
mod chats;
mod config;
mod console;
mod db;
mod discovery;
mod entry;
mod family;
mod farms;
mod files;
mod forensic;
mod invites;
mod lang;
mod leader;
mod mailoauth;
mod mcp;
mod orchestrator;
mod presets;
mod pxe;
mod remote;
mod rules;
mod sessions;
mod settings;
mod sso;
mod telegram;
mod tgcmd;
mod tls;
mod tunnel;
mod vault;
mod vm;
mod vpn;
mod watch;

use anyhow::Context;
use axum::{
    extract::{ConnectInfo, Path, Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use clap::Parser;
use config::{ApprovalMode, Config};
use db::{Db, NodeRow};
use pf_proto::*;
use rand::RngCore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(version = concat!(env!("PF_VERSION"), " (", env!("PF_COMMIT"), ")"), about = "PENTAFRAME node registry")]
struct Cli {
    #[arg(short, long, default_value = "/etc/pf/registry.toml")]
    config: std::path::PathBuf,
    /// Replica id for leader election (overrides ha.id; default: hostname).
    #[arg(long, env = "PF_REGISTRY_ID")]
    id: Option<String>,
    /// URL other machines use to reach this replica (overrides ha.advertise_url).
    #[arg(long, env = "PF_ADVERTISE_URL")]
    advertise_url: Option<String>,
    /// Create the farm CA (tls.ca_cert / tls.ca_key from the config) and exit.
    #[arg(long)]
    init_ca: bool,
    /// Print a new TOTP secret for two-factor admin login and exit.
    #[arg(long)]
    init_totp: bool,
    /// Locked out (phone lost, wrong clock): switch the panel's two-factor login off. Takes
    /// effect at the registry's next start: `pf-registry --reset-2fa && systemctl restart pf-registry`.
    #[arg(long)]
    reset_2fa: bool,
    /// Write a working set of configs for the VLESS entrance (entry, farm, a phone) on
    /// 127.0.0.1 into a folder, and exit (the CI test of the entrance).
    #[arg(long, value_name = "DIR")]
    entry_demo: Option<String>,
    /// Print the sing-box config the farm makes of a VLESS link for a point (farm|pentest), and exit.
    #[arg(long, num_args = 2, value_names = ["LINK", "SCOPE"])]
    vless_config: Option<Vec<String>>,
    /// Print the language-pack template (every text to translate) and exit.
    #[arg(long)]
    lang_template: bool,
    /// Check the brain's hands on a node: run `id -u; hostname` there as root and exit.
    #[arg(long, value_name = "NODE")]
    brain_exec_test: Option<String>,
}

struct AppState {
    cfg: Config,
    cfg_text: String,
    db: Mutex<Db>,
    kube: orchestrator::Kube,
    election: leader::Election,
    /// For proxying requests to the leader.
    http: reqwest::Client,
    sessions: auth::Sessions,
    /// Two-factor secret from registry.toml (fixed); the panel's own lives in settings.
    totp: Option<Vec<u8>>,
    /// A secret shown as a QR code, waiting for its first code to turn 2FA on.
    totp_pending: Mutex<Option<String>>,
    /// Changed from the panel; replicated with the node table.
    settings: std::sync::RwLock<settings::Settings>,
    /// When this replica last sent "the farm is online" (unix secs).
    last_notify: Mutex<Option<u64>>,
    /// AI tasks being driven right now (one runner per task).
    brain_active: Mutex<std::collections::HashSet<String>>,
    /// Plain HTTPS client with public roots (AI APIs).
    web: reqwest::Client,
    /// Latest battery report per node (laptops).
    batteries: Mutex<std::collections::HashMap<String, Battery>>,
    /// Latest disk report and "takes commands" flag per node.
    live: Mutex<std::collections::HashMap<String, (Option<pf_proto::DiskUse>, bool)>>,
    /// Commands waiting for a host's next heartbeat, per node id.
    exec_queue: Mutex<std::collections::HashMap<String, Vec<pf_proto::ExecRequest>>>,
    /// Results that came back, by request id.
    exec_done: Mutex<std::collections::HashMap<String, pf_proto::ExecResult>>,
    /// Devices found on the farm network, not yet connected or hidden.
    found: Mutex<Vec<discovery::Found>>,
}

impl AppState {
    /// WireGuard entrance: from registry.toml, or the one switched on from the panel
    /// (setup-remote.sh leaves its key and the farm network in /etc/wireguard and /etc/pf).
    fn remote_cfg(&self) -> Option<remote::RemoteConfig> {
        if let Some(c) = &self.cfg.remote {
            return Some(c.clone());
        }
        if !std::path::Path::new("/etc/wireguard/pf-remote.key").exists() {
            return None;
        }
        let mut c: remote::RemoteConfig = toml::from_str("").ok()?;
        if let Ok(r) = std::fs::read_to_string("/etc/pf/remote.routes") {
            let routes: Vec<String> = r.split_whitespace().filter(|x| x.len() < 20 && x.contains('/')).map(String::from).collect();
            if !routes.is_empty() {
                c.routes = routes;
            }
        }
        Some(c)
    }

    fn approval(&self) -> ApprovalMode {
        self.settings.read().unwrap().approval.unwrap_or(self.cfg.approval)
    }

    /// Catalog apps plus the user's own apps added in the panel.
    fn all_apps(&self) -> Vec<orchestrator::App> {
        let mut v = self.kube.catalog().to_vec();
        v.extend(self.settings.read().unwrap().custom_apps.iter().cloned());
        v
    }

    fn find_app(&self, name: &str) -> Option<orchestrator::App> {
        self.all_apps().into_iter().find(|a| a.name == name)
    }

    fn storage(&self) -> orchestrator::Storage {
        self.settings.read().unwrap().storage_override().unwrap_or_else(|| self.kube.default_storage().clone())
    }

    /// The two-factor secret in force: registry.toml's, else the one turned on in the panel.
    fn totp_secret(&self) -> Option<Vec<u8>> {
        self.totp.clone().or_else(|| self.settings.read().unwrap().totp_secret.as_deref().and_then(auth::decode_secret))
    }

    fn save_settings(&self, s: settings::Settings) -> anyhow::Result<()> {
        self.db.lock().unwrap().put_setting("settings", &serde_json::to_string(&s)?)?;
        *self.settings.write().unwrap() = s;
        Ok(())
    }
}
type Shared = Arc<AppState>;

// ---------- errors ----------

struct AppError(StatusCode, String);

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Json(ApiError { error: self.1 })).into_response()
    }
}
impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!("internal error: {e:#}");
        AppError(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
    }
}
fn err(code: StatusCode, msg: &str) -> AppError {
    AppError(code, msg.into())
}
type ApiResult<T> = Result<Json<T>, AppError>;

// ---------- helpers ----------

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// Constant-time comparison of two secrets (via their hashes, so lengths match).
fn secret_eq(a: &str, b: &str) -> bool {
    let (x, y) = (Sha256::digest(a.as_bytes()), Sha256::digest(b.as_bytes()));
    x.iter().zip(y.iter()).fold(0u8, |acc, (p, q)| acc | (p ^ q)) == 0
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")
}

fn require_admin(st: &AppState, headers: &HeaderMap) -> Result<(), AppError> {
    let ok = match bearer(headers) {
        Some(t) if t.starts_with("pfs_") => st.sessions.valid(t, now()),
        // An account: its role was checked by accounts::guard in front of every call.
        Some(t) if t.starts_with("pfu_") || t.starts_with("pff_") => accounts::session_user(st, t).is_some(),
        // With two-factor on, the bare admin token is not enough.
        Some(t) => st.totp_secret().is_none() && secret_eq(t, &st.cfg.admin_token),
        None => false,
    };
    if ok {
        Ok(())
    } else if st.totp_secret().is_some() {
        Err(err(StatusCode::UNAUTHORIZED, "login with admin token and 2FA code required"))
    } else {
        Err(err(StatusCode::UNAUTHORIZED, "admin token required"))
    }
}

#[derive(Deserialize)]
struct LoginRequest {
    /// An account's name; empty: the owner (admin token).
    #[serde(default)]
    user: String,
    token: String,
    #[serde(default)]
    code: String,
}

#[derive(serde::Serialize)]
struct LoginReply {
    session: String,
    expires_at: u64,
}

#[derive(serde::Serialize)]
struct AuthInfo {
    totp: bool,
    pairing_code: bool,
    /// A personal computer without a farm: the panel shows only the brain and remote access.
    standalone: bool,
    /// "Sign in with …" (company accounts): the first button's text; empty: off.
    sso: String,
    /// Every way to sign in besides the token: [{id, label}].
    providers: Vec<serde_json::Value>,
}

async fn auth_info(State(st): State<Shared>) -> Json<AuthInfo> {
    let buttons = st.settings.read().unwrap().sso.buttons();
    let sso = buttons.first().map(|b| b.1.clone()).unwrap_or_default();
    let providers = buttons.into_iter().map(|(id, label)| serde_json::json!({ "id": id, "label": label })).collect();
    Json(AuthInfo { totp: st.totp_secret().is_some(), pairing_code: st.cfg.admin.require_pairing_code, standalone: st.cfg.standalone, sso, providers })
}

async fn login(State(st): State<Shared>, Json(req): Json<LoginRequest>) -> ApiResult<LoginReply> {
    if !req.user.trim().is_empty() {
        let (session, expires_at) = accounts::login(&st, req.user.trim(), req.token.trim(), &req.code)?;
        return Ok(Json(LoginReply { session, expires_at }));
    }
    let token_ok = secret_eq(&req.token, &st.cfg.admin_token);
    let Some(secret) = st.totp_secret() else {
        // No 2FA configured: the token itself is the credential.
        return if token_ok { Ok(Json(LoginReply { session: req.token, expires_at: 0 })) } else { Err(err(StatusCode::UNAUTHORIZED, "wrong admin token")) };
    };
    match st.sessions.login(&secret, &req.code, token_ok, now()) {
        Ok((session, expires_at)) => {
            tracing::info!("admin logged in with 2FA");
            Ok(Json(LoginReply { session, expires_at }))
        }
        Err(auth::LoginError::Locked(s)) => Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many failed attempts, wait {s} s"))),
        Err(auth::LoginError::Bad) => {
            tracing::warn!("failed admin login");
            if token_ok {
                // The token is right, the code is not: almost always a clock that is off
                // (a VM after a restart, a hotel network blocking time servers).
                let n = now() % 86400;
                let t = format!("{:02}:{:02}:{:02} UTC", n / 3600, n / 60 % 60, n % 60);
                return Err(err(
                    StatusCode::UNAUTHORIZED,
                    &format!("the token is right, the 2FA code is not. The farm's clock says {t}: if that is wrong, the codes never match (fix the time, or switch 2FA off: pf-registry --reset-2fa on the farm) / токен верный, код 2FA — нет. Часы фермы показывают {t}: если время неверное, коды не совпадут (поправьте время или выключите 2FA: pf-registry --reset-2fa на ферме)"),
                ));
            }
            Err(err(StatusCode::UNAUTHORIZED, "wrong admin token or 2FA code"))
        }
    }
}

// ---------- two-factor login, turned on and off in the panel ----------

#[derive(Deserialize)]
struct CodeReq {
    #[serde(default)]
    code: String,
}

async fn twofa_view(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::json!({ "enabled": st.totp_secret().is_some(), "in_file": st.totp.is_some() })))
}

/// A new secret as a QR code for the authenticator app; it starts working after the first code.
async fn twofa_setup(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let sec = auth::new_secret();
    let uri = format!("otpauth://totp/PENTAFRAME:admin?secret={sec}&issuer=PENTAFRAME&digits=6&period=30");
    let qr = remote::qr_svg(&uri)?;
    *st.totp_pending.lock().unwrap() = Some(sec.clone());
    Ok(Json(serde_json::json!({ "secret": sec, "uri": uri, "qr": qr })))
}

async fn twofa_enable(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<CodeReq>) -> ApiResult<LoginReply> {
    require_admin(&st, &headers)?;
    let sec = st.totp_pending.lock().unwrap().clone().ok_or_else(|| err(StatusCode::CONFLICT, "start again: no QR code is waiting"))?;
    let key = auth::decode_secret(&sec).ok_or_else(|| err(StatusCode::CONFLICT, "start again"))?;
    let (session, expires_at) = match st.sessions.login(&key, &r.code, true, now()) {
        Ok(x) => x,
        Err(auth::LoginError::Locked(s)) => return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many failed attempts, wait {s} s"))),
        Err(auth::LoginError::Bad) => return Err(err(StatusCode::BAD_REQUEST, "wrong code: check the phone's clock and try the next code")),
    };
    let mut s = st.settings.read().unwrap().clone();
    s.totp_secret = Some(sec);
    st.save_settings(s)?;
    *st.totp_pending.lock().unwrap() = None;
    tracing::info!("two-factor login turned on in the panel");
    Ok(Json(LoginReply { session, expires_at }))
}

async fn twofa_disable(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<CodeReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if st.totp.is_some() {
        return Err(err(StatusCode::CONFLICT, "2FA is set in registry.toml (admin.totp_secret): remove it there"));
    }
    let Some(key) = st.totp_secret() else { return Ok(StatusCode::NO_CONTENT) };
    match st.sessions.login(&key, &r.code, true, now()) {
        Ok((session, _)) => st.sessions.logout(&session),
        Err(auth::LoginError::Locked(s)) => return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many failed attempts, wait {s} s"))),
        Err(auth::LoginError::Bad) => return Err(err(StatusCode::BAD_REQUEST, "wrong code")),
    }
    let mut s = st.settings.read().unwrap().clone();
    s.totp_secret = None;
    st.save_settings(s)?;
    tracing::warn!("two-factor login turned off in the panel");
    Ok(StatusCode::NO_CONTENT)
}

/// Ready settings for AI services and MCP tools (lists in the panel and the bot).
async fn brain_presets(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::json!({ "ai": presets::AI, "mcp": presets::MCP, "local": presets::LOCAL })))
}

#[derive(Deserialize)]
struct ModelsQuery {
    provider: String,
}

/// The models a connected AI service offers right now (its own /models list).
async fn brain_models(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<ModelsQuery>) -> ApiResult<Vec<String>> {
    require_admin(&st, &headers)?;
    let b = brain_settings(&st);
    let (url, key) = match q.provider.as_str() {
        "main" => (b.base_url.clone(), b.api_key.clone()),
        "local" => (b.local_url.clone(), String::new()),
        name => b
            .providers
            .iter()
            .find(|p| p.name == name)
            .map(|p| (p.base_url.clone(), p.api_key.clone()))
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such AI connected"))?,
    };
    let mut rq = st.web.get(format!("{}/models", url.trim_end_matches('/'))).timeout(std::time::Duration::from_secs(15));
    if !key.is_empty() {
        rq = rq.bearer_auth(&key);
        if url.contains("anthropic.com") {
            rq = rq.header("x-api-key", &key).header("anthropic-version", "2023-06-01");
        }
    }
    let r = rq.send().await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("the service does not answer: {e}")))?;
    if !r.status().is_success() {
        let code = r.status();
        let body = r.text().await.unwrap_or_default();
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the service answered {code}: {}", brain::tail(&body, 300))));
    }
    let v: serde_json::Value = r.json().await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("not a model list: {e}")))?;
    let list = v["data"].as_array().or_else(|| v["models"].as_array()).cloned().unwrap_or_default();
    let mut ids: Vec<String> = list
        .iter()
        .filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str()).map(|x| x.trim_start_matches("models/").to_string()))
        .filter(|x| x.len() < 200)
        .collect();
    ids.sort();
    ids.dedup();
    ids.truncate(500);
    Ok(Json(ids))
}

#[derive(Deserialize)]
struct PullReq {
    model: String,
}

/// Downloads a model into the farm's own AI (the "ai" app, Ollama), in the background.
async fn brain_pull(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<PullReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let m = r.model.trim().to_string();
    if m.is_empty() || m.len() > 160 || !m.chars().all(|c| c.is_ascii_alphanumeric() || "._:/-".contains(c)) {
        return Err(err(StatusCode::BAD_REQUEST, "model name: letters, digits and . _ : / -"));
    }
    let st2 = st.clone();
    tokio::spawn(async move {
        match st2.kube.kubectl(&["-n", orchestrator::APPS_NS, "exec", "deploy/ai", "--", "ollama", "pull", &m], None).await {
            Ok(_) => tracing::info!(model = %m, "model downloaded into the farm's AI"),
            Err(e) => {
                tracing::warn!(model = %m, "model download failed: {e:#}");
                alert(
                    st2.clone(),
                    format!("⚠️ Модель {m} не скачалась (приложение «Локальная нейросеть» установлено?): {}", brain::tail(&format!("{e:#}"), 300)),
                )
                .await;
            }
        }
    });
    Ok(StatusCode::ACCEPTED)
}

// ---------- updates in place (pf-update on the machine) ----------

const UPDATE_DIR: &str = "/var/lib/pf-update";

/// What the last update did, and whether one is asked for.
fn update_state(st: &AppState) -> serde_json::Value {
    let read = |f: &str| std::fs::read_to_string(format!("{UPDATE_DIR}/{f}")).unwrap_or_default().trim().to_string();
    let request = std::path::Path::new(&st.cfg.db_path).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("update-request");
    serde_json::json!({
        "available": std::path::Path::new("/usr/local/sbin/pf-update").exists(),
        "version": env!("PF_VERSION"),
        "commit": env!("PF_COMMIT"),
        "last": read("last"),
        "ok": read("last-rc") == "0",
        "log": read("last.log"),
        "requested": request.exists(),
    })
}

async fn get_update(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(update_state(&st)))
}

/// Asks pf-update to run now (a systemd path unit watches the request file).
fn request_update(st: &AppState) -> Result<(), AppError> {
    if !std::path::Path::new("/usr/local/sbin/pf-update").exists() {
        return Err(err(StatusCode::CONFLICT, "this machine has no pf-update (installed by an older image): reinstall it once"));
    }
    let request = std::path::Path::new(&st.cfg.db_path).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("update-request");
    std::fs::write(&request, now().to_string()).map_err(anyhow::Error::from)?;
    tracing::info!("update requested");
    Ok(())
}

async fn post_update(State(st): State<Shared>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    request_update(&st)?;
    Ok(StatusCode::ACCEPTED)
}

async fn logout(State(st): State<Shared>, headers: HeaderMap) -> StatusCode {
    if let Some(t) = bearer(&headers) {
        st.sessions.logout(t);
        accounts::logout(t);
    }
    StatusCode::NO_CONTENT
}

/// Verifies an Ed25519 signature (hex) of `msg` by `pubkey_hex`.
fn verify_sig(pubkey_hex: &str, msg: &str, sig_hex: &str) -> bool {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let (Ok(pk), Ok(sig)) = (hex::decode(pubkey_hex), hex::decode(sig_hex)) else {
        return false;
    };
    let (Ok(pk), Ok(sig)) = (<[u8; 32]>::try_from(pk.as_slice()), <[u8; 64]>::try_from(sig.as_slice())) else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_bytes(&pk) else {
        return false;
    };
    vk.verify(msg.as_bytes(), &Signature::from_bytes(&sig)).is_ok()
}

fn valid_passport(p: &Passport) -> Result<(), AppError> {
    let ok = !p.machine_id.is_empty()
        && p.machine_id.len() <= 128
        && p.model.len() <= 256
        && p.cpu_model.len() <= 256
        && p.disks.len() <= 64
        && p.nics.len() <= 64
        && p.public_key.as_ref().is_none_or(|k| k.len() == 64 && k.chars().all(|c| c.is_ascii_hexdigit()));
    if ok {
        Ok(())
    } else {
        Err(err(StatusCode::BAD_REQUEST, "invalid passport"))
    }
}

fn allocate_address(cfg: &Config, used: &[String]) -> Result<Option<AddressAssignment>, AppError> {
    let Some(pool) = &cfg.address_pool else {
        return Ok(None);
    };
    let used: Vec<&str> = used.iter().map(|a| a.split('/').next().unwrap_or("")).collect();
    for n in u32::from(pool.first)..=u32::from(pool.last) {
        let ip = Ipv4Addr::from(n).to_string();
        if !used.contains(&ip.as_str()) {
            return Ok(Some(AddressAssignment {
                address_cidr: format!("{ip}/{}", pool.prefix_len),
                gateway: pool.gateway.to_string(),
                dns: pool.dns.iter().map(|d| d.to_string()).collect(),
            }));
        }
    }
    Err(err(StatusCode::CONFLICT, "address pool exhausted"))
}

// ---------- node endpoints ----------

/// A node whose NIC carries a host's VM MAC is that host's farm VM: link it,
/// and if the host was chosen as a control node, make the VM one.
fn link_vm_node(db: &db::Db, node_id: &str, p: &Passport) -> anyhow::Result<()> {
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

async fn register(State(st): State<Shared>, Json(p): Json<Passport>) -> ApiResult<RegisterResponse> {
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
struct TicketQuery {
    machine_id: String,
    /// Unix seconds, signed together with the node id.
    #[serde(default)]
    ts: u64,
    /// Ed25519 signature (hex) of `ticket_message(node_id, ts)`.
    #[serde(default)]
    sig: String,
}

/// How far a signed timestamp may be from the registry clock.
const SIG_WINDOW_SECS: u64 = 300;

async fn ticket(State(st): State<Shared>, Path(node_id): Path<String>, Query(q): Query<TicketQuery>) -> ApiResult<TicketResponse> {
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

async fn redeem(State(st): State<Shared>, Json(req): Json<RedeemRequest>) -> ApiResult<JoinConfig> {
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
fn host_directive(st: &AppState, db: &db::Db, node: &NodeRow, hs: &db::HostState, vm: Option<&VmReport>) -> anyhow::Result<Option<Directive>> {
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
fn registry_urls(st: &AppState, nodes: &[NodeRow]) -> Vec<String> {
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

async fn heartbeat(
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
    let was_asleep = node.asleep;
    db.touch(&node_id, now(), hb.load1, hb.mem_available_mb, hb.control, &ip, hb.temp_c)?;
    if let Some(usb) = &hb.usb {
        if usb.len() <= 64 && usb.iter().all(|u| valid_busid(&u.busid) && u.name.len() <= 128 && u.id.len() <= 16) && *usb != node.passport.usb {
            let mut p = node.passport.clone();
            p.usb = usb.clone();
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
    let usb_share =
        node.host.is_none().then(|| st.settings.read().unwrap().usb_shares.iter().filter(|u| u.node_id == node_id).map(|u| u.busid.clone()).collect());
    let exec = if hb.accepts_commands { st.exec_queue.lock().unwrap().remove(&node_id).unwrap_or_default() } else { vec![] };
    Ok(Json(HeartbeatReply { directive, registries, usb_share, exec }))
}

// ---------- settings: approval mode, external devices, own apps ----------

#[derive(serde::Serialize)]
struct SettingsView {
    approval: &'static str,
    approval_from_config: &'static str,
    devices: Vec<settings::ExternalDevice>,
    storage_device: Option<String>,
    storage: &'static str,
    custom_apps: Vec<orchestrator::App>,
    /// First 16 hex of sha256(ca.crt): compare with what install-node.sh prints.
    ca_fingerprint: Option<String>,
    /// One-liner that joins an ordinary Linux computer to the farm.
    join_command: Option<String>,
    /// Plugin installers for Windows (PowerShell as admin) and macOS/FreeBSD.
    host_join_windows: Option<String>,
    host_join_unix: Option<String>,
}

/// Where other computers fetch install-node.sh: [pxe] in registry.toml, or the file server
/// setup-pxe.sh started on this machine (the ready VM), at the address the panel was opened on.
fn files_url(st: &AppState, headers: &HeaderMap) -> Option<String> {
    if let Some(p) = &st.cfg.pxe {
        return Some(p.image_url.trim_end_matches('/').to_string());
    }
    if !std::path::Path::new("/srv/pf-pxe/http/install-node.sh").exists() {
        return None;
    }
    let host = headers.get(axum::http::header::HOST)?.to_str().ok()?;
    let host = host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host).trim_matches(['[', ']']);
    let ok = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c));
    ok.then(|| format!("http://{host}:8080"))
}

async fn get_settings(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<SettingsView> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    let storage = match st.storage() {
        orchestrator::Storage::Local => "local",
        orchestrator::Storage::Nfs { .. } => "nfs",
    };
    Ok(Json(SettingsView {
        approval: settings::approval_str(st.approval()),
        approval_from_config: settings::approval_str(st.cfg.approval),
        devices: s.devices,
        storage_device: s.storage_device,
        storage,
        custom_apps: s.custom_apps,
        ca_fingerprint: std::fs::read(&st.cfg.tls.ca_cert).ok().map(|b| hex::encode(Sha256::digest(&b))[..16].to_string()),
        join_command: files_url(&st, &headers).map(|u| format!("curl -sfL {u}/install-node.sh | sudo sh")),
        host_join_windows: files_url(&st, &headers).map(|u| format!("irm {u}/install-host.ps1 | iex")),
        host_join_unix: files_url(&st, &headers).map(|u| format!("curl -sfL {u}/install-host.sh | sudo sh")),
    }))
}

#[derive(Deserialize)]
struct ApprovalReq {
    approval: ApprovalMode,
}

async fn set_approval(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<ApprovalReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    s.approval = Some(r.approval);
    st.save_settings(s)?;
    tracing::warn!(mode = settings::approval_str(r.approval), "approval mode changed from the panel");
    Ok(StatusCode::NO_CONTENT)
}

async fn add_device(State(st): State<Shared>, headers: HeaderMap, Json(d): Json<settings::ExternalDevice>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    settings::validate_device(&d).map_err(bad_request)?;
    st.kube.apply_device(&d).await.map_err(kube_error)?;
    let mut s = st.settings.read().unwrap().clone();
    s.devices.retain(|x| x.name != d.name);
    tracing::info!(device = %d.name, kind = %d.kind, address = %d.address, "external device connected");
    s.devices.push(d);
    st.save_settings(s)?;
    Ok(StatusCode::CREATED)
}

async fn remove_device(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    if s.storage_device.as_deref() == Some(name.as_str()) {
        return Err(err(StatusCode::CONFLICT, "this NAS holds app data: switch storage away from it first"));
    }
    if !orchestrator::valid_k8s_name(&name) {
        return Err(err(StatusCode::BAD_REQUEST, "bad name"));
    }
    st.kube.remove_device(&name).await.map_err(kube_error)?;
    s.devices.retain(|x| x.name != name);
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct StorageReq {
    /// NAS device name, or null for the default from registry.toml.
    device: Option<String>,
}

async fn set_storage(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<StorageReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    if let Some(name) = &r.device {
        let ok = s.devices.iter().any(|d| &d.name == name && d.nfs_path.is_some());
        if !ok {
            return Err(err(StatusCode::BAD_REQUEST, "pick a connected NAS that has an NFS path"));
        }
    }
    s.storage_device = r.device;
    st.save_settings(s)?;
    tracing::warn!("app storage changed: applies to apps installed from now on");
    Ok(StatusCode::NO_CONTENT)
}

async fn add_custom_app(State(st): State<Shared>, headers: HeaderMap, Json(a): Json<orchestrator::App>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    orchestrator::validate_app(&a).map_err(bad_request)?;
    if st.kube.catalog().iter().any(|x| x.name == a.name) {
        return Err(err(StatusCode::CONFLICT, "a catalog app already has this name"));
    }
    if st.all_apps().iter().any(|x| x.node_port == a.node_port && x.name != a.name) {
        return Err(err(StatusCode::CONFLICT, "this port is used by another app"));
    }
    let mut s = st.settings.read().unwrap().clone();
    s.custom_apps.retain(|x| x.name != a.name);
    tracing::info!(app = %a.name, image = %a.image, "own app added");
    s.custom_apps.push(a);
    st.save_settings(s)?;
    Ok(StatusCode::CREATED)
}

async fn remove_custom_app(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let app = st.settings.read().unwrap().custom_apps.iter().find(|a| a.name == name).cloned();
    let Some(app) = app else {
        return Err(err(StatusCode::NOT_FOUND, "no such own app"));
    };
    st.kube.remove_app(&app).await.map_err(kube_error)?;
    let mut s = st.settings.read().unwrap().clone();
    s.custom_apps.retain(|x| x.name != name);
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- network boot ----------

async fn pxe_boot(State(st): State<Shared>, Path(mac): Path<String>) -> (StatusCode, String) {
    let Some(cfg) = st.cfg.pxe.as_ref() else {
        return (StatusCode::OK, pxe::local_boot_script());
    };
    let Some(mac) = pxe::normalize_mac(&mac) else {
        return (StatusCode::OK, pxe::local_boot_script());
    };
    if cfg.mode == "ram" {
        return (StatusCode::OK, pxe::live_script(cfg, false));
    }
    let decision = (|| -> anyhow::Result<bool> {
        let db = st.db.lock().unwrap();
        let node = db.list()?.into_iter().find(|n| n.status != NodeStatus::Retired && n.passport.nics.iter().any(|x| x.mac.eq_ignore_ascii_case(&mac)));
        let installed = db.is_mac_installed(&mac)? || node.as_ref().is_some_and(|n| n.passport.installed);
        let reinstall = node.as_ref().is_some_and(|n| n.reinstall_requested);
        if !installed && !reinstall && !st.settings.read().unwrap().options.auto_install {
            tracing::warn!(%mac, "a new computer asks to install, but automatic installs are off (Options): booting it from its own disk");
            return Ok(false);
        }
        Ok(!installed || reinstall)
    })();
    match decision {
        Ok(true) => {
            tracing::info!(%mac, "network boot: installing Debian to disk");
            (StatusCode::OK, pxe::live_script(cfg, true))
        }
        Ok(false) => (StatusCode::OK, pxe::local_boot_script()),
        Err(e) => {
            // When unsure, never install: that could wipe a machine.
            tracing::error!(%mac, "network boot decision failed ({e:#}): booting from disk");
            (StatusCode::OK, pxe::local_boot_script())
        }
    }
}

/// Called by the installer just before it reboots into the installed system.
async fn pxe_installed(State(st): State<Shared>, Path(mac): Path<String>) -> Result<StatusCode, AppError> {
    let mac = pxe::normalize_mac(&mac).ok_or_else(|| err(StatusCode::BAD_REQUEST, "bad MAC"))?;
    let db = st.db.lock().unwrap();
    db.mark_installed(&mac, now())?;
    if let Some(n) = db.list()?.into_iter().find(|n| n.passport.nics.iter().any(|x| x.mac.eq_ignore_ascii_case(&mac))) {
        db.set_reinstall(&n.node_id, false)?;
    }
    tracing::info!(%mac, "Debian installed to disk");
    Ok(StatusCode::NO_CONTENT)
}

/// Wipe and install the node again: forget it is installed, then reboot it.
async fn reinstall_node(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let node = st.db.lock().unwrap().by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    if node.control_desired || node.control_actual {
        return Err(err(StatusCode::CONFLICT, "demote this control node before reinstalling it"));
    }
    if node.host.is_some() {
        return Err(err(StatusCode::CONFLICT, "a Windows/macOS/FreeBSD computer is not reinstalled by the farm; reinstall its VM node instead"));
    }
    if node.status == NodeStatus::Active {
        st.kube.drain(&node.name).await.map_err(kube_error)?;
    }
    let macs: Vec<String> = node.passport.nics.iter().filter_map(|n| pxe::normalize_mac(&n.mac)).collect();
    let db = st.db.lock().unwrap();
    db.forget_installed(&macs)?;
    db.set_reinstall(&id, true)?;
    tracing::warn!(node = %node.name, "reinstall requested: the node reboots and installs again");
    Ok(StatusCode::NO_CONTENT)
}

// ---------- power: sleep and Wake-on-LAN ----------

/// Moves the node's work elsewhere, then tells it to power off.
async fn sleep_node(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    do_sleep(&st, &id).await
}

async fn do_sleep(st: &AppState, id: &str) -> Result<StatusCode, AppError> {
    let id = id.to_string();
    let node = st.db.lock().unwrap().by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    if node.status != NodeStatus::Active {
        return Err(err(StatusCode::CONFLICT, "only an active node can be put to sleep"));
    }
    if node.control_desired || node.control_actual {
        return Err(err(StatusCode::CONFLICT, "demote this control node before putting it to sleep"));
    }
    if node.host.is_some() {
        let child = st.db.lock().unwrap().child_of(&id)?;
        if let Some(c) = child {
            if c.control_desired || c.control_actual {
                return Err(err(StatusCode::CONFLICT, "its VM is a control node: set the role to worker first"));
            }
            if c.status == NodeStatus::Active {
                st.kube.drain(&c.name).await.map_err(kube_error)?;
                st.db.lock().unwrap().mark_asleep(&c.node_id)?;
            }
        }
        st.db.lock().unwrap().request_power_off(&id)?;
        tracing::info!(node = %node.name, "host: VM drained; power-off goes out with its next heartbeat");
        return Ok(StatusCode::NO_CONTENT);
    }
    st.kube.drain(&node.name).await.map_err(kube_error)?;
    st.db.lock().unwrap().request_power_off(&id)?;
    tracing::info!(node = %node.name, "drained; power-off goes out with its next heartbeat");
    Ok(StatusCode::NO_CONTENT)
}

/// Wake-on-LAN "magic packet": 6 × 0xFF then the MAC 16 times.
fn magic_packet(mac: &str) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = mac.split([':', '-']).map(|h| u8::from_str_radix(h, 16)).collect::<Result<_, _>>().ok()?;
    if bytes.len() != 6 {
        return None;
    }
    let mut p = vec![0xFFu8; 6];
    for _ in 0..16 {
        p.extend_from_slice(&bytes);
    }
    Some(p)
}

async fn wake_node(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    do_wake(&st, &id).await
}

async fn do_wake(st: &AppState, id: &str) -> Result<StatusCode, AppError> {
    let node = st.db.lock().unwrap().by_id(id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await.map_err(|e| AppError::from(anyhow::Error::from(e)))?;
    sock.set_broadcast(true).map_err(|e| AppError::from(anyhow::Error::from(e)))?;
    let mut targets = vec!["255.255.255.255:9".to_string()];
    if let Some(ip) = node.last_ip.as_deref().and_then(|i| i.parse::<std::net::Ipv4Addr>().ok()) {
        let o = ip.octets();
        targets.push(format!("{}.{}.{}.255:9", o[0], o[1], o[2]));
    }
    let mut sent = 0;
    for nic in &node.passport.nics {
        if let Some(pkt) = magic_packet(&nic.mac) {
            for t in &targets {
                if sock.send_to(&pkt, t).await.is_ok() {
                    sent += 1;
                }
            }
        }
    }
    if sent == 0 {
        return Err(err(StatusCode::CONFLICT, "no usable MAC address for this node"));
    }
    tracing::info!(node = %node.name, packets = sent, "Wake-on-LAN sent");
    Ok(StatusCode::NO_CONTENT)
}

// ---------- Prometheus metrics ----------

async fn metrics(State(st): State<Shared>, headers: HeaderMap) -> Result<String, AppError> {
    let metrics_ok = st.cfg.admin.metrics_token.as_deref().zip(bearer(&headers)).is_some_and(|(want, got)| secret_eq(got, want));
    if !metrics_ok {
        require_admin(&st, &headers)?;
    }
    let nodes = st.db.lock().unwrap().list()?;
    let mut o = String::new();
    o.push_str("# HELP pf_registry_leader 1 if this replica is the leader\n# TYPE pf_registry_leader gauge\n");
    o.push_str(&format!("pf_registry_leader {}\n", st.election.is_leader() as u8));
    o.push_str("# TYPE pf_nodes gauge\n");
    for s in ["pending", "approved", "active", "offline", "retired"] {
        let c = nodes.iter().filter(|n| n.status.as_str() == s).count();
        o.push_str(&format!("pf_nodes{{status=\"{s}\"}} {c}\n"));
    }
    let lbl = |n: &NodeRow| format!("node=\"{}\",role=\"{}\"", n.name, n.role.as_deref().unwrap_or(""));
    o.push_str("# TYPE pf_node_up gauge\n# TYPE pf_node_load1 gauge\n# TYPE pf_node_mem_available_bytes gauge\n# TYPE pf_node_temp_celsius gauge\n# TYPE pf_node_cpu_threads gauge\n");
    for n in nodes.iter().filter(|n| n.status != NodeStatus::Retired) {
        let l = lbl(n);
        o.push_str(&format!("pf_node_up{{{l}}} {}\n", (n.status == NodeStatus::Active) as u8));
        o.push_str(&format!("pf_node_cpu_threads{{{l}}} {}\n", n.passport.cpu_threads));
        if let Some(v) = n.load1 {
            o.push_str(&format!("pf_node_load1{{{l}}} {v}\n"));
        }
        if let Some(v) = n.mem_available_mb {
            o.push_str(&format!("pf_node_mem_available_bytes{{{l}}} {}\n", v * 1024 * 1024));
        }
        if let Some(v) = n.temp_c {
            o.push_str(&format!("pf_node_temp_celsius{{{l}}} {v}\n"));
        }
    }
    Ok(o)
}

// ---------- admin endpoints ----------

async fn list_nodes(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Vec<NodeInfo>> {
    require_admin(&st, &headers)?;
    let db = st.db.lock().unwrap();
    let usb = st.settings.read().unwrap().usb_shares.clone();
    let mut list = db::infos(&db.list()?, &usb);
    let bats = st.batteries.lock().unwrap();
    let live = st.live.lock().unwrap();
    for n in &mut list {
        n.battery = bats.get(&n.node_id).copied();
        if let Some((d, c)) = live.get(&n.node_id) {
            n.disk = *d;
            n.accepts_commands = *c;
        }
    }
    drop(live);
    let labels = st.settings.read().unwrap().node_labels.clone();
    for n in &mut list {
        n.label = labels.get(&n.node_id).cloned().unwrap_or_default();
    }
    let levels = st.settings.read().unwrap().tg_2fa_nodes.clone();
    for n in &mut list {
        n.tg_2fa = levels.get(&n.name).cloned().unwrap_or_default();
    }
    if let Some(d) = local_disk() {
        // The registry's own computer (the ready VM): its disk even without an agent report.
        if let Some(n) = list.iter_mut().find(|n| n.control == ControlState::Control && n.disk.is_none()) {
            n.disk = Some(d);
        }
    }
    Ok(Json(list))
}

async fn set_status(st: &AppState, headers: &HeaderMap, node_id: &str, status: NodeStatus) -> Result<StatusCode, AppError> {
    require_admin(st, headers)?;
    let db = st.db.lock().unwrap();
    if db.set_status(node_id, status)? {
        tracing::info!(node_id, status = status.as_str(), "status changed by admin");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err(StatusCode::NOT_FOUND, "unknown node"))
    }
}

#[derive(Deserialize)]
struct ApproveQuery {
    #[serde(default)]
    code: String,
}

async fn approve(State(st): State<Shared>, Path(id): Path<String>, Query(q): Query<ApproveQuery>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if st.cfg.admin.require_pairing_code {
        // Second factor for nodes: the code shown on the node itself.
        let pk = st.db.lock().unwrap().by_id(&id)?.and_then(|n| n.passport.public_key);
        let expected = pk.as_deref().and_then(pairing_code);
        match expected {
            Some(code) if secret_eq(q.code.trim(), &code) => {}
            Some(_) => return Err(err(StatusCode::FORBIDDEN, "wrong pairing code: read it on the node's screen")),
            None => return Err(err(StatusCode::CONFLICT, "node has no identity key yet")),
        }
    }
    set_status(&st, &headers, &id, NodeStatus::Approved).await
}

async fn retire(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    // Names of k3s nodes to delete: the node itself, or a host's VM node.
    let k8s_names: Vec<String> = {
        let db = st.db.lock().unwrap();
        let node = db.by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
        if node.control_desired {
            return Err(err(StatusCode::CONFLICT, "demote this control node before retiring it"));
        }
        if node.host.is_some() {
            match db.child_of(&id)? {
                Some(c) if c.control_desired => {
                    return Err(err(StatusCode::CONFLICT, "its VM is a control node: set the role to worker first"));
                }
                Some(c) => {
                    // The host deletes its VM when it learns it is retired; the VM node goes too.
                    db.set_status(&c.node_id, NodeStatus::Retired)?;
                    vec![c.name]
                }
                None => vec![],
            }
        } else {
            vec![node.name]
        }
    };
    let code = set_status(&st, &headers, &id, NodeStatus::Retired).await?;
    // Take it out of k3s too: its pods are rescheduled on the remaining nodes.
    for name in k8s_names {
        st.kube.delete_node(&name).await.map_err(kube_error)?;
    }
    Ok(code)
}

// ---------- cluster summary ----------

#[derive(serde::Serialize)]
struct ClusterSummary {
    nodes_total: usize,
    nodes_active: usize,
    nodes_pending: usize,
    nodes_offline: usize,
    cpu_threads: u64,
    ram_gb: u64,
    ram_free_gb: f64,
    disk_gb: u64,
    approval: &'static str,
}

async fn cluster(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<ClusterSummary> {
    require_admin(&st, &headers)?;
    let nodes = st.db.lock().unwrap().list()?;
    // Hosts lend resources through their VM node; counting both would double them.
    let active: Vec<_> = nodes.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none()).collect();
    let count = |s: NodeStatus| nodes.iter().filter(|n| n.status == s).count();
    Ok(Json(ClusterSummary {
        nodes_total: nodes.iter().filter(|n| n.status != NodeStatus::Retired).count(),
        nodes_active: active.len(),
        nodes_pending: count(NodeStatus::Pending),
        nodes_offline: count(NodeStatus::Offline),
        cpu_threads: active.iter().map(|n| n.passport.cpu_threads as u64).sum(),
        ram_gb: active.iter().map(|n| n.passport.ram_gb()).sum(),
        ram_free_gb: active.iter().filter_map(|n| n.mem_available_mb).sum::<u64>() as f64 / 1024.0,
        disk_gb: active.iter().map(|n| n.passport.disk_total_gb()).sum(),
        approval: settings::approval_str(st.approval()),
    }))
}

// ---------- orchestrator endpoints ----------

fn bad_request(e: anyhow::Error) -> AppError {
    AppError(StatusCode::BAD_REQUEST, format!("{e:#}"))
}
fn kube_error(e: anyhow::Error) -> AppError {
    tracing::error!("orchestrator: {e:#}");
    AppError(StatusCode::BAD_GATEWAY, format!("{e:#}"))
}

async fn list_apps(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Vec<orchestrator::AppStatus>> {
    require_admin(&st, &headers)?;
    let mut list = st.kube.app_statuses(&st.all_apps()).await.map_err(kube_error)?;
    // Generated app passwords: for the owner and admins only.
    let secrets = if accounts::is_admin(&st, &headers) { st.settings.read().unwrap().app_secrets.clone() } else { Default::default() };
    for a in list.iter_mut().filter(|a| a.installed) {
        if let Some(sec) = secrets.get(&a.app.name) {
            a.secrets = sec.clone();
        }
    }
    Ok(Json(list))
}

#[derive(Deserialize, Default)]
struct InstallQuery {
    #[serde(default)]
    lite: bool,
    /// Run it on this node; empty: the farm picks.
    #[serde(default)]
    node: String,
}

async fn install_app(State(st): State<Shared>, Path(name): Path<String>, Query(q): Query<InstallQuery>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    install_app_named(&st, &name, q.lite, &q.node).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Installs a catalog app (the panel and the Telegram /install). Lite: a demo that
/// fits a small computer (no minimum RAM, tiny reservations).
async fn install_app_named(st: &Shared, name: &str, lite: bool, node: &str) -> Result<(), AppError> {
    let node = resolve_node(st, node);
    let node = node.as_str();
    let mut app = st.find_app(name).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such app"))?;
    // No computer big enough: start it anyway with small reservations, so it can be tried.
    let nodes = st.db.lock().unwrap().list()?;
    let active: Vec<&NodeRow> = nodes.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none() && (node.is_empty() || n.name == node)).collect();
    if !node.is_empty() && active.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, &format!("no working Linux node named {node}")));
    }
    let opt = st.settings.read().unwrap().options.clone();
    if node.is_empty() && !opt.auto_place {
        return Err(err(
            StatusCode::CONFLICT,
            "the farm does not pick computers by itself (Options → The farm picks the computer is off): name the computer, e.g. @pc1 /install files",
        ));
    }
    app.pin_node = node.to_string();
    // Apps must not move: the farm picks the computer now (the most free memory) and pins it there.
    if node.is_empty() && !opt.auto_move {
        if let Some(n) = active
            .iter()
            .filter(|n| n.passport.ram_gb() >= app.min_node_ram_gb as u64)
            .max_by_key(|n| n.mem_available_mb.unwrap_or(0))
            .or_else(|| active.iter().max_by_key(|n| n.mem_available_mb.unwrap_or(0)))
        {
            app.pin_node = n.name.clone();
            tracing::info!(app = %app.name, node = %n.name, "apps do not move (Options): pinned to one computer");
        }
    }
    let biggest = active.iter().map(|n| n.passport.ram_gb()).max().unwrap_or(0);
    let auto_lite = st.settings.read().unwrap().options.auto_lite;
    if !lite && !auto_lite && biggest > 0 && biggest < app.min_node_ram_gb as u64 {
        return Err(err(
            StatusCode::CONFLICT,
            &format!(
                "{} needs a computer with {} GB of memory; the biggest has {biggest} GB. Install it as a demo, or switch on \"light install\" in Options",
                app.name, app.min_node_ram_gb
            ),
        ));
    }
    let lite = lite || (auto_lite && biggest > 0 && biggest < app.min_node_ram_gb as u64);
    if lite {
        tracing::info!(app = %app.name, biggest, wants = app.min_node_ram_gb, "installing with small reservations (demo)");
    }
    app.lite = lite;
    if !app.secret_env.is_empty() {
        // Passwords are generated once per app and kept across reinstalls.
        let mut s = st.settings.read().unwrap().clone();
        let entry = s.app_secrets.entry(app.name.clone()).or_default();
        let mut changed = false;
        for k in &app.secret_env {
            if !entry.contains_key(k) {
                entry.insert(k.clone(), random_hex(8));
                changed = true;
            }
        }
        for (k, v) in entry.iter() {
            app.env.insert(k.clone(), v.clone());
        }
        if changed {
            st.save_settings(s)?;
        }
    }
    if app.prefer_gpu && app.gpu.is_empty() {
        app.gpu = pick_gpu(&st.db.lock().unwrap().list().unwrap_or_default());
    }
    st.kube.install_app(&app, &st.storage()).await.map_err(kube_error)?;
    tracing::info!(app = %app.name, gpu = %app.gpu, "app installed");
    Ok(())
}

/// The newest version of an installed app (the data stays).
async fn update_app(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let app = st.find_app(&name).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such app"))?;
    let image = st.kube.update_app(&app).await.map_err(kube_error)?;
    tracing::warn!(app = %app.name, %image, "app updated");
    Ok(Json(serde_json::json!({ "image": image })))
}

async fn remove_app(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let app = st.find_app(&name).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such app"))?;
    st.kube.remove_app(&app).await.map_err(kube_error)?;
    tracing::info!(app = %app.name, "app removed");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct LogsQuery {
    #[serde(default = "default_lines")]
    lines: u32,
}
fn default_lines() -> u32 {
    200
}

async fn app_logs(State(st): State<Shared>, Path(name): Path<String>, Query(q): Query<LogsQuery>, headers: HeaderMap) -> Result<String, AppError> {
    require_admin(&st, &headers)?;
    let app = st.find_app(&name).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such app"))?;
    let logs = st.kube.app_logs(&app, q.lines).await.unwrap_or_default();
    if !logs.trim().is_empty() {
        return Ok(logs);
    }
    // No output yet: say why instead of an empty window (waiting for a computer, downloading…).
    let status = st.kube.app_statuses(std::slice::from_ref(&app)).await.ok().and_then(|v| v.into_iter().next());
    Ok(match status {
        Some(s) if !s.installed => "not installed / не установлено".to_string(),
        Some(s) => format!(
            "no output yet / вывода пока нет{}{}",
            if s.reason.is_empty() { String::new() } else { format!("\n\nwhy / почему: {}", s.reason) },
            if s.detail.is_empty() { String::new() } else { format!("\n{}", s.detail) }
        ),
        None => "no output yet / вывода пока нет".to_string(),
    })
}

async fn list_jobs(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Vec<orchestrator::JobStatus>> {
    require_admin(&st, &headers)?;
    Ok(Json(st.kube.job_statuses().await.map_err(kube_error)?))
}

async fn create_job(State(st): State<Shared>, headers: HeaderMap, Json(j): Json<orchestrator::JobRequest>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let j = start_split(&st, j).await?;
    Ok(Json(serde_json::json!({ "name": j.name, "parts": j.completions, "parallel": j.parallelism })))
}

/// Divide and rule: a computation split into parts over the farm's computers. With `auto`
/// (or the Options default and no count given) the farm picks the parts: two per computer.
async fn start_split(st: &AppState, mut j: orchestrator::JobRequest) -> Result<orchestrator::JobRequest, AppError> {
    if j.name.trim().is_empty() {
        j.name = format!("split-{}", random_hex(3));
    }
    if j.image.trim().is_empty() {
        j.image = "docker.io/library/alpine:3.22".into();
    }
    let workers = st.db.lock().unwrap().list()?.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none() && !n.asleep).count() as u32;
    if j.auto || (j.completions <= 1 && st.settings.read().unwrap().options.split_by_default && (!j.shell.is_empty())) {
        let (parts, par) = orchestrator::auto_parts(&j, workers);
        j.completions = parts;
        j.parallelism = par;
    }
    j.parallelism = j.parallelism.clamp(1, j.completions.max(1));
    orchestrator::validate_job(&j).map_err(bad_request)?;
    st.kube.run_job(&j).await.map_err(kube_error)?;
    tracing::info!(job = %j.name, parts = j.completions, parallel = j.parallelism, workers, "computation started, split over the farm");
    Ok(j)
}

#[derive(Deserialize)]
struct ResultQuery {
    #[serde(default)]
    tail: Option<u32>,
}

/// All parts' output, in order (plain text).
async fn job_result(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap, Query(q): Query<ResultQuery>) -> Result<String, AppError> {
    require_admin(&st, &headers)?;
    if !orchestrator::valid_k8s_name(&name) {
        return Err(err(StatusCode::BAD_REQUEST, "bad job name"));
    }
    st.kube.job_result(&name, q.tail.unwrap_or(2000).clamp(10, 100_000)).await.map_err(kube_error)
}

async fn delete_job(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if !orchestrator::valid_k8s_name(&name) {
        return Err(err(StatusCode::BAD_REQUEST, "bad job name"));
    }
    st.kube.delete_job(&name).await.map_err(kube_error)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- control nodes ----------

async fn promote(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    do_promote(&st, &id)
}

fn do_promote(st: &AppState, id: &str) -> Result<StatusCode, AppError> {
    let db = st.db.lock().unwrap();
    let node = db.by_id(id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    if node.status != NodeStatus::Active {
        return Err(err(StatusCode::CONFLICT, "only an active node can become a control node"));
    }
    if node.passport.ram_gb() < 2 {
        return Err(err(StatusCode::CONFLICT, "a control node needs at least 2 GB RAM"));
    }
    if node.passport.is_host() {
        return Err(err(StatusCode::CONFLICT, "choose the role of a Windows/macOS/FreeBSD computer with /role"));
    }
    db.set_control_desired(id, true)?;
    tracing::info!(node = %node.name, "promotion requested");
    Ok(StatusCode::NO_CONTENT)
}

async fn demote(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    do_demote(&st, &id).await
}

async fn do_demote(st: &AppState, id: &str) -> Result<StatusCode, AppError> {
    let id = id.to_string();
    let name = {
        let db = st.db.lock().unwrap();
        let node = db.by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
        let others = db.list()?.iter().filter(|n| n.control_desired && n.node_id != id && n.status != NodeStatus::Retired).count();
        if node.control_desired && others == 0 {
            return Err(err(StatusCode::CONFLICT, "this is the last control node: promote another one first"));
        }
        db.set_control_desired(&id, false)?;
        node.name
    };
    // Removing the node object makes k3s drop its etcd member, so the
    // remaining control nodes keep a correct quorum size.
    st.kube.delete_node(&name).await.map_err(kube_error)?;
    tracing::info!(node = %name, "demotion requested");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RoleReq {
    role: String,
}

/// Role of a Windows/macOS/FreeBSD computer: none, worker (its VM obeys the
/// control nodes) or control (its VM becomes one). On a Linux node: control/worker.
async fn set_role(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<RoleReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let role = HostRole::parse(&r.role).ok_or_else(|| err(StatusCode::BAD_REQUEST, "role: none, worker or control"))?;
    let (node, child) = {
        let db = st.db.lock().unwrap();
        let node = db.by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
        let child = db.child_of(&id)?;
        (node, child)
    };
    let Some(hs) = node.host.clone() else {
        return match role {
            HostRole::Control => do_promote(&st, &id),
            HostRole::Worker => do_demote(&st, &id).await,
            HostRole::None => Err(err(StatusCode::BAD_REQUEST, "a Linux node is always in the farm: retire or sleep it")),
        };
    };
    if node.status == NodeStatus::Retired {
        return Err(err(StatusCode::CONFLICT, "this computer is retired"));
    }
    if role != HostRole::None && vm_size(&node.passport).is_none() {
        return Err(err(StatusCode::CONFLICT, "too little memory for a farm VM: the computer needs at least 4 GB"));
    }
    if let Some(c) = &child {
        // The VM node's control role follows the host's.
        match role {
            HostRole::Control if !c.control_desired => {
                if c.status == NodeStatus::Active {
                    do_promote(&st, &c.node_id)?;
                } else {
                    st.db.lock().unwrap().set_control_desired(&c.node_id, true)?;
                }
            }
            HostRole::Worker | HostRole::None if c.control_desired => {
                do_demote(&st, &c.node_id).await?;
            }
            _ => {}
        }
        if role == HostRole::None && c.status == NodeStatus::Active {
            // Move its work away before the VM stops.
            if let Err(e) = st.kube.drain(&c.name).await {
                tracing::warn!(node = %c.name, "drain before stopping the VM: {e:#}");
            }
            st.db.lock().unwrap().mark_asleep(&c.node_id)?;
        }
    }
    st.db.lock().unwrap().set_host(&id, &db::HostState { role, ..hs })?;
    tracing::info!(node = %node.name, role = role.as_str(), "host role changed");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct UsbReq {
    busid: String,
    share: bool,
}

/// Share (or stop sharing) a node's USB device over the network (USB/IP).
async fn share_usb(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<UsbReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if !valid_busid(&r.busid) {
        return Err(err(StatusCode::BAD_REQUEST, "bad USB bus id"));
    }
    let node = st.db.lock().unwrap().by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    if node.host.is_some() {
        return Err(err(StatusCode::CONFLICT, "USB sharing works on Linux nodes"));
    }
    let mut s = st.settings.read().unwrap().clone();
    let share = settings::UsbShare { node_id: id.clone(), busid: r.busid.clone() };
    s.usb_shares.retain(|u| *u != share);
    if r.share {
        if !node.passport.usb.iter().any(|u| u.busid == r.busid) {
            return Err(err(StatusCode::NOT_FOUND, "no such USB device on this node"));
        }
        s.usb_shares.push(share);
    }
    st.save_settings(s)?;
    tracing::info!(node = %node.name, busid = %r.busid, share = r.share, "USB sharing changed");
    Ok(StatusCode::NO_CONTENT)
}

// ---------- farm brain: AI tasks on the control node ----------

#[derive(serde::Serialize)]
struct BrainView {
    configured: bool,
    key_set: bool,
    settings: brain::BrainSettings,
    tasks: Vec<BrainTaskBrief>,
}

#[derive(serde::Serialize)]
struct BrainTaskBrief {
    id: String,
    goal: String,
    status: brain::Status,
    created_at: u64,
    updated_at: u64,
    steps: usize,
    tokens_in: u64,
    tokens_out: u64,
    pending: Option<String>,
    planner: String,
    origin: String,
}

fn brain_settings(st: &AppState) -> brain::BrainSettings {
    st.settings.read().unwrap().brain.clone().unwrap_or_default()
}

async fn get_brain(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<BrainView> {
    require_admin(&st, &headers)?;
    let mut s = brain_settings(&st);
    let key_set = !s.api_key.is_empty();
    s.api_key = String::new(); // never leaves the registry
    for p in &mut s.providers {
        p.api_key = if p.api_key.is_empty() { String::new() } else { "•".into() };
    }
    for f in &mut s.farms {
        f.token = if f.token.is_empty() { String::new() } else { "•".into() };
    }
    if !s.stt_key.is_empty() {
        s.stt_key = "•".into();
    }
    for m in &mut s.mcp {
        m.env.values_mut().chain(m.headers.values_mut()).for_each(|v| *v = "•".into());
    }
    let tasks = st
        .db
        .lock()
        .unwrap()
        .brain_list(50)?
        .into_iter()
        .map(|t| BrainTaskBrief {
            pending: t.pending.as_ref().map(|p| p.reason.clone()),
            steps: t.steps.len(),
            id: t.id,
            goal: t.goal,
            status: t.status,
            created_at: t.created_at,
            updated_at: t.updated_at,
            tokens_in: t.tokens_in,
            tokens_out: t.tokens_out,
            planner: t.planner,
            origin: t.origin,
        })
        .collect();
    let configured = key_set || s.local_only || !s.planner_chain.is_empty();
    Ok(Json(BrainView { configured, key_set, settings: s, tasks }))
}

async fn set_brain(State(st): State<Shared>, headers: HeaderMap, Json(mut b): Json<brain::BrainSettings>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let url_ok = |u: &str| (u.starts_with("https://") || u.starts_with("http://")) && !u.chars().any(char::is_whitespace) && u.len() < 300;
    let name_ok = |m: &str| !m.is_empty() && m.len() < 100 && !m.chars().any(char::is_whitespace);
    if !url_ok(&b.base_url) || !url_ok(&b.local_url) || !name_ok(&b.planner_model) || !name_ok(&b.verifier_model) || !name_ok(&b.local_model) {
        return Err(err(StatusCode::BAD_REQUEST, "check the API addresses and model names"));
    }
    if !["external", "local", "off"].contains(&b.verifier.as_str()) || !["safe_auto", "ask_all", "auto_all"].contains(&b.policy.as_str()) {
        return Err(err(StatusCode::BAD_REQUEST, "verifier: external|local|off; policy: safe_auto|ask_all|auto_all"));
    }
    b.max_steps = b.max_steps.clamp(5, 200);
    let ident_ok = |n: &str| !n.is_empty() && n.len() <= 40 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    for p in &b.providers {
        if !ident_ok(&p.name) || p.name == "main" || p.name == "local" || !url_ok(&p.base_url) {
            return Err(err(StatusCode::BAD_REQUEST, "check the extra AI providers: name (letters, digits, - _; not main/local) and API address"));
        }
    }
    for f in &b.farms {
        if !ident_ok(&f.name) || !url_ok(&f.url) {
            return Err(err(StatusCode::BAD_REQUEST, "check the farms: name (letters, digits, - _) and panel address"));
        }
    }
    if b.schedules.len() > 50 || !b.schedules.iter().all(|x| x.valid()) {
        return Err(err(StatusCode::BAD_REQUEST, "check the schedule: \"HH:MM\" or \"every N h\", days like mon,fri, and a task"));
    }
    if b.mcp.len() > 30 || !b.mcp.iter().all(|m| m.valid()) {
        return Err(err(StatusCode::BAD_REQUEST, "check the MCP servers: a name, and a command or an https:// address"));
    }
    if b.memory.len() > 100 || b.memory.iter().any(|m| m.len() > 600) {
        return Err(err(StatusCode::BAD_REQUEST, "memory: up to 100 lines of up to 300 characters"));
    }
    if !(b.stt_url.is_empty() || url_ok(&b.stt_url)) || !(-14 * 60..=14 * 60).contains(&b.tz_offset_min) {
        return Err(err(StatusCode::BAD_REQUEST, "check the speech-to-text address"));
    }
    for c in b.planner_chain.iter().chain(&b.verifier_chain) {
        if brain::resolve(&b, c).is_none() {
            return Err(err(StatusCode::BAD_REQUEST, &format!("unknown provider or model in the chain: {c} (use provider/model)")));
        }
    }
    let mut s = st.settings.read().unwrap().clone();
    let old = s.brain.clone().unwrap_or_default();
    if b.api_key.is_empty() {
        b.api_key = old.api_key.clone(); // empty keeps the key
    }
    // "•" or empty keeps the stored secret of the same name.
    for p in &mut b.providers {
        if p.api_key.is_empty() || p.api_key == "•" {
            p.api_key = old.providers.iter().find(|o| o.name == p.name).map(|o| o.api_key.clone()).unwrap_or_default();
        }
    }
    for m in &mut b.mcp {
        let o = old.mcp.iter().find(|o| o.name == m.name);
        for (k, v) in m.env.iter_mut() {
            if v == "•" {
                *v = o.and_then(|o| o.env.get(k)).cloned().unwrap_or_default();
            }
        }
        for (k, v) in m.headers.iter_mut() {
            if v == "•" {
                *v = o.and_then(|o| o.headers.get(k)).cloned().unwrap_or_default();
            }
        }
    }
    if b.stt_key == "•" {
        b.stt_key = old.stt_key.clone();
    }
    // A schedule keeps its last start time when the list is saved again.
    for x in &mut b.schedules {
        if let Some(o) = old.schedules.iter().find(|o| o.same(x)) {
            x.last_run = o.last_run;
        } else {
            x.last_run = now().saturating_sub(120); // new: the next slot (also one in the current minute)
        }
    }
    for f in &mut b.farms {
        if f.token.is_empty() || f.token == "•" {
            f.token = old.farms.iter().find(|o| o.name == f.name).map(|o| o.token.clone()).unwrap_or_default();
        }
    }
    s.brain = Some(b);
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NewTaskReq {
    goal: String,
    /// Panel language: summaries come back in it.
    #[serde(default)]
    lang: String,
}

async fn new_brain_task(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NewTaskReq>) -> ApiResult<serde_json::Value> {
    // The panel (admin), or an agent with a chat key: works with 2FA on.
    let who = chat::caller(&st, &headers)?;
    let origin = if who == "admin" { chats::origin_of(&st, &headers) } else { format!("api:{who}") };
    let id = brain_start(&st, &r.goal, &r.lang, &origin, "", false)?;
    Ok(Json(serde_json::json!({ "id": id })))
}

/// Starts a conversation with the brain; every chat window comes through here.
fn brain_start(st: &Shared, goal: &str, lang: &str, origin: &str, conv: &str, local: bool) -> Result<String, AppError> {
    if !st.settings.read().unwrap().options.ai_tasks {
        return Err(err(StatusCode::LOCKED, "the AI is switched off (Options → The AI takes tasks): farm commands still work, /help"));
    }
    let s = brain_settings(st);
    let local = local || s.local_only;
    if s.api_key.is_empty() && s.planner_chain.is_empty() && !local {
        return Err(err(StatusCode::CONFLICT, "set the DeepSeek API key first (or switch to local only)"));
    }
    let lang = if lang == "ru" { "ru".to_string() } else { "en".to_string() };
    let goal = goal.trim();
    if goal.is_empty() || goal.len() > 8000 {
        return Err(err(StatusCode::BAD_REQUEST, "describe the task (up to 8000 characters)"));
    }
    let mut t = brain::Task {
        id: random_hex(6),
        goal: goal.into(),
        status: brain::Status::Running,
        created_at: now(),
        updated_at: now(),
        messages: vec![
            {
                let mut m = brain::system_message(&lang, st.cfg.standalone);
                m["content"] = format!("{}{}", m["content"].as_str().unwrap_or(""), brain::memory_note(&s.memory)).into();
                m
            },
            serde_json::json!({"role": "user", "content": format!("{goal}\n\n{}", farm_inventory(st))}),
        ],
        steps: vec![],
        pending: None,
        summary: String::new(),
        verdict: String::new(),
        rounds: 0,
        tokens_in: 0,
        tokens_out: 0,
        planner: if local { "local".into() } else { "external".into() },
        queue: vec![],
        approved: vec![],
        turns: 0,
        nudges: 0,
        lang,
        origin: origin.into(),
        title: String::new(),
        conv: conv.into(),
    };
    brain_step(&mut t, "user", goal, "", None, "", false);
    st.db.lock().unwrap().brain_save(&t)?;
    tracing::info!(task = %t.id, origin, "AI task started");
    tokio::spawn(brain_drive(st.clone(), t.id.clone()));
    Ok(t.id)
}

#[derive(Deserialize)]
struct MessageReq {
    text: String,
}

/// The owner writes again in a conversation: a follow-up, or yes/no to a pending approval.
async fn brain_message(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<MessageReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    chats::check_message(&st, &headers, &id)?;
    brain_say(&st, &id, &r.text)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Continues a conversation. Waiting for approval: yes/no decides. Finished: a new turn.
fn brain_say(st: &Shared, id: &str, text: &str) -> Result<(), AppError> {
    if !st.settings.read().unwrap().options.ai_tasks {
        return Err(err(StatusCode::LOCKED, "the AI is switched off (Options → The AI takes tasks): farm commands still work, /help"));
    }
    let text = text.trim();
    if text.is_empty() || text.len() > 8000 {
        return Err(err(StatusCode::BAD_REQUEST, "write a message (up to 8000 characters)"));
    }
    {
        let db = st.db.lock().unwrap();
        let mut t = db.brain_get(id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))?;
        match t.status {
            brain::Status::WaitingApproval => {
                let Some(allow) = brain::yes_no(text) else {
                    return Err(err(StatusCode::CONFLICT, "the AI waits for your decision: answer yes or no"));
                };
                drop(db);
                return brain_decide(st, id, allow);
            }
            brain::Status::Running | brain::Status::Verifying => {
                return Err(err(StatusCode::CONFLICT, "the AI is still working on this; wait for its answer"));
            }
            _ => {}
        }
        brain_step(&mut t, "user", text, "", None, "", false);
        t.messages.push(serde_json::json!({"role": "user", "content": text}));
        t.status = brain::Status::Running;
        t.summary.clear();
        t.verdict.clear();
        t.rounds = 0;
        t.turns = 0;
        t.nudges = 0;
        t.updated_at = now();
        db.brain_save(&t)?;
    }
    tokio::spawn(brain_drive(st.clone(), id.to_string()));
    Ok(())
}

/// Waits until the brain answers, asks for approval, or the time is up.
async fn brain_wait(st: &AppState, id: &str, secs: u64) -> Option<brain::Task> {
    let end = now() + secs;
    loop {
        let t = st.db.lock().unwrap().brain_get(id).ok().flatten()?;
        if t.status.finished() || t.status == brain::Status::WaitingApproval || now() >= end {
            return Some(t);
        }
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    }
}

/// The brain's reply for a chat window, in the conversation's language.
fn brain_reply(t: &brain::Task) -> String {
    let ru = t.lang == "ru";
    match t.status {
        brain::Status::Done => {
            let a = t.steps.iter().rev().take_while(|s| s.kind != "user").find(|s| s.kind == "answer").map(|s| s.detail.clone());
            a.unwrap_or_else(|| t.summary.clone())
        }
        brain::Status::Failed => {
            format!("{} {}\n\n{}", if ru { "⚠️ Не получилось:" } else { "⚠️ It did not work out:" }, t.verdict, t.summary).trim().to_string()
        }
        brain::Status::Cancelled => (if ru { "⏹ Остановлено." } else { "⏹ Stopped." }).into(),
        brain::Status::WaitingApproval => {
            let (what, why) = t.pending.as_ref().map(|p| (brain_call_text(&p.call), p.reason.clone())).unwrap_or_default();
            if ru {
                format!("✋ Нужно твоё разрешение ({why}):\n{what}\n\nОтветь «да» или «нет».")
            } else {
                format!("✋ I need your approval ({why}):\n{what}\n\nAnswer yes or no.")
            }
        }
        _ => {
            if ru {
                format!("⏳ Ещё работаю (задача {}). Спроси ещё раз чуть позже.", t.id)
            } else {
                format!("⏳ Still working (task {}). Ask again a bit later.", t.id)
            }
        }
    }
}

/// A tool call as the owner sees it.
fn brain_call_text(call: &serde_json::Value) -> String {
    let name = call["function"]["name"].as_str().unwrap_or("");
    let args: serde_json::Value = serde_json::from_str(call["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or_default();
    let at = args["node"].as_str().map(|n| format!("[{n}] ")).unwrap_or_default();
    match name {
        "run_shell" => format!("{at}$ {}", args["command"].as_str().unwrap_or("")),
        "program_start" => format!("{at}▶ {}", args["command"].as_str().unwrap_or("")),
        "program_input" => format!("{at}⌨ {}: {}", args["id"].as_str().unwrap_or(""), args["text"].as_str().unwrap_or("")),
        "write_file" => format!("{at}write {}", args["path"].as_str().unwrap_or("")),
        "read_file" => format!("{at}read {}", args["path"].as_str().unwrap_or("")),
        "farm_task" => format!("{}: {}", args["farm"].as_str().unwrap_or(""), args["task"].as_str().unwrap_or("")),
        _ => format!("{name} {args}"),
    }
}

async fn get_brain_task(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let who = chat::caller(&st, &headers)?;
    let mut t = st.db.lock().unwrap().brain_get(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))?;
    if who != "admin" && t.origin != format!("api:{who}") {
        return Err(err(StatusCode::NOT_FOUND, "no such task")); // a key sees only its own tasks
    }
    t.messages.clear(); // large, and holds the model's reasoning: not for the panel
    Ok(Json(serde_json::to_value(&t).map_err(anyhow::Error::from)?))
}

#[derive(Deserialize)]
struct ApproveReq {
    allow: bool,
}

async fn approve_brain_task(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<ApproveReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    brain_decide(&st, &id, r.allow)?;
    Ok(StatusCode::NO_CONTENT)
}

fn brain_decide(st: &Shared, id: &str, allow: bool) -> Result<(), AppError> {
    {
        let db = st.db.lock().unwrap();
        let mut t = db.brain_get(id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))?;
        let p = match (&t.status, t.pending.take()) {
            (brain::Status::WaitingApproval, Some(p)) => p,
            _ => return Err(err(StatusCode::CONFLICT, "nothing waits for approval")),
        };
        let call_id = p.call["id"].as_str().unwrap_or("").to_string();
        if allow {
            t.approved.push(call_id);
            t.queue = std::iter::once(p.call).chain(p.rest).collect();
        } else {
            t.messages.push(serde_json::json!({"role": "tool", "tool_call_id": call_id,
                "content": "DENIED by the owner. Do not try this again; find another way or finish and explain."}));
            t.steps.push(brain::Step {
                at: now(),
                kind: "note".into(),
                detail: "denied by the owner".into(),
                purpose: p.reason,
                exit: None,
                output: String::new(),
                risky: true,
            });
            t.queue = p.rest;
        }
        t.status = brain::Status::Running;
        t.updated_at = now();
        db.brain_save(&t)?;
    }
    tokio::spawn(brain_drive(st.clone(), id.to_string()));
    Ok(())
}

async fn cancel_brain_task(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let db = st.db.lock().unwrap();
    let mut t = db.brain_get(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such task"))?;
    if !t.status.finished() {
        t.status = brain::Status::Cancelled;
        t.pending = None;
        t.updated_at = now();
        db.brain_save(&t)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// One runner per task: drives it until it finishes or waits for the owner.
async fn brain_drive(st: Shared, id: String) {
    if !st.brain_active.lock().unwrap().insert(id.clone()) {
        return;
    }
    if let Err(e) = brain_loop(&st, &id).await {
        tracing::warn!(task = %id, "AI task failed: {e:#}");
        let db = st.db.lock().unwrap();
        if let Ok(Some(mut t)) = db.brain_get(&id) {
            if !t.status.finished() {
                t.status = brain::Status::Failed;
                t.verdict = format!("error: {e:#}");
                t.updated_at = now();
                let _ = db.brain_save(&t);
            }
        }
    }
    st.brain_active.lock().unwrap().remove(&id);
}

/// Node list for the planner: where it may run things.
fn farm_inventory(st: &AppState) -> String {
    let farms = brain_settings(st).farms;
    let farms_line = if farms.is_empty() {
        String::new()
    } else {
        format!("Other farms you can hand work to (farm_task): {}\n", farms.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", "))
    };
    if st.cfg.standalone {
        let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        let mut s = format!("You run on the owner's computer \"{}\" ({}).\n{farms_line}", host.trim(), std::env::consts::OS);
        if !all_mcp(st).is_empty() {
            s.push_str(&format!("External tool servers (mcp_list/mcp_call): {}\n", all_mcp(st).iter().map(|m| m.name.clone()).collect::<Vec<_>>().join(", ")));
        }
        return s;
    }
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let mut s = farms_line + "Farm nodes (name, role, threads, RAM GB, notes):\n";
    for n in rows.iter().filter(|n| n.status == NodeStatus::Active) {
        let note = if n.host.is_some() {
            format!("{} computer, not runnable (its VM is a separate node)", n.passport.os)
        } else if n.control_actual {
            "control node".into()
        } else if n.parent.is_some() {
            "VM on a host computer".into()
        } else {
            String::new()
        };
        let mut note = note;
        for (on, what) in [
            (!n.passport.form.is_empty(), n.passport.form.clone()),
            (!n.passport.gpus.is_empty(), format!("GPU {}", n.passport.gpus.join("+"))),
            (n.passport.arch == "aarch64", "ARM64".to_string()),
        ] {
            if on {
                note = if note.is_empty() { what } else { format!("{note}, {what}") };
            }
        }
        s.push_str(&format!("- {} | {} | {} | {} | {}\n", n.name, n.role.as_deref().unwrap_or("-"), n.passport.cpu_threads, n.passport.ram_gb(), note));
    }
    if !all_mcp(st).is_empty() {
        s.push_str(&format!("External tool servers (mcp_list/mcp_call): {}\n", all_mcp(st).iter().map(|m| m.name.clone()).collect::<Vec<_>>().join(", ")));
    }
    s
}

/// Runs a script on the control node (no node) or on a Linux node of the farm.
/// Free space of the disk this registry keeps k3s images and data on.
pub fn local_disk() -> Option<pf_proto::DiskUse> {
    ["/var/lib/rancher", "/var/lib", "/"].iter().find(|p| std::path::Path::new(p).exists()).and_then(|p| pf_proto::disk_use(p))
}

/// Runs a command on a host computer (Windows, macOS) through its agent: it is handed over
/// with the next heartbeat, the answer comes with the one after.
async fn host_exec(st: &AppState, node_id: &str, name: &str, command: &str) -> (i32, String) {
    let accepts = st.live.lock().unwrap().get(node_id).map(|x| x.1).unwrap_or(false);
    if !accepts {
        return (
            -1,
            format!(
                "{name} does not take commands from the farm (its owner has not allowed it). On that computer run the agent installer again with -AllowCommands (Windows) or PF_ALLOW_COMMANDS=1."
            ),
        );
    }
    let id = format!("x{:x}", rand::random::<u64>());
    st.exec_queue.lock().unwrap().entry(node_id.to_string()).or_default().push(pf_proto::ExecRequest { id: id.clone(), command: command.to_string() });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(st.cfg.brain.command_timeout_secs.max(30) + 90);
    while std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if let Some(r) = st.exec_done.lock().unwrap().remove(&id) {
            return (r.code, r.output);
        }
    }
    if let Some(q) = st.exec_queue.lock().unwrap().get_mut(node_id) {
        q.retain(|r| r.id != id);
    }
    (-1, format!("{name} did not answer in time (asleep or offline?)"))
}

/// How messages name a computer: its short name when it has one ("@laptop (pf-virtualbox-15704f)").
fn shown_name(st: &AppState, node_id: &str, name: &str) -> String {
    match st.settings.read().unwrap().node_labels.get(node_id) {
        Some(l) if !l.is_empty() => format!("@{l} ({name})"),
        _ => name.to_string(),
    }
}

/// A computer's farm name from what the owner typed: its short name (label) or its farm name.
fn resolve_node(st: &AppState, name: &str) -> String {
    let labels = st.settings.read().unwrap().node_labels.clone();
    let Some((id, _)) = labels.iter().find(|(_, l)| l.eq_ignore_ascii_case(name)) else { return name.to_string() };
    st.db.lock().unwrap().by_id(id).ok().flatten().map(|n| n.name).unwrap_or_else(|| name.to_string())
}

#[derive(Deserialize)]
struct LabelReq {
    #[serde(default)]
    label: String,
}

/// Gives a computer a short name for @name (empty: none).
async fn set_label(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<LabelReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    set_node_label(&st, &id, &r.label).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

fn set_node_label(st: &AppState, id: &str, label: &str) -> Result<(), String> {
    let label = label.trim().trim_start_matches('@').to_string();
    let rows = st.db.lock().unwrap().list().map_err(|e| e.to_string())?;
    if !rows.iter().any(|n| n.node_id == id) {
        return Err("no such computer".into());
    }
    if !label.is_empty() {
        let ok = label.chars().count() <= 24 && label.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
        if !ok {
            return Err("short name: letters, digits, - and _, up to 24".into());
        }
        if tgcmd::THIS.contains(&label.to_lowercase().as_str()) {
            return Err("this name is taken by @this (the orchestrator's computer)".into());
        }
        let mut s = st.settings.read().unwrap().clone();
        let taken = s.node_labels.iter().any(|(i, l)| i != id && l.eq_ignore_ascii_case(&label))
            || rows.iter().any(|n| n.node_id != id && n.name.eq_ignore_ascii_case(&label));
        if taken {
            return Err("another computer already has this name".into());
        }
        s.node_labels.insert(id.to_string(), label);
        st.save_settings(s).map_err(|e| format!("{e:#}"))?;
    } else {
        let mut s = st.settings.read().unwrap().clone();
        s.node_labels.remove(id);
        st.save_settings(s).map_err(|e| format!("{e:#}"))?;
    }
    Ok(())
}

async fn brain_exec(st: &AppState, node: Option<&str>, script: &str, stdin: Option<&str>) -> (i32, String) {
    let Some(n) = node else {
        return brain::run(&st.cfg.brain, script, stdin).await.unwrap_or_else(|e| (-1, format!("could not run: {e:#}")));
    };
    let resolved = resolve_node(st, n);
    let n = resolved.as_str();
    // A sleeping computer: wake it, the command goes when it is back.
    let sleeping = st.db.lock().unwrap().list().ok().and_then(|l| l.into_iter().find(|x| x.name == n && x.asleep));
    if let Some(z) = sleeping {
        let woke = do_wake(st, &z.node_id).await.is_ok();
        return (
            -1,
            if woke {
                format!("{n} was asleep: Wake-on-LAN sent, it is back in a minute or two; send the command again then")
            } else {
                format!("{n} is asleep and could not be woken (no MAC address?)")
            },
        );
    }
    let host = st.db.lock().unwrap().list().ok().and_then(|l| l.into_iter().find(|x| x.name == n && x.status == NodeStatus::Active && x.host.is_some()));
    if let Some(h) = host {
        if stdin.is_some() {
            return (-1, format!("{n} is a host computer: only plain commands run there"));
        }
        return host_exec(st, &h.node_id, n, script).await;
    }
    // This very computer (the control node the panel runs on): no detour through a pod,
    // which would need its image pulled first (slow on a fresh or nearly full disk).
    if std::fs::read_to_string("/etc/hostname").is_ok_and(|h| h.trim().eq_ignore_ascii_case(n)) && !st.cfg.brain.runner.is_empty() {
        return brain::run(&st.cfg.brain, script, stdin).await.unwrap_or_else(|e| (-1, format!("could not run: {e:#}")));
    }
    let ok = st.db.lock().unwrap().list().map(|l| l.iter().any(|x| x.name == n && x.status == NodeStatus::Active && x.host.is_none())).unwrap_or(false);
    if !ok {
        return (-1, format!("no active Linux node named {n}; see the node list"));
    }
    st.kube.exec_on_node(n, script, stdin, st.cfg.brain.command_timeout_secs).await.unwrap_or_else(|e| (-1, format!("could not run on {n}: {e:#}")))
}

/// Node labels follow the card's readiness (k3s only reads its own labels at registration).
async fn label_gpus(st: Shared, node: String, ready: Vec<String>) {
    if !st.election.is_leader() {
        return;
    }
    let mut args = vec!["label".to_string(), "node".into(), node.clone(), "--overwrite".into()];
    for v in ["nvidia", "amd", "intel"] {
        args.push(if ready.iter().any(|r| r == v) { format!("pf/gpu-ready-{v}=true") } else { format!("pf/gpu-ready-{v}-") });
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Err(e) = st.kube.kubectl(&refs, None).await {
        tracing::warn!(%node, "GPU labels: {e:#}");
    }
}

const K3S_CONFIG: &str = "/etc/rancher/k3s/config.yaml";
static ETCD_CONVERTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The ready VM starts k3s on SQLite (one file, far fewer disk writes than etcd).
fn k3s_on_sqlite() -> bool {
    std::fs::read_to_string(K3S_CONFIG).map(|c| !c.lines().any(|l| l.trim_start().starts_with("cluster-init:"))).unwrap_or(false)
}

/// k3s moves its SQLite data into embedded etcd when it restarts with cluster-init.
async fn convert_to_etcd() -> anyhow::Result<()> {
    tracing::info!("a second control node is wanted: switching k3s from SQLite to embedded etcd");
    let c = tokio::fs::read_to_string(K3S_CONFIG).await?;
    tokio::fs::write(K3S_CONFIG, format!("cluster-init: true\n{c}")).await?;
    anyhow::ensure!(tokio::process::Command::new("systemctl").args(["restart", "k3s"]).status().await?.success(), "systemctl restart k3s failed");
    for _ in 0..100 {
        let ready =
            tokio::process::Command::new("k3s").args(["kubectl", "get", "--raw", "/readyz"]).output().await.map(|o| o.status.success()).unwrap_or(false);
        if ready {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
    anyhow::bail!("k3s did not come back within 5 minutes")
}

/// The GPU maker to use: one with a ready card on an active node, NVIDIA first.
fn pick_gpu(rows: &[NodeRow]) -> String {
    let ready: Vec<&String> = rows.iter().filter(|n| n.status == NodeStatus::Active).flat_map(|n| n.passport.gpus_ready.iter()).collect();
    ["nvidia", "amd", "intel"].iter().find(|v| ready.iter().any(|r| r == *v)).map(|v| v.to_string()).unwrap_or_default()
}

/// MCP servers from registry.toml plus those added in the panel (the panel's win on a name clash).
fn all_mcp(st: &AppState) -> Vec<mcp::McpServer> {
    let panel = brain_settings(st).mcp;
    let mut v: Vec<mcp::McpServer> = st.cfg.brain.mcp.iter().filter(|m| !panel.iter().any(|p| p.name == m.name)).cloned().collect();
    v.extend(panel);
    v
}

/// Hands a task to another farm's brain and waits for its report ("spider" mode).
async fn farm_delegate(st: &AppState, f: &brain::Farm, task: &str, send: &[String], lang: &str, timeout_secs: u64) -> anyhow::Result<String> {
    // Big files: no overall timeout, only for connecting.
    let mut b = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(20));
    if !f.ca_pem.trim().is_empty() {
        b = b.add_root_certificate(reqwest::Certificate::from_pem(f.ca_pem.as_bytes()).context("the farm's CA certificate")?);
    }
    let http = b.build()?;
    let base = f.url.trim_end_matches('/');
    let xfer = files::Transfer { http: http.clone(), base: base.to_string(), token: f.token.clone(), job: format!("job-{}", random_hex(5)) };
    let mut goal = task.to_string();
    if !send.is_empty() {
        let dir = xfer.send(send).await?;
        let names: Vec<String> =
            send.iter().map(|p| files::clean_name(&std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())).collect();
        goal.push_str(&format!(
            "\n\nInput files (on the control node): {dir}/in/ — {}.\nPut every result file into {dir}/out/ (create it): they are sent back automatically.",
            names.join(", ")
        ));
    }
    let r: serde_json::Value = http
        .post(format!("{base}/api/v1/brain/tasks"))
        .timeout(std::time::Duration::from_secs(60))
        .bearer_auth(&f.token)
        .json(&serde_json::json!({"goal": goal, "lang": lang}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let id = r["id"].as_str().context("no task id in the answer")?.to_string();
    let end = now() + timeout_secs.max(300) * 2;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let t: serde_json::Value = http
            .get(format!("{base}/api/v1/brain/tasks/{id}"))
            .timeout(std::time::Duration::from_secs(60))
            .bearer_auth(&f.token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let status = t["status"].as_str().unwrap_or("");
        match status {
            "done" | "failed" | "cancelled" => {
                let local = files::root(st).join(format!("from-{}", files::clean_name(&f.name))).join(&xfer.job);
                let got = xfer.fetch(&local).await.unwrap_or_default();
                let got = if got.is_empty() { String::new() } else { format!("\nresult files, now on this computer: {}", got.join(", ")) };
                return Ok(format!(
                    "{} task {id}: {status}\n{}\nverifier: {}{got}",
                    f.name,
                    t["summary"].as_str().unwrap_or(""),
                    t["verdict"].as_str().unwrap_or("")
                ));
            }
            "waiting_approval" => {
                return Ok(format!(
                    "{} task {id} waits for its owner's approval in that farm's panel ({}). Tell the owner.",
                    f.name,
                    t["pending"]["reason"].as_str().unwrap_or("")
                ));
            }
            _ if now() > end => return Ok(format!("{} task {id} is still running; its report will be in that farm's panel.", f.name)),
            _ => {}
        }
    }
}

/// The worker's summary becomes the answer in the conversation.
fn brain_answer(t: &mut brain::Task) {
    if !t.summary.is_empty() {
        let s = t.summary.clone();
        brain_step(t, "answer", &s, "", None, "", false);
    }
}

fn brain_load(st: &AppState, id: &str) -> anyhow::Result<brain::Task> {
    st.db.lock().unwrap().brain_get(id)?.context("task vanished")
}

/// Saves unless the owner cancelled meanwhile; returns false then.
fn brain_store(st: &AppState, t: &mut brain::Task) -> anyhow::Result<bool> {
    let db = st.db.lock().unwrap();
    if db.brain_get(&t.id)?.is_some_and(|cur| cur.status == brain::Status::Cancelled) {
        return Ok(false);
    }
    t.updated_at = now();
    db.brain_save(t)?;
    Ok(true)
}

fn brain_step(t: &mut brain::Task, kind: &str, detail: &str, purpose: &str, exit: Option<i32>, output: &str, risky: bool) {
    t.steps.push(brain::Step {
        at: now(),
        kind: kind.into(),
        detail: brain::tail(detail, 4000),
        purpose: purpose.into(),
        exit,
        output: brain::tail(output, 20_000),
        risky,
    });
}

async fn brain_loop(st: &AppState, id: &str) -> anyhow::Result<()> {
    let s = brain_settings(st);
    let mcps = all_mcp(st);
    let mut all_farms = s.farms.clone();
    all_farms.extend(st.settings.read().unwrap().links.iter().filter(|l| l.role != "viewer").map(farms::as_brain_farm));
    let tools = brain::tools(&mcps, &all_farms, !st.cfg.brain.browser.is_empty());
    loop {
        let mut t = brain_load(st, id)?;
        if t.status != brain::Status::Running {
            return Ok(());
        }
        // 1. Run the tool calls of the latest model turn.
        if !t.queue.is_empty() {
            let call = t.queue.remove(0);
            let call_id = call["id"].as_str().unwrap_or("").to_string();
            let name = call["function"]["name"].as_str().unwrap_or("").to_string();
            let args: serde_json::Value = serde_json::from_str(call["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or_default();
            if !t.approved.contains(&call_id) {
                if let Some(reason) = brain::needs_approval(&s.policy, &name, &args, &mcps) {
                    let what = args["command"].as_str().or(args["path"].as_str()).unwrap_or("").to_string();
                    brain_step(&mut t, "note", &format!("waits for approval: {what}"), &reason, None, "", true);
                    t.pending = Some(brain::Pending { call, rest: std::mem::take(&mut t.queue), reason });
                    t.status = brain::Status::WaitingApproval;
                    brain_store(st, &mut t)?;
                    tracing::info!(task = %t.id, "AI task waits for approval");
                    return Ok(());
                }
            }
            let risky = t.approved.contains(&call_id);
            let node = args["node"].as_str().filter(|n| !n.is_empty()).map(str::to_string);
            let at = node.as_ref().map(|n| format!("[{n}] ")).unwrap_or_default();
            let reply = match name.as_str() {
                "run_shell" => {
                    let cmd = args["command"].as_str().unwrap_or("");
                    let (code, out) = brain_exec(st, node.as_deref(), cmd, None).await;
                    brain_step(&mut t, "shell", &format!("{at}{cmd}"), args["purpose"].as_str().unwrap_or(""), Some(code), &out, risky);
                    format!("exit {code}\n{}", brain::tail(&out, 6000))
                }
                "read_file" => {
                    let path = args["path"].as_str().unwrap_or("");
                    let (code, out) = brain_exec(st, node.as_deref(), &format!("head -c 20000 -- {}", brain::sh_quote(path)), None).await;
                    brain_step(&mut t, "read", &format!("{at}{path}"), "", Some(code), &brain::tail(&out, 2000), risky);
                    format!("exit {code}\n{out}")
                }
                "write_file" => {
                    let path = args["path"].as_str().unwrap_or("");
                    let content = args["content"].as_str().unwrap_or("");
                    let q = brain::sh_quote(path);
                    let (code, out) = brain_exec(st, node.as_deref(), &format!("mkdir -p -- \"$(dirname -- {q})\" && cat > {q}"), Some(content)).await;
                    brain_step(&mut t, "write", &format!("{at}{path}"), &format!("{} bytes", content.len()), Some(code), &out, risky);
                    format!("exit {code}\n{out}")
                }
                "program_start" => {
                    let cmd = args["command"].as_str().unwrap_or("");
                    let r =
                        sessions::start_in(st, node.as_deref().unwrap_or(""), args["system"].as_str().unwrap_or(""), cmd, args["title"].as_str().unwrap_or(""))
                            .await;
                    let out = match &r {
                        Ok(s) => format!("started window {} on {}", s.id, if s.node.is_empty() { "this computer" } else { &s.node }),
                        Err(e) => format!("error: {e}"),
                    };
                    brain_step(
                        &mut t,
                        "shell",
                        &format!("{at}▶ {cmd}"),
                        args["purpose"].as_str().unwrap_or(""),
                        Some(if r.is_ok() { 0 } else { 1 }),
                        &out,
                        risky,
                    );
                    out
                }
                "split_job" => {
                    let cmd = args["command"].as_str().unwrap_or("");
                    let parts = args["parts"].as_u64().unwrap_or(0) as u32;
                    let j = orchestrator::JobRequest {
                        name: String::new(),
                        image: args["image"].as_str().unwrap_or("").to_string(),
                        command: vec![],
                        completions: parts.max(1),
                        parallelism: parts.clamp(1, 100),
                        cpu_millis: 500,
                        mem_mb: 256,
                        min_node_ram_gb: 0,
                        prefer_role: None,
                        shell: cmd.to_string(),
                        items: args["items"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
                        range_from: args["range_from"].as_i64().unwrap_or(0),
                        range_to: args["range_to"].as_i64().unwrap_or(0),
                        auto: parts == 0,
                    };
                    let r = start_split(st, j).await;
                    let out = match &r {
                        Ok(j) => format!("started split job {}: {} parts, {} at a time; follow it with job_result", j.name, j.completions, j.parallelism),
                        Err(AppError(_, e)) => format!("error: {e}"),
                    };
                    brain_step(&mut t, "shell", &format!("🧩 {cmd}"), args["purpose"].as_str().unwrap_or(""), Some(if r.is_ok() { 0 } else { 1 }), &out, risky);
                    out
                }
                "found_devices" => {
                    let list = st.found.lock().unwrap().clone();
                    if list.is_empty() {
                        "no new devices on the farm network".to_string()
                    } else {
                        serde_json::to_string(&list).unwrap_or_default()
                    }
                }
                "adopt_device" => {
                    let addr = args["address"].as_str().unwrap_or("");
                    let r = adopt_found(st, addr, args["name"].as_str().map(String::from), args["kind"].as_str().map(String::from), false).await;
                    let out = match &r {
                        Ok((d, next)) => format!("connected {} ({}) as {}. {next}", d.name, d.address, d.kind),
                        Err(AppError(_, e)) => format!("error: {e}"),
                    };
                    brain_step(
                        &mut t,
                        "shell",
                        &format!("🔌 {addr}"),
                        "connect a device found on the farm network",
                        Some(if r.is_ok() { 0 } else { 1 }),
                        &out,
                        risky,
                    );
                    out
                }
                "job_result" => {
                    let name = args["name"].as_str().unwrap_or("");
                    let status = st.kube.job_statuses().await.unwrap_or_default().into_iter().find(|j| j.name == name);
                    match status {
                        None => format!("no computation named {name}"),
                        Some(s) => {
                            let tail = args["tail"].as_u64().unwrap_or(200).clamp(10, 5000) as u32;
                            let out = st.kube.job_result(name, tail).await.unwrap_or_else(|e| format!("{e:#}"));
                            format!(
                                "{name}: {}/{} parts done, {} running, {} failed\n{}",
                                s.succeeded,
                                s.completions,
                                s.active,
                                s.failed,
                                brain::tail(&out, 12_000)
                            )
                        }
                    }
                }
                "program_list" => {
                    let list = sessions::list(st).await;
                    let out = if list.is_empty() {
                        "no program windows".to_string()
                    } else {
                        list.iter()
                            .map(|x| {
                                format!(
                                    "{} on {}: {}{}",
                                    x.id,
                                    if x.node.is_empty() { "-" } else { &x.node },
                                    x.command,
                                    if x.finished { " (finished)" } else { "" }
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    brain_step(&mut t, "note", "program windows", "", None, &brain::tail(&out, 2000), false);
                    out
                }
                "program_output" => {
                    let id = args["id"].as_str().unwrap_or("");
                    let out = sessions::read(st, node.as_deref().unwrap_or("-"), id, args["lines"].as_u64().unwrap_or(200) as u32)
                        .await
                        .unwrap_or_else(|e| format!("error: {e}"));
                    brain_step(&mut t, "read", &format!("{at}window {id}"), "", None, &brain::tail(&out, 2000), false);
                    brain::tail(&out, 8000)
                }
                "program_input" => {
                    let id = args["id"].as_str().unwrap_or("");
                    let text = args["text"].as_str().unwrap_or("");
                    let key = args["key"].as_str().unwrap_or("");
                    let r = sessions::send(st, node.as_deref().unwrap_or("-"), id, text, key, args["enter"].as_bool().unwrap_or(true)).await;
                    let out = r.map(|_| "sent".to_string()).unwrap_or_else(|e| format!("error: {e}"));
                    brain_step(&mut t, "shell", &format!("{at}⌨ {id}: {text}{key}"), "", None, &out, risky);
                    out
                }
                "program_stop" => {
                    let id = args["id"].as_str().unwrap_or("");
                    let out =
                        sessions::stop(st, node.as_deref().unwrap_or("-"), id).await.map(|_| "closed".to_string()).unwrap_or_else(|e| format!("error: {e}"));
                    brain_step(&mut t, "note", &format!("{at}close window {id}"), "", None, &out, false);
                    out
                }
                "remember" | "forget" => {
                    let mut set = st.settings.read().unwrap().clone();
                    let mut b = set.brain.clone().unwrap_or_default();
                    let reply = if name == "remember" {
                        let f = args["fact"].as_str().unwrap_or("");
                        if brain::remember(&mut b.memory, f) {
                            "remembered".to_string()
                        } else {
                            "already known or empty".to_string()
                        }
                    } else {
                        format!("forgot {}", brain::forget(&mut b.memory, args["text"].as_str().unwrap_or("")))
                    };
                    set.brain = Some(b);
                    st.save_settings(set)?;
                    brain_step(&mut t, "memory", &format!("{name}: {}", args["fact"].as_str().or(args["text"].as_str()).unwrap_or("")), "", None, "", false);
                    reply
                }
                "browser" => {
                    let session: String = args["session"]
                        .as_str()
                        .unwrap_or("default")
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                        .take(40)
                        .collect();
                    let input = serde_json::json!({"steps": args["steps"], "session": if session.is_empty() { "default".into() } else { session }}).to_string();
                    let cmd = st.cfg.brain.browser.iter().map(|a| brain::sh_quote(a)).collect::<Vec<_>>().join(" ");
                    let (code, out) = brain_exec(st, node.as_deref(), &cmd, Some(&input)).await;
                    let first = args["steps"].as_array().and_then(|s| s.first()).map(|s| s.to_string()).unwrap_or_default();
                    brain_step(
                        &mut t,
                        "browser",
                        &format!("{at}{first}"),
                        &format!("{} steps", args["steps"].as_array().map_or(0, |s| s.len())),
                        Some(code),
                        &brain::tail(&out, 3000),
                        risky,
                    );
                    format!("exit {code}\n{}", brain::tail(&out, 8000))
                }
                "mcp_list" | "mcp_call" => {
                    let server = args["server"].as_str().unwrap_or("");
                    match mcps.iter().find(|m| m.name == server) {
                        None => format!("no tool server named {server}"),
                        Some(m) if name == "mcp_list" => {
                            let filter = args["filter"].as_str().unwrap_or("");
                            let out = mcp::list(m, filter).await.unwrap_or_else(|e| format!("error: {e:#}"));
                            brain_step(&mut t, "mcp", &format!("{server}: tool list {filter}"), "", None, &brain::tail(&out, 3000), false);
                            out
                        }
                        Some(m) => {
                            let tool = args["tool"].as_str().unwrap_or("");
                            let targs = args.get("arguments").cloned().unwrap_or(serde_json::json!({}));
                            let (code, out) = match mcp::call(m, tool, &targs, st.cfg.brain.command_timeout_secs).await {
                                Ok((err, out)) => (if err { 1 } else { 0 }, out),
                                Err(e) => (-1, format!("error: {e:#}")),
                            };
                            brain_step(&mut t, "mcp", &format!("{server}.{tool} {targs}"), "", Some(code), &out, risky);
                            format!("exit {code}\n{}", brain::tail(&out, 8000))
                        }
                    }
                }
                "farm_task" => {
                    let farm = args["farm"].as_str().unwrap_or("");
                    let task = args["task"].as_str().unwrap_or("");
                    let send: Vec<String> = args["send"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
                    let linked = st.settings.read().unwrap().links.iter().find(|l| l.name == farm).map(farms::as_brain_farm);
                    let (code, out) = match s.farms.iter().find(|f| f.name == farm).cloned().or(linked).as_ref() {
                        None => (-1, format!("no farm named {farm}")),
                        Some(f) => match farm_delegate(st, f, task, &send, &t.lang, st.cfg.brain.command_timeout_secs).await {
                            Ok(r) => (0, r),
                            Err(e) => (-1, format!("farm {farm} failed: {e:#}")),
                        },
                    };
                    brain_step(&mut t, "farm", &format!("{farm}: {task}"), "", Some(code), &out, risky);
                    brain::tail(&out, 6000)
                }
                "finish" => {
                    t.summary = args["summary"].as_str().unwrap_or("").to_string();
                    // Every call of the turn needs an answer before the next request.
                    for rest in std::mem::take(&mut t.queue) {
                        t.messages.push(serde_json::json!({"role": "tool", "tool_call_id": rest["id"], "content": "skipped: finish was called"}));
                    }
                    "ok".into()
                }
                other => format!("unknown tool {other}"),
            };
            t.messages.push(serde_json::json!({"role": "tool", "tool_call_id": call_id, "content": reply}));
            if name == "finish" {
                // 2. The planner says it is done: let the verifier judge.
                t.status = brain::Status::Verifying;
                if !brain_store(st, &mut t)? {
                    return Ok(());
                }
                brain_verify(st, &s, &mut t).await?;
                if !brain_store(st, &mut t)? {
                    return Ok(());
                }
                continue;
            }
            if !brain_store(st, &mut t)? {
                return Ok(());
            }
            continue;
        }
        // 3. Ask the planner what to do next.
        if t.turns >= s.max_steps {
            t.status = brain::Status::Failed;
            t.verdict = format!("step limit reached ({})", s.max_steps);
            brain_store(st, &mut t)?;
            return Ok(());
        }
        let models = brain::planner_models(&s, t.planner == "local");
        let (msg, tin, tout, who) = brain::chat_any(&st.web, &models, &t.messages, Some(&tools)).await?;
        tracing::debug!(task = %t.id, %who, "planner answered");
        let mut t2 = brain_load(st, id)?;
        if t2.status != brain::Status::Running {
            return Ok(()); // cancelled while the model was thinking
        }
        t2.turns += 1;
        t2.tokens_in += tin;
        t2.tokens_out += tout;
        let calls: Vec<serde_json::Value> = msg["tool_calls"].as_array().cloned().unwrap_or_default();
        let text = msg["content"].as_str().unwrap_or("").to_string();
        t2.messages.push(msg);
        if calls.is_empty() {
            t2.nudges += 1;
            if !text.trim().is_empty() || t2.nudges > 2 {
                // It keeps talking instead of acting: take the text as its summary.
                t2.summary = text;
                t2.status = brain::Status::Verifying;
                brain_store(st, &mut t2)?;
                brain_verify(st, &s, &mut t2).await?;
            } else {
                if !text.is_empty() {
                    brain_step(&mut t2, "note", &text, "", None, "", false);
                }
                t2.messages.push(serde_json::json!({"role": "user", "content": "Use the tools to act, or call finish with the summary."}));
            }
        } else {
            t2.queue = calls;
        }
        if !brain_store(st, &mut t2)? {
            return Ok(());
        }
    }
}

async fn brain_verify(st: &AppState, s: &brain::BrainSettings, t: &mut brain::Task) -> anyhow::Result<()> {
    let models = brain::verifier_models(s, t.planner == "local");
    // A plain answer with no action since the owner's last message: nothing to verify.
    let acted = t.steps.iter().rev().take_while(|x| x.kind != "user").any(|x| matches!(x.kind.as_str(), "shell" | "write" | "mcp" | "farm"));
    if models.is_empty() || !acted {
        t.status = brain::Status::Done;
        brain_answer(t);
        return Ok(());
    }
    let (msg, tin, tout, who) = brain::chat_any(&st.web, &models, &brain::verify_prompt(t), None).await?;
    let m = brain::Model { url: String::new(), key: String::new(), model: who };

    t.tokens_in += tin;
    t.tokens_out += tout;
    let (pass, reasons, fix) = brain::parse_verdict(msg["content"].as_str().unwrap_or(""));
    brain_step(t, "verdict", if pass { "verification passed" } else { "verification failed" }, &m.model, None, &format!("{reasons}\n{fix}"), false);
    t.verdict = reasons.clone();
    if pass {
        t.status = brain::Status::Done;
        brain_answer(t);
    } else if t.rounds < 2 {
        t.rounds += 1;
        t.status = brain::Status::Running;
        t.messages.push(serde_json::json!({"role": "user", "content": format!(
            "The verifier did not accept the work: {reasons}\nWhat to fix: {fix}\nFix it, check it, then call finish again.")}));
    } else {
        t.status = brain::Status::Failed;
    }
    Ok(())
}

// ---------- remote access: VPN devices and "farm is online" email ----------

#[derive(serde::Serialize)]
struct RemoteView {
    /// The WireGuard entrance exists on this control node (setup-remote.sh ran).
    enabled: bool,
    endpoint: Option<String>,
    listen_port: Option<u16>,
    peers: Vec<RemotePeerView>,
    notify: Option<NotifyView>,
    last_notify: Option<u64>,
}

#[derive(serde::Serialize)]
struct RemotePeerView {
    name: String,
    ip: String,
    created_at: u64,
}

#[derive(serde::Serialize)]
struct NotifyView {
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

async fn get_remote(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<RemoteView> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    let rc = st.remote_cfg();
    let enabled = rc.as_ref().is_some_and(|c| remote::server_public(c).is_some());
    Ok(Json(RemoteView {
        enabled,
        endpoint: s.remote_endpoint,
        listen_port: rc.as_ref().map(|c| c.listen_port),
        peers: s.vpn_peers.iter().map(|p| RemotePeerView { name: p.name.clone(), ip: p.ip.clone(), created_at: p.created_at }).collect(),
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
struct EndpointReq {
    endpoint: String,
}

async fn set_remote_endpoint(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<EndpointReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let e = r.endpoint.trim();
    if !remote::valid_endpoint(e) {
        return Err(err(StatusCode::BAD_REQUEST, "address like home.example.org:51830 or 203.0.113.7:51830"));
    }
    let mut s = st.settings.read().unwrap().clone();
    s.remote_endpoint = Some(e.to_string());
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PeerReq {
    name: String,
}

#[derive(serde::Serialize)]
struct NewPeer {
    name: String,
    ip: String,
    /// Shown once: the device's private key is not kept anywhere on the farm.
    config: String,
    qr_svg: String,
}

/// "Switch VPN on" in the panel: sets up the WireGuard entrance on this control node.
#[derive(Deserialize)]
struct Node2faReq {
    /// "" (the farm's level), "off", "risky" or "all".
    level: String,
}

/// A computer's own level of the 2FA code in Telegram.
async fn set_node_2fa(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<Node2faReq>) -> Result<StatusCode, AppError> {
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
async fn disable_vpn(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let (code, out) = brain::run(&st.cfg.brain, "systemctl disable --now wg-quick@pf-remote 2>&1 || ip link del pf-remote 2>&1; true", None)
        .await
        .map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    tracing::warn!(code, "VPN entrance switched off from the panel");
    Ok(Json(serde_json::json!({ "output": out })))
}

#[derive(Deserialize)]
struct SwitchReq {
    on: bool,
    #[serde(default)]
    value: String,
}

/// One switch for things that are kept but paused: the "farm is online" email, the
/// Telegram bot, shared storage (off: back to local disks), the AI's step approval.
async fn switch_api(State(st): State<Shared>, Path(what): Path<String>, headers: HeaderMap, Json(r): Json<SwitchReq>) -> Result<StatusCode, AppError> {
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

async fn enable_vpn(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let script = ["/opt/pentaframe/deploy/setup-remote.sh", "deploy/setup-remote.sh"].into_iter().find(|p| std::path::Path::new(p).exists());
    let Some(script) = script else { return Err(err(StatusCode::CONFLICT, "setup-remote.sh is not on this computer")) };
    let (code, out) = brain::run(&st.cfg.brain, &format!("sh {script} 2>&1"), None).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("VPN setup failed (exit {code}): {}", brain::tail(&out, 1500))));
    }
    Ok(Json(serde_json::json!({ "log": brain::tail(&out, 3000) })))
}

async fn add_vpn_peer(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<PeerReq>) -> ApiResult<NewPeer> {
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
    let ip = remote::next_ip(cfg, &s.vpn_peers).ok_or_else(|| err(StatusCode::CONFLICT, "no free VPN addresses"))?;
    let (private, public) = remote::keypair();
    s.vpn_peers.push(remote::VpnPeer { name: r.name.clone(), public_key: public, ip: ip.clone(), created_at: now() });
    remote::apply(cfg, &s.vpn_peers).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    st.save_settings(s)?;
    let config = remote::client_conf(cfg, &endpoint, &server_pub, &private, &ip);
    let qr_svg = remote::qr_svg(&config).map_err(AppError::from)?;
    tracing::info!(device = %r.name, %ip, "VPN device added");
    Ok(Json(NewPeer { name: r.name, ip, config, qr_svg }))
}

async fn remove_vpn_peer(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let rc = st.remote_cfg();
    let cfg = rc.as_ref().ok_or_else(|| err(StatusCode::CONFLICT, "remote access is off"))?;
    let mut s = st.settings.read().unwrap().clone();
    let before = s.vpn_peers.len();
    s.vpn_peers.retain(|p| p.name != name);
    if s.vpn_peers.len() == before {
        return Err(err(StatusCode::NOT_FOUND, "no such device"));
    }
    remote::apply(cfg, &s.vpn_peers).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    st.save_settings(s)?;
    tracing::info!(device = %name, "VPN device removed: it can no longer connect");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NotifyReq {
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
fn default_smtp_port() -> u16 {
    587
}
fn yes_default() -> bool {
    true
}

async fn set_notify(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NotifyReq>) -> Result<StatusCode, AppError> {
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

async fn test_notify(State(st): State<Shared>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let n = st.settings.read().unwrap().notify.clone().ok_or_else(|| err(StatusCode::CONFLICT, "set the email first"))?;
    let (subject, body) = status_mail(&st, ("test email", "проверочное письмо")).await;
    mailoauth::send(&st, &n, &subject, &body).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

/// "The farm is online": address, nodes, how to get in — in English and Russian.
async fn status_mail(st: &AppState, reason: (&str, &str)) -> (String, String) {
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
async fn schedule_loop(st: Shared) {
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
fn power_alert(node: &str, prev: Option<Battery>, now: Battery) -> Option<String> {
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
fn room_alert(waiting: &[(String, String)]) -> Option<String> {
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
async fn room_loop(st: Shared) {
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
fn current_advertise(url: &str, mine: &[String]) -> String {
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

fn reset_2fa_flag(db_path: &str) -> std::path::PathBuf {
    std::path::Path::new(db_path).parent().unwrap_or(std::path::Path::new(".")).join("reset-2fa")
}

/// `pf-registry --reset-2fa` left a flag: two-factor login off (after any settings restore).
fn apply_reset_2fa(st: &AppState) {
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
async fn free_flannel_port(st: Shared) {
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
async fn alert(st: Shared, text: String) {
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

// ---------- the farm's certificate: trusted on your devices, no red padlock ----------

/// Names in the panel's certificate and the CA (cert, key) it was issued from.
static TLS_NAMES: std::sync::LazyLock<Mutex<Vec<String>>> = std::sync::LazyLock::new(Default::default);
static TLS_CA: std::sync::LazyLock<Mutex<(String, String)>> = std::sync::LazyLock::new(Default::default);

/// Picks the farm's own or the public (Let's Encrypt) certificate by name.
static TLS_RESOLVER: std::sync::OnceLock<std::sync::Arc<tls::SniResolver>> = std::sync::OnceLock::new();

/// Reissues the panel's certificate when this computer's addresses change, and takes up the
/// public certificate (Let's Encrypt) when it appears or is renewed.
async fn tls_watch() {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
    let mut public_seen: Option<std::time::SystemTime> = None;
    loop {
        tick.tick().await;
        if let Some(res) = TLS_RESOLVER.get() {
            let m = std::fs::metadata(acme::CERT).and_then(|m| m.modified()).ok();
            if m != public_seen {
                public_seen = m;
                let names = acme::names_from_disk();
                match (std::fs::read_to_string(acme::CERT), std::fs::read_to_string(acme::KEY)) {
                    (Ok(c), Ok(k)) if !names.is_empty() => match tls::certified_key(&c, &k) {
                        Ok(key) => {
                            *res.public.write().unwrap() = Some((names.clone(), key));
                            tracing::info!(?names, "public certificate (Let's Encrypt) in use");
                        }
                        Err(e) => tracing::warn!("the public certificate does not load: {e:#}"),
                    },
                    _ => *res.public.write().unwrap() = None,
                }
            }
        }
        let ips = tls::local_ipv4s();
        let mut names = TLS_NAMES.lock().unwrap().clone();
        let missing: Vec<String> = ips.into_iter().filter(|ip| !names.contains(ip)).collect();
        if missing.is_empty() {
            continue;
        }
        names.extend(missing.iter().cloned());
        names.sort();
        names.dedup();
        let (ca, key) = TLS_CA.lock().unwrap().clone();
        match tls::server_cert(&ca, &key, &names) {
            Ok(t) => match (tls::certified_key(&t.chain_pem, &t.key_pem), TLS_RESOLVER.get()) {
                (Ok(k), Some(res)) => {
                    *res.farm.write().unwrap() = k;
                    tracing::info!(?missing, "new address: the panel's certificate reissued");
                    *TLS_NAMES.lock().unwrap() = names;
                }
                (Err(e), _) => tracing::warn!("reloading the certificate failed: {e:#}"),
                _ => {}
            },
            Err(e) => tracing::warn!("reissuing the certificate failed: {e:#}"),
        }
    }
}

/// The farm's CA certificate, for installing on phones and laptops (it is public).
async fn ca_pem(State(st): State<Shared>) -> Result<impl axum::response::IntoResponse, AppError> {
    let pem = std::fs::read_to_string(&st.cfg.tls.ca_cert).map_err(|_| err(StatusCode::NOT_FOUND, "this farm has no CA (TLS is off)"))?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/x-x509-ca-cert"),
            (axum::http::header::CONTENT_DISPOSITION, "attachment; filename=\"pentaframe-ca.crt\""),
        ],
        pem,
    ))
}

async fn ca_der(State(st): State<Shared>) -> Result<impl axum::response::IntoResponse, AppError> {
    let pem = std::fs::read_to_string(&st.cfg.tls.ca_cert).map_err(|_| err(StatusCode::NOT_FOUND, "this farm has no CA (TLS is off)"))?;
    let der = tls::pem_to_der(&pem).ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "the CA file is not PEM"))?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/x-x509-ca-cert"),
            (axum::http::header::CONTENT_DISPOSITION, "attachment; filename=\"pentaframe-ca.cer\""),
        ],
        der,
    ))
}

/// What the panel's certificate covers, so the panel can say when the address it was opened on is not in it.
async fn tls_info(State(st): State<Shared>) -> Json<serde_json::Value> {
    let fp = std::fs::read_to_string(&st.cfg.tls.ca_cert).ok().map(|p| hex::encode(&sha2::Sha256::digest(p.as_bytes())[..8]));
    Json(serde_json::json!({ "tls": st.cfg.tls.enabled, "names": TLS_NAMES.lock().unwrap().clone(), "ca_fingerprint": fp }))
}

// ---------- outside VPN (farm point, pentest point) and two-factor SSH ----------

/// The main computer: where the VPN points live.
fn vpn_node(st: &AppState) -> String {
    std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).unwrap_or_default().chars().take(64).collect::<String>().or_default_node(st)
}

trait OrDefaultNode {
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

fn safe_env(v: &str) -> bool {
    v.chars().all(|c| c.is_ascii_alphanumeric() || " .:/,_-".contains(c))
}

async fn get_vpn(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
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

async fn detect_vpn(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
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
struct VpnReq {
    /// The config text (WireGuard, AmneziaWG, OpenVPN).
    #[serde(default)]
    config: String,
    /// Or a config file found on the main computer.
    #[serde(default)]
    path: String,
    /// Or an installed VPN client (nordvpn, mullvad…), farm point only.
    #[serde(default)]
    client: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    kill_switch: bool,
    /// OpenVPN login (NordVPN service credentials and the like).
    #[serde(default)]
    user: String,
    #[serde(default)]
    password: String,
}

/// Turns a VPN point on; returns what the computer said.
async fn vpn_up(st: &AppState, scope: &str, r: VpnReq) -> Result<String, AppError> {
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
async fn vless_up(st: &AppState, scope: &str, text: &str, kind: &str, r: &VpnReq, node: String) -> Result<String, AppError> {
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
struct XrayServerReq {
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
async fn xray_server(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<XrayServerReq>) -> ApiResult<serde_json::Value> {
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
fn tunnel_targets(st: &AppState, all: bool) -> Vec<(Option<String>, String)> {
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
struct TunnelReq {
    /// tailscale | headscale | cloudflare
    #[serde(default)]
    kind: String,
    /// Tailscale/Headscale auth key, or the Cloudflare tunnel token. Not kept.
    #[serde(default)]
    key: String,
    #[serde(default)]
    login_server: String,
    #[serde(default)]
    all_nodes: bool,
}

/// Brings the tunnel up; returns the sign-in links (Tailscale without a key) and what each
/// computer got.
async fn tunnel_up(st: &AppState, r: TunnelReq) -> Result<serde_json::Value, AppError> {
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

async fn tunnel_down(st: &AppState) -> Result<String, AppError> {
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
async fn tunnel_refresh(st: &AppState) -> (tunnel::TunnelSettings, Vec<serde_json::Value>) {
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
struct TunnelQ {
    /// Only what is saved, without asking the computers (fast, for links in lists).
    #[serde(default)]
    cached: bool,
}

async fn get_tunnel(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<TunnelQ>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    if q.cached {
        return Ok(Json(serde_json::json!({ "tunnel": st.settings.read().unwrap().tunnel, "links": [] })));
    }
    let (t, links) = tunnel_refresh(&st).await;
    Ok(Json(serde_json::json!({ "tunnel": t, "links": links })))
}

async fn set_tunnel(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<TunnelReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(tunnel_up(&st, r).await?))
}

async fn stop_tunnel(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = tunnel_down(&st).await?;
    Ok(Json(serde_json::json!({ "output": out })))
}

#[derive(Deserialize, Default, Clone)]
struct VpsReq {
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
struct EntryReq {
    #[serde(flatten)]
    entry: VpsReq,
    /// A chain: the exit server abroad (the entry sends the internet traffic on to it).
    #[serde(default)]
    exit: Option<VpsReq>,
}

/// Runs a script on the owner's server over SSH (password the first time, then the farm's key).
async fn on_vps(st: &AppState, host: &str, port: u16, login: &str, password: Option<&str>, script: &str) -> (i32, String) {
    let env = format!("HOST='{host}' PORT='{port}' LOGIN='{login}' USEKEY='{}'", if password.is_some() { 0 } else { 1 });
    let stdin = match password {
        Some(p) => format!("{p}\n{script}"),
        None => script.to_string(),
    };
    brain_exec(st, None, &format!("export {env}\n{}", entry::OVER_SSH), Some(&stdin)).await
}

/// Puts the entry's config on the entry server (with the farm's key) and restarts the bridge.
async fn entry_push(st: &AppState, e: &entry::EntrySettings, password: Option<&str>) -> Result<(), AppError> {
    let conf = entry::portal_config(e).map_err(|x| err(StatusCode::BAD_REQUEST, &x))?;
    let (code, out) = on_vps(st, &e.host, e.ssh_port, &e.login, password, &entry::portal_script(&conf, e.vless_port)).await;
    if code != 0 || !out.contains("ENTRY OK") {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the entry server was not set up (exit {code}): {}", brain::tail(&out, 900))));
    }
    Ok(())
}

async fn bridge_up(st: &AppState, e: &entry::EntrySettings) -> Result<String, AppError> {
    let conf = serde_json::to_string_pretty(&entry::bridge_config(e)).unwrap_or_default();
    let (code, out) = brain_exec(st, None, entry::BRIDGE_UP, Some(&conf)).await;
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("the farm's side did not start (exit {code}): {}", brain::tail(&out, 600))));
    }
    Ok(out)
}

fn entry_view(e: &entry::EntrySettings) -> serde_json::Value {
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

async fn get_entry(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let e = st.settings.read().unwrap().entry.clone();
    Ok(Json(entry_view(&e)))
}

/// Sets up the entry (and in a chain the exit first), the farm's side, and a first device.
async fn set_entry(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<EntryReq>) -> ApiResult<serde_json::Value> {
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
struct EntryDeviceReq {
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

async fn add_entry_device(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<EntryDeviceReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    entry_add_device(&st, &r.name, &r.user).await?;
    let e = st.settings.read().unwrap().entry.clone();
    Ok(Json(entry_view(&e)))
}

async fn del_entry_device(State(st): State<Shared>, Path(uuid): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let mut e = st.settings.read().unwrap().entry.clone();
    e.devices.retain(|d| d.uuid != uuid);
    entry_push(&st, &e, None).await?;
    let mut s = st.settings.read().unwrap().clone();
    s.entry = e.clone();
    st.save_settings(s)?;
    Ok(Json(entry_view(&e)))
}

async fn stop_entry(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let (_, out) = brain_exec(&st, None, entry::BRIDGE_DOWN, None).await;
    let mut s = st.settings.read().unwrap().clone();
    s.entry = entry::EntrySettings::default();
    st.save_settings(s)?;
    tracing::warn!("VLESS entrance off (the server keeps Xray; remove it there if not needed)");
    Ok(Json(serde_json::json!({ "output": out })))
}

async fn vpn_down(st: &AppState, scope: &str) -> Result<String, AppError> {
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
            (vpn::PENTEST_DOWN, "")
        }
        _ => return Err(err(StatusCode::NOT_FOUND, "the VPN points are farm and pentest")),
    };
    let (_, out) = brain_exec(st, None, &format!("export CLIENT_DOWN='{client}'\n{script}"), None).await;
    st.save_settings(s)?;
    tracing::warn!(scope, "outside VPN off");
    Ok(out)
}

async fn set_vpn(State(st): State<Shared>, Path(scope): Path<String>, headers: HeaderMap, Json(r): Json<VpnReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = vpn_up(&st, &scope, r).await?;
    Ok(Json(serde_json::json!({ "output": out })))
}

async fn stop_vpn(State(st): State<Shared>, Path(scope): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = vpn_down(&st, &scope).await?;
    Ok(Json(serde_json::json!({ "output": out })))
}

#[derive(Deserialize)]
struct Ssh2faReq {
    on: bool,
}

async fn set_ssh_2fa(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<Ssh2faReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let out = ssh_2fa_switch(&st, r.on).await?;
    Ok(Json(serde_json::json!({ "results": out })))
}

/// Turns two-factor SSH on or off on every working Linux computer of the farm.
async fn ssh_2fa_switch(st: &AppState, on: bool) -> Result<Vec<String>, AppError> {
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
async fn ssh_2fa_apply(st: &AppState, off: bool) -> Vec<String> {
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
async fn vpn_loop(st: Shared) {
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
    }
}

/// After an update new texts appear: languages the AI translated are brought back
/// to 100% by the AI itself (only the new texts), shortly after start and then daily.
async fn lang_topup_loop(st: Shared) {
    tokio::time::sleep(std::time::Duration::from_secs(120)).await;
    loop {
        let ai = { brain_settings(&st).api_key.len() > 3 || brain_settings(&st).local_only };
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
async fn discovery_loop(st: Shared) {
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
                let ports = discovery::open_ports(&ip).await;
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

fn find_found(st: &AppState, key: &str) -> Option<discovery::Found> {
    let k = key.to_lowercase();
    st.found.lock().unwrap().iter().find(|f| f.key == k || f.ip == k || (!f.mac.is_empty() && f.mac == k)).cloned()
}

/// Connect a found device: it becomes an external device farm apps reach by name.
/// Returns the device and what to do next.
async fn adopt_found(st: &AppState, key: &str, name: Option<String>, kind: Option<String>, ru: bool) -> Result<(settings::ExternalDevice, String), AppError> {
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

fn hide_found(st: &AppState, key: &str) -> Result<String, AppError> {
    let f = find_found(st, key).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such found device: see /found"))?;
    let mut s = st.settings.read().unwrap().clone();
    if !s.hidden_devices.contains(&f.key) {
        s.hidden_devices.push(f.key.clone());
    }
    st.save_settings(s)?;
    st.found.lock().unwrap().retain(|x| x.key != f.key);
    Ok(f.ip)
}

async fn list_found(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let list = st.found.lock().unwrap().clone();
    let on = st.settings.read().unwrap().options.discover_allowed;
    let hidden = st.settings.read().unwrap().hidden_devices.len();
    let ports: std::collections::HashMap<u16, &str> = discovery::PORTS.iter().copied().collect();
    Ok(Json(serde_json::json!({ "enabled": on, "hidden": hidden, "found": list, "port_names": ports })))
}

#[derive(Deserialize, Default)]
struct AdoptReq {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    lang: Option<String>,
}

async fn adopt_found_api(State(st): State<Shared>, Path(key): Path<String>, headers: HeaderMap, body: Option<Json<AdoptReq>>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let r = body.map(|b| b.0).unwrap_or_default();
    let ru = r.lang.as_deref().unwrap_or("ru") == "ru";
    let (d, next) = adopt_found(&st, &key, r.name, r.kind, ru).await?;
    Ok(Json(serde_json::json!({ "device": d, "next": next })))
}

/// Who made this device: one look-up on the owner's request (even with the automatic look-up off).
async fn found_vendor_api(State(st): State<Shared>, Path(key): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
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

async fn hide_found_api(State(st): State<Shared>, Path(key): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    hide_found(&st, &key)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The camera recorder in "ask" mode: tells the owner once when its space is full.
async fn recorder_watch(st: Shared) {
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

// ---------- options: what the farm does by itself ----------

/// Kept where the panel's service may write (/etc is read-only for it); pf-update also
/// honours the old /etc/pf/no-auto-update.
const NO_AUTO_UPDATE: &str = "/var/lib/pf-registry/no-auto-update";

async fn get_options(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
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
struct OptionsReq {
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

async fn set_options(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<OptionsReq>) -> Result<StatusCode, AppError> {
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
fn may_sleep(n: &NodeRow) -> bool {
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
async fn autosleep_loop(st: Shared) {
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

async fn notify_loop(st: Shared) {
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

async fn leader_info(State(st): State<Shared>) -> Json<LeaderInfo> {
    let s = st.election.snapshot();
    Json(LeaderInfo { ha: st.election.ha, self_id: st.election.id.clone(), is_leader: s.is_leader, leader_id: s.leader_id, leader_url: s.leader_url })
}

const FWD_AUTH: &str = "x-pf-forward-auth";
const FWD_CLIENT: &str = "x-pf-client-ip";

/// Proof that a request was forwarded by another replica of this registry
/// (all replicas share admin_token). Lets the leader trust the client IP header.
fn forward_proof(st: &AppState) -> String {
    sha256_hex(&format!("pf-forward:{}", st.cfg.admin_token))
}

/// Real client IP: the forwarding replica's header if the forward is authentic.
fn client_ip(st: &AppState, headers: &HeaderMap, peer: SocketAddr) -> String {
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
async fn audit_actions(State(st): State<Shared>, req: Request, next: Next) -> Response {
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

async fn follow_leader(State(st): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, req: Request, next: Next) -> Response {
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

async fn panel() -> axum::response::Html<&'static str> {
    axum::response::Html(include_str!("panel.html"))
}

async fn health() -> &'static str {
    "ok"
}

// ---------- main ----------

fn app(state: Shared) -> Router {
    Router::new()
        .route("/", get(panel))
        .route("/me", get(family::me_page))
        .route("/healthz", get(health))
        .route("/ca.crt", get(ca_pem))
        .route("/ca.cer", get(ca_der))
        .route("/api/v1/tls", get(tls_info))
        .route("/api/v1/cluster", get(cluster))
        .route("/api/v1/apps", get(list_apps))
        .route("/api/v1/apps/{name}/install", post(install_app))
        .route("/api/v1/apps/{name}/remove", post(remove_app))
        .route("/api/v1/apps/{name}/update", post(update_app))
        .route("/api/v1/apps/{name}/logs", get(app_logs))
        .route("/api/v1/jobs", get(list_jobs).post(create_job))
        .route("/api/v1/jobs/{name}", axum::routing::delete(delete_job))
        .route("/api/v1/jobs/{name}/result", get(job_result))
        .route("/api/v1/nodes/register", post(register))
        .route("/api/v1/nodes/{id}/ticket", get(ticket))
        .route("/api/v1/join/redeem", post(redeem))
        .route("/api/v1/nodes/{id}/heartbeat", post(heartbeat))
        .route("/api/v1/nodes", get(list_nodes))
        .route("/api/v1/nodes/{id}/approve", post(approve))
        .route("/api/v1/nodes/{id}/retire", post(retire))
        .route("/api/v1/nodes/{id}/promote", post(promote))
        .route("/api/v1/nodes/{id}/role", post(set_role))
        .route("/api/v1/nodes/{id}/label", axum::routing::put(set_label))
        .route("/api/v1/nodes/{id}/usb", post(share_usb))
        .route("/api/v1/brain", get(get_brain))
        .route("/api/v1/brain/settings", axum::routing::put(set_brain))
        .route("/api/v1/brain/tasks", post(new_brain_task))
        .route("/api/v1/brain/tasks/{id}", get(get_brain_task))
        .route("/api/v1/brain/tasks/{id}/approve", post(approve_brain_task))
        .route("/api/v1/brain/tasks/{id}/cancel", post(cancel_brain_task))
        .route("/api/v1/brain/tasks/{id}/message", post(brain_message))
        .route("/api/v1/brain/files/{*path}", get(files::get).put(files::put).layer(axum::extract::DefaultBodyLimit::max(8 << 30)))
        .route("/api/v1/chat/keys", get(chat::list_keys).post(chat::new_key))
        .route("/api/v1/chat/keys/{name}", axum::routing::delete(chat::delete_key))
        .route("/api/v1/telegram", get(telegram::get_view).put(telegram::set_token))
        .route("/api/v1/telegram/chats/{id}", axum::routing::delete(telegram::unpair))
        .route("/v1/models", get(chat::models))
        .route("/v1/chat/completions", post(chat::completions))
        .route("/api/v1/remote", get(get_remote))
        .route("/api/v1/remote/endpoint", axum::routing::put(set_remote_endpoint))
        .route("/api/v1/remote/enable", post(enable_vpn))
        .route("/api/v1/remote/disable", post(disable_vpn))
        .route("/api/v1/switch/{what}", axum::routing::put(switch_api))
        .route("/api/v1/nodes/{id}/2fa", axum::routing::put(set_node_2fa))
        .route("/api/v1/remote/peers", post(add_vpn_peer))
        .route("/api/v1/remote/peers/{name}", axum::routing::delete(remove_vpn_peer))
        .route("/api/v1/remote/notify", axum::routing::put(set_notify))
        .route("/api/v1/remote/notify/test", post(test_notify))
        .route("/api/v1/remote/notify/oauth", get(mailoauth::state).post(mailoauth::start))
        .route("/api/v1/nodes/{id}/sleep", post(sleep_node))
        .route("/api/v1/nodes/{id}/wake", post(wake_node))
        .route("/api/v1/nodes/{id}/reinstall", post(reinstall_node))
        .route("/api/v1/settings", get(get_settings))
        .route("/api/v1/settings/approval", axum::routing::put(set_approval))
        .route("/api/v1/settings/storage", axum::routing::put(set_storage))
        .route("/api/v1/devices", post(add_device))
        .route("/api/v1/devices/{name}", axum::routing::delete(remove_device))
        .route("/api/v1/custom-apps", post(add_custom_app))
        .route("/api/v1/custom-apps/{name}", axum::routing::delete(remove_custom_app))
        .route("/pxe/boot/{mac}", get(pxe_boot))
        .route("/pxe/installed/{mac}", post(pxe_installed))
        .route("/metrics", get(metrics))
        .route("/api/v1/nodes/{id}/demote", post(demote))
        .route("/api/v1/leader", get(leader_info))
        .route("/api/v1/auth", get(auth_info))
        .route("/api/v1/login", post(login))
        .route("/api/v1/update", get(get_update).post(post_update))
        .route("/api/v1/history", get(audit::api))
        .route("/api/v1/forensic", get(forensic::api))
        .route("/api/v1/backup", get(backup::get).put(backup::set))
        .route("/api/v1/backup/run", post(backup::run_now))
        .route("/api/v1/backup/snapshots", get(backup::snapshots))
        .route("/api/v1/backup/restore", post(backup::restore))
        .route("/api/v1/backup/key", get(backup::key))
        .route("/api/v1/forensic/export", get(forensic::export))
        .route("/api/v1/options", get(get_options).put(set_options))
        .route("/api/v1/found", get(list_found))
        .route("/api/v1/vpn", get(get_vpn))
        .route("/api/v1/vpn/detect", post(detect_vpn))
        .route("/api/v1/vpn/xray-server", post(xray_server))
        .route("/api/v1/tunnel", get(get_tunnel).post(set_tunnel).delete(stop_tunnel))
        .route("/api/v1/entry", get(get_entry).post(set_entry).delete(stop_entry))
        .route("/api/v1/accounts", get(accounts::list).post(accounts::save))
        .route("/api/v1/accounts/{name}", axum::routing::delete(accounts::remove))
        .route("/api/v1/whoami", get(accounts::whoami))
        .route("/api/v1/vault", get(vault::get).post(vault::init))
        .route("/api/v1/vault/items", post(vault::put))
        .route("/api/v1/vault/items/{id}", axum::routing::delete(vault::delete))
        .route("/api/v1/vault/reveal", post(vault::reveal))
        .route("/api/v1/farms", get(farms::list).post(farms::add))
        .route("/api/v1/farms/{name}", axum::routing::delete(farms::remove))
        .route("/api/v1/farms-name", axum::routing::put(farms::rename_self))
        .route("/api/v1/farm-link", post(farms::accept).delete(farms::leave))
        .route("/api/v1/farm-summary", get(farms::summary))
        .route("/api/v1/peer/{name}/{*rest}", axum::routing::any(farms::proxy))
        .route("/api/v1/acme", get(acme::get).post(acme::issue).delete(acme::remove))
        .route("/api/v1/chats", get(chats::list))
        .route("/api/v1/vms", get(vm::list).post(vm::new))
        .route("/api/v1/vms/{name}", post(vm::action))
        .route("/api/v1/chats/{id}", get(chats::get).put(chats::rename).delete(chats::delete))
        .route("/api/v1/chats/{id}/export", get(chats::export))
        .route("/api/v1/sso-config", get(sso::get_config).post(sso::set_config))
        .route("/api/v1/sso/start", get(sso::start))
        .route("/api/v1/sso/callback", get(sso::callback))
        .route("/api/v1/sso/claim", post(sso::claim))
        .route("/api/v1/invites", get(invites::list).post(invites::create))
        .route("/api/v1/invites/{id}", axum::routing::delete(invites::remove))
        .route("/api/v1/register", post(invites::register))
        .route("/api/v1/register/confirm", post(invites::confirm))
        .route("/api/v1/family", get(family::get_family).post(family::set_family))
        .route("/api/v1/family/members", post(family::set_member))
        .route("/api/v1/family/members/{id}", axum::routing::delete(family::del_member))
        .route("/api/v1/family/members/{id}/vless", post(family::member_vless))
        .route("/api/v1/me/profiles", get(family::profiles))
        .route("/api/v1/me/login", post(family::me_login))
        .route("/api/v1/me/logout", post(family::me_logout))
        .route("/api/v1/me", get(family::me))
        .route("/api/v1/me/say", post(family::me_say))
        .route("/api/v1/me/telegram", post(family::me_telegram))
        .route("/api/v1/me/chats/{cid}", get(family::me_chat_get).delete(family::me_chat_del))
        .route("/api/v1/entry/devices", post(add_entry_device))
        .route("/api/v1/entry/devices/{uuid}", axum::routing::delete(del_entry_device))
        .route("/api/v1/vpn/{scope}", axum::routing::put(set_vpn).delete(stop_vpn))
        .route("/api/v1/ssh2fa", axum::routing::put(set_ssh_2fa))
        .route("/api/v1/found/{key}/adopt", post(adopt_found_api))
        .route("/api/v1/found/{key}/hide", post(hide_found_api))
        .route("/api/v1/found/{key}/vendor", post(found_vendor_api))
        .route("/api/v1/lang", get(lang::api_list))
        .route("/api/v1/lang/template", get(lang::api_template))
        .route("/api/v1/lang/{code}", get(lang::api_get).put(lang::api_put).delete(lang::api_delete))
        .route("/api/v1/console/text", post(console::run_text))
        .route("/api/v1/console", post(console::run).get(console::words))
        .route("/api/v1/sessions", get(sessions::api_list).post(sessions::api_start))
        .route("/api/v1/sessions/{node}/{id}", get(sessions::api_read).delete(sessions::api_stop))
        .route("/api/v1/sessions/{node}/{id}/input", post(sessions::api_input))
        .route("/api/v1/brain/presets", get(brain_presets))
        .route("/api/v1/brain/models", get(brain_models))
        .route("/api/v1/brain/pull", post(brain_pull))
        .route("/api/v1/auth/2fa", get(twofa_view))
        .route("/api/v1/auth/2fa/setup", post(twofa_setup))
        .route("/api/v1/auth/2fa/enable", post(twofa_enable))
        .route("/api/v1/auth/2fa/disable", post(twofa_disable))
        .route("/api/v1/logout", post(logout))
        .layer(axum::middleware::from_fn_with_state(state.clone(), accounts::guard))
        .layer(axum::middleware::from_fn_with_state(state.clone(), audit_actions))
        .layer(axum::middleware::from_fn_with_state(state.clone(), follow_leader))
        .layer(axum::middleware::from_fn_with_state(state.clone(), forensic::layer))
        .with_state(state)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cli = Cli::parse();
    if cli.lang_template {
        println!("{}", serde_json::to_string_pretty(&lang::template_json(None))?);
        return Ok(());
    }
    if let Some(dir) = &cli.entry_demo {
        let (p, k) = entry::reality_keys();
        let e = entry::EntrySettings {
            host: "127.0.0.1".into(),
            vless_port: 24443,
            sni: "www.microsoft.com".into(),
            private_key: p,
            public_key: k,
            short_id: entry::short_id(),
            farm_uuid: entry::uuid4(),
            devices: vec![entry::EntryDevice { name: "phone".into(), uuid: entry::uuid4(), user: String::new(), since: 0 }],
            ..Default::default()
        };
        let d = std::path::Path::new(dir);
        std::fs::create_dir_all(d)?;
        std::fs::write(d.join("portal.json"), serde_json::to_string_pretty(&entry::portal_config(&e).map_err(|x| anyhow::anyhow!(x))?)?)?;
        std::fs::write(d.join("bridge.json"), serde_json::to_string_pretty(&entry::bridge_config(&e))?.replace("__LANIP__", "127.0.0.1"))?;
        let phone = serde_json::json!({
            "log": { "loglevel": "warning" },
            "inbounds": [{ "listen": "127.0.0.1", "port": 10808, "protocol": "socks", "settings": { "udp": true } }],
            "outbounds": [entry::xray_outbound(&entry::device_link(&e, &e.devices[0]), "proxy").map_err(|x| anyhow::anyhow!(x))?]
        });
        std::fs::write(d.join("phone.json"), serde_json::to_string_pretty(&phone)?)?;
        println!("{}", entry::device_link(&e, &e.devices[0]));
        return Ok(());
    }
    if let Some(v) = &cli.vless_config {
        let o = vpn::outbound_of(&v[0]).map_err(|e| anyhow::anyhow!(e))?;
        println!("{}", serde_json::to_string_pretty(&vpn::singbox_config(&o, &v[1], true))?);
        return Ok(());
    }
    let (cfg, cfg_text) = Config::load(&cli.config)?;
    if cli.init_totp {
        let sec = auth::new_secret();
        println!("Add to /etc/pf/registry.toml:\n\n[admin]\ntotp_secret = \"{sec}\"\n");
        println!("Then add it to a phone authenticator (scan as QR or type the secret):");
        println!("otpauth://totp/PENTAFRAME:admin?secret={sec}&issuer=PENTAFRAME&digits=6&period=30");
        return Ok(());
    }
    if cli.init_ca {
        tls::init_ca(std::path::Path::new(&cfg.tls.ca_cert), std::path::Path::new(&cfg.tls.ca_key))?;
        println!("farm CA created: {} (public, goes into node images) and {} (secret)", cfg.tls.ca_cert, cfg.tls.ca_key);
        return Ok(());
    }
    if cli.reset_2fa {
        let f = reset_2fa_flag(&cfg.db_path);
        std::fs::write(&f, b"1").with_context(|| format!("writing {}", f.display()))?;
        println!("two-factor login goes off at the registry's next start: systemctl restart pf-registry\nthen sign in with the admin token only and set 2FA up again (Access).");
        return Ok(());
    }
    let db = Db::open(&cfg.db_path).context("opening database")?;
    lang::init(std::path::Path::new(&cfg.db_path).parent().unwrap_or(std::path::Path::new(".")).join("lang"));
    let listen = cfg.listen.clone();
    let hb = cfg.heartbeat_secs;
    let kube = orchestrator::Kube::new(cfg.orchestrator.clone()).context("loading the service catalog")?;
    if let Some(node) = &cli.brain_exec_test {
        let (code, out) = kube.exec_on_node(node, "id -u; cat /etc/hostname", None, 300).await?;
        print!("{out}");
        std::process::exit(code);
    }
    let id = cli
        .id
        .or_else(|| cfg.ha.id.clone())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()))
        .unwrap_or_else(|| "pf-registry".into());
    let url = cli.advertise_url.or_else(|| cfg.ha.advertise_url.clone()).map(|u| current_advertise(&u, &tls::local_ipv4s()));
    if cfg.ha.enabled && url.is_none() {
        anyhow::bail!("ha.enabled needs advertise_url (or PF_ADVERTISE_URL)");
    }
    // This replica's certificate: its hostname, advertised host, loopback and extras.
    let server_tls = if cfg.tls.enabled {
        let ca_cert = std::fs::read_to_string(&cfg.tls.ca_cert)
            .with_context(|| format!("{} missing: run `pf-registry --init-ca` once on the first control node", cfg.tls.ca_cert))?;
        let ca_key = std::fs::read_to_string(&cfg.tls.ca_key).with_context(|| format!("reading {}", cfg.tls.ca_key))?;
        let mut names = vec![id.clone(), "localhost".to_string(), "127.0.0.1".to_string(), "pentaframe.local".to_string(), format!("{id}.local")];
        // Every address this computer has, so the panel opened by IP matches the certificate
        // (a watcher reissues it when the addresses change, e.g. the VM on another network).
        names.extend(tls::local_ipv4s());
        if let Some(host) =
            url.as_deref().and_then(|u| u.split("://").nth(1)).and_then(|h| h.rsplit_once(':').map(|(h, _)| h.to_string()).or(Some(h.to_string())))
        {
            names.push(host);
        }
        if let Some((host, _)) = listen.rsplit_once(':') {
            if host != "0.0.0.0" && host != "[::]" {
                names.push(host.to_string());
            }
        }
        names.extend(cfg.tls.extra_sans.iter().cloned());
        names.sort();
        names.dedup();
        tracing::info!(?names, "TLS certificate issued from the farm CA");
        *TLS_NAMES.lock().unwrap() = names.clone();
        *TLS_CA.lock().unwrap() = (ca_cert.clone(), ca_key.clone());
        Some((tls::server_cert(&ca_cert, &ca_key, &names)?, ca_cert))
    } else {
        tracing::warn!("TLS disabled: tokens travel in clear text on the LAN");
        None
    };
    let election = leader::Election::new(cfg.ha.enabled, id, url, cfg.ha.lease_secs);
    let mut http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).redirect(reqwest::redirect::Policy::none());
    if let Some((_, ca)) = &server_tls {
        http = http.tls_built_in_root_certs(false).add_root_certificate(reqwest::Certificate::from_pem(ca.as_bytes())?);
    }
    let http = http.build()?;
    let totp = cfg.admin.totp_secret.as_deref().and_then(auth::decode_secret);
    if totp.is_none() {
        tracing::warn!("two-factor admin login is off: set admin.totp_secret (pf-registry --init-totp)");
    }
    let initial_settings: settings::Settings = db.get_setting("settings")?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let state = Arc::new(AppState {
        settings: std::sync::RwLock::new(initial_settings),
        cfg,
        cfg_text,
        db: Mutex::new(db),
        kube,
        election,
        http,
        sessions: auth::Sessions::default(),
        totp,
        last_notify: Mutex::new(None),
        totp_pending: Mutex::new(None),
        brain_active: Mutex::new(Default::default()),
        web: reqwest::Client::builder().timeout(std::time::Duration::from_secs(600)).build()?,
        batteries: Mutex::new(Default::default()),
        live: Mutex::new(Default::default()),
        exec_queue: Mutex::new(Default::default()),
        exec_done: Mutex::new(Default::default()),
        found: Mutex::new(vec![]),
    });
    // Tasks cut off by a restart are not resumed blindly: the owner restarts them.
    {
        let db = state.db.lock().unwrap();
        for mut t in db.brain_list(500).unwrap_or_default() {
            if matches!(t.status, brain::Status::Running | brain::Status::Verifying) {
                t.status = brain::Status::Failed;
                t.verdict = "interrupted by a registry restart".into();
                let _ = db.brain_save(&t);
            }
        }
    }
    tokio::spawn(notify_loop(state.clone()));
    tokio::spawn(telegram::bot_loop(state.clone()));
    tokio::spawn(forensic::keeper(state.clone()));
    tokio::spawn(backup::nightly(state.clone()));
    tokio::spawn(watch::watch_loop(state.clone()));
    forensic::write(&state, "system", "system", "start", &format!("pf-registry {} on {}", env!("CARGO_PKG_VERSION"), state.election.id), None);
    tokio::spawn(schedule_loop(state.clone()));
    tokio::spawn(recorder_watch(state.clone()));
    tokio::spawn(autosleep_loop(state.clone()));
    apply_reset_2fa(&state);
    tokio::spawn(room_loop(state.clone()));
    tokio::spawn(free_flannel_port(state.clone()));
    tokio::spawn(discovery_loop(state.clone()));
    tokio::spawn(lang_topup_loop(state.clone()));
    tokio::spawn(vpn_loop(state.clone()));

    if state.election.ha {
        tokio::spawn(ha_loop(state.clone()));
    }

    // Offline watcher: 3 missed heartbeats -> offline.
    let watcher = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(hb));
        loop {
            tick.tick().await;
            let cutoff = now().saturating_sub(hb * 3);
            if !watcher.election.is_leader() {
                continue;
            }
            let before: std::collections::HashSet<String> =
                watcher.db.lock().unwrap().list().unwrap_or_default().into_iter().filter(|n| n.status == NodeStatus::Active).map(|n| n.name).collect();
            let res = watcher.db.lock().unwrap().mark_offline(cutoff);
            match res {
                Ok(n) if n > 0 => {
                    tracing::warn!(count = n, "nodes went offline");
                    let gone: Vec<String> = watcher
                        .db
                        .lock()
                        .unwrap()
                        .list()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|r| r.status == NodeStatus::Offline && before.contains(&r.name))
                        .map(|r| shown_name(&watcher, &r.node_id, &r.name))
                        .collect();
                    if !gone.is_empty() {
                        let list = gone.join(", ");
                        tokio::spawn(alert(watcher.clone(), format!("⚠️ PENTAFRAME: node offline / узел без связи: {list}")));
                    }
                }
                Ok(_) => {}
                Err(e) => tracing::error!("offline watcher: {e:#}"),
            }
        }
    });

    if let Some(p) = state.cfg.pxe.clone() {
        // Plain HTTP for iPXE: same handlers, followers forward to the leader.
        let pxe_app = Router::new()
            .route("/pxe/boot/{mac}", get(pxe_boot))
            .route("/pxe/installed/{mac}", post(pxe_installed))
            .layer(axum::middleware::from_fn_with_state(state.clone(), follow_leader))
            .with_state(state.clone());
        let l = tokio::net::TcpListener::bind(&p.listen).await.with_context(|| format!("pxe listen {}", p.listen))?;
        tracing::info!(listen = %p.listen, mode = %p.mode, "network boot decisions (http)");
        tokio::spawn(async move {
            if let Err(e) = axum::serve(l, pxe_app.into_make_service_with_connect_info::<SocketAddr>()).await {
                tracing::error!("pxe listener: {e}");
            }
        });
    }
    let make = app(state).into_make_service_with_connect_info::<SocketAddr>();
    match server_tls {
        Some((t, _)) => {
            let resolver = std::sync::Arc::new(tls::SniResolver {
                farm: std::sync::RwLock::new(tls::certified_key(&t.chain_pem, &t.key_pem)?),
                public: std::sync::RwLock::new(None),
            });
            let _ = TLS_RESOLVER.set(resolver.clone());
            let rcfg = axum_server::tls_rustls::RustlsConfig::from_config(std::sync::Arc::new(tls::server_config(resolver)));
            tokio::spawn(tls_watch());
            let addr: SocketAddr = listen.parse().context("listen must be ip:port")?;
            let handle = axum_server::Handle::new();
            let h = handle.clone();
            tokio::spawn(async move {
                let _ = tokio::signal::ctrl_c().await;
                h.graceful_shutdown(Some(std::time::Duration::from_secs(5)));
            });
            tracing::info!(%listen, "pf-registry listening (https)");
            axum_server::bind_rustls(addr, rcfg).handle(handle).serve(make).await?;
        }
        None => {
            let listener = tokio::net::TcpListener::bind(&listen).await?;
            tracing::info!(%listen, "pf-registry listening (http)");
            axum::serve(listener, make)
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
        }
    }
    Ok(())
}

/// Election every lease/3 seconds; the leader also snapshots state into k3s.
async fn ha_loop(st: Shared) {
    let period = std::time::Duration::from_secs((st.election.lease_secs / 3).max(2));
    let mut tick = tokio::time::interval(period);
    let mut since_save = 0u32;
    let mut lang_saved = u64::MAX;
    loop {
        tick.tick().await;
        let ls = leader::round(&st.kube, &st.election, now()).await;
        let gained = st.election.set(ls);
        if gained {
            // Take over the replicated state before serving anything.
            match leader::load_state(&st.kube).await {
                Ok(Some(json)) => match serde_json::from_str::<Vec<NodeRow>>(&json) {
                    Ok(rows) => {
                        let n = rows.len();
                        if let Err(e) = st.db.lock().unwrap().restore(&rows) {
                            tracing::error!("restore failed: {e:#}");
                        } else {
                            tracing::info!(nodes = n, "state restored from cluster");
                        }
                    }
                    Err(e) => tracing::error!("bad state snapshot: {e}"),
                },
                Ok(None) => tracing::info!("no state snapshot yet: starting from local database"),
                Err(e) => tracing::error!("state load failed: {e:#}"),
            }
            if let Ok(Some(js)) = leader::load_settings(&st.kube).await {
                match serde_json::from_str::<settings::Settings>(&js) {
                    Ok(s) => {
                        if let Err(e) = st.save_settings(s) {
                            tracing::error!("settings restore failed: {e:#}");
                        }
                    }
                    Err(e) => tracing::error!("bad settings snapshot: {e}"),
                }
            }
            apply_reset_2fa(&st);
            let mut files = vec![("registry.toml".to_string(), st.cfg_text.clone())];
            if st.cfg.tls.enabled {
                // New control nodes need the CA to issue their own certificates.
                for (k, path) in [("ca.crt", &st.cfg.tls.ca_cert), ("ca.key", &st.cfg.tls.ca_key)] {
                    match std::fs::read_to_string(path) {
                        Ok(v) => files.push((k.to_string(), v)),
                        Err(e) => tracing::error!("reading {path}: {e}"),
                    }
                }
            }
            match leader::load_langs(&st.kube).await {
                Ok(l) if !l.is_empty() => lang::restore(l),
                Ok(_) => {}
                Err(e) => tracing::warn!("language packs from the cluster: {e:#}"),
            }
            if let Err(e) = leader::publish_config(&st.kube, &files).await {
                tracing::error!("publishing registry config failed: {e:#}");
            }
        }
        if st.election.is_leader() {
            since_save += 1;
            if gained || since_save >= 2 {
                since_save = 0;
                let rows = st.db.lock().unwrap().list();
                let settings_json = serde_json::to_string(&*st.settings.read().unwrap()).unwrap_or_default();
                match rows.map(|r| serde_json::to_string(&r)) {
                    Ok(Ok(json)) => {
                        if let Err(e) = leader::save_state(&st.kube, &json, &settings_json).await {
                            tracing::warn!("state snapshot failed: {e:#}");
                        }
                    }
                    Ok(Err(e)) => tracing::error!("serialize: {e}"),
                    Err(e) => tracing::error!("list: {e:#}"),
                }
                // Language packs: copied into the cluster when they change.
                let v = lang::VERSION.load(std::sync::atomic::Ordering::Relaxed);
                if v != lang_saved {
                    match leader::save_langs(&st.kube, &lang::snapshot()).await {
                        Ok(()) => lang_saved = v,
                        Err(e) => tracing::warn!("language packs into the cluster: {e:#}"),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod power_tests {
    use super::*;

    #[test]
    fn power_alerts() {
        let b = |percent, on_ac| Battery { percent, on_ac };
        assert!(power_alert("pf-1", None, b(50, false)).is_none());
        assert!(power_alert("pf-1", Some(b(80, true)), b(79, false)).unwrap().contains("power lost"));
        assert!(room_alert(&[]).is_none());
        let mine = vec!["127.0.0.1".to_string(), "192.168.1.108".to_string()];
        assert_eq!(current_advertise("https://192.168.0.5:7700", &mine), "https://192.168.1.108:7700");
        assert_eq!(current_advertise("https://192.168.1.108:7700", &mine), "https://192.168.1.108:7700");
        assert_eq!(current_advertise("https://farm.example.org:7700", &mine), "https://farm.example.org:7700");
        assert_eq!(current_advertise("https://127.0.0.1:7701", &["10.0.2.15".to_string()]), "https://127.0.0.1:7701");
        let a = room_alert(&[("nextcloud".into(), "0/1 nodes are available: 1 Insufficient memory.".into())]).unwrap();
        assert!(a.contains("nextcloud") && a.contains("оперативной памяти") && a.contains("RAM"));
        assert!(power_alert("pf-1", Some(b(40, false)), b(41, true)).unwrap().contains("back"));
        assert!(power_alert("pf-1", Some(b(16, false)), b(15, false)).unwrap().contains("low"));
        assert!(power_alert("pf-1", Some(b(15, false)), b(14, false)).is_none());
    }
}
