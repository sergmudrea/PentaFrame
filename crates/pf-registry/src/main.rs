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
mod brainwork;
mod chat;
mod chats;
mod config;
mod console;
mod db;
mod desk;
mod discovery;
mod engines;
mod entry;
mod family;
mod farms;
mod files;
mod forensic;
mod gpu;
mod hy2;
mod invites;
mod ipmi;
mod lang;
mod leader;
mod links;
mod live;
mod mailoauth;
mod mcp;
mod micro;
mod modules;
mod nodes;
mod options;
mod orchestrator;
mod outside;
mod owner_device;
mod persist;
mod planner;
mod pool;
mod presets;
mod pxe;
mod reduce;
mod remote;
mod remote_api;
mod rules;
mod run;
mod serial;
mod sessions;
mod settings;
mod shared;
mod shares;
mod sso;
mod telegram;
mod tgcmd;
mod tgmirror;
mod tls;
mod tunnel;
mod usbdisk;
mod vault;
mod vm;
mod vpn;
mod watch;
mod watch_micro;
mod weak;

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
    /// With --init-ca: no name constraints (a farm reached by a public address, e.g. a VPS).
    /// Without it the CA signs only local names and private addresses.
    #[arg(long, env = "PF_CA_OPEN")]
    ca_open: bool,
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
        // pf-update on this computer reads it (Options → the farm installs what it needs).
        let flag = std::path::Path::new("/var/lib/pf-registry/no-auto-packages");
        if flag.parent().is_some_and(|d| d.is_dir()) {
            if s.options.auto_packages {
                let _ = std::fs::remove_file(flag);
            } else if !flag.exists() {
                let _ = std::fs::write(flag, "off in Options\n");
            }
        }
        *self.settings.write().unwrap() = s;
        Ok(())
    }
}
type Shared = Arc<AppState>;

pub(crate) use brainwork::*;
pub(crate) use nodes::*;
pub(crate) use options::*;
pub(crate) use outside::*;
pub(crate) use remote_api::*;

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

pub(crate) const UPDATE_DIR: &str = "/var/lib/pf-update";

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

/// The result of an update goes into the log as its own entry once it is known: the "🔄
/// updating…" line said only that it began. Checked at start (an update restarts this program)
/// and every half minute.
async fn update_reporter(st: Shared) {
    let marker = std::path::Path::new(&st.cfg.db_path).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("update-reported");
    loop {
        let last = std::fs::read_to_string(format!("{UPDATE_DIR}/last")).unwrap_or_default().trim().to_string();
        let seen = std::fs::read_to_string(&marker).unwrap_or_default().trim().to_string();
        if !last.is_empty() && last != seen {
            // The first time this farm knows the marker: only remember, say nothing about old runs.
            if !seen.is_empty() {
                let ok = std::fs::read_to_string(format!("{UPDATE_DIR}/last-rc")).unwrap_or_default().trim() == "0";
                let log = std::fs::read_to_string(format!("{UPDATE_DIR}/last.log")).unwrap_or_default();
                let changed: Vec<&str> = log.lines().filter(|l| l.ends_with(": updated") || l.contains("ROLLED BACK")).collect();
                let text = if !ok {
                    format!("⚠️ Обновление не удалось / the update failed:\n{}", brain::tail(log.trim(), 600))
                } else if changed.is_empty() {
                    format!("✅ Обновление: уже последняя версия / already the latest ({})", env!("PF_VERSION"))
                } else {
                    format!("✅ Обновлено до {} / updated to it: {}", env!("PF_VERSION"), changed.join("; "))
                };
                audit::log(&st, "panel", "out", "farm", &text, Some(ok), None);
                if !ok {
                    tokio::spawn(alert(st.clone(), "⚠️ PENTAFRAME: the update failed / обновление не удалось. /update log".to_string()));
                }
            }
            let _ = std::fs::write(&marker, &last);
        }
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    }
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

/// The join command for a computer in the farm's network (no browser around: a VM that joins
/// as a computer of its own).
pub(crate) fn join_command_lan(st: &AppState) -> Option<String> {
    let base = match &st.cfg.pxe {
        Some(p) => p.image_url.trim_end_matches('/').to_string(),
        None if std::path::Path::new("/srv/pf-pxe/http/install-node.sh").exists() => format!("http://{}:8080", nodes::lan_ip()?),
        None => return None,
    };
    Some(format!("curl -sfL {base}/install-node.sh | sh"))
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
    // HTTP/1.1 sends Host; HTTP/2 (what browsers speak) carries it in the URI instead, which
    // the handler does not see here: then this computer's own network address.
    let from_header = headers
        .get(axum::http::header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(|host| host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host).trim_matches(['[', ']']).to_string());
    let host = match from_header.filter(|h| !h.is_empty()) {
        Some(h) => h,
        None => nodes::lan_ip()?,
    };
    let ok = host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c));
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
    // A computer leaving for another system: its installer, once. From then on its MACs are
    // "installed" (it boots its own disk: the farm must not install itself over the new system).
    let other = {
        let db = st.db.lock().unwrap();
        db.list().ok().and_then(|l| {
            l.into_iter().find(|n| n.status != NodeStatus::Retired && n.reinstall_requested && n.passport.nics.iter().any(|x| x.mac.eq_ignore_ascii_case(&mac)))
        })
    }
    .and_then(|n| st.settings.read().unwrap().other_system.get(&n.node_id).cloned().map(|s| (n, s)));
    if let Some((n, system)) = other {
        if let Some(script) = pxe::other_system_script(&system) {
            let macs: Vec<String> = n.passport.nics.iter().filter_map(|x| pxe::normalize_mac(&x.mac)).collect();
            {
                let db = st.db.lock().unwrap();
                for m in &macs {
                    let _ = db.mark_installed(m, now());
                }
                let _ = db.set_reinstall(&n.node_id, false);
                let _ = db.set_status(&n.node_id, NodeStatus::Retired);
            }
            let mut s = st.settings.read().unwrap().clone();
            s.other_system.remove(&n.node_id);
            let _ = st.save_settings(s);
            let _ = st.kube.delete_node(&n.name).await;
            let text = format!(
                "🔁 PENTAFRAME: {} left the farm: it boots the {system} installer now (finish it on its screen). / {} ушёл из фермы: ставится {system}",
                n.name, n.name
            );
            tracing::warn!("{text}");
            tokio::spawn(alert(st.clone(), text));
            return (StatusCode::OK, script);
        }
    }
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
#[derive(Deserialize, Default)]
struct ReinstallReq {
    /// "" or "farm": the farm system again; else one of pxe::OTHER_SYSTEMS.
    #[serde(default)]
    system: String,
    /// Another system needs the computer's name typed: its disk is erased and it leaves the farm.
    #[serde(default)]
    confirm: String,
}

async fn reinstall_node(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, body: axum::body::Bytes) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let r: ReinstallReq =
        if body.is_empty() { ReinstallReq::default() } else { serde_json::from_slice(&body).map_err(|e| err(StatusCode::BAD_REQUEST, &format!("{e}")))? };
    let node = st.db.lock().unwrap().by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    let system = r.system.trim().to_lowercase();
    let other = !(system.is_empty() || system == "farm");
    if other {
        if !pxe::OTHER_SYSTEMS.iter().any(|(k, _)| *k == system) {
            return Err(err(StatusCode::BAD_REQUEST, &format!("systems: farm, {}", pxe::OTHER_SYSTEMS.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", "))));
        }
        let label = st.settings.read().unwrap().node_labels.get(&id).cloned().unwrap_or_default();
        let typed = r.confirm.trim().trim_start_matches('@');
        if typed.is_empty() || !(typed.eq_ignore_ascii_case(&node.name) || (!label.is_empty() && typed.eq_ignore_ascii_case(&label))) {
            return Err(err(
                StatusCode::PRECONDITION_FAILED,
                &format!("type the computer's name ({}) to confirm: its disk is erased and it leaves the farm", node.name),
            ));
        }
        if st.cfg.pxe.is_none() {
            return Err(err(StatusCode::CONFLICT, "network boot is not set up on this farm (pxe/setup-pxe.sh)"));
        }
    }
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
    {
        let mut s = st.settings.read().unwrap().clone();
        if other {
            s.other_system.insert(id.clone(), system.clone());
        } else {
            s.other_system.remove(&id);
        }
        st.save_settings(s)?;
    }
    let db = st.db.lock().unwrap();
    db.forget_installed(&macs)?;
    db.set_reinstall(&id, true)?;
    if other {
        tracing::warn!(node = %node.name, %system, "reinstall with another system requested: the node reboots into that installer and leaves the farm");
    } else {
        tracing::warn!(node = %node.name, "reinstall requested: the node reboots and installs again");
    }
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
    app.gpu_card = st.settings.read().unwrap().gpu_cards.get(&app.name).copied();
    shared::prepare(st, &mut app).await?;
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
    shared::forget(&st, &app.name).await;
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

/// Keeps the farm's names of its computers matched to their k3s node names (they differ on a
/// control node set up before the farm named it): pinned apps, programs on a named computer
/// and pentest splits go to the right node.
async fn names_loop(st: Shared) {
    loop {
        let known: Vec<orchestrator::KnownNode> = st
            .db
            .lock()
            .unwrap()
            .list()
            .unwrap_or_default()
            .into_iter()
            .filter(|n| n.status == NodeStatus::Active && n.host.is_none())
            .map(|n| orchestrator::KnownNode {
                labels: rules::labels_for(&n.passport, n.role.as_deref().unwrap_or(rules::DEFAULT_ROLE)),
                machine_id: n.passport.machine_id.clone(),
                ips: n.last_ip.iter().chain(n.address.iter()).cloned().collect(),
                name: n.name,
            })
            .collect();
        st.kube.refresh_names(&known).await;
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    }
}

async fn create_job(State(st): State<Shared>, headers: HeaderMap, Json(j): Json<orchestrator::JobRequest>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let j = start_split(&st, j).await?;
    Ok(Json(serde_json::json!({ "name": j.name, "parts": j.completions, "parallel": j.parallelism })))
}

/// Divide and rule: a computation split into parts over the farm's computers. With `auto`
/// (or the Options default and no count given) the farm picks the parts: two per computer.
pub(crate) async fn start_split(st: &AppState, mut j: orchestrator::JobRequest) -> Result<orchestrator::JobRequest, AppError> {
    if j.name.trim().is_empty() {
        j.name = format!("split-{}", random_hex(3));
    }
    if j.image.trim().is_empty() {
        j.image = "docker.io/library/alpine:3.22".into();
    }
    // "image=kali": the system's image, as in /shell kali.
    if let Some((_, full)) = sessions::DISTROS.iter().find(|d| d.0 == j.image) {
        j.image = full.to_string();
    }
    // Kali/Parrot with the pentest point on go through it, as their consoles do.
    let pentest_point = st.settings.read().unwrap().vpn.pentest.clone();
    let pentest_image = ["kalilinux/", "parrotsec/"].iter().any(|p| j.image.contains(p));
    if j.vpn.is_empty() && pentest_image && pentest_point.is_some() {
        j.vpn = "pentest".into();
    }
    match j.vpn.as_str() {
        "" => {}
        "pentest" => {
            if pentest_point.is_none() {
                return Err(err(StatusCode::CONFLICT, "the pentest VPN is off: turn it on (Options / Access → outside VPN) or drop vpn=pentest"));
            }
            if j.shell.is_empty() && j.command.is_empty() {
                return Err(err(StatusCode::BAD_REQUEST, "vpn=pentest needs the command the parts run"));
            }
            j.pentest = Some(outside::pentest_bridge(st).await?);
        }
        _ => return Err(err(StatusCode::BAD_REQUEST, "vpn: only \"pentest\"")),
    }
    let workers = match &j.pentest {
        Some(p) => p.nodes.len() as u32,
        None => st.db.lock().unwrap().list()?.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none() && !n.asleep).count() as u32,
    };
    if j.auto || (j.completions <= 1 && st.settings.read().unwrap().options.split_by_default && (!j.shell.is_empty())) {
        let (parts, par) = orchestrator::auto_parts(&j, workers);
        j.completions = parts;
        j.parallelism = par;
    }
    // Other farms have no way to this pentest point: a pentest split stays here.
    if j.pentest.is_none() {
        farms::split_to_farms(st, &mut j, true).await;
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
    if node.host.is_some() && !node.passport.os.to_lowercase().contains("windows") {
        return Err(err(StatusCode::CONFLICT, "USB sharing works on Linux computers and on Windows hosts with usbipd-win (macOS has no USB/IP server)"));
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

// ---------- the farm's certificate: trusted on your devices, no red padlock ----------

/// Names in the panel's certificate and the CA (cert, key) it was issued from.
static TLS_NAMES: std::sync::LazyLock<Mutex<Vec<String>>> = std::sync::LazyLock::new(Default::default);
static TLS_CA: std::sync::LazyLock<Mutex<(String, String)>> = std::sync::LazyLock::new(Default::default);

/// Picks the farm's own or the public (Let's Encrypt) certificate by name.
static TLS_RESOLVER: std::sync::OnceLock<std::sync::Arc<tls::SniResolver>> = std::sync::OnceLock::new();

/// Reissues the panel's certificate when this computer's addresses change, and takes up the
/// public certificate (Let's Encrypt) when it appears or is renewed.
async fn tls_watch(st: Shared) {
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
        let mut ips = tls::local_ipv4s();
        // The tunnel's name for this computer (pc.tail1234.ts.net): the panel opens by it too.
        let tunnel_names: Vec<String> = st
            .settings
            .read()
            .unwrap()
            .tunnel
            .nodes
            .values()
            .filter(|n| !n.name.is_empty() && ips.contains(&n.ip))
            .map(|n| n.name.trim_end_matches('.').to_string())
            .collect();
        ips.extend(tunnel_names);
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
/// The browser micro-agent: any device with a browser works for the farm.
/// The client for your own computer: pentaframe run, pentaframe.map (Python, one file).
async fn python_client() -> impl axum::response::IntoResponse {
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/x-python; charset=utf-8"),
            (axum::http::header::CONTENT_DISPOSITION, "attachment; filename=\"pentaframe.py\""),
        ],
        include_str!("../../../clients/python/pentaframe.py"),
    )
}

async fn micro_page() -> axum::response::Html<&'static str> {
    axum::response::Html(include_str!("m.html"))
}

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

// ---------- main ----------

fn app(state: Shared) -> Router {
    Router::new()
        .route("/", get(panel))
        .route("/me", get(family::me_page))
        .route("/m", get(micro_page))
        .route("/pentaframe.py", get(python_client))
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
        .route("/v1/models", get(engines::models))
        .route("/v1/chat/completions", post(engines::chat).layer(axum::extract::DefaultBodyLimit::max(16 << 20)))
        .route("/api/v1/remote", get(get_remote))
        .route("/api/v1/remote/endpoint", axum::routing::put(set_remote_endpoint))
        .route("/api/v1/remote/enable", post(enable_vpn))
        .route("/api/v1/remote/disable", post(disable_vpn))
        .route("/api/v1/remote/awg", post(remote_api::enable_awg))
        .route("/api/v1/remote/hy2", post(remote_api::enable_hy2))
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
        .route("/api/v1/shares", get(shares::list).post(shares::create))
        .route("/api/v1/shares/browse", get(shares::browse))
        .route("/api/v1/shares/{id}", axum::routing::delete(shares::revoke))
        .route("/s/{token}", get(shares::download))
        .route("/api/v1/farm-guests/{name}/onward", axum::routing::put(farms::set_onward))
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
        .route("/api/v1/vault/import", post(vault::import))
        .route("/api/v1/vault/keys", post(vault::set_keys))
        .route("/api/v1/vault/team", get(vault::team_get).post(vault::team_create))
        .route("/api/v1/vault/team/members", axum::routing::put(vault::team_add))
        .route("/api/v1/vault/team/members/{name}", axum::routing::delete(vault::team_remove))
        .route("/api/v1/vault/team/items", post(vault::team_put))
        .route("/api/v1/vault/team/items/{id}", axum::routing::delete(vault::team_delete))
        .route("/api/v1/vault/team/reveal", post(vault::team_reveal))
        .route("/api/v1/vault/items/{id}", axum::routing::delete(vault::delete))
        .route("/api/v1/vault/reveal", post(vault::reveal))
        .route("/api/v1/farms", get(farms::list).post(farms::add))
        .route("/api/v1/farms/{name}", axum::routing::delete(farms::remove))
        .route("/api/v1/farms/{name}/computer", axum::routing::put(farms::set_computer))
        .route("/api/v1/modules", get(modules::api_get).put(modules::api_set))
        .route("/api/v1/owner-devices", get(owner_device::list))
        .route("/api/v1/run", post(run::start))
        .route("/api/v1/run/{id}", get(run::status).delete(run::stop))
        .route("/api/v1/run/{id}/in", get(run::input))
        .route("/api/v1/run/{id}/out", axum::routing::put(run::output).layer(axum::extract::DefaultBodyLimit::max(8 << 30)))
        .route("/api/v1/run/{id}/result", get(run::result))
        .route("/api/v1/nodes/{id}/owner-device", axum::routing::put(owner_device::mark))
        .route("/api/v1/nodes/{id}/owner-session", post(owner_device::session))
        .route("/api/v1/engines", get(engines::get))
        .route("/api/v1/engines/switches", axum::routing::put(engines::set_switch))
        .route("/api/v1/engines/nodes/{id}", axum::routing::put(engines::set_node))
        .route("/api/v1/engines/models", post(engines::fetch_model))
        .route("/api/v1/engines/models/{name}", axum::routing::delete(engines::delete_model))
        .route("/api/v1/engines/build", post(engines::get_build))
        .route("/api/v1/engines/local", post(engines::add_local))
        .route("/api/v1/engines/pipe", post(engines::get_pipe))
        .route("/api/v1/engines/servers", post(engines::set_server))
        .route("/api/v1/engines/servers/{name}", axum::routing::delete(engines::delete_server))
        .route("/api/v1/engines/groups", post(engines::set_group))
        .route("/api/v1/engines/groups/plan", post(engines::plan_group))
        .route("/api/v1/engines/groups/{name}", axum::routing::delete(engines::delete_group))
        .route("/pf/v1/jobs", get(reduce::list).post(reduce::create))
        .route("/pf/v1/jobs/{id}", get(reduce::get).delete(reduce::stop))
        .route("/api/v1/engines/files/{file}", get(engines::file))
        .route("/api/v1/micro/history", get(watch_micro::api_history))
        .route("/api/v1/micro/alarms", get(watch_micro::api_alarms).put(watch_micro::api_set_alarms))
        .route("/api/v1/farms/{name}/relation", axum::routing::put(farms::set_relation))
        .route("/api/v1/farm-relation", post(farms::accept_relation))
        .route("/api/v1/farms-name", axum::routing::put(farms::rename_self))
        .route("/api/v1/farm-link", post(farms::accept).delete(farms::leave))
        .route("/api/v1/farm-summary", get(farms::summary))
        .route("/api/v1/peer/{name}/{*rest}", axum::routing::any(farms::proxy))
        .route("/api/v1/acme", get(acme::get).post(acme::issue).delete(acme::remove))
        .route("/api/v1/chats", get(chats::list))
        .route("/api/v1/desk", get(desk::status))
        .route("/api/v1/desk/input/{node}", post(desk::input))
        .route("/api/v1/desk/share", post(desk::share_start).delete(desk::share_stop))
        .route("/api/v1/desk/screen/{node}", post(desk::screen_open).delete(desk::screen_close))
        .route("/api/v1/desk/copy", post(desk::copy))
        .route("/api/v1/desk/terminal/{node}", post(desk::terminal))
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
        .route("/api/v1/console/live", get(live::api))
        .route("/api/v1/serial", get(serial::api))
        .route("/api/v1/links", get(links::api_list).post(links::api_set))
        .route("/api/v1/pool", get(pool::api_list).post(pool::api_create))
        .route("/api/v1/pool/{id}", get(pool::api_get).delete(pool::api_stop))
        .route("/api/v1/pool/{id}/result", get(pool::api_result))
        .route("/api/v1/plan", get(planner::api_list).post(planner::api_plan))
        .route("/api/v1/plan/{id}", get(planner::api_get))
        .route("/api/v1/plan/{id}/run", post(planner::api_run))
        .route("/api/v1/ot", get(weak::api_ot_get).post(weak::api_ot_set))
        .route("/api/v1/micro/networks", get(weak::api_nets_get).put(weak::api_nets_set))
        .route("/api/v1/micro/hello", post(micro::api_hello))
        .route("/api/v1/micro/poll", post(micro::api_poll))
        .route("/api/v1/micro", get(micro::api_list))
        .route("/api/v1/micro/code", post(micro::api_code))
        .route("/api/v1/micro/tasks", post(micro::api_task))
        .route("/api/v1/micro/tasks/{id}", get(micro::api_task_state))
        .route("/api/v1/micro/device/{name}", axum::routing::delete(micro::api_remove))
        .route("/api/v1/ipmi", get(ipmi::api_list).post(ipmi::api_add))
        .route("/api/v1/ipmi/{name}", axum::routing::delete(ipmi::api_remove))
        .route("/api/v1/ipmi/{name}/{action}", post(ipmi::api_action))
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
        .layer(axum::middleware::map_response(version_header))
        .layer(axum::middleware::from_fn_with_state(state.clone(), weak::guard))
        .layer(axum::middleware::from_fn_with_state(state.clone(), modules::guard))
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
        tls::init_ca_with(std::path::Path::new(&cfg.tls.ca_cert), std::path::Path::new(&cfg.tls.ca_key), !cli.ca_open)?;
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
    let saved = db.get_setting("settings")?;
    let fresh = saved.is_none();
    let mut initial_settings: settings::Settings = saved.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    if fresh && cfg.first_modules == "simple" {
        modules::simple_start(&mut initial_settings);
        db.put_setting("settings", &serde_json::to_string(&initial_settings)?)?;
        tracing::info!("a fresh farm: the core and the apps; other modules in Options → Modules");
    }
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
    // Sign-ins outlive a restart (an update): the saved session hashes come back.
    persist::init(&state.cfg.db_path);
    state.sessions.restore(persist::load("sessions-owner"), now());
    accounts::restore(persist::load("sessions-accounts"), now());
    family::restore(persist::load("sessions-family"), now());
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
    tokio::spawn(shares::sweeper(state.clone()));
    pool::restore(&state);
    tokio::spawn(pool::sweeper(state.clone()));
    tokio::spawn(reduce::worker(state.clone()));
    tokio::spawn(engines::ext_watch(state.clone()));
    tokio::spawn(update_reporter(state.clone()));
    tokio::spawn(persist::keeper(state.clone()));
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
    tokio::spawn(names_loop(state.clone()));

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
    let st_tls = state.clone();
    let make = app(state).into_make_service_with_connect_info::<SocketAddr>();
    match server_tls {
        Some((t, _)) => {
            let resolver = std::sync::Arc::new(tls::SniResolver {
                farm: std::sync::RwLock::new(tls::certified_key(&t.chain_pem, &t.key_pem)?),
                public: std::sync::RwLock::new(None),
            });
            let _ = TLS_RESOLVER.set(resolver.clone());
            let rcfg = axum_server::tls_rustls::RustlsConfig::from_config(std::sync::Arc::new(tls::server_config(resolver)));
            tokio::spawn(tls_watch(st_tls.clone()));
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
        // Options → auto_failover off: a standby control computer does not take over by itself.
        if !st.election.is_leader() && !st.settings.read().unwrap().options.auto_failover {
            continue;
        }
        let ls = leader::round(&st.kube, &st.election, now()).await;
        // Take over the replicated state BEFORE answering as leader: else the first requests
        // to a new leader see an empty farm for a moment.
        let gained = ls.is_leader && !st.election.is_leader();
        if gained {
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
            // The map-reduce queue: what the last leader copied into the cluster.
            match leader::load_jobs(&st.kube).await {
                Ok(copies) if !copies.is_empty() => {
                    let n = reduce::take_over(&st, copies);
                    tracing::info!(jobs = n, "job queue taken over from the cluster");
                }
                Ok(_) => {}
                Err(e) => tracing::warn!("job queue from the cluster: {e:#}"),
            }
            // The common pool's jobs, likewise.
            match leader::load_pools(&st.kube).await {
                Ok(copies) if !copies.is_empty() => {
                    let n = pool::take_over(&st, copies);
                    tracing::info!(jobs = n, "pool jobs taken over from the cluster");
                }
                Ok(_) => {}
                Err(e) => tracing::warn!("pool jobs from the cluster: {e:#}"),
            }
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
        st.election.set(ls);
        if st.election.is_leader() {
            since_save += 1;
            if gained || since_save >= 2 {
                since_save = 0;
                for (id, files) in reduce::to_replicate(&st) {
                    match leader::put_job(&st.kube, &id, &files).await {
                        Ok(()) => reduce::mark_replicated(&st, &id),
                        Err(e) => tracing::warn!(job = %id, "job copy into the cluster: {e:#}"),
                    }
                }
                for (id, files) in pool::to_replicate(&st) {
                    match leader::put_pool(&st.kube, &id, &files).await {
                        Ok(()) => pool::mark_replicated(&st, &id, &files),
                        Err(e) => tracing::warn!(job = %id, "pool job copy into the cluster: {e:#}"),
                    }
                }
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
