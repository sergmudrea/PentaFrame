//! Graphics cards shared between services. The farm never hands a card to one app alone: every
//! GPU app on a computer uses it (NVIDIA: the runtime, AMD/Intel: the render devices). What is
//! added here: seeing who takes how much video memory, an alert before it runs out, and picking
//! one card for an app on a computer with several ("/gpu ai 1").

use crate::*;

/// One query on a computer: the cards, then the processes on them with the app they belong to
/// (a container's HOSTNAME is its pod's name: "ai-5f7c9d-x2" is the app "ai").
pub const QUERY: &str = r#"if command -v nvidia-smi >/dev/null 2>&1; then
  nvidia-smi --query-gpu=index,name,memory.used,memory.total,utilization.gpu --format=csv,noheader,nounits 2>/dev/null | sed 's/^/CARD|nvidia|/'
  nvidia-smi --query-compute-apps=gpu_uuid,pid,used_memory --format=csv,noheader,nounits 2>/dev/null | while IFS=', ' read -r uuid pid mem; do
    idx=$(nvidia-smi --query-gpu=index,uuid --format=csv,noheader 2>/dev/null | awk -F', ' -v u="$uuid" '$2==u {print $1}')
    h=$(tr '\0' '\n' < /proc/$pid/environ 2>/dev/null | sed -n 's/^HOSTNAME=//p'); echo "PROC|$idx|$pid|$mem|$h"
  done
fi
i=0; for c in /sys/class/drm/card[0-9]*/device; do
  [ -r "$c/mem_info_vram_total" ] || continue
  u=$(( $(cat $c/mem_info_vram_used) / 1048576 )); t=$(( $(cat $c/mem_info_vram_total) / 1048576 )); b=$(cat $c/gpu_busy_percent 2>/dev/null || echo 0)
  echo "CARD|amd|$i, AMD $(cat $c/device 2>/dev/null), $u, $t, $b"; i=$((i+1))
done"#;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Card {
    pub vendor: String,
    pub index: u32,
    pub name: String,
    pub used_mb: u64,
    pub total_mb: u64,
    pub busy: u32,
    /// (app or process id, MB)
    pub users: Vec<(String, u64)>,
}

/// "ai-5f7c9d8b4-x2kq" → "ai"; a pod name has two generated parts after the app's name.
pub fn app_of_pod(h: &str) -> String {
    let parts: Vec<&str> = h.rsplitn(3, '-').collect();
    if parts.len() == 3 && parts[0].len() == 5 && parts[1].len() >= 8 {
        parts[2].to_string()
    } else {
        h.to_string()
    }
}

pub fn parse(out: &str) -> Vec<Card> {
    let mut cards: Vec<Card> = vec![];
    for l in out.lines() {
        if let Some(rest) = l.strip_prefix("CARD|") {
            let Some((vendor, csv)) = rest.split_once('|') else { continue };
            let f: Vec<&str> = csv.split(',').map(str::trim).collect();
            if f.len() < 5 {
                continue;
            }
            cards.push(Card {
                vendor: vendor.into(),
                index: f[0].parse().unwrap_or(0),
                name: f[1].into(),
                used_mb: f[2].parse().unwrap_or(0),
                total_mb: f[3].parse().unwrap_or(0),
                busy: f[4].parse().unwrap_or(0),
                users: vec![],
            });
        } else if let Some(rest) = l.strip_prefix("PROC|") {
            let f: Vec<&str> = rest.split('|').collect();
            if f.len() < 4 {
                continue;
            }
            let idx: u32 = f[0].parse().unwrap_or(0);
            let who = if f.len() > 3 && !f[3].is_empty() { app_of_pod(f[3]) } else { format!("pid {}", f[1]) };
            let mb = f[2].parse().unwrap_or(0);
            if let Some(c) = cards.iter_mut().find(|c| c.vendor == "nvidia" && c.index == idx) {
                c.users.push((who, mb));
            }
        }
    }
    cards
}

/// Computers that reported a graphics card.
fn gpu_nodes(st: &AppState) -> Vec<String> {
    st.db
        .lock()
        .unwrap()
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.status == NodeStatus::Active && n.host.is_none() && !n.passport.gpus.is_empty())
        .map(|n| n.name)
        .collect()
}

pub async fn cards_on(st: &AppState, node: &str) -> Vec<Card> {
    let (_, out) = brain_exec(st, Some(node), QUERY, None).await;
    parse(&out)
}

pub async fn report(st: &AppState, ru: bool) -> String {
    let nodes = gpu_nodes(st);
    if nodes.is_empty() {
        return if ru {
            "🎮 Видеокарт в ферме нет (или драйвер не стоит: pxe/setup-gpu-node.sh).".into()
        } else {
            "🎮 No graphics cards in the farm (or no driver: pxe/setup-gpu-node.sh).".into()
        };
    }
    let picks = st.settings.read().unwrap().gpu_cards.clone();
    let mut t = if ru {
        "🎮 Видеокарты (общие для всех GPU-приложений компьютера):\n".to_string()
    } else {
        "🎮 Graphics cards (shared by every GPU app of the computer):\n".to_string()
    };
    for n in nodes {
        let cards = cards_on(st, &n).await;
        if cards.is_empty() {
            t.push_str(&format!(
                "@{n}: {}\n",
                if ru {
                    "карта есть, памяти не видно (Intel или нет драйвера)"
                } else {
                    "a card, no memory figures (Intel, or no driver)"
                }
            ));
        }
        for c in cards {
            let pct = if c.total_mb > 0 { c.used_mb * 100 / c.total_mb } else { 0 };
            t.push_str(&format!("@{n} #{} {} — {}/{} MB ({pct}%), {}%\n", c.index, c.name, c.used_mb, c.total_mb, c.busy));
            for (who, mb) in &c.users {
                t.push_str(&format!("   • {who}: {mb} MB\n"));
            }
        }
    }
    if !picks.is_empty() {
        t.push_str(&format!(
            "{} {}\n",
            if ru { "Закреплено:" } else { "Pinned:" },
            picks.iter().map(|(a, i)| format!("{a} → #{i}")).collect::<Vec<_>>().join(", ")
        ));
    }
    t.push_str(if ru {
        "Карта общая: все GPU-приложения компьютера работают на ней вместе. На компьютере с несколькими картами: /gpu приложение номер — закрепить, /gpu приложение all — вернуть все."
    } else {
        "A card is shared: every GPU app of the computer runs on it together. With several cards: /gpu app number pins one, /gpu app all gives all back."
    });
    t
}

/// Above this share of video memory the owner is told (once a day per card).
pub const ALERT_PCT: u64 = 95;

/// Cards nearly full: (node, card, used %, users) for the watch loop.
pub async fn nearly_full(st: &AppState) -> Vec<(String, Card, u64)> {
    let mut out = vec![];
    for n in gpu_nodes(st) {
        for c in cards_on(st, &n).await {
            if c.total_mb > 0 && c.used_mb * 100 / c.total_mb >= ALERT_PCT {
                let pct = c.used_mb * 100 / c.total_mb;
                out.push((n.clone(), c, pct));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cards_and_their_apps() {
        let out = "CARD|nvidia|0, NVIDIA GeForce RTX 3060, 9800, 12288, 37\nCARD|nvidia|1, Tesla P4, 100, 7680, 0\nPROC|0|4242|6200|ai-5f7c9d8b4-x2kq7\nPROC|0|5151|3500|frigate-7d9c8b6f5-ab12c\nPROC|1|77|90|\nCARD|amd|0, AMD 0x73bf, 2048, 16368, 5\n";
        let c = parse(out);
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].used_mb, c[0].total_mb, c[0].busy), (9800, 12288, 37));
        assert_eq!(c[0].users, vec![("ai".to_string(), 6200), ("frigate".to_string(), 3500)]);
        assert_eq!(c[1].users, vec![("pid 77".to_string(), 90)]);
        assert_eq!(c[2].vendor, "amd");
        assert_eq!(app_of_pod("speech-6c8f7b9d5c-q9w2e"), "speech");
        assert_eq!(app_of_pod("plain"), "plain");
    }
}
