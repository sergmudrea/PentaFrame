//! The second, hidden log: for working out afterwards what really happened.
//!
//! The ordinary log (audit.rs) is for everyday use: it is shown, searched, and its oldest half
//! goes when it grows. This one is not shown anywhere in the panel's menus, is never trimmed
//! by size, and keeps more: every call that changes something, every sign-in (also failed ones,
//! with the address it came from), reads of sensitive things (passwords, logs, exports, other
//! farms), and every Telegram message and button.
//!
//! Each record carries the hash of the one before it (a chain): removing or changing a line
//! breaks the chain from that point, and `verify` says where. The newest link is also copied
//! into the farm's settings every hour, so the other control computers hold it too.
//!
//! Only the owner reads it (not admin accounts, not other farms), and only with a fresh 2FA code;
//! reading it is written into it as well. Secrets are masked before they are written.
//! Kept for a year in `forensic/<year>-<month>.jsonl` next to the database, readable by root only.

use crate::*;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write as _;
use std::sync::OnceLock;

static CHAIN: Mutex<Option<(u64, String)>> = Mutex::new(None);
const KEEP_DAYS: u64 = 400;
/// The owner reads for this long after one code (paging, searching, downloading).
const UNLOCK_SECS: u64 = 600;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Record {
    pub seq: u64,
    pub ts: u64,
    /// Where it came from: an address, or "telegram", "system".
    #[serde(default)]
    pub ip: String,
    /// Who: "owner", an account, "farm:<name>", "telegram:<chat>", "agent", "anonymous".
    #[serde(default)]
    pub who: String,
    /// "GET /api/v1/vault", "telegram message", "start"…
    pub what: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The answer's status code, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    pub prev: String,
    #[serde(default)]
    pub hash: String,
}

/// Next to the database: "forensic/" (or "forensic-<name>/" for a database not called registry.db).
pub fn dir(st: &AppState) -> std::path::PathBuf {
    let db = std::path::Path::new(&st.cfg.db_path);
    let stem = db.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let name = if stem == "registry" || stem.is_empty() { "forensic".to_string() } else { format!("forensic-{stem}") };
    db.parent().unwrap_or(std::path::Path::new(".")).join(name)
}

/// "?code=123456&q=x" -> "?code=•••&q=x": codes, tokens and keys in an address are hidden too.
fn mask_query(q: &str) -> String {
    q.split('&')
        .map(|kv| match kv.split_once('=') {
            Some((k, _)) if ["code", "token", "key", "secret", "password", "pfi", "state"].iter().any(|x| k.to_lowercase().contains(x)) => format!("{k}=•••"),
            _ => audit::mask(kv),
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn month_file(st: &AppState, ts: u64) -> std::path::PathBuf {
    let (y, m) = year_month(ts);
    dir(st).join(format!("{y:04}-{m:02}.jsonl"))
}

/// Civil year and month of a unix time (UTC), without a date library.
fn year_month(ts: u64) -> (i64, u32) {
    let z = (ts / 86400) as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m)
}

fn hash_of(r: &Record) -> String {
    let mut c = r.clone();
    c.hash = String::new();
    sha256_hex(&serde_json::to_string(&c).unwrap_or_default())
}

fn files(st: &AppState) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> =
        std::fs::read_dir(dir(st)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect();
    v.sort();
    v
}

/// The chain's last link, read from the newest file once.
fn last_link(st: &AppState) -> (u64, String) {
    for f in files(st).iter().rev() {
        if let Some(r) = std::fs::read_to_string(f).ok().and_then(|s| s.lines().rev().find_map(|l| serde_json::from_str::<Record>(l).ok())) {
            return (r.seq, r.hash);
        }
    }
    (0, "genesis".into())
}

/// Writes one record. Never fails loudly: a farm keeps working if the disk is full.
pub fn write(st: &AppState, ip: &str, who: &str, what: &str, detail: &str, status: Option<u16>) {
    let mut chain = CHAIN.lock().unwrap();
    let (seq, prev) = chain.clone().unwrap_or_else(|| last_link(st));
    let mut detail = audit::mask(detail);
    if detail.len() > 2000 {
        let mut cut = 2000;
        while !detail.is_char_boundary(cut) {
            cut -= 1;
        }
        detail.truncate(cut);
        detail.push_str(" …");
    }
    let mut r = Record { seq: seq + 1, ts: now(), ip: ip.into(), who: who.into(), what: what.into(), detail, status, prev, hash: String::new() };
    r.hash = hash_of(&r);
    let Ok(line) = serde_json::to_string(&r) else { return };
    let d = dir(st);
    if std::fs::create_dir_all(&d).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    let mut o = std::fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    if let Ok(mut f) = o.open(month_file(st, r.ts)) {
        if writeln!(f, "{line}").is_ok() {
            *chain = Some((r.seq, r.hash));
        }
    }
}

/// What the hidden log keeps of an HTTP call: every change, every sign-in, sensitive reads.
pub fn worth_keeping(method: &str, path: &str, status: u16) -> bool {
    if path == "/healthz" || path.ends_with("/heartbeat") || (path.starts_with("/api/v1/nodes/") && path.ends_with("/passport")) {
        return false;
    }
    if !path.starts_with("/api/v1/") {
        return false;
    }
    if method != "GET" && method != "HEAD" {
        return true;
    }
    // A refused read is someone trying a door.
    if status == 401 || status == 403 {
        return true;
    }
    const SENSITIVE: &[&str] = &[
        "/api/v1/vault",
        "/api/v1/forensic",
        "/api/v1/history",
        "/api/v1/accounts",
        "/api/v1/invites",
        "/api/v1/peer/",
        "/api/v1/farms",
        "/api/v1/brain/files",
        "/api/v1/files",
        "/api/v1/chats/",
        "/api/v1/entry",
        "/api/v1/vpn",
        "/api/v1/sso",
        "/api/v1/backup",
        "/api/v1/remote",
        "/api/v1/sessions/",
    ];
    SENSITIVE.iter().any(|p| path.starts_with(p))
}

fn who_of(st: &AppState, headers: &HeaderMap) -> String {
    match bearer(headers) {
        Some(t) if t.starts_with("pfm_") => "family".into(),
        Some(_) => match accounts::who(st, headers) {
            Some((n, _)) => n,
            None => "bad token".into(),
        },
        None => "anonymous".into(),
    }
}

/// The layer in front of everything: what was asked, by whom, from where, and the answer.
pub async fn layer(State(st): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let method = req.method().as_str().to_string();
    if !worth_keeping(&method, &path, 401) {
        return next.run(req).await;
    }
    let ip = client_ip(&st, req.headers(), peer);
    let who = who_of(&st, req.headers());
    let (parts, body) = req.into_parts();
    let ctype = parts.headers.get(axum::http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (req, detail) = if method == "GET" || method == "HEAD" || !ctype.contains("json") {
        let q = parts.uri.query().map(|q| format!("?{}", mask_query(q))).unwrap_or_default();
        (Request::from_parts(parts, body), q)
    } else {
        let bytes = axum::body::to_bytes(body, 256 * 1024).await.unwrap_or_default();
        let d = audit::mask(&audit::body_summary(&bytes));
        (Request::from_parts(parts, axum::body::Body::from(bytes)), d)
    };
    let res = next.run(req).await;
    let status = res.status().as_u16();
    if worth_keeping(&method, &path, status) {
        let st2 = st.clone();
        let what = format!("{method} {path}");
        tokio::task::spawn_blocking(move || write(&st2, &ip, &who, &what, &detail, Some(status)));
    }
    res
}

/// Telegram messages and buttons: what reached the bot, from which chat.
pub fn telegram(st: &AppState, chat: i64, kind: &str, text: &str) {
    write(st, "telegram", &format!("telegram:{chat}"), &format!("telegram {kind}"), text, None);
}

/// Checks the whole chain; the first broken place, if any.
pub fn verify(st: &AppState) -> (u64, Option<String>) {
    let mut prev = "genesis".to_string();
    let mut seq = 0u64;
    let mut first = true;
    for f in files(st) {
        let Ok(s) = std::fs::read_to_string(&f) else { continue };
        for (i, l) in s.lines().enumerate() {
            let place = format!("{} line {}", f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), i + 1);
            let Ok(r) = serde_json::from_str::<Record>(l) else { return (seq, Some(format!("{place}: not a record"))) };
            // The oldest files go after a year: the chain then starts at the first one kept.
            if first {
                first = false;
                prev = r.prev.clone();
                seq = r.seq.saturating_sub(1);
            }
            if r.prev != prev {
                return (seq, Some(format!("{place} (record {}): the link to the record before is broken: something was removed or changed", r.seq)));
            }
            if r.seq != seq + 1 {
                return (seq, Some(format!("{place}: record {} follows {seq}: records are missing", r.seq)));
            }
            if hash_of(&r) != r.hash {
                return (seq, Some(format!("{place} (record {}): the record was changed after it was written", r.seq)));
            }
            prev = r.hash;
            seq = r.seq;
        }
    }
    // The link copied into the settings must still be in the chain.
    let anchor = st.settings.read().unwrap().forensic_anchor.clone();
    if let Some((aseq, ahash)) = anchor {
        if aseq > seq {
            return (seq, Some(format!("the chain ends at {seq}, but record {aseq} was seen before: the end was cut off")));
        }
        let found = files(st).iter().any(|f| std::fs::read_to_string(f).is_ok_and(|s| s.contains(&format!("\"hash\":\"{ahash}\""))));
        if !found && aseq > 0 {
            return (seq, Some(format!("record {aseq} copied to the other control computers is not in the chain any more")));
        }
    }
    (seq, None)
}

/// Every hour: the newest link goes into the replicated settings; files older than a year go.
pub async fn keeper(st: Shared) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        let link = CHAIN.lock().unwrap().clone();
        if let Some(link) = link {
            let mut s = st.settings.read().unwrap().clone();
            if s.forensic_anchor.as_ref() != Some(&link) {
                s.forensic_anchor = Some(link);
                let _ = st.save_settings(s);
            }
        }
        let (y, m) = year_month(now().saturating_sub(KEEP_DAYS * 86400));
        let oldest = format!("{y:04}-{m:02}.jsonl");
        for f in files(&st) {
            if f.file_name().is_some_and(|n| n.to_string_lossy().as_ref() < oldest.as_str()) {
                let _ = std::fs::remove_file(f);
            }
        }
    }
}

// ---------- reading it: the owner, with a fresh 2FA code ----------

#[derive(Default)]
struct Gate {
    fails: (u32, u64),
    unlocked: HashMap<String, u64>,
}

fn gate() -> &'static Mutex<Gate> {
    static G: OnceLock<Mutex<Gate>> = OnceLock::new();
    G.get_or_init(Default::default)
}

fn owner_with_code(st: &AppState, headers: &HeaderMap, code: &str) -> Result<(), AppError> {
    require_admin(st, headers)?;
    if !matches!(accounts::who(st, headers), Some((n, _)) if n == "owner") {
        return Err(err(StatusCode::FORBIDDEN, "only the owner"));
    }
    let key = st.totp_secret().ok_or_else(|| err(StatusCode::CONFLICT, "turn two-factor sign-in on first (Settings → Signing in)"))?;
    let session = sha256_hex(bearer(headers).unwrap_or(""));
    let n = now();
    let mut g = gate().lock().unwrap();
    if code.trim().is_empty() {
        return if g.unlocked.get(&session).is_some_and(|t| *t > n) { Ok(()) } else { Err(err(StatusCode::FORBIDDEN, "the 2FA code is needed")) };
    }
    if n < g.fails.1 {
        return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many wrong codes: wait {} s", g.fails.1 - n)));
    }
    match st.sessions.use_code(&key, code, n) {
        true => {
            g.fails = (0, 0);
            g.unlocked.retain(|_, t| *t > n);
            g.unlocked.insert(session, n + UNLOCK_SECS);
            Ok(())
        }
        false => {
            g.fails.0 += 1;
            if g.fails.0 >= 5 {
                g.fails = (0, n + 300);
            }
            Err(err(StatusCode::FORBIDDEN, "wrong 2FA code"))
        }
    }
}

#[derive(Deserialize, Default)]
pub struct Q {
    #[serde(default)]
    code: String,
    #[serde(default)]
    q: String,
    #[serde(default)]
    who: String,
    #[serde(default)]
    from: u64,
    #[serde(default)]
    to: u64,
    #[serde(default)]
    limit: usize,
}

fn matching(st: &AppState, q: &Q) -> Vec<Record> {
    let needle = q.q.trim().to_lowercase();
    let mut out = vec![];
    for f in files(st) {
        let Ok(s) = std::fs::read_to_string(&f) else { continue };
        for l in s.lines() {
            let Ok(r) = serde_json::from_str::<Record>(l) else { continue };
            if (q.from > 0 && r.ts < q.from) || (q.to > 0 && r.ts > q.to) {
                continue;
            }
            if !q.who.is_empty() && !r.who.eq_ignore_ascii_case(q.who.trim()) {
                continue;
            }
            if !needle.is_empty() && !format!("{} {} {} {}", r.what, r.detail, r.who, r.ip).to_lowercase().contains(&needle) {
                continue;
            }
            out.push(r);
        }
    }
    out
}

/// GET /api/v1/forensic?code=123456&q=&who=&from=&to=&limit=: the newest first.
pub async fn api(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<Q>) -> ApiResult<serde_json::Value> {
    owner_with_code(&st, &headers, &q.code)?;
    let all = matching(&st, &q);
    let total = all.len();
    let limit = if q.limit == 0 { 300 } else { q.limit.min(5000) };
    let records: Vec<Record> = all.into_iter().rev().take(limit).collect();
    let (last, broken) = verify(&st);
    let size: u64 = files(&st).iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum();
    Ok(Json(serde_json::json!({ "records": records, "total": total, "last": last, "intact": broken.is_none(), "broken": broken, "bytes": size })))
}

/// GET /api/v1/forensic/export?code=…: everything that matches, as JSON lines, to keep elsewhere.
pub async fn export(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<Q>) -> Result<Response, AppError> {
    owner_with_code(&st, &headers, &q.code)?;
    let body: String = matching(&st, &q).iter().filter_map(|r| serde_json::to_string(r).ok()).map(|l| l + "\n").collect();
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/x-ndjson".to_string()),
            (axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"pentaframe-forensic-{}.jsonl\"", now())),
        ],
        body,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_and_what_is_kept() {
        assert_eq!(year_month(0), (1970, 1));
        assert_eq!(year_month(1_798_761_600), (2027, 1)); // 2027-01-01
        assert_eq!(year_month(1_796_083_199), (2026, 11)); // 2026-11-30 23:59:59
        assert!(worth_keeping("POST", "/api/v1/login", 200));
        assert!(worth_keeping("GET", "/api/v1/vault", 200));
        assert!(worth_keeping("GET", "/api/v1/nodes", 401));
        assert!(!worth_keeping("GET", "/api/v1/nodes", 200));
        assert!(!worth_keeping("POST", "/api/v1/heartbeat", 200));
        assert!(!worth_keeping("GET", "/", 200));
        assert_eq!(mask_query("code=123456&q=vault"), "code=•••&q=vault");
        assert_eq!(mask_query("pfi=pfi_abc&ca=ff"), "pfi=•••&ca=ff");
    }

    #[test]
    fn a_changed_record_breaks_the_hash() {
        let mut r = Record { seq: 1, ts: 5, who: "owner".into(), what: "POST /api/v1/x".into(), prev: "genesis".into(), ..Default::default() };
        r.hash = hash_of(&r);
        assert_eq!(hash_of(&r), r.hash);
        r.who = "someone".into();
        assert_ne!(hash_of(&r), r.hash);
    }
}
