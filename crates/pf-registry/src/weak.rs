//! Small devices kept apart, and industrial (OT) equipment only with the owner's explicit consent.
//!
//! * The isolated network: requests from the networks of small devices (the farm's own gateway
//!   networks 10.79.0.0/16 and any the owner names, e.g. the router's IoT VLAN) reach only what a
//!   micro-agent needs: join, poll, the browser agent page and the farm's CA. Never the panel, the
//!   API, the console or the apps' pages, whatever key they carry.
//! * OT: PLCs, Modbus, S7, EtherNet/IP, OPC UA, BACnet, DNP3, IEC 104, CAN. Without consent the
//!   farm does not knock on their ports, gives no task to an OT capability and does not bring up a
//!   CAN bus. Consent is typed by an admin (a fixed phrase), logged with who and when, and can be
//!   taken back at any moment.

use crate::*;
use serde::{Deserialize, Serialize};

/// Ports of industrial protocols: knocked on only with consent.
pub const OT_PORTS: &[u16] = &[102, 502, 789, 1911, 2404, 4840, 20000, 44818, 47808];
/// Capabilities that touch industrial equipment.
pub const OT_CAPS: &[&str] = &["modbus", "s7", "opcua", "plc", "bacnet", "dnp3", "profinet", "ethercat", "ethernetip", "iec104", "can", "canopen", "j1939"];
pub const PHRASES: &[&str] = &["РАЗРЕШАЮ OT", "ALLOW OT"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OtConsent {
    pub by: String,
    pub at: u64,
}

pub fn ot_allowed(st: &AppState) -> bool {
    st.settings.read().unwrap().ot_consent.is_some()
}

pub fn is_ot_cap(c: &str) -> bool {
    let c = c.to_lowercase();
    OT_CAPS.iter().any(|x| c == *x || c.starts_with(&format!("{x}.")) || c.starts_with(&format!("{x}-")))
}

fn ot_text(st: &AppState, ru: bool) -> String {
    match st.settings.read().unwrap().ot_consent.clone() {
        Some(c) => {
            if ru {
                format!(
                    "🏭 OT разрешено ({} , {}). Ферма может опрашивать ПЛК и промышленные порты и давать задачи OT-устройствам. Забрать согласие: /ot off",
                    c.by,
                    fmt_time(c.at)
                )
            } else {
                format!(
                    "🏭 OT allowed ({}, {}). The farm may knock on PLC and industrial ports and give tasks to OT devices. Take it back: /ot off",
                    c.by,
                    fmt_time(c.at)
                )
            }
        }
        None => {
            if ru {
                "🏭 OT не разрешено: ферма не трогает промышленное оборудование (порты Modbus, S7, EtherNet/IP, OPC UA, BACnet, DNP3, IEC 104; шины CAN; задачи OT-возможностям). Разрешить — только если это ваше оборудование и вы понимаете риск: /ot allow РАЗРЕШАЮ OT".into()
            } else {
                "🏭 OT not allowed: the farm does not touch industrial equipment (Modbus, S7, EtherNet/IP, OPC UA, BACnet, DNP3, IEC 104 ports; CAN buses; tasks for OT capabilities). Allow it only for your own equipment and if you understand the risk: /ot allow ALLOW OT".into()
            }
        }
    }
}

fn fmt_time(t: u64) -> String {
    chrono_like(t)
}

/// "2026-12-09 01:30 UTC" without a date library.
fn chrono_like(t: u64) -> String {
    let days = (t / 86400) as i64;
    let (h, m) = ((t % 86400) / 3600, (t % 3600) / 60);
    // Civil from days (Howard Hinnant).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02} UTC")
}

pub fn set_ot(st: &AppState, allow: bool, phrase: &str, by: &str) -> Result<(), String> {
    let mut s = st.settings.read().unwrap().clone();
    if allow {
        if !PHRASES.iter().any(|p| p.eq_ignore_ascii_case(phrase.trim())) {
            return Err("type the phrase exactly: РАЗРЕШАЮ OT (or ALLOW OT)".into());
        }
        s.ot_consent = Some(OtConsent { by: by.to_string(), at: now() });
    } else {
        s.ot_consent = None;
    }
    st.save_settings(s).map_err(|e| format!("{e:#}"))?;
    forensic::write(st, "system", by, if allow { "OT allowed" } else { "OT consent taken back" }, "", None);
    tracing::warn!(%by, allow, "OT consent changed");
    Ok(())
}

#[derive(Deserialize)]
pub struct OtReq {
    allow: bool,
    #[serde(default)]
    confirm: String,
}

pub async fn api_ot_get(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let c = st.settings.read().unwrap().ot_consent.clone();
    Ok(Json(serde_json::json!({ "allowed": c.is_some(), "consent": c, "ports": OT_PORTS, "caps": OT_CAPS })))
}

pub async fn api_ot_set(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<OtReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let by = accounts::who(&st, &headers).map(|w| w.0).unwrap_or_else(|| "owner".into());
    set_ot(&st, r.allow, &r.confirm, &by).map_err(|e| err(StatusCode::PRECONDITION_FAILED, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// "/ot", "/ot allow РАЗРЕШАЮ OT", "/ot off".
pub fn ot_command(st: &AppState, args: &[&str], ru: bool, by: &str) -> String {
    match args.first().copied().unwrap_or("") {
        "" => ot_text(st, ru),
        "allow" | "разрешить" => match set_ot(st, true, &args[1..].join(" "), by) {
            Ok(()) => ot_text(st, ru),
            Err(_) => {
                if ru {
                    "❌ Впишите фразу целиком: /ot allow РАЗРЕШАЮ OT".into()
                } else {
                    "❌ Type the whole phrase: /ot allow ALLOW OT".into()
                }
            }
        },
        "off" | "выкл" | "deny" => match set_ot(st, false, "", by) {
            Ok(()) => ot_text(st, ru),
            Err(e) => format!("❌ {e}"),
        },
        _ => ot_text(st, ru),
    }
}

// ---------- the isolated network of small devices ----------

fn parse_cidr(s: &str) -> Option<(u32, u32)> {
    let (ip, len) = s.trim().split_once('/').unwrap_or((s.trim(), "32"));
    let ip: std::net::Ipv4Addr = ip.parse().ok()?;
    let len: u32 = len.parse().ok().filter(|l| *l <= 32)?;
    let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
    Some((u32::from(ip) & mask, mask))
}

pub fn valid_cidr(s: &str) -> bool {
    parse_cidr(s).is_some() && s.contains('/')
}

/// The networks of small devices: the gateways' own and those the owner named.
pub fn iot_networks(st: &AppState) -> Vec<String> {
    let mut v = vec!["10.79.0.0/16".to_string()];
    v.extend(st.settings.read().unwrap().iot_networks.iter().cloned());
    v
}

pub fn in_iot(st: &AppState, ip: std::net::IpAddr) -> bool {
    let std::net::IpAddr::V4(a) = ip else { return false };
    let a = u32::from(a);
    iot_networks(st).iter().filter_map(|n| parse_cidr(n)).any(|(net, mask)| a & mask == net)
}

/// What a small device may reach.
fn allowed_path(p: &str) -> bool {
    matches!(p, "/api/v1/micro/hello" | "/api/v1/micro/poll" | "/m" | "/healthz" | "/ca.crt" | "/ca.cer")
}

/// In front of everything: a request from the small devices' networks reaches only the
/// micro-agent's own calls.
pub async fn guard(axum::extract::State(st): axum::extract::State<Shared>, req: Request, next: axum::middleware::Next) -> axum::response::Response {
    let ip = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    if let Some(ip) = ip {
        if in_iot(&st, ip) && !allowed_path(req.uri().path()) {
            tracing::warn!(%ip, path = %req.uri().path(), "refused: a small device's network reaches only the micro-agent calls");
            return err(StatusCode::FORBIDDEN, "this address is in the isolated network for small devices: only the micro-agent calls are open here")
                .into_response();
        }
    }
    next.run(req).await
}

#[derive(Deserialize)]
pub struct NetsReq {
    networks: Vec<String>,
}

pub async fn api_nets_get(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::json!({ "networks": st.settings.read().unwrap().iot_networks, "always": ["10.79.0.0/16"] })))
}

pub async fn api_nets_set(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<NetsReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let nets: Vec<String> = r.networks.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if nets.len() > 16 {
        return Err(err(StatusCode::BAD_REQUEST, "at most 16 networks"));
    }
    if let Some(bad) = nets.iter().find(|n| !valid_cidr(n)) {
        return Err(err(StatusCode::BAD_REQUEST, &format!("not a network: {bad} (like 192.168.50.0/24)")));
    }
    // Never the farm's own computers: that would lock the owner out.
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    for n in &nets {
        let (net, mask) = parse_cidr(n).unwrap();
        if mask.count_ones() < 16 {
            return Err(err(StatusCode::BAD_REQUEST, &format!("{n} is too wide: name the small devices' own network")));
        }
        if let Some(r) = rows
            .iter()
            .filter(|r| r.status != pf_proto::NodeStatus::Retired)
            .find(|r| r.last_ip.as_deref().and_then(|a| a.parse::<std::net::Ipv4Addr>().ok()).is_some_and(|a| u32::from(a) & mask == net))
        {
            return Err(err(
                StatusCode::CONFLICT,
                &format!("{n} holds the farm computer {}: small devices need a network of their own (a separate VLAN or Wi-Fi)", r.name),
            ));
        }
    }
    let mut s = st.settings.read().unwrap().clone();
    s.iot_networks = nets;
    st.save_settings(s)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn networks_and_paths() {
        let (net, mask) = parse_cidr("192.168.50.0/24").unwrap();
        assert_eq!(u32::from("192.168.50.77".parse::<std::net::Ipv4Addr>().unwrap()) & mask, net);
        assert!(valid_cidr("10.79.0.0/16") && !valid_cidr("10.79.0.0") && !valid_cidr("x/24") && !valid_cidr("10.0.0.0/33"));
        assert!(allowed_path("/api/v1/micro/poll") && !allowed_path("/api/v1/nodes") && !allowed_path("/") && !allowed_path("/api/v1/micro"));
        assert!(is_ot_cap("modbus") && is_ot_cap("S7") && is_ot_cap("can.j1939") && !is_ot_cap("camera") && !is_ot_cap("relay"));
        assert_eq!(chrono_like(0), "1970-01-01 00:00 UTC");
        assert_eq!(chrono_like(1_796_774_400), "2026-12-09 00:00 UTC");
    }
}
