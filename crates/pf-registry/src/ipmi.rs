//! Servers with a management controller (IPMI: iDRAC, iLO, XClarity, Supermicro, …): power on,
//! off, cycle and reset, the sensors, and the serial console over the LAN (SOL) in a window.
//! The farm runs ipmitool on one of its computers in the same network as the controller.
//! The password is never shown back and never put on a command line: it goes in through stdin
//! (or a 0600 file in /run for the console window, removed as soon as the console starts).

use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct IpmiHost {
    pub name: String,
    /// The controller's address (BMC), e.g. 192.168.1.50.
    pub host: String,
    pub user: String,
    #[serde(default)]
    pub password: String,
    /// The farm computer that talks to it (empty: the main one).
    #[serde(default)]
    pub node: String,
}

pub const ACTIONS: &[&str] = &["status", "on", "off", "cycle", "reset", "soft", "sensors"];

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 32 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn valid_host(h: &str) -> bool {
    !h.is_empty() && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
}

fn valid_user(u: &str) -> bool {
    !u.is_empty() && u.len() <= 32 && u.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@'))
}

const NEED_TOOL: &str = "command -v ipmitool >/dev/null || apt-get install -y -qq ipmitool >/dev/null 2>&1 || (apt-get update -qq >/dev/null 2>&1 && apt-get install -y -qq ipmitool >/dev/null 2>&1) || { echo 'NOTOOL'; exit 9; }";

fn args_for(action: &str) -> &'static str {
    match action {
        "on" => "chassis power on",
        "off" => "chassis power off",
        "cycle" => "chassis power cycle",
        "reset" => "chassis power reset",
        "soft" => "chassis power soft",
        "sensors" => "sdr elist full",
        _ => "chassis power status",
    }
}

pub fn find(st: &AppState, name: &str) -> Option<IpmiHost> {
    st.settings.read().unwrap().ipmi.iter().find(|h| h.name.eq_ignore_ascii_case(name)).cloned()
}

/// Runs one ipmitool action; the password goes in through stdin into a temporary 0600 file.
pub async fn run(st: &AppState, h: &IpmiHost, action: &str) -> Result<String, String> {
    if !ACTIONS.contains(&action) {
        return Err(format!("unknown action {action}: {}", ACTIONS.join(", ")));
    }
    let script = format!(
        "{NEED_TOOL}\nF=$(mktemp); chmod 600 \"$F\"; cat > \"$F\"\ntimeout 40 ipmitool -I lanplus -H '{host}' -U '{user}' -f \"$F\" {args} 2>&1; rc=$?; rm -f \"$F\"; exit $rc",
        host = h.host,
        user = h.user,
        args = args_for(action)
    );
    let node = (!h.node.is_empty()).then_some(h.node.as_str());
    let (code, out) = brain_exec(st, node, &script, Some(&h.password)).await;
    let out = out.trim().to_string();
    if out.contains("NOTOOL") {
        return Err("ipmitool could not be installed on that computer (no internet?)".into());
    }
    if code != 0 {
        return Err(brain::tail(&out, 400).to_string());
    }
    Ok(out)
}

/// The serial console over the LAN, in a program window. Leave it with "~." (ipmitool's escape).
pub async fn sol_command(st: &AppState, h: &IpmiHost) -> Result<String, String> {
    let file = format!("/run/pf-ipmi/{}.pw", h.name);
    // The file goes away by itself in two minutes even if the console is never opened.
    let prep = format!(
        "{NEED_TOOL}\nmkdir -p /run/pf-ipmi; chmod 700 /run/pf-ipmi; umask 077; cat > '{file}'; systemd-run --quiet --on-active=120 rm -f '{file}' >/dev/null 2>&1 || true"
    );
    let node = (!h.node.is_empty()).then_some(h.node.as_str());
    let (code, out) = brain_exec(st, node, &prep, Some(&h.password)).await;
    if code != 0 {
        return Err(if out.contains("NOTOOL") { "ipmitool could not be installed on that computer".into() } else { brain::tail(&out, 300).to_string() });
    }
    Ok(format!(
        "echo 'PENTAFRAME: console of {n} over IPMI (SOL). Leave: ~. (tilde, dot)'; (sleep 4; rm -f '{file}') & ipmitool -I lanplus -H '{host}' -U '{user}' -f '{file}' sol activate; rm -f '{file}'",
        n = h.name,
        host = h.host,
        user = h.user
    ))
}

/// "Chassis Power is on" → "on".
pub fn power_of(out: &str) -> &'static str {
    let o = out.to_lowercase();
    if o.contains("power is on") {
        "on"
    } else if o.contains("power is off") {
        "off"
    } else {
        "?"
    }
}

pub async fn list_text(st: &AppState, ru: bool) -> String {
    let hosts = st.settings.read().unwrap().ipmi.clone();
    if hosts.is_empty() {
        return if ru {
            "🗄 Серверов с IPMI нет. Добавить: /ipmi add имя адрес-BMC пользователь пароль [@компьютер] (сообщение с паролем сотру). Или в панели: Устройства → Серверы (IPMI).".into()
        } else {
            "🗄 No IPMI servers. Add one: /ipmi add name bmc-address user password [@computer] (the message with the password is wiped). Or in the panel: Devices → Servers (IPMI).".into()
        };
    }
    let mut t = if ru { "🗄 Серверы (IPMI):\n".to_string() } else { "🗄 Servers (IPMI):\n".to_string() };
    for h in &hosts {
        let state = match run(st, h, "status").await {
            Ok(o) => match power_of(&o) {
                "on" => "🟢 on".to_string(),
                "off" => "⚫ off".to_string(),
                _ => format!("? {}", brain::tail(&o, 80)),
            },
            Err(e) => format!("⚠️ {}", brain::tail(&e, 120)),
        };
        t.push_str(&format!("• {} ({}) — {state}\n", h.name, h.host));
    }
    t.push_str(if ru {
        "/ipmi имя on|off|cycle|reset|soft — питание; /ipmi имя sensors — датчики; /ipmi имя sol — консоль; /ipmi del имя"
    } else {
        "/ipmi name on|off|cycle|reset|soft — power; /ipmi name sensors; /ipmi name sol — the console; /ipmi del name"
    });
    t
}

pub fn add(st: &AppState, h: IpmiHost) -> Result<(), String> {
    if !valid_name(&h.name) || !valid_host(&h.host) || !valid_user(&h.user) || h.password.is_empty() || h.password.len() > 64 || h.password.contains('\n') {
        return Err("name (letters, digits, - _), the controller's address, a user and a password are needed".into());
    }
    let mut s = st.settings.read().unwrap().clone();
    s.ipmi.retain(|x| !x.name.eq_ignore_ascii_case(&h.name));
    s.ipmi.push(h);
    st.save_settings(s).map_err(|e| format!("{e:#}"))
}

pub fn remove(st: &AppState, name: &str) -> bool {
    let mut s = st.settings.read().unwrap().clone();
    let n = s.ipmi.len();
    s.ipmi.retain(|x| !x.name.eq_ignore_ascii_case(name));
    n != s.ipmi.len() && st.save_settings(s).is_ok()
}

// ---------- the panel ----------

#[derive(Serialize)]
pub struct View {
    name: String,
    host: String,
    user: String,
    node: String,
    power: String,
    error: String,
}

pub async fn api_list(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Vec<View>> {
    require_admin(&st, &headers)?;
    let hosts = st.settings.read().unwrap().ipmi.clone();
    let mut out = vec![];
    for h in hosts {
        let (power, error) = match run(&st, &h, "status").await {
            Ok(o) => (power_of(&o).to_string(), String::new()),
            Err(e) => ("?".into(), e),
        };
        out.push(View { name: h.name, host: h.host, user: h.user, node: h.node, power, error });
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct AddReq {
    name: String,
    host: String,
    user: String,
    password: String,
    #[serde(default)]
    node: String,
}

pub async fn api_add(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<AddReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    let node = if r.node.is_empty() { String::new() } else { resolve_node(&st, &r.node) };
    add(&st, IpmiHost { name: r.name.trim().into(), host: r.host.trim().into(), user: r.user.trim().into(), password: r.password, node })
        .map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn api_remove(State(st): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if remove(&st, &name) {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err(StatusCode::NOT_FOUND, "no such server"))
    }
}

pub async fn api_action(State(st): State<Shared>, headers: HeaderMap, Path((name, action)): Path<(String, String)>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let h = find(&st, &name).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such server"))?;
    let out = run(&st, &h, &action).await.map_err(|e| err(StatusCode::BAD_GATEWAY, &e))?;
    Ok(Json(serde_json::json!({ "output": out, "power": power_of(&out) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks() {
        assert!(valid_name("r640-1") && !valid_name("a b") && !valid_name("x;rm"));
        assert!(valid_host("192.168.1.50") && valid_host("idrac.lan") && !valid_host("1.2.3.4; reboot") && !valid_host("a'b"));
        assert!(valid_user("ADMIN") && !valid_user("root'x"));
        assert_eq!(power_of("Chassis Power is on"), "on");
        assert_eq!(power_of("Chassis Power is off"), "off");
        assert_eq!(args_for("cycle"), "chassis power cycle");
        assert_eq!(args_for("anything"), "chassis power status");
    }
}
