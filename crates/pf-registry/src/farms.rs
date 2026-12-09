//! Other farms in one panel. Farm B lets farm A in with an invitation token made "for another
//! farm" (the same generator as for people, with a level: viewer, operator, admin). A connects
//! with B's connection string (address, token, B's certificate fingerprint); B makes an account
//! "farm:A" with a long key only A keeps, and A's panel then works with B through A: the
//! islands on the Farms page, and inside an island every page of the panel, now about B.
//! Access is one-way; "both ways" gives B a token to A in the same step, with its own level.

use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct FarmLink {
    /// The other farm's name (as it calls itself).
    pub name: String,
    pub url: String,
    /// Its CA certificate (pinned by fingerprint when connecting).
    #[serde(default)]
    pub ca_pem: String,
    /// The key it gave this farm ("pff_…"); never shown.
    pub key: String,
    /// The level it gave: viewer, operator, admin.
    pub role: String,
    #[serde(default)]
    pub farm_id: String,
    #[serde(default)]
    pub since: u64,
    /// "As one computer": this farm's compute jobs go to it too, by its power, and it spreads
    /// them over its own computers. Only with the admin level there (equals or a junior farm).
    #[serde(default)]
    pub computer: bool,
    /// Who gives the tasks: "" or "equals", "senior" (this farm gives that one tasks: it is our
    /// computer), "junior" (that farm gives this one tasks). Changed only with the other side's
    /// 2FA code, typed here and passed on.
    #[serde(default)]
    pub relation: String,
}

/// This farm's name for other farms (set in the panel; else the main computer's name).
pub fn own_name(st: &AppState) -> String {
    let n = st.settings.read().unwrap().farm_name.clone();
    if !n.is_empty() {
        return n;
    }
    let h = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
    if h.is_empty() {
        "farm".into()
    } else {
        h
    }
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.chars().count() <= 32 && n.chars().all(|c| c.is_alphanumeric() || "-_. ".contains(c))
}

fn slug(n: &str) -> String {
    let s: String = n.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "farm".into()
    } else {
        s.chars().take(32).collect()
    }
}

/// The full SHA-256 of this farm's CA file: other farms pin it.
pub fn ca_fingerprint(st: &AppState) -> String {
    use sha2::Digest;
    std::fs::read(&st.cfg.tls.ca_cert).map(|b| hex::encode(sha2::Sha256::digest(&b))).unwrap_or_default()
}

/// "https://host:7700/?pfi=pfi_…&ca=<sha256>" — what the other farm pastes.
pub struct Connect {
    pub url: String,
    pub invite: String,
    pub ca: String,
}

pub fn parse_connect(s: &str) -> Result<Connect, String> {
    let s = s.trim();
    let u = reqwest::Url::parse(s).map_err(|_| "a connection string from the other farm's Invitations page, https://…?pfi=…")?;
    if u.scheme() != "https" && !(u.scheme() == "http" && matches!(u.host_str(), Some("127.0.0.1") | Some("localhost"))) {
        return Err("the other farm's address must be https://".into());
    }
    let q: std::collections::HashMap<String, String> = u.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let invite = q.get("pfi").cloned().ok_or("the connection string has no pfi=…")?;
    if !invites::looks_like(&invite) {
        return Err("the token in the connection string looks wrong".into());
    }
    let ca = q.get("ca").cloned().unwrap_or_default().to_lowercase();
    if !ca.is_empty() && (ca.len() != 64 || !ca.chars().all(|c| c.is_ascii_hexdigit())) {
        return Err("the certificate fingerprint looks wrong".into());
    }
    let base = format!("{}://{}{}", u.scheme(), u.host_str().unwrap_or(""), u.port().map(|p| format!(":{p}")).unwrap_or_default());
    Ok(Connect { url: base, invite, ca })
}

/// A client for one farm: its own CA plus the public roots (a Let's Encrypt domain works too).
pub fn client(ca_pem: &str) -> anyhow::Result<reqwest::Client> {
    let mut b = reqwest::Client::builder().timeout(std::time::Duration::from_secs(60)).connect_timeout(std::time::Duration::from_secs(10));
    if !ca_pem.is_empty() {
        b = b.add_root_certificate(reqwest::Certificate::from_pem(ca_pem.as_bytes())?);
    }
    Ok(b.build()?)
}

/// The other farm's CA, fetched without trust and accepted only if its fingerprint matches.
async fn fetch_ca(url: &str, fp: &str) -> Result<String, String> {
    use sha2::Digest;
    if url.starts_with("http://") {
        return Ok(String::new());
    }
    let c = reqwest::Client::builder().danger_accept_invalid_certs(true).timeout(std::time::Duration::from_secs(15)).build().map_err(|e| e.to_string())?;
    let r = c.get(format!("{url}/ca.crt")).send().await.map_err(|e| format!("the other farm does not answer at {url}: {e}"))?;
    let pem = r.bytes().await.map_err(|e| e.to_string())?;
    if fp.is_empty() {
        return Err("the connection string has no certificate fingerprint (ca=…): copy it from the other farm's Invitations page".into());
    }
    if hex::encode(sha2::Sha256::digest(&pem)) != fp {
        return Err("the other farm's certificate does not match the fingerprint: a wrong address, or someone in between".into());
    }
    String::from_utf8(pem.to_vec()).map_err(|_| "the certificate is not text".into())
}

#[derive(Deserialize, Default)]
pub struct LinkReq {
    /// The connection string of the farm to connect to.
    connect: String,
    /// Both ways: a level for the other farm here ("" — one way only).
    #[serde(default)]
    back_role: String,
    /// This farm's address as the other farm reaches it (for both ways).
    #[serde(default)]
    back_url: String,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Back {
    url: String,
    invite: String,
    ca: String,
}

#[derive(Serialize, Deserialize)]
pub struct AcceptReq {
    invite: String,
    name: String,
    #[serde(default)]
    farm_id: String,
    #[serde(default)]
    back: Option<Back>,
}

/// Connects to another farm with its connection string; returns the link.
pub async fn connect(st: &AppState, c: Connect, back: Option<Back>) -> Result<FarmLink, String> {
    let ca_pem = fetch_ca(&c.url, &c.ca).await?;
    let http = client(&ca_pem).map_err(|e| e.to_string())?;
    let me = own_name(st);
    let farm_id = st.settings.read().unwrap().farm_id.clone();
    let req = AcceptReq { invite: c.invite.clone(), name: me, farm_id, back };
    let r = http.post(format!("{}/api/v1/farm-link", c.url)).json(&req).send().await.map_err(|e| format!("the other farm does not answer: {e}"))?;
    let status = r.status();
    let v: serde_json::Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("the other farm refused: {}", v["error"].as_str().unwrap_or(status.as_str())));
    }
    let key = v["key"].as_str().filter(|k| k.starts_with("pff_")).ok_or("the other farm gave no key")?.to_string();
    let name = v["name"].as_str().map(|n| n.chars().take(32).collect::<String>()).filter(|n| valid_name(n)).unwrap_or_else(|| "farm".into());
    let mut link = FarmLink {
        name: name.clone(),
        url: c.url,
        ca_pem,
        key,
        role: v["role"].as_str().unwrap_or("viewer").into(),
        farm_id: v["farm_id"].as_str().unwrap_or("").chars().take(64).collect(),
        since: now(),
        computer: false,
        relation: String::new(),
    };
    let mut s = st.settings.read().unwrap().clone();
    // The same farm again: replace; another with the same name: a number.
    s.links.retain(|l| !(l.farm_id == link.farm_id && !l.farm_id.is_empty()) && l.url != link.url);
    let mut n = 2;
    while s.links.iter().any(|l| l.name == link.name) {
        link.name = format!("{name} {n}");
        n += 1;
    }
    s.links.push(link.clone());
    st.save_settings(s).map_err(|e| e.to_string())?;
    tracing::warn!(farm = %link.name, role = %link.role, "connected to another farm");
    if let Some(b) = v["back_error"].as_str() {
        return Err(format!("connected to {} ({}), but its way back here failed: {b}", link.name, link.role));
    }
    Ok(link)
}

/// The other farm asks to come in with our invitation: it gets an account and a key.
pub async fn accept(State(st): State<Shared>, Json(r): Json<AcceptReq>) -> ApiResult<serde_json::Value> {
    let name: String = r.name.chars().filter(|c| c.is_alphanumeric() || "-_. ".contains(*c)).take(32).collect();
    if name.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "name the farm"));
    }
    let inv = invites::redeem(&st, &r.invite, "farm", &format!("farm:{name}"))?;
    let mut b = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
    let key = format!("pff_{}", hex::encode(b));
    let acct = format!("farm:{}", slug(&name));
    let mut s = st.settings.read().unwrap().clone();
    s.accounts.retain(|a| a.name != acct);
    s.accounts.push(accounts::Account {
        name: acct.clone(),
        role: inv.role.clone(),
        pass_hash: sha256_hex(&key),
        nodes: if inv.role == "operator" { inv.nodes.clone() } else { vec![] },
        since: now(),
        kind: "farm".into(),
        salt: r.farm_id.chars().take(64).collect(),
        ..Default::default()
    });
    st.save_settings(s)?;
    tracing::warn!(farm = %acct, role = %inv.role, "another farm connected here");
    let mut out = serde_json::json!({ "key": key, "name": own_name(&st), "farm_id": st.settings.read().unwrap().farm_id, "role": inv.role });
    // Both ways: connect back with the token it brought.
    if let Some(back) = r.back {
        let res = match parse_connect(&format!("{}/?pfi={}&ca={}", back.url.trim_end_matches('/'), back.invite, back.ca)) {
            Ok(c) => connect(&st, c, None).await.map(|_| ()),
            Err(e) => Err(e),
        };
        if let Err(e) = res {
            out["back_error"] = serde_json::json!(e);
        }
    }
    Ok(Json(out))
}

/// A farm key ("pff_…") stands for its account.
pub fn farm_account(st: &AppState, token: &str) -> Option<accounts::Account> {
    let h = sha256_hex(token);
    st.settings.read().unwrap().accounts.iter().find(|a| a.kind == "farm" && secret_eq(&a.pass_hash, &h)).cloned()
}

/// What another farm shows on its island.
pub async fn summary(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let total = rows.len();
    let online = rows.iter().filter(|n| n.status == NodeStatus::Active && n.last_seen.is_some_and(|t| now().saturating_sub(t) < 120)).count();
    let apps = if st.cfg.standalone { vec![] } else { st.kube.app_statuses(&st.all_apps()).await.unwrap_or_default() };
    let s = st.settings.read().unwrap().clone();
    let who = accounts::who(&st, &headers).map(|(n, r)| serde_json::json!({ "name": n, "role": r }));
    Ok(Json(serde_json::json!({
        "name": own_name(&st), "farm_id": s.farm_id, "version": env!("PF_VERSION"),
        "nodes": total, "online": online,
        "apps_installed": apps.iter().filter(|a| a.installed).count(), "apps_running": apps.iter().filter(|a| a.ready).count(),
        "vms": s.vms.len(), "you": who,
        "pool": crate::pool::capacity(&st),
    })))
}

// ---------- the owner's side ----------

pub async fn list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let links = st.settings.read().unwrap().links.clone();
    let mut tasks = vec![];
    for l in links.clone() {
        tasks.push(tokio::spawn(async move {
            let Ok(c) = client(&l.ca_pem) else { return serde_json::json!({ "error": "bad certificate" }) };
            match c.get(format!("{}/api/v1/farm-summary", l.url)).bearer_auth(&l.key).timeout(std::time::Duration::from_secs(8)).send().await {
                Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
                Ok(r) if r.status() == StatusCode::UNAUTHORIZED || r.status() == StatusCode::FORBIDDEN => {
                    serde_json::json!({ "error": "the other farm took the access away" })
                }
                Ok(r) => serde_json::json!({ "error": format!("answers {}", r.status()) }),
                Err(_) => serde_json::json!({ "error": "does not answer" }),
            }
        }));
    }
    let mut out = vec![];
    let accounts = st.settings.read().unwrap().accounts.clone();
    let mut changed: Vec<(String, String)> = vec![];
    for (l, t) in links.iter().zip(tasks) {
        let sum = t.await.unwrap_or_default();
        // The other farm may have changed our level there: keep the link in step.
        let mut l = l.clone();
        if let Some(r) = sum["you"]["role"].as_str().filter(|r| accounts::ROLES.contains(r) && *r != l.role) {
            changed.push((l.name.clone(), r.to_string()));
            l.role = r.to_string();
            if r != "admin" {
                l.computer = false;
            }
        }
        // Its level here: the account it made with its farm id.
        let here = accounts
            .iter()
            .find(|a| a.kind == "farm" && ((!l.farm_id.is_empty() && a.salt == l.farm_id) || a.name == format!("farm:{}", slug(&l.name))))
            .map(|a| a.role.clone())
            .unwrap_or_default();
        out.push(serde_json::json!({
            "name": l.name, "url": l.url, "role": l.role, "since": l.since, "summary": sum,
            "here": here, "access": relation(&l.role, &here), "computer": l.computer,
            "relation": if l.relation.is_empty() { "equals" } else { l.relation.as_str() },
        }));
    }
    if !changed.is_empty() {
        let mut s = st.settings.read().unwrap().clone();
        for (n, r) in changed {
            if let Some(l) = s.links.iter_mut().find(|l| l.name == n) {
                tracing::warn!(farm = %n, from = %l.role, to = %r, "our level on another farm changed");
                l.computer &= r == "admin";
                l.role = r;
            }
        }
        st.save_settings(s)?;
    }
    // Farms that have access here.
    let guests: Vec<_> = st
        .settings
        .read()
        .unwrap()
        .accounts
        .iter()
        .filter(|a| a.kind == "farm")
        .map(|a| serde_json::json!({ "name": a.name, "role": a.role, "last_login": a.last_login, "onward": a.onward }))
        .collect();
    Ok(Json(serde_json::json!({ "farms": out, "guests": guests, "me": own_name(&st), "ca": ca_fingerprint(&st) })))
}

pub async fn add(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<LinkReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let c = parse_connect(&r.connect).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    let back = if r.back_role.is_empty() {
        None
    } else {
        if !accounts::ROLES.contains(&r.back_role.as_str()) {
            return Err(err(StatusCode::BAD_REQUEST, "the level for the other farm: viewer, operator or admin"));
        }
        let back_url = r.back_url.trim().trim_end_matches('/').to_string();
        if !(back_url.starts_with("https://") || back_url.starts_with("http://127.0.0.1")) {
            return Err(err(StatusCode::BAD_REQUEST, "this farm's address as the other one reaches it: https://…"));
        }
        let (token, _) =
            invites::make(&st, &format!("farm {}", c.url), &r.back_role, vec![], invites::Channels { farm: true, ..Default::default() }, 1, 1, "owner")?;
        Some(Back { url: back_url, invite: token, ca: ca_fingerprint(&st) })
    };
    let link = connect(&st, c, back).await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(serde_json::json!({ "name": link.name, "role": link.role })))
}

pub async fn remove(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let Some(l) = s.links.iter().find(|l| l.name == name).cloned() else { return Err(err(StatusCode::NOT_FOUND, "no such farm")) };
    s.links.retain(|x| x.name != name);
    st.save_settings(s)?;
    // Tell the other farm to drop our account (best effort).
    if let Ok(c) = client(&l.ca_pem) {
        let _ = c.delete(format!("{}/api/v1/farm-link", l.url)).bearer_auth(&l.key).timeout(std::time::Duration::from_secs(8)).send().await;
    }
    Ok(Json(serde_json::json!({ "removed": name })))
}

/// The parts of a /split that went to farms working as computers of this one: job → lines.
fn split_notes() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<String>>> {
    static N: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Vec<String>>>> = std::sync::OnceLock::new();
    N.get_or_init(Default::default)
}

pub fn split_note(job: &str) -> Vec<String> {
    split_notes().lock().unwrap().get(job).cloned().unwrap_or_default()
}

/// A /split over numbers or a list: farms working as computers of this one take their share
/// (by their power) as a /split of their own; this farm keeps the rest. A part that came from
/// another farm is not passed on again.
pub async fn split_to_farms(st: &AppState, j: &mut crate::orchestrator::JobRequest, ru: bool) {
    if j.name.contains("-f-") || (j.items.is_empty() && j.range_to <= j.range_from) {
        return;
    }
    // The farm's power: asked now (the pool's sweeper asks only while it has work).
    crate::pool::refresh_power(st).await;
    let shares = crate::pool::farm_shares(st);
    if shares.is_empty() {
        return;
    }
    let mine = crate::pool::local_threads(st) as u64;
    let total: u64 = mine + shares.iter().map(|s| s.1 as u64).sum::<u64>();
    let mut notes = vec![];
    for (l, threads) in shares {
        // A job name the other farm's cluster takes: latin, short (a farm's name may be "Дача").
        let part = format!("{}-f-{}", j.name.chars().take(40).collect::<String>().trim_end_matches('-'), &crate::sha256_hex(&l.name)[..6]);
        let spec = if !j.items.is_empty() {
            let n = (j.items.len() as u64 * threads as u64 / total) as usize;
            if n == 0 || n >= j.items.len() {
                continue;
            }
            let taken: Vec<String> = j.items.split_off(j.items.len() - n);
            format!("items={}", taken.join(","))
        } else {
            let span = j.range_to - j.range_from + 1;
            let n = span * threads as i64 / total as i64;
            if n <= 0 || n >= span {
                continue;
            }
            let from = j.range_to - n + 1;
            let s = format!("range={from}-{}", j.range_to);
            j.range_to = from - 1;
            s
        };
        let image = if j.image.is_empty() { String::new() } else { format!(" image={}", j.image) };
        let line = format!("/split name={part}{image} {spec} {}", j.shell);
        let a = send(st, &l, &line, "", if ru { "ru" } else { "en" }, false, 0).await;
        let ok = a.text.contains(&part);
        tracing::info!(farm = %l.name, %part, ok, "a share of the split went to a junior farm");
        notes.push(if ok {
            if ru {
                format!("🏝 {}: своя часть ({spec}) — результат: @{} /result {part}", l.name, l.name)
            } else {
                format!("🏝 {}: its share ({spec}) — result: @{} /result {part}", l.name, l.name)
            }
        } else {
            format!("⚠️ {}: {}", l.name, a.text.lines().last().unwrap_or(""))
        });
    }
    if !notes.is_empty() {
        split_notes().lock().unwrap().insert(j.name.clone(), notes);
    }
}

/// Who is who: "equals" (both admins), "junior" (this farm runs it), "senior" (it runs this
/// farm), "view" (only looks).
pub fn relation(there: &str, here: &str) -> &'static str {
    match (there == "admin", here == "admin") {
        (true, true) => "equals",
        (true, false) => "junior",
        (false, true) => "senior",
        _ => "view",
    }
}

#[derive(Deserialize)]
pub struct ComputerReq {
    on: bool,
}

/// PUT /api/v1/farms/{name}/computer: that farm as one more computer of this one (or back).
pub async fn set_computer(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap, Json(r): Json<ComputerReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let mut s = st.settings.read().unwrap().clone();
    let Some(l) = s.links.iter_mut().find(|l| l.name == name) else { return Err(err(StatusCode::NOT_FOUND, "no such farm")) };
    if r.on && l.role != "admin" {
        return Err(err(StatusCode::CONFLICT, "only an equal or a junior farm can be a computer of this one: it has to give this farm the admin level"));
    }
    l.computer = r.on;
    st.save_settings(s)?;
    tracing::warn!(farm = %name, on = r.on, "another farm as one computer of this farm");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct RelationReq {
    /// What this farm becomes: "senior", "junior" or "equals".
    want: String,
    /// The other farm's owner's 2FA code (its consent), passed on to it.
    #[serde(default)]
    code: String,
    /// This farm's owner's own code: a junior farm steps back to equals by itself.
    #[serde(default)]
    own_code: String,
}

fn flip(want: &str) -> &'static str {
    match want {
        "senior" => "junior",
        "junior" => "senior",
        _ => "equals",
    }
}

/// Wrong 2FA codes from other farms: (count, locked until).
fn relation_fails() -> &'static std::sync::Mutex<(u32, u64)> {
    static F: std::sync::OnceLock<std::sync::Mutex<(u32, u64)>> = std::sync::OnceLock::new();
    F.get_or_init(Default::default)
}

/// PUT /api/v1/farms/{name}/relation: become senior, junior or equals with that farm. Its
/// owner's 2FA code goes there from here: nobody has to open the other farm's panel.
pub async fn set_relation(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap, Json(r): Json<RelationReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let want = match r.want.as_str() {
        "senior" | "junior" | "equals" => r.want.clone(),
        _ => return Err(err(StatusCode::BAD_REQUEST, "want: senior, junior or equals")),
    };
    let l = st.settings.read().unwrap().links.iter().find(|l| l.name == name).cloned().ok_or_else(|| err(StatusCode::NOT_FOUND, "no such farm"))?;
    // A junior farm takes itself back with its own owner's code: the hardware is its owner's.
    let release = want == "equals" && l.relation == "junior";
    if release {
        if let Some(key) = st.totp_secret() {
            if !st.sessions.use_code(&key, &r.own_code, now()) {
                return Err(err(StatusCode::FORBIDDEN, "this farm's own 2FA code is needed to step back to equals"));
            }
        }
    } else if r.code.trim().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "the other farm's 2FA code: its owner agrees by it"));
    }
    let c = client(&l.ca_pem).map_err(|e| err(StatusCode::BAD_GATEWAY, &e.to_string()))?;
    let resp = c
        .post(format!("{}/api/v1/farm-relation", l.url))
        .bearer_auth(&l.key)
        .json(&serde_json::json!({ "want": flip(&want), "code": r.code.trim(), "release": release }))
        .send()
        .await
        .map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{} does not answer: {e}", l.name)))?;
    if !resp.status().is_success() {
        let s = resp.status();
        let v: serde_json::Value = resp.json().await.unwrap_or_default();
        let code = if s == StatusCode::FORBIDDEN { StatusCode::FORBIDDEN } else { StatusCode::BAD_GATEWAY };
        return Err(AppError(code, format!("{}: {}", l.name, v["error"].as_str().unwrap_or(s.as_str()))));
    }
    let mut s = st.settings.read().unwrap().clone();
    if want == "junior" {
        // The senior farm gives the tasks here: its account gets the admin level.
        if let Some(a) =
            s.accounts.iter_mut().find(|a| a.kind == "farm" && ((!l.farm_id.is_empty() && a.salt == l.farm_id) || a.name == format!("farm:{}", slug(&l.name))))
        {
            a.role = "admin".into();
        }
    }
    if let Some(x) = s.links.iter_mut().find(|x| x.name == name) {
        x.relation = want.clone();
        if want == "senior" {
            x.role = "admin".into();
        }
        x.computer = want == "senior";
    }
    st.save_settings(s)?;
    tracing::warn!(farm = %name, relation = %want, "farm seniority changed, agreed by the other side");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct PeerRelationReq {
    want: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    release: bool,
}

/// POST /api/v1/farm-relation: another farm asks for a new order between us with our owner's
/// 2FA code. A farm that is our junior steps back to equals without it (its owner's call).
pub async fn accept_relation(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<PeerRelationReq>) -> Result<StatusCode, AppError> {
    let token = bearer(&headers).unwrap_or("");
    let acct = farm_account(&st, token).ok_or_else(|| err(StatusCode::FORBIDDEN, "only a connected farm"))?;
    let want = match r.want.as_str() {
        "senior" | "junior" | "equals" => r.want.clone(),
        _ => return Err(err(StatusCode::BAD_REQUEST, "want: senior, junior or equals")),
    };
    let mut s = st.settings.read().unwrap().clone();
    let back = s.links.iter().position(|l| (!acct.salt.is_empty() && l.farm_id == acct.salt) || format!("farm:{}", slug(&l.name)) == acct.name);
    let current = back.map(|i| s.links[i].relation.clone()).unwrap_or_default();
    // A farm that is our junior may always go back to equals: its owner already said so there.
    let free = r.release && want == "equals" && current == "senior";
    if !free {
        let n = now();
        let mut f = relation_fails().lock().unwrap();
        if n < f.1 {
            return Err(AppError(StatusCode::TOO_MANY_REQUESTS, format!("too many wrong codes: wait {} s", f.1 - n)));
        }
        match st.totp_secret() {
            Some(key) if st.sessions.use_code(&key, &r.code, n) => *f = (0, 0),
            Some(_) => {
                f.0 += 1;
                if f.0 >= 5 {
                    *f = (0, n + 300);
                }
                return Err(err(StatusCode::FORBIDDEN, "wrong 2FA code of this farm's owner"));
            }
            None => {
                return Err(err(
                    StatusCode::FORBIDDEN,
                    "this farm has no two-factor sign-in: its owner agrees only in its own panel (Settings → Signing in first)",
                ))
            }
        }
    }
    match want.as_str() {
        // We become junior: that farm gives us tasks with the admin level here.
        "junior" => {
            if let Some(a) = s.accounts.iter_mut().find(|a| a.name == acct.name) {
                a.role = "admin".into();
            }
            if let Some(i) = back {
                s.links[i].relation = "junior".into();
                s.links[i].computer = false;
            }
        }
        // We become senior: that farm is our computer; we need our own way to it.
        "senior" => {
            let Some(i) = back else {
                return Err(err(StatusCode::CONFLICT, "connect both ways first: the senior farm needs its own link to the junior one"));
            };
            s.links[i].relation = "senior".into();
            s.links[i].role = "admin".into();
            s.links[i].computer = true;
        }
        _ => {
            if let Some(i) = back {
                s.links[i].relation = "equals".into();
                s.links[i].computer = false;
            }
        }
    }
    st.save_settings(s)?;
    tracing::warn!(farm = %acct.name, relation = %want, "farm seniority changed by the other farm");
    Ok(StatusCode::NO_CONTENT)
}

/// The other farm says goodbye: its account here goes.
pub async fn leave(State(st): State<Shared>, headers: HeaderMap) -> Result<StatusCode, AppError> {
    let t = bearer(&headers).filter(|t| t.starts_with("pff_")).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "a farm key"))?;
    let a = farm_account(&st, t).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "unknown farm"))?;
    let mut s = st.settings.read().unwrap().clone();
    s.accounts.retain(|x| x.name != a.name);
    st.save_settings(s)?;
    tracing::warn!(farm = %a.name, "another farm disconnected");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct NameReq {
    name: String,
}

pub async fn rename_self(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NameReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let n = r.name.trim().to_string();
    if !n.is_empty() && !valid_name(&n) {
        return Err(err(StatusCode::BAD_REQUEST, "the name: letters, digits, spaces, - _ ."));
    }
    let mut s = st.settings.read().unwrap().clone();
    s.farm_name = n;
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Everything the panel does, about another farm: the call goes there with this farm's key.
pub async fn proxy(State(st): State<Shared>, Path((name, rest)): Path<(String, String)>, headers: HeaderMap, req: Request) -> Result<Response, AppError> {
    require_admin(&st, &headers)?;
    let l = st.settings.read().unwrap().links.iter().find(|l| l.name == name).cloned().ok_or_else(|| err(StatusCode::NOT_FOUND, "no such farm"))?;
    if rest.contains("..") {
        return Err(err(StatusCode::BAD_REQUEST, "not through another farm"));
    }
    // Through farm after farm (where each owner allows it): never in a circle, at most 3 hops.
    let hops = hops_of(&headers);
    if hops >= MAX_HOPS {
        return Err(err(StatusCode::LOOP_DETECTED, "too many farms in a row"));
    }
    let q = req.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
    let method = req.method().clone();
    let ctype = req.headers().get(axum::http::header::CONTENT_TYPE).cloned();
    let body = axum::body::to_bytes(req.into_body(), 8 << 20).await.map_err(|_| err(StatusCode::PAYLOAD_TOO_LARGE, "too large"))?;
    let c = client(&l.ca_pem).map_err(|e| AppError(StatusCode::BAD_GATEWAY, e.to_string()))?;
    let mut rq = c.request(method, format!("{}/api/v1/{rest}{q}", l.url)).bearer_auth(&l.key).header(HOPS, (hops + 1).to_string()).body(body);
    if let Some(ct) = ctype {
        rq = rq.header(axum::http::header::CONTENT_TYPE, ct);
    }
    let r = rq.send().await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("{} does not answer: {e}", l.name)))?;
    let status = r.status();
    let ct = r.headers().get(axum::http::header::CONTENT_TYPE).cloned();
    let cd = r.headers().get(axum::http::header::CONTENT_DISPOSITION).cloned();
    let bytes = r.bytes().await.map_err(|e| AppError(StatusCode::BAD_GATEWAY, e.to_string()))?;
    // Their "who are you" must not sign the owner out here.
    let status = if status == StatusCode::UNAUTHORIZED { StatusCode::FORBIDDEN } else { status };
    let mut resp = Response::builder().status(status.as_u16());
    if let Some(ct) = ct {
        resp = resp.header(axum::http::header::CONTENT_TYPE, ct);
    }
    if let Some(cd) = cd {
        resp = resp.header(axum::http::header::CONTENT_DISPOSITION, cd);
    }
    Ok(resp.body(axum::body::Body::from(bytes)).unwrap_or_default())
}

/// How many farms a call has already passed through.
pub const HOPS: &str = "x-pf-hops";
const MAX_HOPS: u32 = 3;

pub fn hops_of(headers: &HeaderMap) -> u32 {
    headers.get(HOPS).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0)
}

#[derive(Deserialize)]
pub struct OnwardReq {
    onward: String,
}

/// PUT /api/v1/farm-guests/{name}/onward: the owner sets how far an admin-level farm may go on.
pub async fn set_onward(State(st): State<Shared>, Path(name): Path<String>, headers: HeaderMap, Json(r): Json<OnwardReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let v = if r.onward == "none" { String::new() } else { r.onward };
    if !accounts::ONWARD.contains(&v.as_str()) {
        return Err(err(StatusCode::BAD_REQUEST, "none, limited or full"));
    }
    let mut s = st.settings.read().unwrap().clone();
    let a = s.accounts.iter_mut().find(|a| a.name == name && a.kind == "farm").ok_or_else(|| err(StatusCode::NOT_FOUND, "no such farm here"))?;
    if a.role != "admin" && !v.is_empty() {
        return Err(err(StatusCode::CONFLICT, "only a farm with the admin level can be let further"));
    }
    a.onward = v;
    st.save_settings(s).map_err(|e| AppError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// The AI's farm_task can use connected farms too.
pub fn as_brain_farm(l: &FarmLink) -> brain::Farm {
    brain::Farm { name: l.name.clone(), url: l.url.clone(), token: l.key.clone(), ca_pem: l.ca_pem.clone() }
}

/// Is "name" a computer of this farm (its name, short name or "@this")?
fn local_node(st: &AppState, name: &str) -> bool {
    if tgcmd::THIS.contains(&name.to_lowercase().as_str()) || st.settings.read().unwrap().node_labels.values().any(|l| l.eq_ignore_ascii_case(name)) {
        return true;
    }
    st.db.lock().unwrap().list().unwrap_or_default().iter().any(|r| r.name.eq_ignore_ascii_case(name) || r.node_id == name)
}

/// The farm part of a chat line, split off: "@office@pc1 df -h" -> (office, "@pc1 df -h"),
/// "@office df -h" -> (office, "df -h"): that farm's orchestrator picks the computer.
/// A computer here with the same name wins over a farm, unless the farm is written "@office@".
pub fn split_farm(names: &[String], text: &str, is_node: impl Fn(&str) -> bool) -> Option<(String, String)> {
    let t = text.trim();
    let first = t.split_whitespace().next()?;
    let rest = t[first.len()..].trim();
    let a = first.strip_prefix('@')?;
    let (farm, node, explicit) = match a.split_once('@') {
        Some((f, n)) => (f, n, true),
        None => (a, "", false),
    };
    if farm.is_empty() || node.contains('@') {
        return None;
    }
    let name = names.iter().find(|n| n.eq_ignore_ascii_case(farm) || slug(n) == slug(farm))?;
    if !explicit && is_node(farm) {
        return None;
    }
    let line = if node.is_empty() { rest.to_string() } else { format!("@{node} {rest}").trim().to_string() };
    Some((name.clone(), line))
}

pub fn addressed(st: &AppState, text: &str) -> Option<(FarmLink, String)> {
    if !text.trim_start().starts_with('@') {
        return None;
    }
    let links = st.settings.read().unwrap().links.clone();
    let names: Vec<String> = links.iter().map(|l| l.name.clone()).collect();
    let (name, line) = split_farm(&names, text, |n| local_node(st, n))?;
    links.into_iter().find(|l| l.name == name).map(|l| (l, line))
}

/// That farm's answer, buttons and task marked so they come back through this farm.
#[derive(Default, Debug)]
pub struct Answer {
    pub text: String,
    pub keyboard: Option<serde_json::Value>,
    pub task: Option<String>,
}

/// Buttons of the other farm: "f:office|m:status", pressed here, go there.
pub fn mark_buttons(farm: &str, kb: &mut serde_json::Value, telegram: bool) {
    let Some(rows) = kb["inline_keyboard"].as_array_mut() else { return };
    for row in rows.iter_mut() {
        if let Some(bs) = row.as_array_mut() {
            for b in bs.iter_mut() {
                if let Some(d) = b["callback_data"].as_str() {
                    b["callback_data"] = serde_json::Value::String(format!("f:{farm}|{d}"));
                }
            }
            // Telegram takes at most 64 bytes of button data.
            if telegram {
                bs.retain(|b| b["callback_data"].as_str().is_some_and(|d| d.len() <= 64));
            }
        }
    }
    rows.retain(|r| r.as_array().is_some_and(|a| !a.is_empty()));
}

/// "f:office|y:abc" -> ("office", "y:abc").
pub fn button_of(data: &str) -> Option<(&str, &str)> {
    data.strip_prefix("f:")?.split_once('|')
}

fn header(l: &FarmLink) -> String {
    format!("🏝 {}", l.name)
}

/// A line or a pressed button for that farm's chat; it answers as its own console does.
pub async fn send(st: &AppState, l: &FarmLink, text: &str, button: &str, lang: &str, telegram: bool, hops: u32) -> Answer {
    if hops >= MAX_HOPS {
        return Answer { text: format!("{}\n⚠️ too many farms in a row", header(l)), ..Default::default() };
    }
    let wait = st.cfg.brain.command_timeout_secs + 90;
    let r = async {
        let c = client(&l.ca_pem).map_err(|e| e.to_string())?;
        let r = c
            .post(format!("{}/api/v1/console", l.url))
            .timeout(std::time::Duration::from_secs(wait))
            .bearer_auth(&l.key)
            .header(HOPS, (hops + 1).to_string())
            .json(&serde_json::json!({ "text": text, "button": button, "lang": lang }))
            .send()
            .await
            .map_err(|e| format!("{} does not answer: {e}", l.name))?;
        let status = r.status();
        let v: serde_json::Value = r.json().await.unwrap_or_default();
        match status.as_u16() {
            200 => Ok(v),
            401 | 403 => Err(format!("{} refused ({}): {}", l.name, l.role, v["error"].as_str().unwrap_or("no access"))),
            _ => Err(format!("{}: {} {}", l.name, status, v["error"].as_str().unwrap_or(""))),
        }
    }
    .await;
    match r {
        Err(e) => Answer { text: format!("{}\n⚠️ {e}", header(l)), ..Default::default() },
        Ok(v) => {
            let mut text = v["text"].as_str().unwrap_or("").to_string();
            if let Some(w) = v["open"].as_array() {
                let ru = lang.is_empty() || lang == "ru";
                text.push_str(&if ru {
                    format!("\n🪟 Окно {} открыто на той ферме: Фермы → {}", w.get(1).and_then(|x| x.as_str()).unwrap_or(""), l.name)
                } else {
                    format!("\n🪟 Window {} is open on that farm: Farms → {}", w.get(1).and_then(|x| x.as_str()).unwrap_or(""), l.name)
                });
            }
            let mut keyboard = v.get("keyboard").filter(|k| !k.is_null()).cloned();
            if let Some(k) = keyboard.as_mut() {
                mark_buttons(&l.name, k, telegram);
            }
            Answer { text: format!("{}\n{}", header(l), text.trim()).trim().to_string(), keyboard, task: v["task"].as_str().map(String::from) }
        }
    }
}

/// Waits for that farm's AI task: its answer, or its question with buttons that come back here.
pub async fn wait_task(st: &AppState, l: &FarmLink, id: &str, ru: bool, telegram: bool) -> Answer {
    let end = now() + st.cfg.brain.command_timeout_secs.max(300) * 2;
    let Ok(c) = client(&l.ca_pem) else { return Answer::default() };
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let t: serde_json::Value = match c.get(format!("{}/api/v1/brain/tasks/{id}", l.url)).bearer_auth(&l.key).send().await {
            Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
            Ok(r) => return Answer { text: format!("{}\n⚠️ {}", header(l), r.status()), ..Default::default() },
            Err(e) => return Answer { text: format!("{}\n⚠️ {e}", header(l)), ..Default::default() },
        };
        let status = t["status"].as_str().unwrap_or("");
        match status {
            "running" | "verifying" if now() < end => continue,
            "waiting_approval" => {
                let mut kb = serde_json::json!({"inline_keyboard": [[
                    {"text": if ru { "✅ Разрешить" } else { "✅ Allow" }, "callback_data": format!("y:{id}")},
                    {"text": if ru { "⛔ Запретить" } else { "⛔ Deny" }, "callback_data": format!("n:{id}")}
                ]]});
                mark_buttons(&l.name, &mut kb, telegram);
                let why = t["pending"]["reason"].as_str().unwrap_or("");
                return Answer {
                    text: format!("{}\n{}", header(l), if ru { format!("✋ Нужно разрешение: {why}") } else { format!("✋ Needs your permission: {why}") }),
                    keyboard: Some(kb),
                    task: Some(id.to_string()),
                };
            }
            "running" | "verifying" => {
                return Answer {
                    text: format!(
                        "{}\n{}",
                        header(l),
                        if ru {
                            format!("Задача {id} ещё идёт: Фермы → {}", l.name)
                        } else {
                            format!("Task {id} is still running: Farms → {}", l.name)
                        }
                    ),
                    task: Some(id.to_string()),
                    ..Default::default()
                }
            }
            _ => {
                let answer = t["steps"].as_array().and_then(|s| s.iter().rev().find(|x| x["kind"] == "answer")).and_then(|x| x["detail"].as_str());
                let text = answer.or(t["summary"].as_str()).filter(|x| !x.is_empty()).unwrap_or(status);
                return Answer { text: format!("{}\n{}", header(l), text), task: Some(id.to_string()), ..Default::default() };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farm_addresses() {
        let names = vec!["office".to_string(), "Дача 2".to_string()];
        let pc = |n: &str| n == "pc1" || n == "office2";
        assert_eq!(split_farm(&names, "@office@pc1 df -h", pc), Some(("office".into(), "@pc1 df -h".into())));
        assert_eq!(split_farm(&names, "@office df -h", pc), Some(("office".into(), "df -h".into())));
        assert_eq!(split_farm(&names, "@Office покажи диски", pc), Some(("office".into(), "покажи диски".into())));
        assert_eq!(split_farm(&names, "@office@pc1 /install files", pc), Some(("office".into(), "@pc1 /install files".into())));
        assert_eq!(split_farm(&names, "@дача-2@nas ls", pc), Some(("Дача 2".into(), "@nas ls".into())));
        assert_eq!(split_farm(&names, "@office", pc), Some(("office".into(), String::new())));
        assert_eq!(split_farm(&names, "@pc1 ls", pc), None);
        assert_eq!(split_farm(&names, "ssh me@office", pc), None);
        assert_eq!(split_farm(&names, "@a@b@c ls", pc), None);
        // A computer here named like the farm: the computer, unless "@office@".
        let clash = |n: &str| n == "office";
        assert_eq!(split_farm(&names, "@office ls", clash), None);
        assert_eq!(split_farm(&names, "@office@ ls", clash), Some(("office".into(), "ls".into())));
        let mut kb = serde_json::json!({"inline_keyboard": [[{"text": "a", "callback_data": "m:status"}, {"text": "b", "callback_data": "x".repeat(70)}]]});
        mark_buttons("office", &mut kb, true);
        assert_eq!(kb["inline_keyboard"][0].as_array().unwrap().len(), 1);
        assert_eq!(button_of(kb["inline_keyboard"][0][0]["callback_data"].as_str().unwrap()), Some(("office", "m:status")));
    }

    #[test]
    fn connection_strings() {
        let fp = "a".repeat(64);
        let c = parse_connect(&format!("https://192.168.1.10:7700/?pfi=pfi_abcdefghijklmnopqrstuvwx&ca={fp}")).unwrap();
        assert_eq!((c.url.as_str(), c.invite.as_str(), c.ca.as_str()), ("https://192.168.1.10:7700", "pfi_abcdefghijklmnopqrstuvwx", fp.as_str()));
        assert!(parse_connect("http://192.168.1.10:7700/?pfi=pfi_abcdefghijklmnopqrstuvwx").is_err());
        assert!(parse_connect("https://x.org/?ca=abc").is_err());
        assert!(parse_connect("https://x.org/?pfi=pfi_abcdefghijklmnopqrstuvwx&ca=zz").is_err());
        assert_eq!(slug("Дача 2"), "дача-2");
        assert_eq!(slug("Home Lab"), "home-lab");
        assert!(valid_name("Дача 2") && !valid_name("a/b"));
    }
}
