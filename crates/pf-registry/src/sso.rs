//! Sign-in with the company's accounts (OpenID Connect: Google Workspace, Microsoft Entra,
//! Keycloak, Authentik, Okta…). The farm is a "confidential client" with the authorization
//! code flow and PKCE. Only people with an account get in: the first time with an invitation
//! token (its role and computers become the account's); removing the account ends the access.
//!
//! The ID token comes straight from the provider's token endpoint over TLS, with the farm's
//! client secret: per OpenID Connect Core 3.1.3.7 the TLS check stands in for the signature;
//! issuer, audience, expiry and the one-time nonce are checked.

use crate::*;
use data_encoding::BASE64URL_NOPAD;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SsoSettings {
    /// https://accounts.google.com, https://login.microsoftonline.com/<tenant>/v2.0,
    /// https://keycloak.example.org/realms/<realm>…
    #[serde(default)]
    pub issuer: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    /// The button: "Войти через Google".
    #[serde(default)]
    pub label: String,
}

impl SsoSettings {
    pub fn on(&self) -> bool {
        !self.issuer.is_empty() && !self.client_id.is_empty()
    }
}

// ---------- sign-ins waiting for the provider ----------

struct Pending {
    /// An invitation typed before going to the provider (a first sign-in).
    invite: String,
    verifier: String,
    nonce: String,
    redirect: String,
    at: u64,
}

fn pending() -> &'static Mutex<HashMap<String, Pending>> {
    static P: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

fn rnd(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
    BASE64URL_NOPAD.encode(&b)
}

fn pkce(verifier: &str) -> String {
    use sha2::Digest;
    BASE64URL_NOPAD.encode(&sha2::Sha256::digest(verifier.as_bytes()))
}

/// Only https, except a provider on this machine (tests, a local Keycloak).
fn url_ok(u: &str) -> bool {
    u.starts_with("https://") || u.starts_with("http://127.0.0.1") || u.starts_with("http://localhost")
}

async fn discover(st: &AppState, issuer: &str) -> Result<serde_json::Value, AppError> {
    let url = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
    let v: serde_json::Value = st
        .web
        .get(&url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("the sign-in provider did not answer ({url}): {e}")))?
        .json()
        .await
        .map_err(|e| AppError(StatusCode::BAD_GATEWAY, format!("the provider's settings are not JSON: {e}")))?;
    for k in ["authorization_endpoint", "token_endpoint", "issuer"] {
        if !v[k].as_str().is_some_and(url_ok) {
            return Err(AppError(StatusCode::BAD_GATEWAY, format!("the provider has no usable {k}")));
        }
    }
    Ok(v)
}

/// The address the provider sends the person back to (register it there).
pub fn redirect_uri(headers: &HeaderMap) -> Option<String> {
    let host = headers.get(axum::http::header::HOST)?.to_str().ok()?;
    let ok = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    let proto = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).unwrap_or("https");
    let proto = if proto == "http" && (host.starts_with("127.0.0.1") || host.starts_with("localhost")) { "http" } else { "https" };
    ok.then(|| format!("{proto}://{host}/api/v1/sso/callback"))
}

#[derive(Deserialize)]
pub struct StartQ {
    #[serde(default)]
    login_hint: String,
    #[serde(default)]
    invite: String,
}

/// "Sign in with …": off to the provider.
pub async fn start(State(st): State<Shared>, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<StartQ>) -> Result<Response, AppError> {
    let s = st.settings.read().unwrap().sso.clone();
    if !s.on() {
        return Err(err(StatusCode::NOT_FOUND, "sign-in with company accounts is off"));
    }
    let d = discover(&st, &s.issuer).await?;
    let redirect = redirect_uri(&headers).ok_or_else(|| err(StatusCode::BAD_REQUEST, "unknown farm address"))?;
    let (state, nonce, verifier) = (rnd(24), rnd(24), rnd(48));
    let mut url =
        reqwest::Url::parse(d["authorization_endpoint"].as_str().unwrap_or("")).map_err(|_| err(StatusCode::BAD_GATEWAY, "bad authorization_endpoint"))?;
    {
        let mut p = url.query_pairs_mut();
        p.append_pair("response_type", "code")
            .append_pair("client_id", &s.client_id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("scope", "openid email profile")
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &pkce(&verifier))
            .append_pair("code_challenge_method", "S256");
        if !q.login_hint.is_empty() && q.login_hint.len() < 200 {
            p.append_pair("login_hint", &q.login_hint);
        }
    }
    {
        let mut g = pending().lock().unwrap();
        let n = now();
        g.retain(|_, p| p.at + 600 > n);
        if g.len() > 500 {
            return Err(err(StatusCode::TOO_MANY_REQUESTS, "too many sign-ins at once, try in a minute"));
        }
        g.insert(state, Pending { invite: q.invite.trim().chars().take(80).collect(), verifier, nonce, redirect, at: n });
    }
    Ok(axum::response::Redirect::to(url.as_str()).into_response())
}

#[derive(Deserialize)]
pub struct CallbackQ {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

fn page(body: &str) -> Response {
    axum::response::Html(format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>PENTAFRAME</title><body style='font-family:system-ui;max-width:520px;margin:60px auto;padding:0 18px'>{body}</body>"
    ))
    .into_response()
}

fn refused(why: &str) -> Response {
    let why = why.replace(['<', '>', '&', '"', '\''], " ");
    tracing::warn!("company sign-in refused: {why}");
    page(&format!("<h2>Вход не выполнен / Not signed in</h2><p>{why}</p><p><a href='/'>← PENTAFRAME</a></p>"))
}

/// Claims of the ID token, after the checks.
pub fn check_id_token(id_token: &str, issuer: &str, client_id: &str, nonce: &str, now: u64) -> Result<serde_json::Value, String> {
    let payload = id_token.split('.').nth(1).ok_or("the ID token is not a JWT")?;
    let bytes = BASE64URL_NOPAD.decode(payload.trim_end_matches('=').as_bytes()).map_err(|_| "the ID token is not base64url")?;
    let c: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| "the ID token is not JSON")?;
    if c["iss"].as_str().map(|s| s.trim_end_matches('/')) != Some(issuer.trim_end_matches('/')) {
        return Err("the ID token is from another issuer".into());
    }
    let aud_ok = match &c["aud"] {
        serde_json::Value::String(a) => a == client_id,
        serde_json::Value::Array(a) => a.iter().any(|x| x == client_id),
        _ => false,
    };
    if !aud_ok {
        return Err("the ID token is for another application".into());
    }
    if c["exp"].as_u64().unwrap_or(0) + 60 < now {
        return Err("the ID token has expired".into());
    }
    if !secret_eq(c["nonce"].as_str().unwrap_or(""), nonce) {
        return Err("the ID token does not belong to this sign-in".into());
    }
    if c["email_verified"] == serde_json::json!(false) || c["email_verified"] == serde_json::json!("false") {
        return Err("the e-mail is not verified by the provider".into());
    }
    Ok(c)
}

/// Back from the provider: the code becomes a session of the farm (or a clear refusal).
pub async fn callback(State(st): State<Shared>, axum::extract::Query(q): axum::extract::Query<CallbackQ>) -> Response {
    if !q.error.is_empty() {
        return refused(&format!("{}: {}", q.error, q.error_description));
    }
    let Some(p) = pending().lock().unwrap().remove(&q.state) else {
        return refused("this sign-in link is old or was used already: start again");
    };
    if p.at + 600 < now() || q.code.is_empty() {
        return refused("the sign-in took too long: start again");
    }
    let s = st.settings.read().unwrap().sso.clone();
    if !s.on() {
        return refused("sign-in with company accounts is off");
    }
    let d = match discover(&st, &s.issuer).await {
        Ok(d) => d,
        Err(AppError(_, e)) => return refused(&e),
    };
    let form = [
        ("grant_type", "authorization_code"),
        ("code", q.code.as_str()),
        ("redirect_uri", p.redirect.as_str()),
        ("client_id", s.client_id.as_str()),
        ("client_secret", s.client_secret.as_str()),
        ("code_verifier", p.verifier.as_str()),
    ];
    let r = st.web.post(d["token_endpoint"].as_str().unwrap_or("")).form(&form).timeout(std::time::Duration::from_secs(20)).send().await;
    let v: serde_json::Value = match r {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
        Ok(r) => {
            let st = r.status();
            let t = r.text().await.unwrap_or_default();
            return refused(&format!("the provider refused the code ({st}): {}", t.chars().take(300).collect::<String>()));
        }
        Err(e) => return refused(&format!("the provider did not answer: {e}")),
    };
    let claims = match check_id_token(v["id_token"].as_str().unwrap_or(""), d["issuer"].as_str().unwrap_or(""), &s.client_id, &p.nonce, now()) {
        Ok(c) => c,
        Err(e) => return refused(&e),
    };
    let email = claims["email"].as_str().unwrap_or("").to_lowercase();
    if !invites::valid_email(&email) {
        return refused("the provider gave no e-mail address");
    }
    let known = st.settings.read().unwrap().accounts.iter().any(|a| a.name == email);
    if known {
        return signed_in(&st, &email);
    }
    if !p.invite.is_empty() {
        return match invites::sso_account(&st, &email, &p.invite) {
            Ok(_) => signed_in(&st, &email),
            Err(AppError(_, e)) => refused(&e),
        };
    }
    // The first time without a token: ask for it (the e-mail is verified, kept 10 minutes).
    let claim = rnd(24);
    {
        let mut g = claim_store().lock().unwrap();
        let n = now();
        g.retain(|_, (_, t)| *t + 600 > n);
        g.insert(claim.clone(), (email.clone(), n));
    }
    let e = email.replace(['<', '>', '&', '"', '\''], " ");
    page(&format!(
        "<h2>{e}</h2><p>Первый вход: введите токен приглашения, который вам дали.<br>First sign-in: enter the invitation token you were given.</p>\
         <form id=f><input id=t placeholder='pfi_…' style='width:100%;padding:10px;font:inherit' autocomplete=off><p><button style='padding:10px 18px;font:inherit'>OK</button></p></form><p id=m style='color:#b33'></p>\
         <script>document.getElementById('f').onsubmit=async e=>{{e.preventDefault();const r=await fetch('/api/v1/sso/claim',{{method:'POST',headers:{{'content-type':'application/json'}},body:JSON.stringify({{claim:'{claim}',invite:document.getElementById('t').value.trim()}})}});const d=await r.json().catch(()=>({{}}));if(r.ok){{try{{sessionStorage.setItem('pf_token',d.session)}}catch(x){{}}location.replace('/')}}else document.getElementById('m').textContent=d.error||r.status}}</script>"
    ))
}

fn claim_store() -> &'static Mutex<HashMap<String, (String, u64)>> {
    static C: OnceLock<Mutex<HashMap<String, (String, u64)>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn signed_in(st: &AppState, email: &str) -> Response {
    let (session, _) = accounts::open_session(email);
    let role = st.settings.read().unwrap().accounts.iter().find(|a| a.name == email).map(|a| a.role.clone()).unwrap_or_default();
    tracing::warn!(user = %email, %role, "company sign-in");
    audit::log(st, &format!("panel:{email}"), "in", "farm", &format!("signed in with the company account as {role}"), Some(true), None);
    page(&format!("<p>…</p><script>try{{sessionStorage.setItem('pf_token','{session}')}}catch(e){{}}location.replace('/')</script>"))
}

#[derive(Deserialize)]
pub struct ClaimReq {
    claim: String,
    invite: String,
}

/// The invitation for a first company sign-in.
pub async fn claim(State(st): State<Shared>, Json(r): Json<ClaimReq>) -> ApiResult<serde_json::Value> {
    let email = {
        let g = claim_store().lock().unwrap();
        g.get(&r.claim).filter(|(_, t)| *t + 600 > now()).map(|(e, _)| e.clone())
    }
    .ok_or_else(|| err(StatusCode::GONE, "sign in with the company account again"))?;
    invites::sso_account(&st, &email, &r.invite)?;
    claim_store().lock().unwrap().remove(&r.claim);
    let (session, expires_at) = accounts::open_session(&email);
    tracing::warn!(user = %email, "company account registered with an invitation");
    Ok(Json(serde_json::json!({ "session": session, "expires_at": expires_at })))
}

// ---------- the owner's side ----------

fn view(s: &SsoSettings) -> serde_json::Value {
    serde_json::json!({
        "issuer": s.issuer, "client_id": s.client_id, "has_secret": !s.client_secret.is_empty(),
        "label": s.label, "on": s.on(),
    })
}

pub async fn get_config(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().sso.clone();
    let mut v = view(&s);
    v["redirect_uri"] = serde_json::json!(redirect_uri(&headers));
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct ConfigReq {
    #[serde(default)]
    issuer: String,
    #[serde(default)]
    client_id: String,
    /// Empty: keep the saved one.
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    label: String,
}

pub async fn set_config(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<ConfigReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let issuer = r.issuer.trim().trim_end_matches('/').to_string();
    if !issuer.is_empty() {
        if !url_ok(&issuer) {
            return Err(err(StatusCode::BAD_REQUEST, "the provider's address must be https://"));
        }
        if r.client_id.trim().is_empty() {
            return Err(err(StatusCode::BAD_REQUEST, "the client ID from the provider is needed"));
        }
        // Check now, not at the first sign-in.
        let d = discover(&st, &issuer).await?;
        if d["issuer"].as_str().map(|s| s.trim_end_matches('/')) != Some(issuer.as_str()) {
            return Err(err(StatusCode::BAD_REQUEST, "the provider calls itself by another address: use its issuer exactly"));
        }
    }
    let mut s = st.settings.read().unwrap().clone();
    let secret = if r.client_secret.is_empty() { s.sso.client_secret.clone() } else { r.client_secret.trim().to_string() };
    s.sso = SsoSettings { issuer, client_id: r.client_id.trim().to_string(), client_secret: secret, label: r.label.trim().chars().take(40).collect() };
    st.save_settings(s.clone())?;
    tracing::warn!(on = s.sso.on(), "company sign-in saved");
    let mut v = view(&s.sso);
    v["redirect_uri"] = serde_json::json!(redirect_uri(&headers));
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(c: serde_json::Value) -> String {
        format!("{}.{}.sig", BASE64URL_NOPAD.encode(b"{\"alg\":\"RS256\"}"), BASE64URL_NOPAD.encode(c.to_string().as_bytes()))
    }

    #[test]
    fn tokens() {
        assert_eq!(pkce("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let c = serde_json::json!({"iss":"https://id.corp.com","aud":"farm","exp":2000,"nonce":"n1","email":"a@corp.com","email_verified":true});
        assert!(check_id_token(&jwt(c.clone()), "https://id.corp.com/", "farm", "n1", 1000).is_ok());
        assert!(check_id_token(&jwt(c.clone()), "https://evil.com", "farm", "n1", 1000).is_err());
        assert!(check_id_token(&jwt(c.clone()), "https://id.corp.com", "other", "n1", 1000).is_err());
        assert!(check_id_token(&jwt(c.clone()), "https://id.corp.com", "farm", "n2", 1000).is_err());
        assert!(check_id_token(&jwt(c.clone()), "https://id.corp.com", "farm", "n1", 5000).is_err());
        let mut u = c;
        u["email_verified"] = serde_json::json!(false);
        assert!(check_id_token(&jwt(u), "https://id.corp.com", "farm", "n1", 1000).is_err());
    }
}
