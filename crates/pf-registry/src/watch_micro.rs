//! Readings of small devices over time, alarms by threshold, and the farm's voice and board:
//! a device that can `say` speaks the farm's alerts, one with a `display` shows them.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};

/// A point at most every 30 s, two days of them.
const EVERY: u64 = 30;
const KEEP: usize = 5760;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Alarm {
    /// A reading name: temperature, humidity, power…
    pub key: String,
    /// One device, or "" for any.
    #[serde(default)]
    pub device: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<f64>,
    /// Also spoken by devices that can `say`.
    #[serde(default)]
    pub say: bool,
}

#[derive(Default)]
struct Hist {
    /// (device, key) → points.
    points: HashMap<(String, String), VecDeque<(u64, f64)>>,
    /// Alarms firing now: (alarm index, device).
    firing: HashSet<(usize, String)>,
}

fn hist() -> &'static Mutex<Hist> {
    static H: OnceLock<Mutex<Hist>> = OnceLock::new();
    H.get_or_init(Default::default)
}

fn num(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_bool().map(|b| if b { 1.0 } else { 0.0 })).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// New readings from a device: kept for the charts, checked against the alarms.
pub fn record(st: &Shared, device: &str, readings: &std::collections::BTreeMap<String, serde_json::Value>) {
    let now = now();
    let alarms = st.settings.read().unwrap().micro_alarms.clone();
    let mut fire: Vec<(String, bool)> = vec![];
    {
        let mut h = hist().lock().unwrap();
        for (k, v) in readings {
            let Some(x) = num(v) else { continue };
            let q = h.points.entry((device.to_string(), k.clone())).or_default();
            if q.back().is_none_or(|p| now.saturating_sub(p.0) >= EVERY) {
                q.push_back((now, x));
                while q.len() > KEEP {
                    q.pop_front();
                }
            }
            for (i, a) in alarms.iter().enumerate() {
                if a.key != *k || (!a.device.is_empty() && a.device != device) {
                    continue;
                }
                let bad = a.above.is_some_and(|t| x > t) || a.below.is_some_and(|t| x < t);
                let id = (i, device.to_string());
                let was = h.firing.contains(&id);
                if bad && !was {
                    h.firing.insert(id);
                    let lim = match (a.above, a.below) {
                        (Some(t), _) if x > t => format!("> {t}"),
                        (_, Some(t)) => format!("< {t}"),
                        _ => String::new(),
                    };
                    fire.push((format!("🚨 {device}: {k} = {x} ({lim})"), a.say));
                } else if !bad && was {
                    h.firing.remove(&id);
                    fire.push((format!("✅ {device}: {k} = {x}, back to normal"), a.say));
                }
            }
        }
    }
    for (text, say) in fire {
        tracing::warn!(device, "{text}");
        let st = st.clone();
        tokio::spawn(async move {
            crate::remote_api::alert(st.clone(), text.clone()).await;
            if say {
                speak(&st, &text);
            }
        });
    }
}

/// The farm's voice and board: every device that can `say` or show a text gets it.
pub fn speak(st: &AppState, text: &str) {
    let plain: String = text.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace() || ".,:;!?-=<>()%".contains(*c)).collect();
    for (name, caps, _) in crate::micro::online_with(st, &["say", "display"]) {
        for cap in ["say", "display"] {
            if caps.iter().any(|c| c == cap) {
                let _ = crate::micro::assign(st, cap, serde_json::json!({ "text": plain.trim() }), None, Some(&name));
            }
        }
    }
}

/// The farm's own alerts also go to the voice and the board, when the owner wants it.
pub fn on_alert(st: &AppState, text: &str) {
    if st.settings.read().unwrap().micro_voice {
        speak(st, text);
    }
}

#[derive(Deserialize)]
pub struct HistQ {
    device: String,
    key: String,
    /// Seconds back (default: a day).
    #[serde(default)]
    since: u64,
}

pub fn points(device: &str, key: &str, since: u64) -> Vec<(u64, f64)> {
    let from = now().saturating_sub(if since == 0 { 86_400 } else { since });
    hist().lock().unwrap().points.get(&(device.to_string(), key.to_string())).map(|q| q.iter().filter(|p| p.0 >= from).copied().collect()).unwrap_or_default()
}

pub async fn api_history(State(st): State<Shared>, headers: HeaderMap, Query(q): Query<HistQ>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    Ok(Json(serde_json::json!({ "device": q.device, "key": q.key, "points": points(&q.device, &q.key, q.since) })))
}

pub async fn api_alarms(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap();
    let firing: Vec<_> = hist().lock().unwrap().firing.iter().map(|(i, d)| serde_json::json!([i, d])).collect();
    Ok(Json(serde_json::json!({ "alarms": s.micro_alarms, "voice": s.micro_voice, "firing": firing })))
}

#[derive(Deserialize)]
pub struct AlarmsReq {
    alarms: Vec<Alarm>,
    #[serde(default)]
    voice: Option<bool>,
}

fn check(a: &Alarm) -> Result<(), String> {
    if a.key.is_empty() || a.key.len() > 32 || !a.key.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) {
        return Err("a reading name: temperature, humidity…".into());
    }
    if a.above.is_none() && a.below.is_none() {
        return Err(format!("{}: above or below what?", a.key));
    }
    Ok(())
}

pub async fn api_set_alarms(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<AlarmsReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    if r.alarms.len() > 50 {
        return Err(err(StatusCode::BAD_REQUEST, "at most 50 alarms"));
    }
    for a in &r.alarms {
        check(a).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    }
    let mut s = st.settings.read().unwrap().clone();
    s.micro_alarms = r.alarms;
    if let Some(v) = r.voice {
        s.micro_voice = v;
    }
    st.save_settings(s)?;
    hist().lock().unwrap().firing.clear();
    Ok(StatusCode::NO_CONTENT)
}

/// A line of bars for the console: ▁▂▃▄▅▆▇█.
pub fn spark(p: &[(u64, f64)], width: usize) -> String {
    if p.is_empty() {
        return String::new();
    }
    let step = p.len().div_ceil(width).max(1);
    let vals: Vec<f64> = p.chunks(step).map(|c| c.iter().map(|x| x.1).sum::<f64>() / c.len() as f64).collect();
    let (lo, hi) = vals.iter().fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    vals.iter().map(|v| if hi > lo { BARS[(((v - lo) / (hi - lo)) * 7.0).round() as usize] } else { BARS[3] }).collect()
}

/// /micro chart DEVICE KEY · /micro alarm KEY >N|<N [DEVICE] [say] · /micro alarms · /micro alarm rm N · /micro voice on|off
pub fn command(st: &AppState, args: &[&str], ru: bool) -> String {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    match args.first().copied().unwrap_or("") {
        "chart" => {
            let (Some(d), Some(k)) = (args.get(1), args.get(2)) else {
                return say("Как: /micro chart УСТРОЙСТВО показание", "Usage: /micro chart DEVICE reading");
            };
            let p = points(d, k, 0);
            if p.is_empty() {
                return say("Показаний за сутки нет", "No readings in the last day");
            }
            let (lo, hi) = p.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x.1), b.max(x.1)));
            format!("📈 {d} {k}: {} (min {lo}, max {hi}, {} {})\n{}", p.last().map(|x| x.1).unwrap_or(0.0), p.len(), say("точек", "points"), spark(&p, 40))
        }
        "voice" => {
            let v = matches!(args.get(1).copied(), Some("on") | Some("вкл"));
            let mut s = st.settings.read().unwrap().clone();
            s.micro_voice = v;
            match st.save_settings(s) {
                Ok(()) => {
                    if v {
                        say(
                            "🔊 Оповещения фермы теперь говорят устройства с say и показывают устройства с display",
                            "🔊 The farm's alerts are now spoken by devices with say and shown by devices with display",
                        )
                    } else {
                        say("🔇 Голос и табло фермы выключены", "🔇 The farm's voice and board are off")
                    }
                }
                Err(e) => format!("⚠️ {e}"),
            }
        }
        "alarms" => {
            let s = st.settings.read().unwrap();
            if s.micro_alarms.is_empty() {
                return say("Тревог нет. Пример: /micro alarm temperature >30 kitchen say", "No alarms. Example: /micro alarm temperature >30 kitchen say");
            }
            let firing = hist().lock().unwrap().firing.clone();
            s.micro_alarms
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let on = firing.iter().any(|f| f.0 == i);
                    format!(
                        "{} {i}. {} {}{}{}{}",
                        if on { "🚨" } else { "•" },
                        a.key,
                        a.above.map(|t| format!(">{t} ")).unwrap_or_default(),
                        a.below.map(|t| format!("<{t} ")).unwrap_or_default(),
                        if a.device.is_empty() { say("(любое)", "(any)") } else { a.device.clone() },
                        if a.say { " 🔊" } else { "" }
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        "alarm" => {
            let mut s = st.settings.read().unwrap().clone();
            if args.get(1) == Some(&"rm") {
                let Some(i) = args.get(2).and_then(|x| x.parse::<usize>().ok()).filter(|i| *i < s.micro_alarms.len()) else {
                    return say("Как: /micro alarm rm НОМЕР (/micro alarms)", "Usage: /micro alarm rm NUMBER (/micro alarms)");
                };
                s.micro_alarms.remove(i);
                hist().lock().unwrap().firing.clear();
                return match st.save_settings(s) {
                    Ok(()) => say("🗑 Тревога убрана", "🗑 Alarm removed"),
                    Err(e) => format!("⚠️ {e}"),
                };
            }
            let mut a = Alarm { key: args.get(1).unwrap_or(&"").to_string(), ..Default::default() };
            for w in args.iter().skip(2) {
                if let Some(t) = w.strip_prefix('>').and_then(|x| x.parse().ok()) {
                    a.above = Some(t);
                } else if let Some(t) = w.strip_prefix('<').and_then(|x| x.parse().ok()) {
                    a.below = Some(t);
                } else if *w == "say" || *w == "голос" {
                    a.say = true;
                } else {
                    a.device = w.to_string();
                }
            }
            if let Err(e) = check(&a) {
                return format!("⚠️ {e}. {}", say("Пример: /micro alarm temperature >30 kitchen say", "Example: /micro alarm temperature >30 kitchen say"));
            }
            s.micro_alarms.push(a);
            match st.save_settings(s) {
                Ok(()) => say(
                    "🚨 Тревога добавлена: придёт в Telegram и на почту (/micro alarms)",
                    "🚨 Alarm added: it comes to Telegram and the email (/micro alarms)",
                ),
                Err(e) => format!("⚠️ {e}"),
            }
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparks() {
        let p: Vec<(u64, f64)> = (0..16).map(|i| (i, i as f64)).collect();
        assert_eq!(spark(&p, 8), "▁▂▃▄▄▅▆█");
        assert_eq!(spark(&[(1, 5.0)], 8), "▄");
        assert!(check(&Alarm { key: "temperature".into(), above: Some(30.0), ..Default::default() }).is_ok());
        assert!(check(&Alarm { key: "temperature".into(), ..Default::default() }).is_err());
    }
}
