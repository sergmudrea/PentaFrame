//! pf-registry — runs on the control node.
//!
//! Accepts node passports, keeps the node list in SQLite, hands out one-time
//! join tickets to approved nodes and exchanges them for a full [`JoinConfig`]
//! (hostname, address, role, labels, k3s join data).

mod config;
mod db;
mod orchestrator;
mod rules;

use anyhow::Context;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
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
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(version, about = "PENTAFRAME node registry")]
struct Cli {
    #[arg(short, long, default_value = "/etc/pf/registry.toml")]
    config: std::path::PathBuf,
}

struct AppState {
    cfg: Config,
    db: Mutex<Db>,
    kube: orchestrator::Kube,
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
    headers
        .get("authorization")?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

fn require_admin(st: &AppState, headers: &HeaderMap) -> Result<(), AppError> {
    match bearer(headers) {
        Some(t) if secret_eq(t, &st.cfg.admin_token) => Ok(()),
        _ => Err(err(StatusCode::UNAUTHORIZED, "admin token required")),
    }
}

fn valid_passport(p: &Passport) -> Result<(), AppError> {
    let ok = !p.machine_id.is_empty()
        && p.machine_id.len() <= 128
        && p.model.len() <= 256
        && p.cpu_model.len() <= 256
        && p.disks.len() <= 64
        && p.nics.len() <= 64;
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

async fn register(State(st): State<Shared>, Json(p): Json<Passport>) -> ApiResult<RegisterResponse> {
    valid_passport(&p)?;
    let db = st.db.lock().unwrap();
    if let Some(existing) = db.by_machine(&p.machine_id)? {
        // Known machine (reboot / came back): keep its identity and status.
        db.update_passport(&existing.node_id, &p)?;
        tracing::info!(node = %existing.name, status = existing.status.as_str(), "node re-registered");
        return Ok(Json(RegisterResponse {
            node_id: existing.node_id,
            name: existing.name,
            status: existing.status,
        }));
    }
    let node_id = random_hex(8);
    let name = rules::hostname_for(&st.cfg.hostname_prefix, &p, &node_id);
    let status = match st.cfg.approval {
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
        passport: p,
    };
    db.insert(&row, now())?;
    tracing::info!(node = %name, status = status.as_str(), "new node discovered");
    Ok(Json(RegisterResponse { node_id, name, status }))
}

#[derive(Deserialize)]
struct TicketQuery {
    machine_id: String,
}

async fn ticket(
    State(st): State<Shared>,
    Path(node_id): Path<String>,
    Query(q): Query<TicketQuery>,
) -> ApiResult<TicketResponse> {
    let db = st.db.lock().unwrap();
    let node = db
        .by_id(&node_id)?
        .filter(|n| n.machine_id == q.machine_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    if !node.status.may_join() {
        return Ok(Json(TicketResponse { status: node.status, ticket: None, expires_at: None }));
    }
    let ticket = random_hex(32);
    let expires_at = now() + st.cfg.ticket_ttl_secs;
    db.add_ticket(&sha256_hex(&ticket), &node_id, expires_at)?;
    Ok(Json(TicketResponse { status: node.status, ticket: Some(ticket), expires_at: Some(expires_at) }))
}

async fn redeem(State(st): State<Shared>, Json(req): Json<RedeemRequest>) -> ApiResult<JoinConfig> {
    let k3s_token = st.cfg.k3s_token().map_err(AppError::from)?;
    let db = st.db.lock().unwrap();
    let t = now();
    if !db.consume_ticket(&sha256_hex(&req.ticket), &req.node_id, t)? {
        return Err(err(StatusCode::FORBIDDEN, "invalid, used or expired ticket"));
    }
    let node = db
        .by_id(&req.node_id)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    if !node.status.may_join() {
        return Err(err(StatusCode::FORBIDDEN, "node may not join"));
    }

    let role = rules::role_for(&node.passport, &st.cfg.rules);
    let labels = rules::labels_for(&node.passport, &role);
    let address = match &node.address {
        // Keep the address the node already had.
        Some(a) => {
            let pool = st.cfg.address_pool.as_ref();
            pool.map(|p| AddressAssignment {
                address_cidr: a.clone(),
                gateway: p.gateway.to_string(),
                dns: p.dns.iter().map(|d| d.to_string()).collect(),
            })
        }
        None => allocate_address(&st.cfg, &db.used_addresses()?)?,
    };
    let node_key = random_hex(32);
    db.activate(
        &node.node_id,
        &role,
        address.as_ref().map(|a| a.address_cidr.as_str()),
        &sha256_hex(&node_key),
        t,
    )?;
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
    }))
}

async fn heartbeat(
    State(st): State<Shared>,
    Path(node_id): Path<String>,
    headers: HeaderMap,
    Json(hb): Json<Heartbeat>,
) -> Result<StatusCode, AppError> {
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
    db.touch(&node_id, now(), hb.load1, hb.mem_available_mb)?;
    tracing::debug!(node = %node.name, load1 = hb.load1, mem_mb = hb.mem_available_mb, "heartbeat");
    Ok(StatusCode::NO_CONTENT)
}

// ---------- admin endpoints ----------

async fn list_nodes(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Vec<NodeInfo>> {
    require_admin(&st, &headers)?;
    let db = st.db.lock().unwrap();
    Ok(Json(db.list()?.iter().map(NodeRow::info).collect()))
}

async fn set_status(
    st: &AppState,
    headers: &HeaderMap,
    node_id: &str,
    status: NodeStatus,
) -> Result<StatusCode, AppError> {
    require_admin(st, headers)?;
    let db = st.db.lock().unwrap();
    if db.set_status(node_id, status)? {
        tracing::info!(node_id, status = status.as_str(), "status changed by admin");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err(StatusCode::NOT_FOUND, "unknown node"))
    }
}

async fn approve(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    set_status(&st, &headers, &id, NodeStatus::Approved).await
}

async fn retire(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    set_status(&st, &headers, &id, NodeStatus::Retired).await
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
    let active: Vec<_> = nodes.iter().filter(|n| n.status == NodeStatus::Active).collect();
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
        approval: match st.cfg.approval {
            ApprovalMode::Strict => "strict",
            ApprovalMode::Trusted => "trusted",
        },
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
    Ok(Json(st.kube.app_statuses().await.map_err(kube_error)?))
}

async fn install_app(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let app = orchestrator::find_app(&name).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such app"))?;
    st.kube.install_app(app).await.map_err(kube_error)?;
    tracing::info!(app = app.name, "app installed");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_app(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let app = orchestrator::find_app(&name).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such app"))?;
    st.kube.remove_app(app).await.map_err(kube_error)?;
    tracing::info!(app = app.name, "app removed");
    Ok(StatusCode::NO_CONTENT)
}

async fn list_jobs(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Vec<orchestrator::JobStatus>> {
    require_admin(&st, &headers)?;
    Ok(Json(st.kube.job_statuses().await.map_err(kube_error)?))
}

async fn create_job(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(j): Json<orchestrator::JobRequest>,
) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    orchestrator::validate_job(&j).map_err(bad_request)?;
    st.kube.run_job(&j).await.map_err(kube_error)?;
    tracing::info!(job = %j.name, pieces = j.completions, parallel = j.parallelism, "job started");
    Ok(StatusCode::CREATED)
}

async fn delete_job(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if !orchestrator::valid_k8s_name(&name) {
        return Err(err(StatusCode::BAD_REQUEST, "bad job name"));
    }
    st.kube.delete_job(&name).await.map_err(kube_error)?;
    Ok(StatusCode::NO_CONTENT)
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
        .route("/healthz", get(health))
        .route("/api/v1/cluster", get(cluster))
        .route("/api/v1/apps", get(list_apps))
        .route("/api/v1/apps/{name}/install", post(install_app))
        .route("/api/v1/apps/{name}/remove", post(remove_app))
        .route("/api/v1/jobs", get(list_jobs).post(create_job))
        .route("/api/v1/jobs/{name}", axum::routing::delete(delete_job))
        .route("/api/v1/nodes/register", post(register))
        .route("/api/v1/nodes/{id}/ticket", get(ticket))
        .route("/api/v1/join/redeem", post(redeem))
        .route("/api/v1/nodes/{id}/heartbeat", post(heartbeat))
        .route("/api/v1/nodes", get(list_nodes))
        .route("/api/v1/nodes/{id}/approve", post(approve))
        .route("/api/v1/nodes/{id}/retire", post(retire))
        .with_state(state)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cli = Cli::parse();
    let cfg = Config::load(&cli.config)?;
    let db = Db::open(&cfg.db_path).context("opening database")?;
    let listen = cfg.listen.clone();
    let hb = cfg.heartbeat_secs;
    let kube = orchestrator::Kube::new(cfg.orchestrator.clone());
    let state = Arc::new(AppState { cfg, db: Mutex::new(db), kube });

    // Offline watcher: 3 missed heartbeats -> offline.
    let watcher = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(hb));
        loop {
            tick.tick().await;
            let cutoff = now().saturating_sub(hb * 3);
            match watcher.db.lock().unwrap().mark_offline(cutoff) {
                Ok(n) if n > 0 => tracing::warn!(count = n, "nodes went offline"),
                Ok(_) => {}
                Err(e) => tracing::error!("offline watcher: {e:#}"),
            }
        }
    });

    let listener = tokio::net::TcpListener::bind(&listen).await?;
    tracing::info!(%listen, "pf-registry listening");
    axum::serve(listener, app(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
