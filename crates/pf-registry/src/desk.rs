//! The desk module (Options → Modules → "Desk", off until switched on): the farm's
//! computers as one desk.
//!
//! * **Remote**: a phone (or any browser) as the touchpad and keyboard of a farm computer.
//! * **One mouse and keyboard**: a computer's mouse walks off the edge of its screen onto the
//!   next computer of a row (Scroll Lock jumps to the next one).
//! * **Screen**: a computer's desktop (X11) in the browser, with a password.
//! * **Files**: a file or folder straight from one computer to another, in parallel, sealed.
//! * **Terminal**: a shell on a computer, in the console's windows.
//!
//! Input travels on the desk lane (pf-desk: UDP, sealed with the farm's desk key, see
//! `pf_desk::lane`); every computer that takes input runs `pf-agent desk serve`. The key is
//! made once, kept in the settings and written to /etc/pf-desk/key (0600) on the computers.

use crate::*;
use pf_desk::lane::{Event, Sender};
use serde::{Deserialize, Serialize};
use std::net::UdpSocket;
use std::sync::Mutex;

pub const LANE_PORT: u16 = 51850;
pub const SCREEN_PORT: u16 = 6090;
pub const FILES_PORT: u16 = 51860;

/// The desk key (made on first use).
fn key(st: &AppState) -> Result<String, AppError> {
    let k = st.settings.read().unwrap().desk_key.clone();
    if !k.is_empty() {
        return Ok(k);
    }
    let mut s = st.settings.read().unwrap().clone();
    s.desk_key = pf_desk::lane::new_key();
    let k = s.desk_key.clone();
    st.save_settings(s)?;
    Ok(k)
}

fn key_bytes(st: &AppState) -> Result<[u8; 32], AppError> {
    pf_desk::lane::parse_key(&key(st)?).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &format!("{e:#}")))
}

/// The farm's address of a computer.
fn ip_of(st: &AppState, node: &str) -> Result<String, AppError> {
    let rows = st.db.lock().unwrap().list()?;
    rows.iter()
        .find(|n| n.name == node)
        .and_then(|n| n.last_ip.clone().or_else(|| n.address.clone()))
        .ok_or_else(|| err(StatusCode::NOT_FOUND, &format!("no address known for {node}")))
}

fn node_arg(st: &AppState, node: &str) -> Result<String, AppError> {
    let n = brainwork::resolve_node(st, node.trim());
    if n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') {
        return Err(err(StatusCode::BAD_REQUEST, "name a farm computer"));
    }
    Ok(n)
}

/// Writes the key (from stdin) and the agent's place; every desk script starts with this.
const PRELUDE: &str = r#"set -e
install -d -m 700 /etc/pf-desk
(umask 077; IFS= read -r K; printf '%s\n' "$K" > /etc/pf-desk/key)
A=$(command -v pf-agent || echo /usr/local/bin/pf-agent)
"$A" desk size >/dev/null 2>&1 || { echo "OLD_AGENT: this computer's pf-agent has no desk yet: /update the farm"; exit 3; }
"#;

const SERVE: &str = r#"modprobe uinput 2>/dev/null || true
if ! systemctl is-active -q pf-desk-serve; then
  systemctl reset-failed pf-desk-serve 2>/dev/null || true
  systemd-run --quiet --unit pf-desk-serve --collect -p Restart=on-failure "$A" desk serve --bind 0.0.0.0:51850 --key-file /etc/pf-desk/key
fi
echo "SIZE $("$A" desk size)"
"#;

async fn run_on(st: &AppState, node: &str, script: &str, stdin: Option<&str>, secs: u64) -> Result<String, AppError> {
    let (code, out) = st.kube.exec_on_node(node, script, stdin, secs).await.map_err(|e| err(StatusCode::BAD_GATEWAY, &format!("{node}: {e:#}")))?;
    if code != 0 {
        let line = out
            .lines()
            .find(|l| l.starts_with("OLD_AGENT") || l.starts_with("NO_DESKTOP") || l.starts_with("WAYLAND"))
            .map(|l| l.split_once(": ").map(|x| x.1).unwrap_or(l).to_string());
        return Err(err(StatusCode::BAD_GATEWAY, &line.unwrap_or_else(|| format!("{node}: {}", brain::tail(&out, 600)))));
    }
    Ok(out)
}

/// Makes sure a computer takes input; its screen size ("none" without a screen).
async fn ensure_serve(st: &AppState, node: &str) -> Result<String, AppError> {
    let k = key(st)?;
    let out = run_on(st, node, &format!("{PRELUDE}{SERVE}"), Some(&format!("{k}\n")), 120).await?;
    let size = out.lines().find_map(|l| l.strip_prefix("SIZE ")).unwrap_or("none").trim().to_string();
    SERVING.lock().unwrap().insert(node.to_string(), size.clone());
    Ok(size)
}

/// Computers known to take input (since this registry started) and their screen sizes.
static SERVING: Mutex<std::collections::BTreeMap<String, String>> = Mutex::new(std::collections::BTreeMap::new());
/// The registry's own sender on the lane (the remote).
static LANE: Mutex<Option<(Sender, UdpSocket)>> = Mutex::new(None);

fn send(st: &AppState, to: &str, events: &[Event]) -> Result<(), AppError> {
    let k = key_bytes(st)?;
    let mut lane = LANE.lock().unwrap();
    if lane.is_none() {
        let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;
        *lane = Some((Sender::new(&k), sock));
    }
    let (tx, sock) = lane.as_mut().unwrap();
    let must = events.iter().any(Event::must_arrive);
    for p in tx.seal_all(events) {
        for _ in 0..if must { 3 } else { 1 } {
            let _ = sock.send_to(&p, to);
        }
    }
    Ok(())
}

fn off(st: &AppState) -> Result<(), AppError> {
    if !modules::on(st, "desk") {
        return Err(err(StatusCode::NOT_FOUND, &modules::off_text("desk", false)));
    }
    Ok(())
}

// ---------- the panel's API ----------

pub async fn status(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    off(&st)?;
    let rows = st.db.lock().unwrap().list()?;
    let serving = SERVING.lock().unwrap().clone();
    let nodes: Vec<_> = rows
        .iter()
        .filter(|n| n.status == NodeStatus::Active && n.host.is_none())
        .map(|n| serde_json::json!({ "name": n.name, "size": serving.get(&n.name), "ip": n.last_ip.clone().or_else(|| n.address.clone()) }))
        .collect();
    let s = st.settings.read().unwrap();
    Ok(Json(serde_json::json!({ "nodes": nodes, "share": s.desk_share, "screens": s.desk_screens.keys().collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
pub struct InputReq {
    #[serde(default)]
    events: Vec<Event>,
    /// Typed as key presses (US layout).
    #[serde(default)]
    text: String,
    /// "ctrl+alt+t", "enter"...
    #[serde(default)]
    combo: String,
}

/// The remote: events, text or a key combination for a computer.
pub async fn input(State(st): State<Shared>, Path(node): Path<String>, headers: HeaderMap, Json(r): Json<InputReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    off(&st)?;
    let node = node_arg(&st, &node)?;
    let mut events = r.events;
    if events.len() > 2000 || r.text.chars().count() > 4000 {
        return Err(err(StatusCode::BAD_REQUEST, "too much at once"));
    }
    let (typed, skipped) = pf_desk::keys::type_text(&r.text);
    events.extend(typed);
    if !r.combo.is_empty() {
        events.extend(pf_desk::keys::combo(&r.combo).ok_or_else(|| err(StatusCode::BAD_REQUEST, "unknown key in the combination"))?);
    }
    let fresh = !SERVING.lock().unwrap().contains_key(&node);
    if fresh {
        ensure_serve(&st, &node).await?;
    }
    let to = format!("{}:{LANE_PORT}", ip_of(&st, &node)?);
    send(&st, &to, &events)?;
    Ok(Json(serde_json::json!({ "sent": events.len(), "skipped_chars": skipped, "started": fresh })))
}

#[derive(Deserialize)]
pub struct ShareReq {
    /// The computer whose mouse and keyboard drive the row.
    source: String,
    /// Computers left to right; the source among them.
    row: Vec<String>,
    #[serde(default = "one")]
    speed: f64,
}

fn one() -> f64 {
    1.0
}

/// A running row.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct DeskShare {
    pub source: String,
    pub row: Vec<String>,
    pub speed: f64,
}

/// One mouse and keyboard: starts the row (the others take input, the source shares).
pub async fn share_start(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<ShareReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    off(&st)?;
    let source = node_arg(&st, &r.source)?;
    let row: Vec<String> = r.row.iter().map(|n| node_arg(&st, n)).collect::<Result<_, _>>()?;
    if row.len() < 2 || row.iter().filter(|n| **n == source).count() != 1 || row.len() > 8 {
        return Err(err(StatusCode::BAD_REQUEST, "a row of 2 to 8 computers with the source once"));
    }
    if !(0.2..=5.0).contains(&r.speed) {
        return Err(err(StatusCode::BAD_REQUEST, "speed: 0.2 to 5"));
    }
    let mut parts = Vec::new();
    for n in &row {
        if *n == source {
            parts.push("local".to_string());
            continue;
        }
        let size = ensure_serve(&st, n).await?;
        // A computer without a screen still takes the keyboard (its text console): count it as 1920x1080.
        let size = if size == "none" { "1920x1080".to_string() } else { size };
        parts.push(format!("{n}@{}:{LANE_PORT}:{size}", ip_of(&st, n)?));
    }
    let spec = parts.join(",");
    let script = format!(
        "{PRELUDE}systemctl stop pf-desk-share 2>/dev/null || true\nsystemctl reset-failed pf-desk-share 2>/dev/null || true\n\
         \"$A\" desk size | grep -qx none && {{ echo \"NO_DESKTOP: {source} has no screen to share from\"; exit 4; }}\n\
         systemd-run --quiet --unit pf-desk-share --collect \"$A\" desk share --row '{spec}' --key-file /etc/pf-desk/key --speed {}\nsleep 2\nsystemctl is-active pf-desk-share || {{ journalctl -u pf-desk-share -n 15 --no-pager; exit 1; }}",
        r.speed
    );
    run_on(&st, &source, &script, Some(&format!("{}\n", key(&st)?)), 120).await?;
    let mut s = st.settings.read().unwrap().clone();
    s.desk_share = Some(DeskShare { source: source.clone(), row: row.clone(), speed: r.speed });
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "source": source, "row": row })))
}

pub async fn share_stop(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let Some(sh) = s.desk_share.take() else { return Ok(Json(serde_json::json!({ "stopped": false }))) };
    let _ = st.kube.exec_on_node(&sh.source, "systemctl stop pf-desk-share 2>/dev/null || true", None, 60).await;
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "stopped": true })))
}

const SCREEN: &str = r#"S=""; T=""
for s in $(loginctl list-sessions --no-legend 2>/dev/null | awk '{print $1}'); do
  t=$(loginctl show-session "$s" -p Type --value); a=$(loginctl show-session "$s" -p Active --value)
  if [ "$a" = yes ] && { [ "$t" = x11 ] || [ "$t" = wayland ]; }; then S=$s; T=$t; break; fi
done
[ -n "$S" ] || { echo "NO_DESKTOP: nobody is logged in to a desktop on this computer (the mouse and keyboard still work on its text console)"; exit 4; }
[ "$T" = x11 ] || { echo "WAYLAND: the desktop runs on Wayland: choose an Xorg (X11) session at login, or use RustDesk"; exit 5; }
D=$(loginctl show-session "$S" -p Display --value); [ -n "$D" ] || D=:0
NEED=""; command -v x11vnc >/dev/null || NEED="x11vnc"
{ command -v websockify >/dev/null && [ -d /usr/share/novnc ]; } || NEED="$NEED novnc websockify"
if [ -n "$NEED" ]; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get install -y -qq $NEED >/dev/null 2>&1 || { apt-get update -qq >/dev/null 2>&1; apt-get install -y -qq $NEED >/dev/null; }
fi
x11vnc -storepasswd "$(cat /etc/pf-desk/vncpass.txt)" /etc/pf-desk/vncpass >/dev/null 2>&1
rm -f /etc/pf-desk/vncpass.txt
systemctl stop pf-desk-vnc pf-desk-web 2>/dev/null || true
systemctl reset-failed pf-desk-vnc pf-desk-web 2>/dev/null || true
systemd-run --quiet --unit pf-desk-vnc --collect -p Restart=on-failure x11vnc -display "$D" -auth guess -rfbport 5990 -localhost -rfbauth /etc/pf-desk/vncpass -forever -shared -quiet
systemd-run --quiet --unit pf-desk-web --collect -p RuntimeMaxSec=8h websockify --web /usr/share/novnc 0.0.0.0:6090 127.0.0.1:5990
sleep 1
systemctl is-active -q pf-desk-vnc || { journalctl -u pf-desk-vnc -n 10 --no-pager; exit 1; }
echo OK
"#;

/// A computer's desktop in the browser (8 hours at most); the password goes to the admin.
pub async fn screen_open(State(st): State<Shared>, Path(node): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    off(&st)?;
    let node = node_arg(&st, &node)?;
    let pass = vm::password(8);
    // The key and the screen's password go in on stdin, never on a command line.
    let script = format!("{PRELUDE}IFS= read -r P; (umask 077; printf '%s' \"$P\" > /etc/pf-desk/vncpass.txt)\n{SCREEN}");
    run_on(&st, &node, &script, Some(&format!("{}\n{pass}\n", key(&st)?)), 600).await?;
    let url = format!("http://{}:{SCREEN_PORT}/vnc.html?autoconnect=1&resize=scale", ip_of(&st, &node)?);
    let mut s = st.settings.read().unwrap().clone();
    s.desk_screens.insert(node.clone(), url.clone());
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "node": node, "url": url, "password": pass })))
}

pub async fn screen_close(State(st): State<Shared>, Path(node): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let node = node_arg(&st, &node)?;
    let _ = st.kube.exec_on_node(&node, "systemctl stop pf-desk-web pf-desk-vnc 2>/dev/null || true; rm -f /etc/pf-desk/vncpass", None, 60).await;
    let mut s = st.settings.read().unwrap().clone();
    s.desk_screens.remove(&node);
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "closed": node })))
}

#[derive(Deserialize)]
pub struct CopyReq {
    from: String,
    /// An absolute path on `from` (a file or a folder).
    path: String,
    to: String,
    /// An absolute folder on `to` (made if missing).
    dest: String,
    #[serde(default)]
    parallel: Option<usize>,
}

fn abs_path(p: &str) -> Result<String, AppError> {
    let p = p.trim();
    if !p.starts_with('/') || p.contains("..") || p.contains('\'') || p.contains('\n') || p.len() > 1000 {
        return Err(err(StatusCode::BAD_REQUEST, "give an absolute path without .. or quotes"));
    }
    let p = p.trim_end_matches('/');
    Ok(if p.is_empty() { "/".into() } else { p.to_string() })
}

/// Files: a file or folder from one computer straight to another.
pub async fn copy(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<CopyReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    off(&st)?;
    let (from, to) = (node_arg(&st, &r.from)?, node_arg(&st, &r.to)?);
    let (path, dest) = (abs_path(&r.path)?, abs_path(&r.dest)?);
    if path == "/" {
        return Err(err(StatusCode::BAD_REQUEST, "copy a folder, not the whole disk"));
    }
    let (root, name) = path.rsplit_once('/').map(|(a, b)| (if a.is_empty() { "/".to_string() } else { a.to_string() }, b.to_string())).unwrap();
    let k = format!("{}\n", key(&st)?);
    let unit = format!("pf-desk-give-{}", random_hex(4));
    let give = format!(
        "{PRELUDE}[ -e '{path}' ] || {{ echo 'no such file or folder: {path}'; exit 2; }}\nsystemd-run --quiet --unit {unit} --collect -p RuntimeMaxSec=7200 \"$A\" desk give --bind 0.0.0.0:{FILES_PORT} --root '{root}' --key-file /etc/pf-desk/key --secs 7200\nsleep 1"
    );
    run_on(&st, &from, &give, Some(&k), 120).await?;
    let addr = format!("{}:{FILES_PORT}", ip_of(&st, &from)?);
    let take = format!(
        "{PRELUDE}mkdir -p '{dest}'\n\"$A\" desk take --from {addr} --path '{name}' --to '{dest}' --key-file /etc/pf-desk/key --parallel {}",
        r.parallel.unwrap_or(4).clamp(1, 16)
    );
    let res = run_on(&st, &to, &take, Some(&k), 6 * 3600).await;
    let _ = st.kube.exec_on_node(&from, &format!("systemctl stop {unit} 2>/dev/null || true"), None, 60).await;
    let out = res?;
    let done: serde_json::Value = out.lines().rev().find_map(|l| serde_json::from_str(l).ok()).unwrap_or_default();
    Ok(Json(serde_json::json!({ "from": from, "path": path, "to": to, "dest": format!("{dest}/{name}"), "done": done })))
}

/// Terminal: a shell on a computer, as a console window.
pub async fn terminal(State(st): State<Shared>, Path(node): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    off(&st)?;
    let node = node_arg(&st, &node)?;
    let s = sessions::start_in(&st, &node, "", "bash -l", &format!("Terminal {node}")).await.map_err(|e| err(StatusCode::BAD_GATEWAY, &e))?;
    Ok(Json(serde_json::to_value(s).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_must_be_plain_and_absolute() {
        assert_eq!(abs_path("/srv/in/").ok().as_deref(), Some("/srv/in"));
        assert_eq!(abs_path("/").ok().as_deref(), Some("/"));
        for bad in ["srv", "/a/../etc", "/a'b", "/a\nb"] {
            assert!(abs_path(&bad.replace("\\n", "\n")).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_desk_module_starts_off_and_owns_its_api() {
        assert!(modules::known("desk"));
        assert!(modules::OFF_BY_DEFAULT.contains(&"desk"));
        assert_eq!(modules::of_path("/api/v1/desk/share"), Some("desk"));
    }
}
