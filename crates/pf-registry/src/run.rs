//! `pentaframe run`: a program from the owner's computer runs whole on the farm's freest strong
//! computer. Its folder goes there (a tar.gz uploaded through /api/v1/brain/files), it runs at a
//! low priority as nobody, and its output and the files it made or changed come back.
//!
//! The computer fetches the folder and sends the results with a one-time token of this run,
//! not with any key of the owner's.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize)]
pub struct Run {
    pub id: String,
    pub by: String,
    pub node: String,
    pub command: String,
    /// "running", "done", "failed".
    pub state: String,
    pub code: Option<i32>,
    pub started: u64,
    pub finished: Option<u64>,
    #[serde(skip)]
    token_hash: String,
    #[serde(skip)]
    input: Option<std::path::PathBuf>,
    #[serde(skip)]
    error: String,
}

fn runs() -> &'static Mutex<HashMap<String, Run>> {
    static R: OnceLock<Mutex<HashMap<String, Run>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

fn dir(st: &AppState, id: &str) -> std::path::PathBuf {
    files::root(st).join("runs").join(id)
}

/// Who may compute: an admin, or a program key made with "computing" on.
pub fn compute_caller(st: &AppState, headers: &HeaderMap) -> Result<String, AppError> {
    if let Some(t) = bearer(headers).filter(|t| t.starts_with("pfk_")) {
        let h = sha256_hex(t);
        let s = st.settings.read().unwrap();
        let k = s.chat_keys.iter().find(|k| secret_eq(&k.hash, &h)).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "unknown key"))?;
        if !k.compute {
            return Err(err(StatusCode::FORBIDDEN, "this key only chats: make a key with \"computing\" on (Console → Create a key for a program)"));
        }
        return Ok(format!("key:{}", k.name));
    }
    require_admin(st, headers).map(|_| "admin".to_string())
}

/// The freest strong computer that runs the farm's commands: free threads first, then memory.
pub fn pick(st: &AppState) -> Option<String> {
    let live = st.live.lock().unwrap().clone();
    let now = now();
    st.db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.status == pf_proto::NodeStatus::Active && n.host.is_none() && !n.asleep)
        .filter(|n| n.passport.os.is_empty() || n.passport.os.to_lowercase().contains("linux"))
        .filter(|n| now.saturating_sub(n.last_seen.unwrap_or(0)) < 60)
        .filter(|n| live.get(&n.node_id).is_some_and(|l| l.1))
        .map(|n| {
            let threads = n.passport.cpu_threads.max(1) as f64;
            let free = (threads - n.load1.unwrap_or(0.0)).max(0.1);
            (free * 1000.0 + n.mem_available_mb.unwrap_or(0) as f64 / 1024.0, n.node_id)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}

#[derive(Deserialize)]
pub struct RunReq {
    /// The command line, as on the owner's computer.
    command: String,
    /// The folder, uploaded first with PUT /api/v1/brain/files/<path> (a .tar.gz).
    #[serde(default)]
    input: String,
    /// A computer by name; empty: the freest.
    #[serde(default)]
    node: String,
    /// Minutes before it is stopped (default 60, at most a day).
    #[serde(default)]
    minutes: u32,
}

/// The script the computer runs once, in the background: fetch, run, send back.
fn script(id: &str, token: &str, command: &str, with_input: bool, minutes: u32) -> String {
    let b = |s: &str| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, s.as_bytes());
    format!(
        r#"B=/var/lib/pf-run; [ -w /var/lib ] || B=${{TMPDIR:-/tmp}}/pf-run
D=$B/{id}
R=${{PF_REGISTRY%%,*}}
[ -n "$R" ] || R=$(sed -n 's/^PF_REGISTRY=//p' /etc/default/pf-agent 2>/dev/null | cut -d, -f1)
C="curl -sf --retry 3 -H Authorization:Bearer\ {token}"
CA=${{PF_CA:-/etc/pf/ca.crt}}; [ -f "$CA" ] && C="$C --cacert $CA"
CMD=$(printf %s '{cmd}' | base64 -d)
mkdir -p $D/w; cd $D/w
if [ {with_input} = 1 ]; then eval "$C \"$R/api/v1/run/{id}/in\"" | tar xzf - || {{ echo "could not fetch the folder from $R" > $D/log; eval "$C -X PUT --data-binary @$D/log \"$R/api/v1/run/{id}/out?code=97\""; exit 0; }}; fi
touch $D/start; sleep 1
if [ "$(id -u)" = 0 ] && command -v setpriv >/dev/null; then chown -R 65534:65534 $D/w; AS="setpriv --reuid=65534 --regid=65534 --clear-groups"; else AS=""; fi
HOME=$D/w timeout {minutes}m $AS nice -n 10 sh -c "$CMD" > $D/log 2>&1 < /dev/null; code=$?
find . -type f -newer $D/start ! -name '.pf-*' > $D/changed
cp $D/log .pf-log
echo .pf-log >> $D/changed
tar czf $D/out.tar.gz -T $D/changed 2>/dev/null || tar czf $D/out.tar.gz .pf-log
eval "$C -X PUT --data-binary @$D/out.tar.gz \"$R/api/v1/run/{id}/out?code=$code\""
cd /; rm -rf $D
"#,
        cmd = b(command),
        with_input = if with_input { 1 } else { 0 },
    )
}

/// POST /api/v1/run: starts the program on a computer of the farm.
pub async fn start(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<RunReq>) -> ApiResult<serde_json::Value> {
    let by = compute_caller(&st, &headers)?;
    let (id, node) = start_run(&st, &by, r)?;
    Ok(Json(serde_json::json!({ "id": id, "node": node })))
}

/// A program on the freest computer (or the one named); (run id, computer).
pub fn command_run(st: &AppState, by: &str, command: &str) -> Result<(String, String), AppError> {
    start_run(st, by, RunReq { command: command.into(), input: String::new(), node: String::new(), minutes: 0 })
}

fn start_run(st: &AppState, by: &str, r: RunReq) -> Result<(String, String), AppError> {
    let by = by.to_string();
    if r.command.trim().is_empty() || r.command.len() > 8000 {
        return Err(err(StatusCode::BAD_REQUEST, "the command: up to 8000 characters"));
    }
    let input = if r.input.is_empty() {
        None
    } else {
        let who = if by == "admin" { "admin".to_string() } else { by.trim_start_matches("key:").to_string() };
        let rel = files::safe_rel(&r.input).ok_or_else(|| err(StatusCode::BAD_REQUEST, "input: a path from the files upload"))?;
        let p = files::root(st).join(files::clean_name(&who)).join(rel);
        if !p.is_file() {
            return Err(err(StatusCode::NOT_FOUND, "the uploaded folder is not there: upload it first"));
        }
        Some(p)
    };
    let node_id = if r.node.is_empty() {
        pick(st).ok_or_else(|| err(StatusCode::CONFLICT, "no computer of the farm takes commands right now"))?
    } else {
        let n = resolve_node(st, &r.node);
        st.db.lock().unwrap().list()?.into_iter().find(|x| x.name == n).map(|x| x.node_id).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such computer"))?
    };
    let node_name = st.db.lock().unwrap().by_id(&node_id)?.map(|n| n.name).unwrap_or_default();
    let id = format!("r{}", random_hex(5));
    let token = format!("pfr_{}", random_hex(24));
    let minutes = if r.minutes == 0 { 60 } else { r.minutes.min(1440) };
    let sh = script(&id, &token, &r.command, input.is_some(), minutes);
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, sh.as_bytes());
    // A unit of its own where systemd runs; else a process of its own (a container, a test).
    let command = format!(
        "B=/var/lib/pf-run; [ -w /var/lib ] || B=${{TMPDIR:-/tmp}}/pf-run; mkdir -p $B && printf '%s' '{b64}' | base64 -d > $B/{id}.sh && \
{{ [ \"$(id -u)\" = 0 ] && systemd-run --quiet --unit pf-run-{id} --collect -E PF_REGISTRY=\"$PF_REGISTRY\" -E PF_CA=\"$PF_CA\" sh $B/{id}.sh 2>/dev/null || \
{{ setsid sh $B/{id}.sh > /dev/null 2>&1 < /dev/null & }}; }}; echo started"
    );
    let _ = std::fs::create_dir_all(dir(st, &id));
    runs().lock().unwrap().insert(
        id.clone(),
        Run {
            id: id.clone(),
            by: by.clone(),
            node: node_name.clone(),
            command: r.command.chars().take(300).collect(),
            state: "running".into(),
            code: None,
            started: now(),
            finished: None,
            token_hash: sha256_hex(&token),
            input,
            error: String::new(),
        },
    );
    st.exec_queue.lock().unwrap().entry(node_id).or_default().push(pf_proto::ExecRequest { id: format!("run-start-{id}"), command });
    tracing::info!(%id, %by, node = %node_name, "a program from the owner's computer runs on the farm");
    Ok((id, node_name))
}

/// Where a run is: (state, exit code, computer), for the planner. Its output and files are at
/// /api/v1/run/{id}/result.
pub fn state_of(id: &str) -> Option<(String, Option<i32>, String)> {
    let r = runs().lock().unwrap().get(id).cloned()?;
    Some((r.state, r.code, r.node))
}

fn mine(st: &AppState, headers: &HeaderMap, id: &str) -> Result<Run, AppError> {
    let by = compute_caller(st, headers)?;
    let r = runs().lock().unwrap().get(id).cloned().ok_or_else(|| err(StatusCode::NOT_FOUND, "no such run"))?;
    if r.by != by && by != "admin" {
        return Err(err(StatusCode::NOT_FOUND, "no such run"));
    }
    Ok(r)
}

/// GET /api/v1/run/{id}: where it is.
pub async fn status(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let mut r = mine(&st, &headers, &id)?;
    // The start itself failed on the computer (no base64, no disk…).
    if r.state == "running" {
        if let Some(x) = st.exec_done.lock().unwrap().remove(&format!("run-start-{id}")) {
            if x.code != 0 {
                let mut g = runs().lock().unwrap();
                if let Some(m) = g.get_mut(&id) {
                    m.state = "failed".into();
                    m.error = brain::tail(&x.output, 1500);
                    m.finished = Some(now());
                    r = m.clone();
                }
            }
        }
    }
    let mut v = serde_json::to_value(&r).unwrap_or_default();
    if !r.error.is_empty() {
        v["error"] = serde_json::json!(r.error);
    }
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct OutQ {
    #[serde(default)]
    code: i32,
}

fn by_token(headers: &HeaderMap, id: &str) -> Result<Run, AppError> {
    let t = bearer(headers).unwrap_or("");
    let r = runs().lock().unwrap().get(id).cloned().ok_or_else(|| err(StatusCode::NOT_FOUND, "no such run"))?;
    if !secret_eq(&sha256_hex(t), &r.token_hash) {
        return Err(err(StatusCode::UNAUTHORIZED, "not this run's token"));
    }
    Ok(r)
}

/// GET /api/v1/run/{id}/in: the computer fetches the folder (its run token).
pub async fn input(State(_st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<Response, AppError> {
    let r = by_token(&headers, &id)?;
    let p = r.input.ok_or_else(|| err(StatusCode::NOT_FOUND, "no folder for this run"))?;
    let f = tokio::fs::File::open(&p).await.map_err(anyhow::Error::from)?;
    let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
    Ok(([(axum::http::header::CONTENT_LENGTH, len.to_string())], axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(f))).into_response())
}

/// PUT /api/v1/run/{id}/out?code=N: the computer sends the results (its run token).
pub async fn output(
    State(st): State<Shared>,
    Path(id): Path<String>,
    Query(q): Query<OutQ>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<StatusCode, AppError> {
    let r = by_token(&headers, &id)?;
    if r.state != "running" {
        return Err(err(StatusCode::CONFLICT, "this run has its results already"));
    }
    tokio::fs::create_dir_all(dir(&st, &id)).await.map_err(anyhow::Error::from)?;
    tokio::fs::write(dir(&st, &id).join("out.tar.gz"), &body).await.map_err(anyhow::Error::from)?;
    let mut g = runs().lock().unwrap();
    if let Some(m) = g.get_mut(&id) {
        m.state = if q.code == 0 { "done" } else { "failed" }.into();
        m.code = Some(q.code);
        m.finished = Some(now());
        m.token_hash.clear(); // used once
    }
    tracing::info!(%id, code = q.code, size = body.len(), "a program's results came back from the farm's computer");
    Ok(StatusCode::NO_CONTENT)
}

/// GET /api/v1/run/{id}/result: the made and changed files (tar.gz, with .pf-log: the output).
pub async fn result(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<Response, AppError> {
    let r = mine(&st, &headers, &id)?;
    if r.state == "running" {
        return Err(err(StatusCode::CONFLICT, "still running"));
    }
    let p = dir(&st, &id).join("out.tar.gz");
    let f = tokio::fs::File::open(&p).await.map_err(|_| err(StatusCode::NOT_FOUND, "no results (the start failed?)"))?;
    let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
    Ok(([(axum::http::header::CONTENT_LENGTH, len.to_string())], axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(f))).into_response())
}

/// DELETE /api/v1/run/{id}: stop it on the computer.
pub async fn stop(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    let r = mine(&st, &headers, &id)?;
    if let Some(node_id) = st.db.lock().unwrap().list()?.into_iter().find(|n| n.name == r.node).map(|n| n.node_id) {
        st.exec_queue.lock().unwrap().entry(node_id).or_default().push(pf_proto::ExecRequest {
            id: format!("run-stop-{id}"),
            command: format!("systemctl stop pf-run-{id} 2>/dev/null; pkill -f pf-run/{id} ; true"),
        });
    }
    if let Some(m) = runs().lock().unwrap().get_mut(&id) {
        if m.state == "running" {
            m.state = "failed".into();
            m.error = "stopped".into();
            m.finished = Some(now());
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_carries_the_command_safely() {
        let s = script("rabc", "pfr_x", "echo 'a\"b' $HOME; rm -rf ~", true, 5);
        assert!(!s.contains("rm -rf ~"), "the command travels in base64");
        assert!(s.contains("timeout 5m") && s.contains("/api/v1/run/rabc/out?code=$code"));
    }
}
