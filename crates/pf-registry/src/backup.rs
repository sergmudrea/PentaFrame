//! Backups: every night every farm computer copies its apps' data (and the main one also the
//! farm's own state: settings, database, certificates, logs) into one encrypted restic
//! repository: a folder (a NAS share or a USB disk mounted on the computers), another computer
//! or a VPS over SFTP, or S3 / Backblaze B2 / MinIO / a restic REST server.
//!
//! The repository is encrypted with a recovery key the farm makes once and shows once; without
//! it nobody (the NAS, the VPS, the cloud) can read the copies. Copies are deduplicated: a night
//! with few changes adds little. Kept: 7 daily, 4 weekly, 6 monthly (adjustable).
//!
//! A backup runs on each computer by itself (systemd-run), so a long first copy does not hang on
//! the panel; the farm polls each one's status file. An app is restored with one button: it is
//! stopped, its folder put back from the chosen copy (the current one kept beside it), started.

use crate::*;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BackupSettings {
    #[serde(default)]
    pub enabled: bool,
    /// restic repository: "/mnt/nas/pf-backup", "sftp:pf@192.168.1.20:/backup",
    /// "s3:https://s3.example.org/bucket", "b2:bucket:path", "rest:https://host:8000/".
    #[serde(default)]
    pub repo: String,
    /// When, every night (the farm's clock, "HH:MM").
    #[serde(default = "default_at")]
    pub at: String,
    #[serde(default = "seven")]
    pub keep_daily: u32,
    #[serde(default = "four")]
    pub keep_weekly: u32,
    #[serde(default = "six")]
    pub keep_monthly: u32,
    /// The repository's key: shown once, then only to the owner with a 2FA code.
    #[serde(default)]
    pub password: String,
    /// Credentials for S3/B2 ("AWS_ACCESS_KEY_ID", "B2_ACCOUNT_KEY"…); never shown back.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// The farm's SSH key for SFTP targets: its public half goes into the server's authorized_keys.
    #[serde(default)]
    pub ssh_key: String,
    #[serde(default)]
    pub ssh_pub: String,
    /// The day ("YYYY-MM-DD") the nightly run last started.
    #[serde(default)]
    pub last_day: String,
    /// Each computer's last result.
    #[serde(default)]
    pub results: BTreeMap<String, RunResult>,
}

fn default_at() -> String {
    "03:30".into()
}
fn seven() -> u32 {
    7
}
fn four() -> u32 {
    4
}
fn six() -> u32 {
    6
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            repo: String::new(),
            at: default_at(),
            keep_daily: 7,
            keep_weekly: 4,
            keep_monthly: 6,
            password: String::new(),
            env: BTreeMap::new(),
            ssh_key: String::new(),
            ssh_pub: String::new(),
            last_day: String::new(),
            results: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct RunResult {
    /// "running", "ok", "failed".
    pub state: String,
    #[serde(default)]
    pub started: u64,
    #[serde(default)]
    pub finished: u64,
    #[serde(default)]
    pub snapshot: String,
    #[serde(default)]
    pub added: u64,
    #[serde(default)]
    pub files: u64,
    #[serde(default)]
    pub error: String,
    /// "backup" or "restore <app>".
    #[serde(default)]
    pub what: String,
}

/// Names restic and its backends read from the environment; nothing else is passed on.
const ENV_OK: &[&str] = &[
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_DEFAULT_REGION",
    "AWS_SESSION_TOKEN",
    "B2_ACCOUNT_ID",
    "B2_ACCOUNT_KEY",
    "AZURE_ACCOUNT_NAME",
    "AZURE_ACCOUNT_KEY",
    "GOOGLE_PROJECT_ID",
    "RESTIC_REST_USERNAME",
    "RESTIC_REST_PASSWORD",
];

pub fn valid_repo(r: &str) -> Result<(), &'static str> {
    let r = r.trim();
    if r.is_empty() {
        return Err("where to keep the copies: a folder, sftp:user@host:/path, s3:…, b2:…, rest:…");
    }
    if r.chars().any(|c| c.is_control() || "'\"`$\\;|&<>".contains(c)) {
        return Err("the address has characters that are not allowed");
    }
    let ok = r.starts_with('/') || ["sftp:", "s3:", "b2:", "rest:", "azure:", "gs:"].iter().any(|p| r.starts_with(p));
    if !ok {
        return Err("start with / (a folder), sftp:, s3:, b2:, rest:, azure: or gs:");
    }
    if let Some(rest) = r.strip_prefix("sftp:") {
        let Some((uh, path)) = rest.split_once(':') else { return Err("sftp:user@host:/path") };
        if !uh.contains('@') || path.is_empty() {
            return Err("sftp:user@host:/path");
        }
    }
    Ok(())
}

pub fn valid_at(at: &str) -> bool {
    matches!(at.split_once(':'), Some((h, m)) if h.len() == 2 && m.len() == 2 && h.parse::<u32>().is_ok_and(|h| h < 24) && m.parse::<u32>().is_ok_and(|m| m < 60))
}

/// The worker that runs on a computer: backup or restore, status in a JSON file.
const RUN: &str = r#"set -u
B="$PFB"; R="$PFR"
. "$R/env"
export RESTIC_PASSWORD RESTIC_REPOSITORY
STATUS="$B/$STATUSFILE"
clean() { rm -f "$R/env" "$R/key"; }
trap clean EXIT
put() { printf '{"state":"%s","started":%s,"finished":%s,"snapshot":"%s","added":%s,"files":%s,"what":"%s","error":"%s"}\n' "$1" "$START" "$2" "$3" "${4:-0}" "${5:-0}" "$WHAT" "$(printf '%s' "${6:-}" | tr -d '"\\' | tr '\n\r\t' '   ' | cut -c1-600)" > "$STATUS.tmp" && mv "$STATUS.tmp" "$STATUS"; }
START=$(date +%s)
put running 0 ""
if ! command -v restic >/dev/null 2>&1; then
  if command -v apt-get >/dev/null 2>&1; then (apt-get install -y -qq restic || (apt-get update -qq && apt-get install -y -qq restic)) >/dev/null 2>&1; fi
fi
command -v restic >/dev/null 2>&1 || { put failed "$(date +%s)" "" 0 0 "restic is not installed and could not be installed (apt-get install restic)"; exit 1; }
OPT=""
case "$RESTIC_REPOSITORY" in sftp:*)
  UH=${RESTIC_REPOSITORY#sftp:}; UH=${UH%%:*}
  OPT="sftp.command=ssh -i $R/key -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile=$B/known_hosts -o BatchMode=yes -o ConnectTimeout=20 $UH -s sftp" ;;
esac
r() { if [ -n "$OPT" ]; then restic -o "$OPT" "$@"; else restic "$@"; fi; }
LOG="$B/last.log"
case "$RESTIC_REPOSITORY" in /*) mkdir -p "$RESTIC_REPOSITORY" 2>/dev/null ;; esac
if ! r cat config >/dev/null 2>"$LOG"; then
  r init >>"$LOG" 2>&1 || r cat config >/dev/null 2>>"$LOG" || { put failed "$(date +%s)" "" 0 0 "$(tail -n 3 "$LOG")"; exit 1; }
fi
if [ "$MODE" = backup ]; then
  P=""; for p in $PATHS; do [ -e "$p" ] && P="$P $p"; done
  [ -n "$P" ] || { put ok "$(date +%s)" "" 0 0 "nothing to copy here"; exit 0; }
  # shellcheck disable=SC2086
  if r backup --json --host "$HOSTN" --tag pentaframe --exclude '*.db-wal' --exclude '*.db-shm' --exclude '*.sock' $P > "$B/last.json.out" 2>>"$LOG"; then
    S=$(grep '"message_type":"summary"' "$B/last.json.out" | tail -n 1)
    SNAP=$(printf '%s' "$S" | sed -n 's/.*"snapshot_id":"\([0-9a-f]*\)".*/\1/p' | cut -c1-8)
    ADDED=$(printf '%s' "$S" | sed -n 's/.*"data_added":\([0-9]*\).*/\1/p')
    FILES=$(printf '%s' "$S" | sed -n 's/.*"total_files_processed":\([0-9]*\).*/\1/p')
    r forget --host "$HOSTN" --tag pentaframe --keep-daily "$KD" --keep-weekly "$KW" --keep-monthly "$KM" --prune >>"$LOG" 2>&1 || true
    put ok "$(date +%s)" "$SNAP" "${ADDED:-0}" "${FILES:-0}"
  else
    put failed "$(date +%s)" "" 0 0 "$(tail -n 3 "$LOG")"; exit 1
  fi
else
  # restore: the current folder is kept beside it, then the copy is put back.
  [ -e "$TARGETDIR" ] && mv "$TARGETDIR" "$TARGETDIR.before-restore-$START"
  if r restore "$SNAP" --host "$HOSTN" --include "$TARGETDIR" --target / >>"$LOG" 2>&1 && [ -e "$TARGETDIR" ]; then
    put ok "$(date +%s)" "$SNAP"
  else
    [ -e "$TARGETDIR.before-restore-$START" ] && [ ! -e "$TARGETDIR" ] && mv "$TARGETDIR.before-restore-$START" "$TARGETDIR"
    put failed "$(date +%s)" "" 0 0 "$(tail -n 3 "$LOG")"; exit 1
  fi
fi
"#;

/// Puts the worker and its secrets on the computer (from stdin, never on a command line) and
/// starts it in the background; a run that is already going is left alone.
const START: &str = r#"set -e
if [ -w /var/lib ] || [ "$(id -u)" = 0 ]; then B=/var/lib/pf-backup; else B="$HOME/.pf-backup"; fi
R=/run/pf-backup; mkdir -p "$R" 2>/dev/null && [ -w "$R" ] || R="$B/run"
umask 077; mkdir -p "$B" "$R"; chmod 700 "$B" "$R"
read -r RUNB; read -r ENVB; read -r KEYB
if [ -f "$B/STATUSFILE" ] && grep -q '"state":"running"' "$B/STATUSFILE" && pgrep -f "$R/run.sh" >/dev/null 2>&1; then echo "already running"; exit 0; fi
printf '%s' "$RUNB" | base64 -d > "$R/run.sh"
printf '%s' "$ENVB" | base64 -d > "$R/env"
printf "PFB='%s'\nPFR='%s'\n" "$B" "$R" >> "$R/env"
[ -z "$KEYB" ] || printf '%s' "$KEYB" | base64 -d > "$R/key"
if command -v systemd-run >/dev/null 2>&1 && [ -d /run/systemd/system ] && [ "$(id -u)" = 0 ]; then
  systemctl reset-failed pf-backup >/dev/null 2>&1 || true
  systemd-run --quiet --unit pf-backup --collect env PFB="$B" PFR="$R" sh "$R/run.sh"
else
  PFB="$B" PFR="$R" setsid nohup sh "$R/run.sh" >/dev/null 2>&1 < /dev/null &
fi
echo started
"#;

const STATUS: &str = r#"if [ -w /var/lib ] || [ "$(id -u)" = 0 ]; then B=/var/lib/pf-backup; else B="$HOME/.pf-backup"; fi
cat "$B/STATUSFILE" 2>/dev/null || echo '{}'"#;

fn q(v: &str) -> String {
    format!("'{}'", v.replace('\'', "'\\''"))
}

fn b64(s: &str) -> String {
    data_encoding::BASE64.encode(s.as_bytes())
}

/// The computers that copy their data: every active Linux one, and this one (the farm's state).
fn computers(st: &AppState) -> Vec<String> {
    st.db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.status == NodeStatus::Active && n.host.is_none() && !n.asleep)
        .map(|n| n.name)
        .collect()
}

/// This computer's name in the cluster: k3s keeps the name it was set up with, and the
/// hostname may have changed since (the ready VM is renamed on its first start).
pub(crate) fn kube_here() -> String {
    std::fs::read_to_string(crate::brainwork::K3S_CONFIG)
        .ok()
        .and_then(|c| c.lines().find_map(|l| l.trim().strip_prefix("node-name:").map(|v| v.trim().trim_matches('"').trim_matches('\'').to_string())))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(this_host)
}

/// Does this cluster node name mean this very computer?
pub(crate) fn is_here(node: &str) -> bool {
    node.eq_ignore_ascii_case(&kube_here()) || node.eq_ignore_ascii_case(&this_host())
}

pub(crate) fn this_host() -> String {
    std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "main".into())
}

/// The farm's own state, copied consistently next to the database before the main computer's run.
fn snapshot_state(st: &AppState) -> Vec<String> {
    let dbdir = std::path::Path::new(&st.cfg.db_path).parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let snap = dbdir.join("backup-snapshot.db");
    let _ = std::fs::remove_file(&snap);
    if let Err(e) = st.db.lock().unwrap().snapshot(&snap.to_string_lossy()) {
        tracing::warn!("backup: database snapshot failed: {e:#}");
    }
    let mut p =
        vec![snap.to_string_lossy().to_string(), dbdir.join("history.jsonl").to_string_lossy().to_string(), forensic::dir(st).to_string_lossy().to_string()];
    let etc = std::path::Path::new(&st.cfg.tls.ca_cert).parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_else(|| "/etc/pf".into());
    p.push(etc);
    p.push("/etc/pf".into());
    p.dedup();
    p
}

fn env_file(b: &BackupSettings, mode: &str, host: &str, paths: &str, what: &str, extra: &[(&str, &str)]) -> String {
    let mut e = format!(
        "RESTIC_PASSWORD={}\nRESTIC_REPOSITORY={}\nMODE={mode}\nHOSTN={}\nPATHS={}\nKD={}\nKW={}\nKM={}\nWHAT={}\nSTATUSFILE={}\n",
        q(&b.password),
        q(b.repo.trim()),
        q(host),
        q(paths),
        b.keep_daily,
        b.keep_weekly,
        b.keep_monthly,
        q(what),
        if mode == "backup" { "last-backup.json" } else { "last-restore.json" }
    );
    for (k, v) in &b.env {
        if ENV_OK.contains(&k.as_str()) {
            e.push_str(&format!("{k}={}\nexport {k}\n", q(v)));
        }
    }
    for (k, v) in extra {
        e.push_str(&format!("{k}={}\n", q(v)));
    }
    e
}

async fn start_on(st: &AppState, node: Option<&str>, env: &str, b: &BackupSettings, status_file: &str) -> Result<(), String> {
    let stdin = format!("{}\n{}\n{}\n", b64(RUN), b64(env), if b.repo.starts_with("sftp:") { b64(&b.ssh_key) } else { String::new() });
    let script = START.replace("STATUSFILE", status_file);
    let (code, out) = brain_exec(st, node, &script, Some(&stdin)).await;
    if code == 0 {
        Ok(())
    } else {
        Err(brain::tail(out.trim(), 300))
    }
}

async fn status_on(st: &AppState, node: Option<&str>, status_file: &str) -> Option<RunResult> {
    let (code, out) = brain_exec(st, node, &STATUS.replace("STATUSFILE", status_file), None).await;
    if code != 0 {
        return None;
    }
    serde_json::from_str(out.trim().lines().last()?).ok()
}

fn record(st: &AppState, who: &str, r: RunResult) {
    let mut s = st.settings.read().unwrap().clone();
    s.backup.results.insert(who.to_string(), r);
    let _ = st.save_settings(s);
}

/// One backup of the whole farm: started everywhere, then followed until each one ends.
pub async fn run_all(st: Shared) -> Result<usize, String> {
    let b = st.settings.read().unwrap().backup.clone();
    valid_repo(&b.repo)?;
    if b.password.is_empty() {
        return Err("no repository key yet: save the backup settings first".into());
    }
    let data_root = st.kube.data_root().to_string();
    let me = this_host();
    let mut started: Vec<(Option<String>, String)> = vec![];
    // This computer: the farm's state and its own apps' data.
    let mut paths = snapshot_state(&st);
    paths.push(data_root.clone());
    let env = env_file(&b, "backup", &me, &paths.join(" "), "backup", &[]);
    match start_on(&st, None, &env, &b, "last-backup.json").await {
        Ok(()) => started.push((None, me.clone())),
        Err(e) => {
            record(&st, &me, RunResult { state: "failed".into(), started: now(), finished: now(), error: e, what: "backup".into(), ..Default::default() })
        }
    }
    for n in computers(&st).into_iter().filter(|n| !n.eq_ignore_ascii_case(&me)) {
        let env = env_file(&b, "backup", &n, &data_root, "backup", &[]);
        match start_on(&st, Some(&n), &env, &b, "last-backup.json").await {
            Ok(()) => started.push((Some(n.clone()), n)),
            Err(e) => {
                record(&st, &n, RunResult { state: "failed".into(), started: now(), finished: now(), error: e, what: "backup".into(), ..Default::default() })
            }
        }
    }
    let count = started.len();
    tokio::spawn(follow(st, started, "last-backup.json"));
    Ok(count)
}

/// Polls each computer until its run ends; a failure is an alert.
async fn follow(st: Shared, runs: Vec<(Option<String>, String)>, file: &'static str) {
    let mut left = runs;
    let end = now() + 24 * 3600;
    while !left.is_empty() && now() < end {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let mut still = vec![];
        for (node, name) in left {
            match status_on(&st, node.as_deref(), file).await {
                Some(r) if r.state == "running" || r.state.is_empty() => {
                    still.push((node, name));
                }
                Some(r) => {
                    if r.state == "failed" {
                        tokio::spawn(alert(st.clone(), format!("⚠️ PENTAFRAME: backup on {name} failed / резервная копия на {name} не удалась: {}", r.error)));
                    }
                    record(&st, &name, r);
                }
                None => still.push((node, name)),
            }
        }
        left = still;
    }
}

/// Every minute: is it time for tonight's run?
pub async fn nightly(st: Shared) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        if !st.election.is_leader() {
            continue;
        }
        let b = st.settings.read().unwrap().backup.clone();
        if !b.enabled || b.repo.is_empty() {
            continue;
        }
        let (day, hm) = local_day_and_time();
        if hm.as_str() >= b.at.as_str() && b.last_day != day {
            let mut s = st.settings.read().unwrap().clone();
            s.backup.last_day = day;
            let _ = st.save_settings(s);
            if let Err(e) = run_all(st.clone()).await {
                tokio::spawn(alert(st.clone(), format!("⚠️ PENTAFRAME: the nightly backup did not start / ночная копия не запустилась: {e}")));
            }
        }
    }
}

/// "2026-12-08", "03:31" in the farm's local time (as `date` sees it), UTC if that fails.
fn local_day_and_time() -> (String, String) {
    if let Ok(o) = std::process::Command::new("date").arg("+%Y-%m-%d %H:%M").output() {
        if let Some((d, t)) = String::from_utf8_lossy(&o.stdout).trim().split_once(' ') {
            return (d.to_string(), t.to_string());
        }
    }
    let n = now();
    let (y, m) = (1970 + n / 31_557_600, 0);
    (format!("{y}-{m:02}-{}", n / 86400), format!("{:02}:{:02}", n / 3600 % 24, n / 60 % 60))
}

// ---------- the panel ----------

#[derive(Serialize)]
pub struct View {
    enabled: bool,
    repo: String,
    at: String,
    keep_daily: u32,
    keep_weekly: u32,
    keep_monthly: u32,
    has_key: bool,
    env_keys: Vec<String>,
    ssh_pub: String,
    results: BTreeMap<String, RunResult>,
    data_root: String,
}

pub async fn get(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<View> {
    require_admin(&st, &headers)?;
    let b = st.settings.read().unwrap().backup.clone();
    Ok(Json(View {
        enabled: b.enabled,
        repo: b.repo,
        at: b.at,
        keep_daily: b.keep_daily,
        keep_weekly: b.keep_weekly,
        keep_monthly: b.keep_monthly,
        has_key: !b.password.is_empty(),
        env_keys: b.env.keys().cloned().collect(),
        ssh_pub: b.ssh_pub,
        results: b.results,
        data_root: st.kube.data_root().to_string(),
    }))
}

#[derive(Deserialize)]
pub struct SetReq {
    #[serde(default)]
    enabled: bool,
    repo: String,
    #[serde(default)]
    at: String,
    #[serde(default)]
    keep_daily: Option<u32>,
    #[serde(default)]
    keep_weekly: Option<u32>,
    #[serde(default)]
    keep_monthly: Option<u32>,
    /// "KEY=value" lines; empty keeps what is saved.
    #[serde(default)]
    env: String,
}

/// An SSH key pair for SFTP targets, made with ssh-keygen on this computer.
async fn new_ssh_key(st: &AppState) -> Result<(String, String), AppError> {
    let script = "set -e; d=$(mktemp -d); ssh-keygen -q -t ed25519 -N '' -C pentaframe-backup -f \"$d/k\" >/dev/null; base64 -w0 \"$d/k\"; echo; cat \"$d/k.pub\"; rm -rf \"$d\"";
    let (code, out) = brain::run(&st.cfg.brain, script, None).await.unwrap_or_else(|e| (-1, e.to_string()));
    let mut lines = out.lines();
    match (code, lines.next(), lines.next()) {
        (0, Some(k), Some(p)) if p.starts_with("ssh-ed25519 ") => {
            let key = data_encoding::BASE64.decode(k.trim().as_bytes()).map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "ssh-keygen output"))?;
            Ok((String::from_utf8_lossy(&key).to_string(), p.trim().to_string()))
        }
        _ => Err(AppError(StatusCode::INTERNAL_SERVER_ERROR, format!("could not make an SSH key (ssh-keygen): {}", brain::tail(&out, 200)))),
    }
}

pub async fn set(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<SetReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    valid_repo(&r.repo).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let at = if r.at.trim().is_empty() { default_at() } else { r.at.trim().to_string() };
    if !valid_at(&at) {
        return Err(err(StatusCode::BAD_REQUEST, "the time is HH:MM"));
    }
    let mut env = BTreeMap::new();
    for l in r.env.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (k, v) = l.split_once('=').ok_or_else(|| err(StatusCode::BAD_REQUEST, "credentials are KEY=value lines"))?;
        if !ENV_OK.contains(&k.trim()) {
            return Err(AppError(StatusCode::BAD_REQUEST, format!("{} is not a storage credential this knows ({})", k.trim(), ENV_OK.join(", "))));
        }
        env.insert(k.trim().to_string(), v.trim().to_string());
    }
    let mut b = st.settings.read().unwrap().backup.clone();
    let mut shown_key = None;
    if b.password.is_empty() {
        let mut k = [0u8; 24];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut k);
        b.password = data_encoding::BASE32_NOPAD.encode(&k).to_lowercase();
        shown_key = Some(b.password.clone());
    }
    if r.repo.starts_with("sftp:") && b.ssh_key.is_empty() {
        let (k, p) = new_ssh_key(&st).await?;
        b.ssh_key = k;
        b.ssh_pub = p;
    }
    b.enabled = r.enabled;
    b.repo = r.repo.trim().to_string();
    b.at = at;
    b.keep_daily = r.keep_daily.unwrap_or(b.keep_daily).clamp(1, 365);
    b.keep_weekly = r.keep_weekly.unwrap_or(b.keep_weekly).min(520);
    b.keep_monthly = r.keep_monthly.unwrap_or(b.keep_monthly).min(240);
    if !env.is_empty() {
        b.env = env;
    }
    let mut s = st.settings.read().unwrap().clone();
    s.backup = b.clone();
    st.save_settings(s).map_err(|e| AppError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "recovery_key": shown_key, "ssh_pub": b.ssh_pub })))
}

pub async fn run_now(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let n = run_all(st.clone()).await.map_err(|e| AppError(StatusCode::CONFLICT, e))?;
    Ok(Json(serde_json::json!({ "started": n })))
}

#[derive(Deserialize)]
pub struct SnapQ {
    #[serde(default)]
    host: String,
}

/// The copies in the repository (read from this computer).
pub async fn snapshots(State(st): State<Shared>, headers: HeaderMap, Query(sq): Query<SnapQ>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let b = st.settings.read().unwrap().backup.clone();
    valid_repo(&b.repo).map_err(|e| err(StatusCode::CONFLICT, e))?;
    let host = if sq.host.trim().is_empty() { String::new() } else { format!(" --host {}", q(sq.host.trim())) };
    let mut script = String::from("set -e; read -r RESTIC_PASSWORD; export RESTIC_PASSWORD; R=$(mktemp -d); trap 'rm -rf $R' EXIT; read -r KEYB; [ -z \"$KEYB\" ] || { printf '%s' \"$KEYB\" | base64 -d > $R/key; chmod 600 $R/key; }\n");
    for (k, v) in &b.env {
        if ENV_OK.contains(&k.as_str()) {
            script.push_str(&format!("export {k}={}\n", q(v)));
        }
    }
    let opt = if let Some(rest) = b.repo.strip_prefix("sftp:") {
        let uh = rest.split(':').next().unwrap_or("");
        format!(" -o {}", q(&format!("sftp.command=ssh -i $R/key -o StrictHostKeyChecking=accept-new -o BatchMode=yes {uh} -s sftp")))
    } else {
        String::new()
    };
    script.push_str(&format!("restic -r {}{} snapshots --json --tag pentaframe{host}", q(&b.repo), opt.replace("$R", "\"$R\"")));
    let stdin = format!("{}\n{}\n", b.password, if b.repo.starts_with("sftp:") { b64(&b.ssh_key) } else { String::new() });
    let (code, out) = brain::run(&st.cfg.brain, &script, Some(&stdin)).await.unwrap_or_else(|e| (-1, e.to_string()));
    if code != 0 {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("could not read the copies: {}", brain::tail(out.trim(), 300))));
    }
    let list: Vec<serde_json::Value> = out.lines().rev().find_map(|l| serde_json::from_str(l).ok()).unwrap_or_default();
    let v: Vec<_> =
        list.iter().map(|s| serde_json::json!({ "id": s["short_id"], "time": s["time"], "host": s["hostname"], "paths": s["paths"] })).rev().collect();
    Ok(Json(serde_json::json!({ "snapshots": v })))
}

#[derive(Deserialize)]
pub struct RestoreReq {
    app: String,
    #[serde(default)]
    snapshot: String,
}

/// Puts an app's data back: stop it, restore its folders, start it again.
pub async fn restore(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<RestoreReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let b = st.settings.read().unwrap().backup.clone();
    valid_repo(&b.repo).map_err(|e| err(StatusCode::CONFLICT, e))?;
    if !r.app.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || r.app.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "an app name"));
    }
    let snap = if r.snapshot.trim().is_empty() { "latest".to_string() } else { r.snapshot.trim().to_string() };
    if !(snap == "latest" || (snap.len() >= 8 && snap.chars().all(|c| c.is_ascii_hexdigit()))) {
        return Err(err(StatusCode::BAD_REQUEST, "a copy id (8 hex) or latest"));
    }
    // Which computer has the app's data now (or this one, when it is not installed).
    let statuses = st.kube.app_statuses(st.kube.catalog()).await.unwrap_or_default();
    let installed = statuses.iter().find(|a| a.app.name == r.app && a.installed);
    let node = installed.and_then(|a| a.node.clone());
    let me = this_host();
    let (exec_node, host) = match &node {
        Some(n) if !is_here(n) => (Some(n.clone()), n.clone()),
        _ => (None, me.clone()),
    };
    let dir = format!("{}/{}", st.kube.data_root(), r.app);
    if installed.is_some() {
        st.kube.scale_app(&r.app, 0).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("could not stop {}: {e:#}", r.app)))?;
    }
    let env = env_file(&b, "restore", &host, "", &format!("restore {}", r.app), &[("TARGETDIR", &dir), ("SNAP", &snap)]);
    let res = start_on(&st, exec_node.as_deref(), &env, &b, "last-restore.json").await;
    let st2 = st.clone();
    let app = r.app.clone();
    let was = installed.is_some();
    tokio::spawn(async move {
        // Wait for the restore, then start the app again whatever happened.
        let end = now() + 6 * 3600;
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let s = status_on(&st2, exec_node.as_deref(), "last-restore.json").await;
            if let Some(s) = s.filter(|s| s.state != "running") {
                if s.state == "failed" {
                    tokio::spawn(alert(st2.clone(), format!("⚠️ PENTAFRAME: restoring {app} failed / восстановление {app} не удалось: {}", s.error)));
                }
                record(&st2, &format!("restore:{app}"), s);
                break;
            }
            if now() > end {
                break;
            }
        }
        if was {
            let _ = st2.kube.scale_app(&app, 1).await;
        }
    });
    res.map_err(|e| AppError(StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(serde_json::json!({ "restoring": r.app, "on": host, "from": snap, "folder": dir })))
}

#[derive(Deserialize)]
pub struct KeyQ {
    #[serde(default)]
    code: String,
}

/// The recovery key again: the owner, with a fresh 2FA code.
pub async fn key(State(st): State<Shared>, headers: HeaderMap, Query(k): Query<KeyQ>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    if !matches!(accounts::who(&st, &headers), Some((n, _)) if n == "owner") {
        return Err(err(StatusCode::FORBIDDEN, "only the owner"));
    }
    if let Some(secret) = st.totp_secret() {
        if !st.sessions.use_code(&secret, &k.code, now()) {
            return Err(err(StatusCode::FORBIDDEN, "a fresh 2FA code is needed"));
        }
    }
    let b = st.settings.read().unwrap().backup.clone();
    Ok(Json(serde_json::json!({ "recovery_key": b.password, "repo": b.repo })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_and_times() {
        assert!(valid_repo("/mnt/nas/pf-backup").is_ok());
        assert!(valid_repo("sftp:pf@192.168.1.20:/backup").is_ok());
        assert!(valid_repo("s3:https://s3.example.org/bucket").is_ok());
        assert!(valid_repo("sftp:192.168.1.20:/backup").is_err());
        assert!(valid_repo("nas/backup").is_err());
        assert!(valid_repo("/mnt/$(reboot)").is_err());
        assert!(valid_at("03:30") && valid_at("23:59") && !valid_at("24:00") && !valid_at("3:30"));
        let b = BackupSettings { password: "pw'x".into(), repo: "/r".into(), ..Default::default() };
        let e = env_file(&b, "backup", "pc1", "/a /b", "backup", &[]);
        assert!(e.contains("RESTIC_PASSWORD='pw'\\''x'") && e.contains("PATHS='/a /b'") && e.contains("STATUSFILE=last-backup.json"));
    }
}
