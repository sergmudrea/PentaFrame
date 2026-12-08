//! A way out to the farm from anywhere, without a public IP and without forwarding ports:
//! the farm itself connects out to a tunnel service and gets a name there.
//!
//! * `tailscale` (the default): every Linux computer of the farm joins your tailnet and is
//!   reached by its name or 100.x address from your phone and laptop with the Tailscale
//!   app — the panel, SSH (still with the farm's own 2FA), RustDesk (the farm's server as the
//!   ID server), any app port.
//! * `headscale`: the same with your own coordination server (`login_server`).
//! * `cloudflare`: a Cloudflare Tunnel with the token from the Cloudflare dashboard; the
//!   routes (panel → https://localhost:7700, ssh → ssh://localhost:22) are set there.
//!
//! Auth keys and tokens are used once and not kept: Tailscale and cloudflared keep their own
//! state. Without a key, Tailscale answers with a sign-in link to open once.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct TunnelNode {
    /// Address in the tailnet (100.x).
    #[serde(default)]
    pub ip: String,
    /// Name in the tailnet (pentaframe-pc.tail1234.ts.net).
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct TunnelSettings {
    /// "" (off) | tailscale | headscale | cloudflare
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub login_server: String,
    /// Every Linux computer of the farm, not only the main one.
    #[serde(default)]
    pub all_nodes: bool,
    #[serde(default)]
    pub since: u64,
    /// What each computer got: name → address and name in the tailnet.
    #[serde(default)]
    pub nodes: std::collections::BTreeMap<String, TunnelNode>,
}

/// A computer's name in the tailnet: letters, digits and dashes.
pub fn ts_hostname(name: &str) -> String {
    let h: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let h = h.trim_matches('-').to_string();
    if h.is_empty() {
        "pentaframe".into()
    } else if h.starts_with("pentaframe") || h.starts_with("pf-") {
        h.chars().take(60).collect()
    } else {
        format!("pentaframe-{h}").chars().take(60).collect()
    }
}

/// "LOGIN_URL …", "IP …", "NAME …", "STATE …" lines into a node record and a sign-in link.
pub fn parse_status(out: &str) -> (TunnelNode, Option<String>) {
    let mut n = TunnelNode::default();
    let mut url = None;
    for l in out.lines() {
        if let Some(v) = l.strip_prefix("LOGIN_URL ") {
            url = Some(v.trim().to_string());
        } else if let Some(v) = l.strip_prefix("IP ") {
            n.ip = v.trim().to_string();
        } else if let Some(v) = l.strip_prefix("NAME ") {
            n.name = v.trim().trim_end_matches('.').to_string();
        } else if let Some(v) = l.strip_prefix("STATE ") {
            n.state = v.trim().to_string();
        }
    }
    (n, url)
}

/// Status lines of Tailscale on a computer.
pub const TS_STATUS: &str = r#"
command -v tailscale >/dev/null || { echo "STATE NotInstalled"; exit 0; }
J=$(tailscale status --json 2>/dev/null || true)
echo "$J" | tr ',' '\n' | sed -n 's/.*"BackendState": *"\([^"]*\)".*/STATE \1/p' | head -1
echo "$J" | tr ',' '\n' | sed -n 's/.*"AuthURL": *"\(https[^"]*\)".*/LOGIN_URL \1/p' | head -1
tailscale ip -4 2>/dev/null | head -1 | sed 's/^/IP /'
echo "$J" | awk '/"Self"/{s=1} s && /"DNSName"/{gsub(/[",]/,""); print "NAME", $2; exit}'
true
"#;

/// Joins the tailnet. Env: HN (name), LOGIN (Headscale address or empty); stdin: the auth key
/// (may be empty: then the sign-in link is printed).
pub const TS_UP: &str = r#"
set -e
if ! command -v tailscale >/dev/null; then
  curl -fsSL https://tailscale.com/install.sh | sh >/dev/null 2>&1 || { echo "could not install Tailscale (no internet?)"; exit 3; }
fi
systemctl enable --now tailscaled >/dev/null 2>&1 || true
IFS= read -r KEY || true
K=$(mktemp); trap 'rm -f "$K"' EXIT; (umask 077; printf '%s' "$KEY" > "$K")
A=""; [ -n "$KEY" ] && A="--auth-key=file:$K"
L=""; [ -n "$LOGIN" ] && L="--login-server=$LOGIN"
# Not Tailscale's own SSH: the farm's sshd with its 2FA stays the way in.
OUT=$(tailscale up $A $L --hostname="$HN" --accept-dns=false --reset --timeout=25s 2>&1) || true
echo "$OUT" | grep -o 'https://[^ ]*' | head -1 | sed 's/^/LOGIN_URL /'
"#;

pub const TS_DOWN: &str = r#"command -v tailscale >/dev/null && { tailscale down 2>&1 || true; }; echo down"#;

/// Cloudflare Tunnel as a service. stdin: the token from the Cloudflare dashboard.
pub const CF_UP: &str = r#"
set -e
if ! command -v cloudflared >/dev/null; then
  A=$(dpkg --print-architecture 2>/dev/null || echo amd64)
  T=$(mktemp -d)
  curl -fsSL -o "$T/cf.deb" "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-$A.deb"
  dpkg -i "$T/cf.deb" >/dev/null; rm -rf "$T"
fi
IFS= read -r TOKEN
cloudflared service uninstall >/dev/null 2>&1 || true
cloudflared service install "$TOKEN" >/dev/null 2>&1
sleep 3
systemctl is-active --quiet cloudflared && echo "STATE Running" || { journalctl -u cloudflared -n 15 --no-pager; exit 4; }
"#;

pub const CF_STATUS: &str = r#"systemctl is-active --quiet cloudflared 2>/dev/null && echo "STATE Running" || echo "STATE Stopped""#;
pub const CF_DOWN: &str = r#"cloudflared service uninstall >/dev/null 2>&1 || true; echo down"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_status() {
        assert_eq!(ts_hostname("pf-virtualbox-a009b3"), "pf-virtualbox-a009b3");
        assert_eq!(ts_hostname("PC"), "pentaframe-pc");
        let (n, url) = parse_status("STATE Running\nIP 100.101.102.103\nNAME pentaframe-pc.tail12.ts.net.\n");
        assert_eq!((n.ip.as_str(), n.name.as_str(), n.state.as_str()), ("100.101.102.103", "pentaframe-pc.tail12.ts.net", "Running"));
        assert!(url.is_none());
        let (_, url) = parse_status("LOGIN_URL https://login.tailscale.com/a/abc123\nSTATE NeedsLogin\n");
        assert_eq!(url.as_deref(), Some("https://login.tailscale.com/a/abc123"));
    }
}
