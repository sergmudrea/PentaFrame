//! Programs in windows: long-running programs (nmap, tshark, a shell, a build...)
//! started on any farm computer, each in its own tmux session on that computer.
//! The farm finds them again by asking every computer (they outlive the panel and
//! the registry), shows where each runs, its screen, and takes keystrokes for it.
//! The panel, the AI (program_* tools) and the Telegram bot use the same functions.

use crate::*;
use serde::Serialize;

/// tmux on the computer (installed on first use; Debian or Alpine).
/// The commands run as a short-lived systemd unit, and systemd ends every process of a
/// unit when it finishes — the tmux server too. A scope of its own keeps the window alive.
const KEEP: &str = "S=''; [ \"$(id -u)\" = 0 ] && [ -d /run/systemd/system ] && command -v systemd-run >/dev/null && ! tmux ls >/dev/null 2>&1 && S=\"systemd-run --quiet --scope --unit=pf-windows-$$ --\"; $S ";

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
    ("parrot", "docker.io/parrotsec/security:latest"),
    ("ubuntu", "docker.io/library/ubuntu:24.04"),
    ("debian", "docker.io/library/debian:trixie"),
    ("fedora", "docker.io/library/fedora:latest"),
    ("arch", "docker.io/library/archlinux:latest"),
    ("alpine", "docker.io/library/alpine:latest"),
];

/// The command wrapped to run inside a distro container: k3s's containerd, else Docker or Podman.
/// Its home (/root) is kept on the computer in /var/lib/pf-distro/<name>, so installed
/// tools and files are there next time.
/// Pentest systems: they go out through the pentest VPN point when it is on.
pub const PENTEST_DISTROS: &[&str] = &["kali", "parrot"];

fn in_distro(distro: &str, id: &str, command: &str, via_vpn: bool) -> Result<String, String> {
    let Some((name, image)) = DISTROS.iter().find(|d| d.0 == distro) else {
        return Err(format!("unknown system {distro}: {}", DISTROS.iter().map(|d| d.0).collect::<Vec<_>>().join(", ")));
    };
    let shell = if *name == "alpine" { "sh" } else { "bash" };
    let cmd = if command.trim().is_empty() { format!("{shell} -l") } else { command.to_string() };
    let q = brain::sh_quote(&cmd);
    let home = format!("/var/lib/pf-distro/{name}");
    if via_vpn {
        // Inside the pentest VPN's own network namespace: no other way out, so if the
        // tunnel falls the system is cut off instead of leaking the real address.
        let ns = format!("/var/run/netns/{}", crate::vpn::NETNS);
        return Ok(format!(
            "mkdir -p {home}; [ -e {ns} ] || {{ echo 'the pentest VPN is down: {name} does not start without it (Options / Access → outside VPN)'; exit 1; }}; \
if command -v k3s >/dev/null; then echo 'getting {name}… (through the pentest VPN)'; k3s ctr image pull {image} >/dev/null && \
k3s ctr run --rm -t --with-ns network:{ns} --privileged --mount type=bind,src={home},dst=/root,options=rbind:rw \
--mount type=bind,src=/etc/netns/{n}/resolv.conf,dst=/etc/resolv.conf,options=rbind:ro {image} {id}-c {shell} -lc {q}; \
elif command -v podman >/dev/null; then podman run --rm -it --network ns:{ns} --privileged -v {home}:/root -v /etc/netns/{n}/resolv.conf:/etc/resolv.conf:ro {image} {shell} -lc {q}; \
else echo 'the pentest VPN needs k3s or podman here (Docker cannot join a network namespace)'; fi",
            n = crate::vpn::NETNS
        ));
    }
    Ok(format!(
        "mkdir -p {home}; if command -v k3s >/dev/null; then echo 'getting {name}…'; k3s ctr image pull {image} >/dev/null && \
k3s ctr run --rm -t --net-host --privileged --mount type=bind,src={home},dst=/root,options=rbind:rw {image} {id}-c {shell} -lc {q}; \
elif command -v docker >/dev/null; then docker run --rm -it --network host --privileged -v {home}:/root {image} {shell} -lc {q}; \
elif command -v podman >/dev/null; then podman run --rm -it --network host --privileged -v {home}:/root {image} {shell} -lc {q}; \
else echo 'no container runtime here (k3s, docker or podman)'; fi"
    ))
}

// ---------- Windows computers in full mode (the plugin with PF_FULL=1) ----------
// No tmux there: each window is a folder in C:\ProgramData\Pentaframe\sessions\<id> with the
// command, its output (out.log) and, for a PowerShell console, the lines typed into it (in.txt).
// The farm reaches it through the agent (host_exec); commands arrive base64-encoded.

const WIN_ROOT: &str = "C:\\ProgramData\\Pentaframe\\sessions";

/// Is `node` a Windows computer that takes the farm's commands?
pub fn win_host(st: &AppState, node: &str) -> bool {
    if node.is_empty() || node == "-" {
        return false;
    }
    let name = resolve_node(st, node);
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    rows.iter()
        .find(|n| n.name == name && n.host.is_some())
        .is_some_and(|n| n.passport.os == "windows" && st.live.lock().unwrap().get(&n.node_id).is_some_and(|l| l.1))
}

fn b64(s: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(s.as_bytes())
}

/// PowerShell that decodes a base64 string into a variable.
fn ps_text(var: &str, s: &str) -> String {
    format!("${var}=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{}'));", b64(s))
}

fn win_start_script(id: &str, command: &str, title: &str, screen: bool, now: u64) -> String {
    let d = format!("{WIN_ROOT}\\{id}");
    // An empty command: an interactive PowerShell console fed line by line from in.txt.
    let body = if command.trim().is_empty() {
        format!(
            "$d='{d}'; $pos=0; 'PowerShell {id}: введите команду внизу окна / type a command below' | Out-File -Append \"$d\\out.log\" -Encoding utf8\n\
while (-not (Test-Path \"$d\\stop\")) {{\n\
  if (Test-Path \"$d\\in.txt\") {{ $l = @(Get-Content \"$d\\in.txt\" -Encoding utf8)\n\
    for ($i = $pos; $i -lt $l.Count; $i++) {{ \"PS $((Get-Location).Path)> $($l[$i])\" | Out-File -Append \"$d\\out.log\" -Encoding utf8\n\
      try {{ Invoke-Expression $l[$i] *>&1 | Out-String -Width 200 | Out-File -Append \"$d\\out.log\" -Encoding utf8 }} catch {{ $_ | Out-String | Out-File -Append \"$d\\out.log\" -Encoding utf8 }} }}\n\
    $pos = $l.Count }}\n\
  Start-Sleep -Milliseconds 400 }}\n"
        )
    } else {
        format!(
            "$d='{d}'\n& {{\n{command}\n}} *>&1 | Out-String -Stream -Width 200 | Out-File -Append \"$d\\out.log\" -Encoding utf8\n\
\"`n[program finished, exit $LASTEXITCODE]\" | Out-File -Append \"$d\\out.log\" -Encoding utf8\nNew-Item -ItemType File \"$d\\done\" -Force | Out-Null\n"
        )
    };
    let launch = if screen {
        // On the desktop of whoever is logged on: a one-off task in their session.
        format!(
            "$u=(Get-CimInstance Win32_ComputerSystem).UserName; if (-not $u) {{ 'nobody is logged on to this computer: a window cannot be shown'; exit 3 }}\n\
$a=New-ScheduledTaskAction -Execute 'powershell.exe' -Argument \"-NoProfile -ExecutionPolicy Bypass -WindowStyle Minimized -File `\"$d\\cmd.ps1`\"\"\n\
$p=New-ScheduledTaskPrincipal -UserId $u -LogonType Interactive -RunLevel Highest\n\
Register-ScheduledTask -TaskName 'PF-{id}' -Action $a -Principal $p -Force | Out-Null; Start-ScheduledTask -TaskName 'PF-{id}'; $procid=0\n"
        )
    } else {
        "$procid=(Start-Process powershell.exe -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',\"$d\\cmd.ps1\" -WindowStyle Hidden -PassThru).Id\n".to_string()
    };
    format!(
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $d='{d}'; New-Item -ItemType Directory -Force $d | Out-Null\n{}{}{}\
Set-Content \"$d\\cmd.ps1\" $body -Encoding UTF8\n{launch}\
@{{id='{id}'; title=$title; cmd=$cmd; pid=$procid; started={now}; screen=${screen}}} | ConvertTo-Json | Set-Content \"$d\\meta.json\" -Encoding UTF8\n'started'",
        ps_text("body", &body),
        ps_text("title", title),
        ps_text("cmd", if command.trim().is_empty() { "PowerShell" } else { command }),
    )
}

const WIN_LIST: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-ChildItem 'C:\\ProgramData\\Pentaframe\\sessions' -Directory -EA 0 | ForEach-Object { $m = Get-Content \"$($_.FullName)\\meta.json\" -Raw -EA 0 | ConvertFrom-Json; if ($m) { $alive = $m.pid -and (Get-Process -Id $m.pid -EA 0); $done = (Test-Path \"$($_.FullName)\\done\") -or (-not $m.screen -and -not $alive); $t = if ($m.screen) { \"$($m.title) (на экране)\" } else { $m.title }; \"$($m.id)|~|$($m.started)|~|$(if ($done) {1} else {0})|~|$t|~|$($m.cmd -replace '\\r?\\n',' ')\" } }";

async fn win_list(st: &AppState, node: &str) -> Vec<Session> {
    let (_, out) = brain_exec(st, Some(node), WIN_LIST, None).await;
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.trim().splitn(5, "|~|").collect();
            (f.len() == 5 && valid_id(f[0])).then(|| Session {
                id: f[0].to_string(),
                node: node.to_string(),
                started: f[1].parse().unwrap_or(0),
                finished: f[2] == "1",
                title: f[3].to_string(),
                command: f[4].to_string(),
            })
        })
        .collect()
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
    if nodes.is_empty() && win_places(st).is_empty() {
        vec![None]
    } else {
        nodes
    }
}

/// Windows computers in full mode, where windows also live.
fn win_places(st: &AppState) -> Vec<String> {
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let live = st.live.lock().unwrap();
    rows.into_iter()
        .filter(|n| n.status == NodeStatus::Active && n.host.is_some() && n.passport.os == "windows" && live.get(&n.node_id).is_some_and(|l| l.1))
        .map(|n| n.name)
        .collect()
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
    // A farm command with no computer named goes to the main computer while it has room;
    // when it is busy (little free memory or every core loaded) to the freest working computer.
    let up: Vec<_> = list.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none() && !n.asleep).collect();
    let roomy = |n: &&&crate::db::NodeRow| n.mem_available_mb.unwrap_or(u64::MAX) >= 512 && n.load1.unwrap_or(0.0) < n.passport.cpu_threads.max(1) as f64;
    up.iter()
        .find(|n| n.control_actual && roomy(n))
        .or_else(|| up.iter().filter(roomy).max_by_key(|n| n.mem_available_mb.unwrap_or(0)))
        .or_else(|| up.iter().find(|n| n.control_actual))
        .or_else(|| up.first())
        .map(|n| n.name.clone())
        .unwrap_or_default()
}

/// `distro` empty: on the computer itself; else inside that system (kali, ubuntu...).
pub async fn start_in(st: &AppState, node: &str, distro: &str, command: &str, title: &str) -> Result<Session, String> {
    let command = command.trim();
    if (command.is_empty() && distro.is_empty() && !win_host(st, node)) || command.len() > 4000 {
        return Err("give a command (up to 4000 characters)".into());
    }
    // Kali/Parrot with the pentest VPN on: only on the computer that holds the VPN point.
    let pentest_vpn = st.settings.read().unwrap().vpn.pentest.clone().filter(|_| PENTEST_DISTROS.contains(&distro));
    let node = match (&pentest_vpn, node.is_empty()) {
        (Some(p), true) => p.node.clone(),
        (Some(p), false) if crate::resolve_node(st, node) != p.node => {
            return Err(format!("the pentest VPN is on: {distro} runs on {} (it holds the VPN point), not on {node}", p.node));
        }
        (_, true) => default_node(st),
        _ => node.to_string(),
    };
    let id = format!("pf-{}", random_hex(3));
    let title = if !title.trim().is_empty() {
        title.trim().chars().take(60).collect()
    } else if !distro.is_empty() {
        format!("{distro}: {}", command.split_whitespace().next().unwrap_or("shell"))
    } else {
        command.split_whitespace().next().unwrap_or("program").to_string()
    };
    if win_host(st, &node) {
        // Windows: "" in the background (output kept), "screen" on the logged-on user's desktop.
        if !distro.is_empty() && distro != "screen" && distro != "windows" {
            return Err(format!("{node} is a Windows computer: Linux systems ({distro}) run on the farm's Linux computers"));
        }
        let screen = distro == "screen";
        let now = now();
        let (code, out) = brain_exec(st, Some(&node), &win_start_script(&id, command, &title, screen, now), None).await;
        if code != 0 || !out.contains("started") {
            return Err(format!("could not start on {node}: {}", brain::tail(&out, 500)));
        }
        let shown = if command.is_empty() { "PowerShell".to_string() } else { command.to_string() };
        return Ok(Session {
            id, node, command: shown, title: if screen { format!("{title} (на экране)") } else { title }, started: now, finished: false
        });
    }
    let shown = if distro.is_empty() { command.to_string() } else { format!("[{distro}] {}", if command.is_empty() { "shell" } else { command }) };
    let run = if distro.is_empty() { command.to_string() } else { in_distro(distro, &id, command, pentest_vpn.is_some())? };
    let now = now();
    // The window keeps a shell after the program ends, so its output stays and you can go on.
    let inner = format!("{run}; e=$?; tmux set-option -t {id} @pf_done 1 2>/dev/null; echo; echo \"[program finished, exit $e]\"; exec bash -l");
    let script = format!(
        "{PREP}; {KEEP}tmux new-session -d -s {id} -x 220 -y 50 -- bash -lc {inner} && tmux set-option -t {id} @pf_cmd {cmd} && tmux set-option -t {id} @pf_title {title} && tmux set-option -t {id} @pf_started {now} && tmux set-option -t {id} history-limit 20000 >/dev/null && echo started",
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
        let (_, out) = match node.as_deref() {
            None => brain::run_quiet(script, 10).await,
            Some(n) => brain_exec(st, Some(n), script, None).await,
        };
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
    let win = win_places(st);
    for w in futures_util::future::join_all(win.iter().map(|n| win_list(st, n))).await {
        all.extend(w);
    }
    all.sort_by_key(|s| std::cmp::Reverse(s.started));
    all
}

/// The window's screen and recent history.
pub async fn read(st: &AppState, node: &str, id: &str, lines: u32) -> Result<String, String> {
    if !valid_id(id) {
        return Err("bad window id".into());
    }
    let script = if win_host(st, node) {
        format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $d='{WIN_ROOT}\\{id}'; if (-not (Test-Path $d)) {{ 'no such window'; exit 1 }}; Get-Content \"$d\\out.log\" -Tail {} -Encoding utf8 -EA 0", lines.clamp(10, 5000))
    } else {
        format!("tmux capture-pane -p -J -t {id} -S -{}", lines.clamp(10, 5000))
    };
    let (code, out) = brain_exec(st, node_arg(node), &script, None).await;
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
    if win_host(st, node) {
        if !key.is_empty() && key != "Enter" {
            return Err("Windows windows take typed lines only (a PowerShell console); stop a program with ✕".into());
        }
        if text.is_empty() {
            return Ok(());
        }
        let script = format!(
            "$d='{WIN_ROOT}\\{id}'; if (-not (Test-Path \"$d\\cmd.ps1\")) {{ 'no such window'; exit 1 }}; {} Add-Content \"$d\\in.txt\" $t -Encoding utf8; 'ok'",
            ps_text("t", text)
        );
        let (code, out) = brain_exec(st, Some(node), &script, None).await;
        return if code == 0 { Ok(()) } else { Err(brain::tail(&out, 300).to_string()) };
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
    let script = if win_host(st, node) {
        format!(
            "$d='{WIN_ROOT}\\{id}'; New-Item -ItemType File \"$d\\stop\" -Force -EA 0 | Out-Null; $m = Get-Content \"$d\\meta.json\" -Raw -EA 0 | ConvertFrom-Json; if ($m -and $m.pid) {{ taskkill /T /F /PID $m.pid 2>&1 | Out-Null }}; Unregister-ScheduledTask -TaskName 'PF-{id}' -Confirm:$false -EA 0; Start-Sleep 1; Remove-Item -Recurse -Force $d -EA 0; 'closed'"
        )
    } else {
        format!("tmux kill-session -t {id}")
    };
    let (code, out) = brain_exec(st, node_arg(node), &script, None).await;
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
    let mut nodes: Vec<String> = places(&st).into_iter().flatten().collect();
    let win = win_places(&st);
    nodes.extend(win.iter().cloned());
    Ok(Json(serde_json::json!({ "sessions": list(&st).await, "nodes": nodes, "windows": win, "default_node": default_node(&st) })))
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

#[cfg(test)]
mod win_tests {
    use super::*;
    #[test]
    fn windows_scripts_carry_the_command_safely() {
        let s = win_start_script("pf-abc123", "nmap -sV 'x' \"y\" $env:X", "nmap", false, 1);
        assert!(!s.contains("nmap -sV"), "the command travels base64-encoded");
        assert!(s.contains("Start-Process powershell.exe"));
        let g = win_start_script("pf-abc123", "notepad", "n", true, 1);
        assert!(g.contains("LogonType Interactive"));
        if std::env::var("PF_SHOW").is_ok() {
            println!("{s}\n----\n{g}\n----\n{}", win_start_script("pf-abc123", "", "ps", false, 1));
        }
    }
}
