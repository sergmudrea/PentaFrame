//! A public certificate for the owner's own domain (Let's Encrypt, DNS-01 through acme.sh):
//! no certificate to install on phones and laptops, and it works for a farm with no port
//! open to the internet — the check is a DNS record the farm makes with the DNS provider's
//! token. acme.sh renews it by itself; the panel takes the new one up within half a minute.
//! Addresses, .local and tunnel names keep the farm's own certificate.

use crate::*;
use serde::{Deserialize, Serialize};

pub const CERT: &str = "/etc/pf/tls/public.crt";
pub const KEY: &str = "/etc/pf/tls/public.key";
const NAMES: &str = "/etc/pf/tls/public.names";

/// DNS providers acme.sh knows (its dns_* name), with the keys each wants.
pub const PROVIDERS: &[(&str, &str, &str)] = &[
    ("dns_cf", "Cloudflare", "CF_Token"),
    ("dns_duckdns", "DuckDNS", "DuckDNS_Token"),
    ("dns_regru", "REG.RU", "REGRU_API_Username REGRU_API_Password"),
    ("dns_hetzner", "Hetzner", "HETZNER_Token"),
    ("dns_dgon", "DigitalOcean", "DO_API_KEY"),
    ("dns_aws", "Amazon Route 53", "AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY"),
    ("dns_gd", "GoDaddy", "GD_Key GD_Secret"),
    ("dns_namecheap", "Namecheap", "NAMECHEAP_USERNAME NAMECHEAP_API_KEY NAMECHEAP_SOURCEIP"),
    ("dns_selectel", "Selectel", "SL_Key"),
    ("dns_yc", "Yandex Cloud DNS", "YC_Zone_ID YC_Folder_ID YC_SA_ID YC_SA_Key_ID YC_SA_Key_File_PEM_b64"),
];

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct AcmeSettings {
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub wildcard: bool,
    #[serde(default)]
    pub dns: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub expires: String,
    #[serde(default)]
    pub since: u64,
}

/// The names the certificate on disk is for (written next to it).
pub fn names_from_disk() -> Vec<String> {
    std::fs::read_to_string(NAMES).unwrap_or_default().split_whitespace().map(String::from).collect()
}

pub fn valid_domain(d: &str) -> bool {
    let d = d.trim_end_matches('.');
    d.len() <= 200
        && d.contains('.')
        && d.split('.')
            .all(|l| !l.is_empty() && l.len() <= 63 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !l.starts_with('-') && !l.ends_with('-'))
        && !d.ends_with(".local")
}

/// "KEY=value" lines for the provider; only names acme.sh would use, no quotes or newlines.
pub fn parse_env(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut v = vec![];
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (k, val) = l.split_once('=').ok_or_else(|| format!("not KEY=value: {}", l.chars().take(20).collect::<String>()))?;
        let (k, val) = (k.trim(), val.trim().trim_matches('"').trim_matches('\''));
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || k.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(format!("a strange key name: {k}"));
        }
        if ["PATH", "HOME", "LD_PRELOAD", "LD_LIBRARY_PATH", "SHELL", "IFS", "BASH_ENV", "ENV"].contains(&k) {
            return Err(format!("{k} cannot be set"));
        }
        if val.is_empty() || val.contains(['\n', '\r', '\'', '"', '`', '$', '\\']) {
            return Err(format!("{k}: a strange value"));
        }
        v.push((k.to_string(), val.to_string()));
    }
    if v.is_empty() {
        return Err("the DNS provider's keys are needed (KEY=value, one per line)".into());
    }
    Ok(v)
}

/// Installs acme.sh (with its renewal job) if needed, gets the certificate through the DNS
/// provider and puts it where the panel takes it from. stdin: KEY=value lines.
const ISSUE: &str = r#"
set -e
export HOME=/root
H=/root/.acme.sh
if [ ! -x $H/acme.sh ]; then
  command -v crontab >/dev/null || apt-get -o DPkg::Lock::Timeout=180 install -y -qq cron >/dev/null
  curl -fsSL https://get.acme.sh | sh -s email="$EMAIL" >/dev/null
fi
while IFS= read -r l; do [ -n "$l" ] && export "$l"; done
$H/acme.sh --set-default-ca --server letsencrypt >/dev/null
D="-d $DOMAIN"; [ "$WILD" = 1 ] && D="$D -d *.$DOMAIN"
set +e
$H/acme.sh --issue --dns "$DNS" $D --keylength ec-256 --dnssleep 60 > /tmp/pf-acme.log 2>&1
rc=$?
set -e
if [ $rc != 0 ] && [ $rc != 2 ]; then tail -25 /tmp/pf-acme.log; exit 5; fi
mkdir -p /etc/pf/tls
$H/acme.sh --install-cert -d "$DOMAIN" --ecc --fullchain-file /etc/pf/tls/public.crt --key-file /etc/pf/tls/public.key >/dev/null
chmod 600 /etc/pf/tls/public.key
N="$DOMAIN"; [ "$WILD" = 1 ] && N="$N *.$DOMAIN"
echo "$N" > /etc/pf/tls/public.names
echo "END $(openssl x509 -enddate -noout -in /etc/pf/tls/public.crt | cut -d= -f2)"
echo "ACME OK"
"#;

const REMOVE: &str = r#"
export HOME=/root
[ -x /root/.acme.sh/acme.sh ] && /root/.acme.sh/acme.sh --remove -d "$DOMAIN" --ecc >/dev/null 2>&1 || true
rm -f /etc/pf/tls/public.crt /etc/pf/tls/public.key /etc/pf/tls/public.names
echo "removed"
"#;

pub async fn get(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let a = st.settings.read().unwrap().acme.clone();
    let on_disk = !names_from_disk().is_empty();
    let providers: Vec<_> = PROVIDERS.iter().map(|p| serde_json::json!({ "id": p.0, "name": p.1, "keys": p.2 })).collect();
    Ok(Json(serde_json::json!({ "acme": a, "in_use": on_disk, "providers": providers })))
}

#[derive(Deserialize)]
pub struct IssueReq {
    domain: String,
    #[serde(default)]
    wildcard: bool,
    dns: String,
    #[serde(default)]
    email: String,
    /// KEY=value lines (used once, not kept: acme.sh keeps them for renewals).
    env: String,
}

pub async fn issue(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<IssueReq>) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let domain = r.domain.trim().trim_end_matches('.').to_lowercase();
    if !valid_domain(&domain) {
        return Err(err(StatusCode::BAD_REQUEST, "a real domain, like farm.example.org (not .local)"));
    }
    if !PROVIDERS.iter().any(|p| p.0 == r.dns) {
        return Err(err(StatusCode::BAD_REQUEST, "pick the DNS provider from the list"));
    }
    let email = r.email.trim().to_string();
    if !email.is_empty() && !invites::valid_email(&email) {
        return Err(err(StatusCode::BAD_REQUEST, "the e-mail for Let's Encrypt looks wrong"));
    }
    let env = parse_env(&r.env).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    let stdin: String = env.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    let vars = format!("DOMAIN='{domain}' DNS='{}' EMAIL='{email}' WILD='{}'", r.dns, if r.wildcard { 1 } else { 0 });
    let (code, out) = brain_exec(&st, None, &format!("export {vars}\n{ISSUE}"), Some(&stdin)).await;
    if code != 0 || !out.contains("ACME OK") {
        return Err(AppError(StatusCode::BAD_GATEWAY, format!("Let's Encrypt did not issue the certificate (exit {code}): {}", brain::tail(&out, 1500))));
    }
    let expires = out.lines().find_map(|l| l.strip_prefix("END ")).unwrap_or("").to_string();
    let mut s = st.settings.read().unwrap().clone();
    s.acme = AcmeSettings { domain: domain.clone(), wildcard: r.wildcard, dns: r.dns, email, expires: expires.clone(), since: now() };
    st.save_settings(s)?;
    tracing::warn!(%domain, %expires, "public certificate issued (Let's Encrypt)");
    Ok(Json(serde_json::json!({ "domain": domain, "expires": expires })))
}

pub async fn remove(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let a = st.settings.read().unwrap().acme.clone();
    let (_, out) = brain_exec(&st, None, &format!("export DOMAIN='{}'\n{REMOVE}", a.domain), None).await;
    let mut s = st.settings.read().unwrap().clone();
    s.acme = AcmeSettings::default();
    st.save_settings(s)?;
    Ok(Json(serde_json::json!({ "output": out })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs() {
        assert!(valid_domain("farm.example.org") && valid_domain("a-b.example.co.uk"));
        assert!(
            !valid_domain("farm") && !valid_domain("farm.local") && !valid_domain("-a.example.org") && !valid_domain("a b.org") && !valid_domain("a;rm.org")
        );
        assert_eq!(parse_env("CF_Token=abc123\n# note\n").unwrap(), vec![("CF_Token".into(), "abc123".into())]);
        assert!(
            parse_env("").is_err()
                && parse_env("PATH=/tmp").is_err()
                && parse_env("X=$(id)").is_err()
                && parse_env("1X=a").is_err()
                && parse_env("A B=c").is_err()
        );
    }
}
