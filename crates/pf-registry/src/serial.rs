//! A computer's serial console through a USB-serial adapter (a router, a switch, a server's
//! console port, a microcontroller): "/serial" lists the adapters, "/serial ttyUSB0 115200"
//! opens a console window you can type into.

use crate::*;

/// Adapters on a computer: "device|name" per line.
const LIST: &str = r#"for d in /dev/ttyUSB* /dev/ttyACM*; do [ -e "$d" ] || continue
  n=""; for l in /dev/serial/by-id/*; do [ -e "$l" ] && [ "$(readlink -f "$l")" = "$d" ] && n=$(basename "$l"); done
  echo "${d#/dev/}|$n"; done"#;

pub const SPEEDS: &[u32] = &[1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];

pub fn valid_port(p: &str) -> bool {
    let p = p.trim_start_matches("/dev/");
    (p.starts_with("ttyUSB") || p.starts_with("ttyACM") || p.starts_with("ttyS")) && p.len() < 12 && p[3..].chars().all(|c| c.is_ascii_alphanumeric())
}

/// The console program for a port: picocom (installed when missing); C-a C-x leaves it.
pub fn console_command(port: &str, speed: u32) -> String {
    let p = port.trim_start_matches("/dev/");
    format!(
        "command -v picocom >/dev/null || (apt-get install -y -qq picocom >/dev/null 2>&1 || (apt-get update -qq >/dev/null 2>&1 && apt-get install -y -qq picocom >/dev/null 2>&1)); \
         echo 'PENTAFRAME: console {p} at {speed} baud. Leave: Ctrl-A then Ctrl-X'; picocom -q -b {speed} /dev/{p}"
    )
}

pub async fn list(st: &AppState, node: &str, ru: bool) -> String {
    let (_, out) = brain_exec(st, (!node.is_empty()).then_some(node), LIST, None).await;
    let rows: Vec<(&str, &str)> = out.lines().filter_map(|l| l.split_once('|')).filter(|(d, _)| valid_port(d)).collect();
    let on = if node.is_empty() { String::new() } else { format!("@{node} ") };
    if rows.is_empty() {
        return if ru {
            format!("🔌 USB-serial адаптеров нет. Вставьте адаптер (в виртуальной машине: Устройства → USB) и повторите: {on}/serial")
        } else {
            format!("🔌 No USB-serial adapters. Plug one in (in a virtual machine: Devices → USB) and try again: {on}/serial")
        };
    }
    let mut t = if ru { "🔌 Консоли через USB-serial:\n".to_string() } else { "🔌 Consoles through USB-serial:\n".to_string() };
    for (d, n) in &rows {
        let name = if n.is_empty() { String::new() } else { format!(" — {}", n.replace('_', " ")) };
        t.push_str(&format!("• {d}{name}\n   {on}/serial {d} 115200\n"));
    }
    t.push_str(if ru {
        "Скорость: 9600 (старые устройства, Cisco), 115200 (роутеры, Linux, ESP32). Выйти из консоли: Ctrl-A, потом Ctrl-X."
    } else {
        "Speed: 9600 (older devices, Cisco), 115200 (routers, Linux, ESP32). Leave the console: Ctrl-A, then Ctrl-X."
    });
    t
}

/// Every adapter on every Linux computer of the farm, for the panel: [{node, port, name}].
pub async fn api(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<Vec<serde_json::Value>> {
    require_admin(&st, &headers)?;
    let nodes: Vec<String> =
        st.db.lock().unwrap().list().unwrap_or_default().into_iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none()).map(|n| n.name).collect();
    let mut out = vec![];
    for n in nodes {
        let (_, text) = brain_exec(&st, Some(&n), LIST, None).await;
        for (d, name) in text.lines().filter_map(|l| l.split_once('|')).filter(|(d, _)| valid_port(d)) {
            out.push(serde_json::json!({"node": n, "port": d, "name": name.replace('_', " ")}));
        }
    }
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_and_command() {
        assert!(valid_port("ttyUSB0") && valid_port("/dev/ttyACM1") && valid_port("ttyS0"));
        assert!(!valid_port("sda") && !valid_port("ttyUSB0; rm -rf /") && !valid_port("../tty"));
        let c = console_command("/dev/ttyUSB0", 9600);
        assert!(c.contains("picocom -q -b 9600 /dev/ttyUSB0"));
    }
}
