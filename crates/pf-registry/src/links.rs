//! Device links: a device without its own working network card reaches the farm through a
//! channel that ends on a farm computer (USB as a network card, Thunderbolt, Bluetooth, a serial
//! line with PPP, CAN, a JTAG/SWD probe), and that computer becomes its gateway.
//!
//! Each gateway gets its own small network 10.79.N.0/29 (the computer .1, the device .2). By
//! default the device reaches only the farm's own networks; the internet is a separate switch.

use crate::*;
use pf_proto::{valid_link_id, Gateway, Link};
use serde::{Deserialize, Serialize};

/// A gateway the owner asked for, kept in the settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GatewayWant {
    pub node_id: String,
    #[serde(flatten)]
    pub gw: Gateway,
}

/// Kinds a computer can be the gateway of, and what the device side does.
pub const KINDS: &[(&str, &str, &str)] = &[
    (
        "usb-net",
        "Устройство получает адрес сам (DHCP): плата в режиме USB-сетевой карты (Raspberry Pi Zero: dtoverlay=dwc2 и modules-load=dwc2,g_ether), телефон в режиме USB-модема.",
        "The device takes its address by itself (DHCP): a board as a USB network card (Raspberry Pi Zero: dtoverlay=dwc2 and modules-load=dwc2,g_ether), a phone in USB tethering.",
    ),
    ("thunderbolt", "Второй компьютер по кабелю Thunderbolt / USB4 получает адрес сам (DHCP).", "A second computer on a Thunderbolt / USB4 cable takes its address by itself (DHCP)."),
    ("bluetooth-pan", "Устройство уже подключено по Bluetooth PAN: адрес по DHCP.", "The device is already joined over Bluetooth PAN: its address by DHCP."),
    (
        "bluetooth",
        "Адаптер раздаёт сеть по Bluetooth (PAN, нужен bluez-tools): на телефоне или плате — «Подключиться к сети через Bluetooth».",
        "The adapter serves a network over Bluetooth (PAN, needs bluez-tools): on the phone or board: join the network over Bluetooth.",
    ),
    (
        "serial",
        "PPP по проводу UART / RS-232 / RS-485: на устройстве pppd /dev/ttyS0 СКОРОСТЬ noauth defaultroute nodetach (ESP32: lwIP PPPoS; Windows: «модем на COM-порту»).",
        "PPP over a UART / RS-232 / RS-485 line: on the device pppd /dev/ttyS0 SPEED noauth defaultroute nodetach (ESP32: lwIP PPPoS; Windows: a modem on a COM port).",
    ),
    (
        "can",
        "Шина CAN поднимается с заданной скоростью; другие компьютеры фермы работают с ней по сети через socketcand (TCP 29536), если он установлен.",
        "The CAN bus comes up at the bitrate given; other farm computers use it over the network through socketcand (TCP 29536), if installed.",
    ),
    (
        "jtag",
        "OpenOCD раздаёт отладчик фермы: gdb → АДРЕС:3333, telnet → АДРЕС:4444. Нужен целевой чип (stm32f1x, rp2040, esp32…).",
        "OpenOCD serves the probe to the farm: gdb → ADDRESS:3333, telnet → ADDRESS:4444. Needs the target chip (stm32f1x, rp2040, esp32…).",
    ),
    (
        "pcie",
        "Карта внутри компьютера: ферма видит её и учитывает как вычислительный ресурс; шлюз не нужен.",
        "A card inside the computer: the farm sees it and counts it as compute; no gateway is needed.",
    ),
];

fn needs_subnet(kind: &str) -> bool {
    matches!(kind, "usb-net" | "thunderbolt" | "bluetooth-pan" | "bluetooth" | "serial")
}

/// The next free 10.79.N.0/29.
fn free_subnet(taken: &[GatewayWant]) -> Option<String> {
    (1..=250u32).map(|i| format!("10.79.{i}.0/29")).find(|s| !taken.iter().any(|g| &g.gw.subnet == s))
}

/// What this computer is asked to be the gateway of (the heartbeat reply).
pub fn for_node(st: &AppState, node_id: &str) -> Vec<Gateway> {
    // Isolated devices reach the farm's control computers on its port, nothing else.
    let port = st.cfg.port();
    let allow: Vec<String> = st
        .db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.control_actual && n.status != pf_proto::NodeStatus::Retired)
        .filter_map(|n| n.last_ip.or(n.address))
        .filter(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok())
        .map(|ip| format!("{ip}:{port}"))
        .collect();
    st.settings
        .read()
        .unwrap()
        .gateways
        .iter()
        .filter(|g| g.node_id == node_id)
        .map(|g| {
            let mut gw = g.gw.clone();
            if !gw.farm && !gw.internet && !gw.subnet.is_empty() {
                gw.allow = allow.clone();
            }
            gw
        })
        .collect()
}

#[derive(Deserialize)]
pub struct SetReq {
    /// A computer: its id, name or short name.
    pub node: String,
    pub id: String,
    pub on: bool,
    /// "isolated" (default: only the farm's micro-agent port), "farm" (the farm's networks) or "internet".
    #[serde(default)]
    pub scope: String,
    /// Older clients: internet = true is scope "internet".
    #[serde(default)]
    pub internet: bool,
    #[serde(default)]
    pub speed: Option<u32>,
    #[serde(default)]
    pub target: String,
}

/// Turns a gateway on or off. Returns what was set (with its network).
pub fn set(st: &AppState, r: SetReq) -> Result<Option<Gateway>, String> {
    let name = crate::brainwork::resolve_node(st, r.node.trim_start_matches('@'));
    let node = st
        .db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .find(|n| n.status != pf_proto::NodeStatus::Retired && (n.node_id == name || n.name.eq_ignore_ascii_case(&name)))
        .ok_or_else(|| format!("no computer {}", r.node))?;
    if !valid_link_id(&r.id) {
        return Err("bad link name".into());
    }
    let mut s = st.settings.read().unwrap().clone();
    if !r.on {
        let before = s.gateways.len();
        s.gateways.retain(|g| !(g.node_id == node.node_id && g.gw.id == r.id));
        if s.gateways.len() == before {
            return Err(format!("{} is not a gateway on {}", r.id, node.name));
        }
        st.save_settings(s).map_err(|e| format!("{e:#}"))?;
        tracing::info!(node = %node.name, link = %r.id, "gateway off");
        return Ok(None);
    }
    let link: Link = node.passport.links.iter().find(|l| l.id == r.id).cloned().ok_or_else(|| format!("{} has no link {} (see /links)", node.name, r.id))?;
    if link.kind == "can" && !crate::weak::ot_allowed(st) {
        return Err("a CAN bus is industrial or vehicle equipment: allowed only after the owner's consent (/ot)".into());
    }
    if link.kind == "pcie" {
        return Err("a card inside the computer needs no gateway".into());
    }
    let speed = match link.kind.as_str() {
        "serial" => Some(r.speed.unwrap_or(115_200)),
        "can" => Some(r.speed.unwrap_or(500_000)),
        _ => None,
    };
    if let Some(v) = speed {
        let ok = match link.kind.as_str() {
            "serial" => [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115_200, 230_400, 460_800, 921_600, 1_000_000, 2_000_000, 3_000_000].contains(&v),
            _ => (10_000..=1_000_000).contains(&v),
        };
        if !ok {
            return Err(format!("speed {v} does not fit a {} link", link.kind));
        }
    }
    let target = r.target.trim().to_lowercase();
    if link.kind == "jtag" && (target.is_empty() || !target.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') || target.len() > 32) {
        return Err("JTAG needs the target chip as OpenOCD names it: stm32f1x, stm32f4x, rp2040, esp32, nrf52…".into());
    }
    let old = s.gateways.iter().position(|g| g.node_id == node.node_id && g.gw.id == r.id);
    let subnet = match old.map(|i| s.gateways[i].gw.subnet.clone()) {
        Some(sn) if !sn.is_empty() => sn,
        _ if needs_subnet(&link.kind) => free_subnet(&s.gateways).ok_or("no free gateway network left")?,
        _ => String::new(),
    };
    let scope = if r.internet {
        "internet"
    } else if r.scope.is_empty() {
        "isolated"
    } else {
        r.scope.as_str()
    };
    if !["isolated", "farm", "internet"].contains(&scope) {
        return Err("scope: isolated, farm or internet".into());
    }
    let net = needs_subnet(&link.kind);
    let gw = Gateway {
        kind: link.kind.clone(),
        id: link.id.clone(),
        subnet,
        internet: net && scope == "internet",
        farm: net && scope != "isolated",
        allow: vec![],
        speed,
        target: if link.kind == "jtag" { target } else { String::new() },
    };
    if let Some(i) = old {
        s.gateways.remove(i);
    }
    s.gateways.push(GatewayWant { node_id: node.node_id.clone(), gw: gw.clone() });
    st.save_settings(s).map_err(|e| format!("{e:#}"))?;
    tracing::info!(node = %node.name, link = %gw.id, kind = %gw.kind, subnet = %gw.subnet, internet = gw.internet, "gateway on");
    Ok(Some(gw))
}

#[derive(Serialize)]
pub struct LinkView {
    #[serde(flatten)]
    link: Link,
    gateway: Option<Gateway>,
    /// What the device side does (in the panel's language).
    how: String,
}

#[derive(Serialize)]
pub struct NodeLinks {
    node_id: String,
    node: String,
    address: String,
    links: Vec<LinkView>,
}

pub fn views(st: &AppState, ru: bool) -> Vec<NodeLinks> {
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let gws = st.settings.read().unwrap().gateways.clone();
    rows.into_iter()
        .filter(|n| n.status != pf_proto::NodeStatus::Retired && !n.passport.links.is_empty())
        .map(|n| NodeLinks {
            address: n.last_ip.clone().or(n.address.clone()).unwrap_or_default(),
            links: n
                .passport
                .links
                .iter()
                .map(|l| LinkView {
                    gateway: gws.iter().find(|g| g.node_id == n.node_id && g.gw.id == l.id).map(|g| g.gw.clone()),
                    how: KINDS.iter().find(|k| k.0 == l.kind).map(|k| if ru { k.1 } else { k.2 }).unwrap_or_default().to_string(),
                    link: l.clone(),
                })
                .collect(),
            node_id: n.node_id,
            node: n.name,
        })
        .collect()
}

#[derive(Deserialize, Default)]
pub struct ListQ {
    #[serde(default)]
    lang: String,
}

pub async fn api_list(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<ListQ>) -> ApiResult<Vec<NodeLinks>> {
    require_admin(&st, &headers)?;
    Ok(Json(views(&st, q.lang != "en")))
}

pub async fn api_set(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<SetReq>) -> ApiResult<Option<Gateway>> {
    require_admin(&st, &headers)?;
    set(&st, r).map(Json).map_err(|e| err(StatusCode::BAD_REQUEST, &e))
}

fn kind_ru(k: &str) -> &'static str {
    match k {
        "usb-net" => "USB как сетевая карта",
        "thunderbolt" => "Thunderbolt / USB4",
        "bluetooth-pan" => "Bluetooth PAN",
        "bluetooth" => "Bluetooth-адаптер",
        "serial" => "последовательный порт",
        "can" => "шина CAN",
        "jtag" => "отладчик JTAG/SWD",
        "pcie" => "карта PCIe / M.2",
        _ => "канал",
    }
}

/// "/links" and "/link @pc ID on|off [farm|internet] [speed N] [target CHIP]".
pub fn command(st: &AppState, cmd: &str, args: &[&str], ru: bool) -> String {
    if cmd == "links" || args.is_empty() {
        let v = views(st, ru);
        if v.is_empty() {
            return if ru {
                "🔌 Каналов для устройств нет. Подключите к компьютеру фермы плату по USB (режим сетевой карты), USB-serial адаптер, USB-CAN, отладчик ST-Link/J-Link или Bluetooth-адаптер — появятся здесь.".into()
            } else {
                "🔌 No device links. Plug a board over USB (as a network card), a USB-serial adapter, a USB-CAN, an ST-Link/J-Link probe or a Bluetooth adapter into a farm computer and it shows here.".into()
            };
        }
        let mut out = String::from(if ru { "🔌 Каналы для устройств\n" } else { "🔌 Device links\n" });
        for n in v {
            out.push_str(&format!("@{} ({})\n", n.node, n.address));
            for l in n.links {
                let state = match &l.gateway {
                    Some(g) if !g.subnet.is_empty() => format!(
                        " → {} {}{}",
                        if ru { "шлюз" } else { "gateway" },
                        g.subnet,
                        match (g.internet, g.farm, ru) {
                            (true, _, true) => ", с интернетом",
                            (true, _, false) => ", with internet",
                            (false, true, true) => ", сети фермы",
                            (false, true, false) => ", farm networks",
                            (false, false, true) => ", изолировано",
                            (false, false, false) => ", isolated",
                        }
                    ),
                    Some(g) if g.kind == "jtag" => format!(" → OpenOCD {}:3333 ({})", n.address, g.target),
                    Some(g) => format!(" → {}{}", if ru { "включено" } else { "on" }, g.speed.map(|s| format!(", {s}")).unwrap_or_default()),
                    None => String::new(),
                };
                out.push_str(&format!("  {} {} — {}{state}\n", l.link.id, if ru { kind_ru(&l.link.kind) } else { &l.link.kind }, l.link.name));
            }
        }
        out.push_str(if ru {
            "Сделать шлюзом: /link @компьютер usb0 on [farm|internet] · serial: speed 115200 · can: speed 500000 · jtag: target stm32f1x · выключить: off"
        } else {
            "Make it a gateway: /link @computer usb0 on [farm|internet] · serial: speed 115200 · can: speed 500000 · jtag: target stm32f1x · stop: off"
        });
        return out;
    }
    let mut w = args.iter().map(|s| s.trim_start_matches('@'));
    let (Some(node), Some(id), Some(onoff)) = (w.next(), w.next(), w.next()) else {
        return if ru {
            "Как: /link @компьютер КАНАЛ on|off [farm|internet] [speed N] [target ЧИП]".into()
        } else {
            "Usage: /link @computer LINK on|off [farm|internet] [speed N] [target CHIP]".into()
        };
    };
    let rest: Vec<&str> = w.collect();
    let on = match onoff {
        "on" | "вкл" => true,
        "off" | "выкл" => false,
        _ => return if ru { "on или off".into() } else { "on or off".into() },
    };
    let after = |k: &str| rest.iter().position(|x| *x == k).and_then(|i| rest.get(i + 1)).map(|s| s.to_string());
    let req = SetReq {
        node: node.to_string(),
        id: id.to_string(),
        on,
        scope: if rest.iter().any(|x| *x == "internet" || *x == "интернет") {
            "internet".into()
        } else if rest.iter().any(|x| *x == "farm" || *x == "ферма") {
            "farm".into()
        } else {
            "isolated".into()
        },
        internet: false,
        speed: after("speed").and_then(|s| s.parse().ok()),
        target: after("target").unwrap_or_default(),
    };
    match set(st, req) {
        Ok(Some(g)) if !g.subnet.is_empty() => {
            let (gw, peer) = (g.subnet.replace(".0/29", ".1"), g.subnet.replace(".0/29", ".2"));
            let inet = match (g.internet, g.farm, ru) {
                (true, _, true) => "Интернет разрешён.",
                (true, _, false) => "Internet allowed.",
                (false, true, true) => "Только сети фермы (интернет: добавьте internet).",
                (false, true, false) => "Farm networks only (internet: add internet).",
                (false, false, true) => "Изолировано: устройству открыт только порт фермы для микро-агента (сети фермы: farm, интернет: internet).",
                (false, false, false) => "Isolated: the device reaches only the farm's micro-agent port (the farm's networks: farm, the internet: internet).",
            };
            if ru {
                format!("✅ @{node} — шлюз для {id}: устройство получит {peer}, компьютер {gw}. {inet}")
            } else {
                format!("✅ @{node} is the gateway of {id}: the device gets {peer}, the computer {gw}. {inet}")
            }
        }
        Ok(Some(g)) => {
            if ru {
                format!("✅ @{node} {id}: включено ({})", g.speed.map(|s| s.to_string()).unwrap_or(g.target))
            } else {
                format!("✅ @{node} {id}: on ({})", g.speed.map(|s| s.to_string()).unwrap_or(g.target))
            }
        }
        Ok(None) => {
            if ru {
                format!("⏹ @{node} {id}: шлюз выключен")
            } else {
                format!("⏹ @{node} {id}: gateway off")
            }
        }
        Err(e) => format!("❌ {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnets_are_handed_out_in_turn() {
        let g = |s: &str| GatewayWant {
            node_id: "n".into(),
            gw: Gateway {
                kind: "usb-net".into(),
                id: "usb0".into(),
                subnet: s.into(),
                internet: false,
                farm: false,
                allow: vec![],
                speed: None,
                target: String::new(),
            },
        };
        assert_eq!(free_subnet(&[]).as_deref(), Some("10.79.1.0/29"));
        assert_eq!(free_subnet(&[g("10.79.1.0/29"), g("10.79.3.0/29")]).as_deref(), Some("10.79.2.0/29"));
        assert!(needs_subnet("serial") && !needs_subnet("can") && !needs_subnet("jtag"));
    }
}
