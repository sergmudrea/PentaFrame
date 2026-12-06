//! Programs in windows: long-running programs (nmap, tshark, a shell, a build...)
//! started on any farm computer, each in its own tmux session on that computer.
//! The farm finds them again by asking every computer (they outlive the panel and
//! the registry), shows where each runs, its screen, and takes keystrokes for it.
//! The panel, the AI (program_* tools) and the Telegram bot use the same functions.

use crate::*;
use serde::Serialize;

/// tmux on the computer (installed on first use; Debian or Alpine).
const PREP: &str = "command -v tmux >/dev/null 2>&1 || { (apt-get install -y -qq tmux || (apt-get update -qq && apt-get install -y -qq tmux) || apk add -q tmux) >/dev/null 2>&1; }; command -v tmux >/dev/null 2>&1 || { echo 'tmux could not be installed'; exit 3; }";

#[derive(Serialize, Clone, Debug)]
pub struct Session {
    pub id: String,
    /// Farm node it runs on ("" = this computer, a farm without nodes).
    pub node: String,
    pub command: String,
    pub title: String,
    pub started: u64,
    /// The program has ended (the window stays with a shell in it).
    pub finished: bool,
}

/// Systems a program can run in (a container on that computer, with its network).
pub const DISTROS: &[(&str, &str)] = &[
    ("kali", "docker.io/kalilinux/kali-rolling:latest"),
    ("ubuntu", "docker.io/library/ubuntu:24.04"),
    ("debian", "docker.io/library/debian:trixie"),
    ("fedora", "docker.io/library/fedora:latest"),
    ("arch", "docker.io/library/archlinux:latest"),
    ("alpine", "docker.io/library/alpine:latest"),
];

/// The command wrapped to run inside a distro container: k3s's containerd, else Docker or Podman.
/// Its home (/root) is kept on the computer in /var/lib/pf-distro/<name>, so installed
/// tools and files are there next time.
fn in_distro(distro: &str, id: &str, command: &str) -> Result<String, String> {
    let Some((name, image)) = DISTROS.iter().find(|d| d.0 == distro) else {
        return Err(format!("unknown system {distro}: {}", DISTROS.iter().map(|d| d.0).collect::<Vec<_>>().join(", ")));
    };
    let shell = if *name == "alpine" { "sh" } else { "bash" };
    let cmd = if command.trim().is_empty() { format!("{shell} -l") } else { command.to_string() };
    let q = brain::sh_quote(&cmd);
    let home = format!("/var/lib/pf-distro/{name}");
    Ok(format!(
        "mkdir -p {home}; if command -v k3s >/dev/null; then echo 'getting {name}…'; k3s ctr image pull {image} >/dev/null && \
k3s ctr run --rm -t --net-host --privileged --mount type=bind,src={home},dst=/root,options=rbind:rw {image} {id}-c {shell} -lc {q}; \
elif command -v docker >/dev/null; then docker run --rm -it --network host --privileged -v {home}:/root {image} {shell} -lc {q}; \
elif command -v podman >/dev/null; then podman run --rm -it --network host --privileged -v {home}:/root {image} {shell} -lc {q}; \
else echo 'no container runtime here (k3s, docker or podman)'; fi"
    ))
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 9 && id.starts_with("pf-") && id[3..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Where sessions live: the farm's active Linux nodes, or this computer alone.
fn places(st: &AppState) -> Vec<Option<String>> {
    if st.cfg.standalone || st.kube.dry_run() {
        return vec![None];
    }
    let nodes: Vec<Option<String>> = st
        .db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.status == NodeStatus::Active && n.host.is_none())
        .map(|n| Some(n.name))
        .collect();
    if nodes.is_empty() {
        vec![None]
    } else {
        nodes
    }
}

fn node_arg(node: &str) -> Option<&str> {
    (!node.is_empty() && node != "-").then_some(node)
}

/// The control node a program goes to when none is named.
pub fn default_node(st: &AppState) -> String {
    let list = st.db.lock().unwrap().list().unwrap_or_default();
    if st.cfg.standalone || st.kube.dry_run() {
        return String::new();
    }
    list.iter()
        .find(|n| n.status == NodeStatus::Active && n.control_actual && n.host.is_none())
        .or_else(|| list.iter().find(|n| n.status == NodeStatus::Active && n.host.is_none()))
        .map(|n| n.name.clone())
        .unwrap_or_default()
}

/// `distro` empty: on the computer itself; else inside that system (kali, ubuntu...).
pub async fn start_in(st: &AppState, node: &str, distro: &str, command: &str, title: &str) -> Result<Session, String> {
    let command = command.trim();
    if (command.is_empty() && distro.is_empty()) || command.len() > 4000 {
        return Err("give a command (up to 4000 characters)".into());
    }
    let node = if node.is_empty() { default_node(st) } else { node.to_string() };
    let id = format!("pf-{}", random_hex(3));
    let title = if !title.trim().is_empty() {
        title.trim().chars().take(60).collect()
    } else if !distro.is_empty() {
        format!("{distro}: {}", command.split_whitespace().next().unwrap_or("shell"))
    } else {
        command.split_whitespace().next().unwrap_or("program").to_string()
    };
    let shown = if distro.is_empty() { command.to_string() } else { format!("[{distro}] {}", if command.is_empty() { "shell" } else { command }) };
    let run = if distro.is_empty() { command.to_string() } else { in_distro(distro, &id, command)? };
    let now = now();
    // The window keeps a shell after the program ends, so its output stays and you can go on.
    let inner = format!("{run}; e=$?; tmux set-option -t {id} @pf_done 1 2>/dev/null; echo; echo \"[program finished, exit $e]\"; exec bash -l");
    let script = format!(
        "{PREP}; tmux new-session -d -s {id} -x 220 -y 50 -- bash -lc {inner} && tmux set-option -t {id} @pf_cmd {cmd} && tmux set-option -t {id} @pf_title {title} && tmux set-option -t {id} @pf_started {now} && tmux set-option -t {id} history-limit 20000 >/dev/null && echo started",
        inner = brain::sh_quote(&inner),
        cmd = brain::sh_quote(&shown),
        title = brain::sh_quote(&title),
    );
    let (code, out) = brain_exec(st, node_arg(&node), &script, None).await;
    if code != 0 {
        return Err(format!("could not start on {}: {}", if node.is_empty() { "this computer" } else { &node }, brain::tail(&out, 500)));
    }
    tracing::info!(%id, node = %node, command, distro, "program started in a window");
    Ok(Session { id, node, command: shown, title, started: now, finished: false })
}

/// Every program window on every computer of the farm.
pub async fn list(st: &AppState) -> Vec<Session> {
    // tmux shows control characters as "_", so the fields are split by a printable mark.
    let script = "tmux ls -F '#{session_name}|~|#{@pf_started}|~|#{@pf_done}|~|#{@pf_title}|~|#{@pf_cmd}' 2>/dev/null | grep '^pf-' || true";
    let jobs = places(st).into_iter().map(|node| async move {
        let (_, out) = brain_exec(st, node.as_deref(), script, None).await;
        out.lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.splitn(5, "|~|").collect();
                (f.len() == 5 && valid_id(f[0])).then(|| Session {
                    id: f[0].to_string(),
                    node: node.clone().unwrap_or_default(),
                    started: f[1].parse().unwrap_or(0),
                    finished: f[2] == "1",
                    title: f[3].to_string(),
                    command: f[4].to_string(),
                })
            })
            .collect::<Vec<_>>()
    });
    let mut all: Vec<Session> = futures_util::future::join_all(jobs).await.into_iter().flatten().collect();
    all.sort_by_key(|s| std::cmp::Reverse(s.started));
    all
}

/// The window's screen and recent history.
pub async fn read(st: &AppState, node: &str, id: &str, lines: u32) -> Result<String, String> {
    if !valid_id(id) {
        return Err("bad window id".into());
    }
    let (code, out) = brain_exec(st, node_arg(node), &format!("tmux capture-pane -p -J -t {id} -S -{}", lines.clamp(10, 5000)), None).await;
    if code != 0 {
        return Err(format!("no such window: {}", brain::tail(&out, 300)));
    }
    Ok(out.trim_end().to_string())
}

/// Keys the panel's buttons send (tmux names).
const KEYS: &[&str] = &["Enter", "C-c", "C-d", "C-z", "C-l", "Tab", "Escape", "Up", "Down", "Left", "Right", "PageUp", "PageDown", "q", "y", "n"];

/// Types text into the window (Enter after it unless `enter` is false), or presses a key.
pub async fn send(st: &AppState, node: &str, id: &str, text: &str, key: &str, enter: bool) -> Result<(), String> {
    if !valid_id(id) {
        return Err("bad window id".into());
    }
    let mut script = String::new();
    if !text.is_empty() {
        script.push_str(&format!("tmux send-keys -t {id} -l -- {}", brain::sh_quote(text)));
        if enter {
            script.push_str(&format!(" && tmux send-keys -t {id} Enter"));
        }
    }
    if !key.is_empty() {
        if !KEYS.contains(&key) {
            return Err(format!("unknown key {key}"));
        }
        if !script.is_empty() {
            script.push_str(" && ");
        }
        script.push_str(&format!("tmux send-keys -t {id} {key}"));
    }
    if script.is_empty() {
        return Ok(());
    }
    let (code, out) = brain_exec(st, node_arg(node), &script, None).await;
    if code != 0 {
        return Err(brain::tail(&out, 300));
    }
    Ok(())
}

pub async fn stop(st: &AppState, node: &str, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("bad window id".into());
    }
    let (code, out) = brain_exec(st, node_arg(node), &format!("tmux kill-session -t {id}"), None).await;
    if code != 0 {
        return Err(brain::tail(&out, 300));
    }
    tracing::info!(%id, node, "program window closed");
    Ok(())
}

// ---------- API ----------

#[derive(Deserialize)]
pub struct StartReq {
    #[serde(default)]
    node: String,
    #[serde(default)]
    distro: String,
    #[serde(default)]
    command: String,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize)]
pub struct ReadQuery {
    #[serde(default = "default_lines")]
    lines: u32,
}
fn default_lines() -> u32 {
    400
}

#[derive(Deserialize)]
pub struct InputReq {
    #[serde(default)]
    text: String,
    #[serde(default)]
    key: String,
    #[serde(default = "yes")]
    enter: bool,
}
fn yes() -> bool {
    true
}

fn bad(e: String) -> AppError {
    AppError(StatusCode::BAD_REQUEST, e)
}

pub async fn api_list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let nodes: Vec<String> = places(&st).into_iter().flatten().collect();
    Ok(Json(serde_json::json!({ "sessions": list(&st).await, "nodes": nodes, "default_node": default_node(&st) })))
}

pub async fn api_start(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<StartReq>) -> ApiResult<Session> {
    require_admin(&st, &headers)?;
    start_in(&st, &r.node, &r.distro, &r.command, &r.title).await.map(Json).map_err(bad)
}

pub async fn api_read(
    State(st): State<Shared>,
    Path((node, id)): Path<(String, String)>,
    Query(q): Query<ReadQuery>,
    headers: HeaderMap,
) -> Result<String, AppError> {
    require_admin(&st, &headers)?;
    read(&st, &node, &id, q.lines).await.map_err(bad)
}

pub async fn api_input(
    State(st): State<Shared>,
    Path((node, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(r): Json<InputReq>,
) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    send(&st, &node, &id, &r.text, &r.key, r.enter).await.map_err(bad)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn api_stop(State(st): State<Shared>, Path((node, id)): Path<(String, String)>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    stop(&st, &node, &id).await.map_err(bad)?;
    Ok(StatusCode::NO_CONTENT)
}
