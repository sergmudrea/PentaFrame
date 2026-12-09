//! The owner's own computer: a laptop with the plugin opens the panel already signed in as the
//! owner when its user logs in, no password typed. The owner marks it once, with a 2FA code;
//! unmarking (or retiring the computer) ends it. Whoever can log into that computer is then
//! the farm's owner, so it is meant for the owner's personal laptop only.

use crate::*;
use serde::Deserialize;

fn is_owner(st: &AppState, headers: &HeaderMap) -> bool {
    matches!(accounts::who(st, headers), Some((n, _)) if n == "owner")
}

pub async fn list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Vec<String>> {
    require_admin(&st, &headers)?;
    Ok(Json(st.settings.read().unwrap().owner_devices.clone()))
}

#[derive(Deserialize)]
pub struct MarkReq {
    on: bool,
    #[serde(default)]
    code: String,
}

/// PUT /api/v1/nodes/{id}/owner-device: the owner marks or unmarks their own computer.
pub async fn mark(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap, Json(r): Json<MarkReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if !is_owner(&st, &headers) {
        return Err(err(StatusCode::FORBIDDEN, "only the owner marks their own computer"));
    }
    if r.on {
        let key = st
            .totp_secret()
            .ok_or_else(|| err(StatusCode::CONFLICT, "turn two-factor sign-in on first (Settings → Signing in): the computer gets the owner's door"))?;
        if !st.sessions.use_code(&key, &r.code, now()) {
            return Err(err(StatusCode::FORBIDDEN, "a fresh 2FA code is needed"));
        }
    }
    let node = st.db.lock().unwrap().by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "no such computer"))?;
    let mut s = st.settings.read().unwrap().clone();
    s.owner_devices.retain(|x| *x != id);
    if r.on {
        s.owner_devices.push(id.clone());
    }
    st.save_settings(s)?;
    tracing::warn!(node = %node.name, on = r.on, "the owner's own computer: the panel opens on it signed in");
    crate::forensic::write(&st, "", "owner", "owner device", &format!("{} {}", node.name, if r.on { "on" } else { "off" }), None);
    Ok(StatusCode::NO_CONTENT)
}

/// POST /api/v1/nodes/{id}/owner-session: the agent on the owner's computer (its node key) gets
/// a panel session for the owner.
pub async fn session(State(st): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let key = bearer(&headers).ok_or_else(|| err(StatusCode::UNAUTHORIZED, "node key required"))?;
    let node = st.db.lock().unwrap().by_id(&id)?.ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    match &node.node_key_hash {
        Some(h) if secret_eq(&sha256_hex(key), h) => {}
        _ => return Err(err(StatusCode::UNAUTHORIZED, "bad node key")),
    }
    if node.status != pf_proto::NodeStatus::Active || !st.settings.read().unwrap().owner_devices.contains(&id) {
        return Err(err(StatusCode::FORBIDDEN, "not the owner's computer"));
    }
    let (session, exp) = st.sessions.issue(now());
    tracing::warn!(node = %node.name, "the owner signed in from their own computer");
    crate::forensic::write(&st, "", "owner", "sign-in from the owner's computer", &node.name, None);
    Ok(Json(serde_json::json!({ "session": session, "expires": exp })))
}
