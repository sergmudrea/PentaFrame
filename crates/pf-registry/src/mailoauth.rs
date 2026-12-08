//! Mail without an app password: sign in to Microsoft (Outlook, Hotmail, Microsoft 365) or
//! Yandex once, by a code on any device (the device flow: the farm in the home network needs
//! no public address), and the farm sends with OAuth (SMTP XOAUTH2). Outlook.com no longer
//! takes passwords over SMTP at all, so there this is the only way.
//!
//! Each provider needs the owner's own app registration (its client ID): Microsoft Entra
//! "App registrations" with "Allow public client flows"; Yandex oauth.yandex.ru with the
//! mail:smtp access. Gmail does not allow mail access through the device flow: there the app
//! password stays.

use crate::*;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct MailOAuth {
    /// "microsoft" or "yandex".
    pub provider: String,
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    pub refresh_token: String,
}

pub struct Endpoints {
    pub device: &'static str,
    pub token: &'static str,
    pub scope: &'static str,
    pub smtp: (&'static str, u16),
}

pub fn endpoints(provider: &str) -> Option<Endpoints> {
    match provider {
        "microsoft" => Some(Endpoints {
            device: "https://login.microsoftonline.com/common/oauth2/v2.0/devicecode",
            token: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: "offline_access https://outlook.office.com/SMTP.Send",
            smtp: ("smtp-mail.outlook.com", 587),
        }),
        "yandex" => {
            Some(Endpoints { device: "https://oauth.yandex.ru/device/code", token: "https://oauth.yandex.ru/token", scope: "", smtp: ("smtp.yandex.ru", 465) })
        }
        _ => None,
    }
}

/// A fresh access token from the saved refresh token; the provider may hand a new refresh
/// token too (returned to be saved).
pub async fn access_token(http: &reqwest::Client, o: &MailOAuth) -> anyhow::Result<(String, Option<String>)> {
    let e = endpoints(&o.provider).ok_or_else(|| anyhow::anyhow!("unknown mail provider"))?;
    let mut form = vec![("grant_type", "refresh_token"), ("refresh_token", o.refresh_token.as_str()), ("client_id", o.client_id.as_str())];
    if !o.client_secret.is_empty() {
        form.push(("client_secret", o.client_secret.as_str()));
    }
    if !e.scope.is_empty() {
        form.push(("scope", e.scope));
    }
    let v: serde_json::Value = http.post(e.token).form(&form).timeout(std::time::Duration::from_secs(20)).send().await?.json().await?;
    let at = v["access_token"].as_str().ok_or_else(|| {
        anyhow::anyhow!(
            "the mail provider did not renew the access: {} (sign in again in the panel: Access → Mail)",
            v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("?")
        )
    })?;
    Ok((at.to_string(), v["refresh_token"].as_str().filter(|r| *r != o.refresh_token).map(String::from)))
}

/// Sends with OAuth when the mail settings have it, else with the password.
pub async fn send(st: &AppState, n: &remote::Notify, subject: &str, body: &str) -> anyhow::Result<()> {
    let mut n = n.clone();
    if let Some(o) = n.oauth.clone() {
        let (at, new_refresh) = access_token(&st.web, &o).await?;
        if let Some(r) = new_refresh {
            let mut s = st.settings.read().unwrap().clone();
            if let Some(m) = s.notify.as_mut().and_then(|m| m.oauth.as_mut()) {
                m.refresh_token = r;
            }
            let _ = st.save_settings(s);
        }
        n.access_token = at;
    }
    remote::send_mail(&n, subject, body).await
}

// ---------- signing in by a code ----------

#[derive(Clone, Default, Serialize)]
pub struct Flow {
    pub state: String,
    pub user_code: String,
    pub verification_uri: String,
    pub message: String,
}

fn flow() -> &'static Mutex<Flow> {
    static F: OnceLock<Mutex<Flow>> = OnceLock::new();
    F.get_or_init(Default::default)
}

#[derive(Deserialize)]
pub struct StartReq {
    provider: String,
    client_id: String,
    #[serde(default)]
    client_secret: String,
    /// The mailbox (sender and login).
    email: String,
    /// Where the emails go; empty: the same mailbox.
    #[serde(default)]
    to: String,
}

pub async fn start(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<StartReq>) -> ApiResult<Flow> {
    require_admin(&st, &headers)?;
    let e = endpoints(&r.provider).ok_or_else(|| err(StatusCode::BAD_REQUEST, "Microsoft or Yandex"))?;
    let email = r.email.trim().to_string();
    let to = if r.to.trim().is_empty() { email.clone() } else { r.to.trim().to_string() };
    if !remote::valid_email(&email) || !remote::valid_email(&to) {
        return Err(err(StatusCode::BAD_REQUEST, "the mailbox address looks wrong"));
    }
    let cid = r.client_id.trim().to_string();
    if cid.is_empty() || cid.len() > 100 || !cid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(err(StatusCode::BAD_REQUEST, "the client ID of your app registration"));
    }
    if r.provider == "yandex" && r.client_secret.trim().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "Yandex needs the app's client secret too"));
    }
    let mut form = vec![("client_id", cid.clone())];
    if !e.scope.is_empty() {
        form.push(("scope", e.scope.to_string()));
    }
    let v: serde_json::Value = st
        .web
        .post(e.device)
        .form(&form)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|x| AppError(StatusCode::BAD_GATEWAY, format!("the mail provider did not answer: {x}")))?
        .json()
        .await
        .map_err(|_| err(StatusCode::BAD_GATEWAY, "the mail provider's answer is not JSON"))?;
    let (Some(device), Some(code)) = (v["device_code"].as_str(), v["user_code"].as_str()) else {
        return Err(AppError(
            StatusCode::BAD_GATEWAY,
            format!("the provider refused: {}", v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("?")),
        ));
    };
    let uri = v["verification_uri"].as_str().or(v["verification_url"].as_str()).unwrap_or("").to_string();
    let f = Flow { state: "waiting".into(), user_code: code.into(), verification_uri: uri, message: String::new() };
    *flow().lock().unwrap() = f.clone();
    let interval = v["interval"].as_u64().unwrap_or(5).clamp(2, 30);
    let expires = v["expires_in"].as_u64().unwrap_or(900).min(1800);
    let (device, provider, secret) = (device.to_string(), r.provider.clone(), r.client_secret.trim().to_string());
    let st2 = st.clone();
    tokio::spawn(async move {
        let e = endpoints(&provider).unwrap();
        let until = now() + expires;
        while now() < until {
            tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
            let mut form = vec![("client_id", cid.clone())];
            if provider == "yandex" {
                form.push(("grant_type", "device_code".into()));
                form.push(("code", device.clone()));
                form.push(("client_secret", secret.clone()));
            } else {
                form.push(("grant_type", "urn:ietf:params:oauth:grant-type:device_code".into()));
                form.push(("device_code", device.clone()));
            }
            let Ok(resp) = st2.web.post(e.token).form(&form).send().await else { continue };
            let v: serde_json::Value = resp.json().await.unwrap_or_default();
            if let Some(rt) = v["refresh_token"].as_str() {
                let mut s = st2.settings.read().unwrap().clone();
                let old = s.notify.clone().unwrap_or(remote::Notify { smtp_port: 587, daily: true, ..Default::default() });
                s.notify = Some(remote::Notify {
                    email: to.clone(),
                    smtp_host: e.smtp.0.into(),
                    smtp_port: e.smtp.1,
                    smtp_user: email.clone(),
                    smtp_password: String::new(),
                    smtp_from: email.clone(),
                    oauth: Some(MailOAuth { provider: provider.clone(), client_id: cid.clone(), client_secret: secret.clone(), refresh_token: rt.into() }),
                    off: false,
                    ..old
                });
                let _ = st2.save_settings(s);
                let mut f = flow().lock().unwrap();
                f.state = "ok".into();
                f.message = format!("signed in: mail goes from {email} through {provider}");
                tracing::warn!(%email, %provider, "mail: signed in with OAuth");
                return;
            }
            match v["error"].as_str().unwrap_or("") {
                "authorization_pending" | "slow_down" | "" => continue,
                other => {
                    let mut f = flow().lock().unwrap();
                    f.state = "error".into();
                    f.message = v["error_description"].as_str().unwrap_or(other).to_string();
                    return;
                }
            }
        }
        let mut f = flow().lock().unwrap();
        if f.state == "waiting" {
            f.state = "error".into();
            f.message = "the code expired: start again".into();
        }
    });
    Ok(Json(f))
}

pub async fn state(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Flow> {
    require_admin(&st, &headers)?;
    Ok(Json(flow().lock().unwrap().clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers() {
        assert_eq!(endpoints("microsoft").unwrap().smtp, ("smtp-mail.outlook.com", 587));
        assert!(endpoints("yandex").unwrap().device.contains("device/code"));
        assert!(endpoints("gmail").is_none());
    }
}
