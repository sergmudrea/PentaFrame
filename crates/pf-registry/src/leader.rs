//! Leader election and state replication for several control nodes.
//!
//! Every control node runs a pf-registry replica. They compete for a Kubernetes
//! `Lease` (stored in k3s's replicated etcd) using optimistic concurrency: an
//! update carries the `resourceVersion` it read, so two replicas can never both
//! win. The holder is the leader and serves the API; followers redirect to it.
//!
//! The leader snapshots the node table into a Secret every few seconds; a replica
//! that becomes leader restores from it. With `ha.enabled = false` the registry is
//! always leader and nothing touches Kubernetes.

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::sync::RwLock;

pub const SYSTEM_NS: &str = "pf-system";
pub const LEASE_NAME: &str = "pf-registry";
pub const STATE_SECRET: &str = "pf-registry-state";
pub const CONFIG_SECRET: &str = "pf-registry-config";
const URL_ANNOTATION: &str = "pf/url";

#[derive(Debug, Clone, Default)]
pub struct LeaderState {
    pub is_leader: bool,
    pub leader_id: Option<String>,
    pub leader_url: Option<String>,
}

pub struct Election {
    pub ha: bool,
    pub id: String,
    pub url: Option<String>,
    pub lease_secs: u64,
    state: RwLock<LeaderState>,
}

impl Election {
    pub fn new(ha: bool, id: String, url: Option<String>, lease_secs: u64) -> Self {
        let state = if ha { LeaderState::default() } else { LeaderState { is_leader: true, leader_id: Some(id.clone()), leader_url: url.clone() } };
        Self { ha, id, url, lease_secs, state: RwLock::new(state) }
    }

    pub fn snapshot(&self) -> LeaderState {
        self.state.read().unwrap().clone()
    }

    pub fn is_leader(&self) -> bool {
        self.state.read().unwrap().is_leader
    }

    /// Sets the new state, returns true if this replica just became leader.
    pub fn set(&self, s: LeaderState) -> bool {
        let mut cur = self.state.write().unwrap();
        let gained = s.is_leader && !cur.is_leader;
        if gained {
            tracing::info!(id = %self.id, "this registry is now the LEADER");
        } else if !s.is_leader && cur.is_leader {
            tracing::warn!(id = %self.id, leader = ?s.leader_id, "lost leadership");
        }
        *cur = s;
        gained
    }
}

// ---------- time (Kubernetes MicroTime, UTC) ----------

/// Days since 1970-01-01 -> (year, month, day). Howard Hinnant's civil_from_days.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn fmt_micro(unix: u64) -> String {
    let (y, m, d) = civil((unix / 86_400) as i64);
    let s = unix % 86_400;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000000Z", s / 3600, s / 60 % 60, s % 60)
}

/// Parses "YYYY-MM-DDTHH:MM:SS[.frac]Z" to unix seconds.
pub fn parse_time(t: &str) -> Option<u64> {
    let t = t.strip_suffix('Z')?;
    let (date, time) = t.split_once('T')?;
    let mut dp = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, mo, d) = (dp.next()??, dp.next()?? as u32, dp.next()?? as u32);
    let time = time.split('.').next()?;
    let mut tp = time.split(':').map(|x| x.parse::<u64>().ok());
    let (h, mi, s) = (tp.next()??, tp.next()??, tp.next()??);
    let days = days_from_civil(y, mo, d);
    (days >= 0).then(|| days as u64 * 86_400 + h * 3600 + mi * 60 + s)
}

// ---------- election step (pure) ----------

#[derive(Debug, PartialEq)]
pub enum Step {
    /// No lease yet: create it with us as holder.
    Create(Value),
    /// We hold it: write it back with a fresh renewTime.
    Renew(Value),
    /// Holder stopped renewing: take it over.
    TakeOver(Value),
    /// Someone else holds a live lease.
    Follow { leader_id: String, leader_url: Option<String> },
}

pub fn decide(lease: Option<&Value>, me: &str, my_url: Option<&str>, lease_secs: u64, now: u64) -> Step {
    let now_s = fmt_micro(now);
    let Some(l) = lease else {
        return Step::Create(json!({
            "apiVersion": "coordination.k8s.io/v1",
            "kind": "Lease",
            "metadata": {
                "name": LEASE_NAME, "namespace": SYSTEM_NS,
                "annotations": { URL_ANNOTATION: my_url.unwrap_or("") }
            },
            "spec": {
                "holderIdentity": me, "leaseDurationSeconds": lease_secs,
                "acquireTime": now_s, "renewTime": now_s, "leaseTransitions": 0
            }
        }));
    };
    let holder = l["spec"]["holderIdentity"].as_str().unwrap_or("");
    let dur = l["spec"]["leaseDurationSeconds"].as_u64().unwrap_or(lease_secs);
    let renewed = l["spec"]["renewTime"].as_str().and_then(parse_time).unwrap_or(0);
    let mut next = l.clone();
    next["metadata"]["annotations"][URL_ANNOTATION] = json!(my_url.unwrap_or(""));
    next["spec"]["renewTime"] = json!(now_s);
    next["spec"]["leaseDurationSeconds"] = json!(lease_secs);
    if holder == me {
        return Step::Renew(next);
    }
    if holder.is_empty() || now > renewed + dur {
        next["spec"]["holderIdentity"] = json!(me);
        next["spec"]["acquireTime"] = json!(now_s);
        let t = l["spec"]["leaseTransitions"].as_u64().unwrap_or(0);
        next["spec"]["leaseTransitions"] = json!(t + 1);
        return Step::TakeOver(next);
    }
    Step::Follow {
        leader_id: holder.to_string(),
        leader_url: l["metadata"]["annotations"][URL_ANNOTATION].as_str().filter(|s| !s.is_empty()).map(str::to_string),
    }
}

// ---------- kubectl side ----------

/// One election round. Returns the resulting leader state.
pub async fn round(kube: &crate::orchestrator::Kube, el: &Election, now: u64) -> LeaderState {
    let lease = match kube.kubectl(&["get", "lease", LEASE_NAME, "-n", SYSTEM_NS, "-o", "json", "--ignore-not-found"], None).await {
        Ok(out) if out.trim().is_empty() => None,
        Ok(out) => match serde_json::from_str::<Value>(&out) {
            Ok(v) => Some(v),
            Err(e) => {
                tracing::warn!("lease parse: {e}");
                return LeaderState::default();
            }
        },
        Err(e) => {
            // API unreachable: we cannot prove we hold the lease, so we are not leader.
            tracing::warn!("lease read failed: {e:#}");
            return LeaderState::default();
        }
    };
    let me_leader = LeaderState { is_leader: true, leader_id: Some(el.id.clone()), leader_url: el.url.clone() };
    match decide(lease.as_ref(), &el.id, el.url.as_deref(), el.lease_secs, now) {
        Step::Create(v) => {
            let _ = kube.kubectl(&["create", "namespace", SYSTEM_NS], None).await;
            match kube.kubectl(&["create", "-f", "-"], Some(v.to_string())).await {
                Ok(_) => me_leader,
                Err(_) => LeaderState::default(), // someone else created it first
            }
        }
        // replace carries resourceVersion: fails on a concurrent update.
        Step::Renew(v) | Step::TakeOver(v) => match kube.kubectl(&["replace", "-f", "-"], Some(v.to_string())).await {
            Ok(_) => me_leader,
            Err(e) => {
                tracing::info!("lease update lost: {e:#}");
                LeaderState::default()
            }
        },
        Step::Follow { leader_id, leader_url } => LeaderState { is_leader: false, leader_id: Some(leader_id), leader_url },
    }
}

fn secret(name: &str, entries: &[(String, String)]) -> Value {
    let data: serde_json::Map<String, Value> = entries.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    json!({
        "apiVersion": "v1", "kind": "Secret", "type": "Opaque",
        "metadata": { "name": name, "namespace": SYSTEM_NS, "labels": { "pf/managed": "true" } },
        "stringData": data
    })
}

/// Server-side apply: no last-applied annotation duplicating the payload.
async fn put_secret(kube: &crate::orchestrator::Kube, name: &str, entries: &[(String, String)]) -> Result<()> {
    kube.kubectl(&["apply", "--server-side", "--force-conflicts", "--field-manager=pf-registry", "-f", "-"], Some(secret(name, entries).to_string())).await?;
    Ok(())
}

async fn get_secret(kube: &crate::orchestrator::Kube, name: &str, key: &str) -> Result<Option<String>> {
    use base64::Engine;
    let out = kube.kubectl(&["get", "secret", name, "-n", SYSTEM_NS, "-o", "json", "--ignore-not-found"], None).await?;
    if out.trim().is_empty() {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(&out)?;
    let Some(b64) = v["data"][key].as_str() else {
        return Ok(None);
    };
    let raw = base64::engine::general_purpose::STANDARD.decode(b64).context("secret base64")?;
    Ok(Some(String::from_utf8(raw)?))
}

/// A map-reduce job, one Secret each, so a new leader takes the queue over.
pub async fn put_job(kube: &crate::orchestrator::Kube, id: &str, files: &[(String, String)]) -> Result<()> {
    let mut v = secret(&format!("pf-job-{}", id.to_lowercase()), files);
    v["metadata"]["labels"]["pf/job"] = serde_json::json!("true");
    kube.kubectl(&["apply", "--server-side", "--force-conflicts", "--field-manager=pf-registry", "-f", "-"], Some(v.to_string())).await?;
    Ok(())
}

/// Every job copied into the cluster: (job id, files).
pub async fn load_jobs(kube: &crate::orchestrator::Kube) -> Result<Vec<(String, Vec<(String, String)>)>> {
    use base64::Engine;
    let out = kube.kubectl(&["get", "secret", "-n", SYSTEM_NS, "-l", "pf/job=true", "-o", "json"], None).await?;
    let v: Value = serde_json::from_str(&out)?;
    let mut jobs = vec![];
    for item in v["items"].as_array().cloned().unwrap_or_default() {
        let name = item["metadata"]["name"].as_str().unwrap_or_default();
        let Some(id) = name.strip_prefix("pf-job-") else { continue };
        let mut files = vec![];
        if let Some(d) = item["data"].as_object() {
            for (k, b64) in d {
                if let Some(t) = b64.as_str().and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok()).and_then(|r| String::from_utf8(r).ok()) {
                    files.push((k.clone(), t));
                }
            }
        }
        jobs.push((id.to_string(), files));
    }
    Ok(jobs)
}

/// A common-pool job, one Secret each (label pf/pool, name pf-pool-<id>): a new leader takes it over.
pub async fn put_pool(kube: &crate::orchestrator::Kube, id: &str, files: &[(String, String)]) -> Result<()> {
    let mut v = secret(&format!("pf-pool-{}", id.to_lowercase()), files);
    v["metadata"]["labels"]["pf/pool"] = serde_json::json!("true");
    kube.kubectl(&["apply", "--server-side", "--force-conflicts", "--field-manager=pf-registry", "-f", "-"], Some(v.to_string())).await?;
    Ok(())
}

/// Every pool job copied into the cluster: (job id, files).
pub async fn load_pools(kube: &crate::orchestrator::Kube) -> Result<Vec<(String, Vec<(String, String)>)>> {
    use base64::Engine;
    let out = kube.kubectl(&["get", "secret", "-n", SYSTEM_NS, "-l", "pf/pool=true", "-o", "json"], None).await?;
    let v: Value = serde_json::from_str(&out)?;
    let mut jobs = vec![];
    for item in v["items"].as_array().cloned().unwrap_or_default() {
        let name = item["metadata"]["name"].as_str().unwrap_or_default();
        let Some(id) = name.strip_prefix("pf-pool-") else { continue };
        let mut files = vec![];
        if let Some(d) = item["data"].as_object() {
            for (k, b64) in d {
                if let Some(t) = b64.as_str().and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok()).and_then(|r| String::from_utf8(r).ok()) {
                    files.push((k.clone(), t));
                }
            }
        }
        jobs.push((id.to_string(), files));
    }
    Ok(jobs)
}

/// A forgotten pool job's copy out of the cluster.
pub async fn delete_pool(kube: &crate::orchestrator::Kube, id: &str) -> Result<()> {
    kube.kubectl(&["delete", "secret", "-n", SYSTEM_NS, &format!("pf-pool-{}", id.to_lowercase()), "--ignore-not-found"], None).await?;
    Ok(())
}

pub async fn save_state(kube: &crate::orchestrator::Kube, nodes_json: &str, settings_json: &str) -> Result<()> {
    put_secret(kube, STATE_SECRET, &[("nodes.json".into(), nodes_json.into()), ("settings.json".into(), settings_json.into())]).await
}

pub async fn load_settings(kube: &crate::orchestrator::Kube) -> Result<Option<String>> {
    get_secret(kube, STATE_SECRET, "settings.json").await
}

pub async fn load_state(kube: &crate::orchestrator::Kube) -> Result<Option<String>> {
    get_secret(kube, STATE_SECRET, "nodes.json").await
}

/// Language packs, so every control node that becomes the leader has them.
pub const LANG_SECRET: &str = "pf-registry-lang";

pub async fn save_langs(kube: &crate::orchestrator::Kube, packs: &[(String, String)]) -> Result<()> {
    put_secret(kube, LANG_SECRET, packs).await
}

pub async fn load_langs(kube: &crate::orchestrator::Kube) -> Result<Vec<(String, String)>> {
    use base64::Engine;
    let out = kube.kubectl(&["get", "secret", LANG_SECRET, "-n", SYSTEM_NS, "-o", "json", "--ignore-not-found"], None).await?;
    if out.trim().is_empty() {
        return Ok(vec![]);
    }
    let v: Value = serde_json::from_str(&out)?;
    let mut list = vec![];
    for (k, b) in v["data"].as_object().into_iter().flatten() {
        if let Some(raw) = b.as_str().and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok()) {
            list.push((k.clone(), String::from_utf8_lossy(&raw).to_string()));
        }
    }
    Ok(list)
}

/// What new control nodes start with: registry.toml, and the farm CA when TLS is on.
pub async fn publish_config(kube: &crate::orchestrator::Kube, files: &[(String, String)]) -> Result<()> {
    let toml = files.iter().find(|(k, _)| k == "registry.toml").map(|(_, v)| v.as_str()).unwrap_or("");
    if !toml.contains("[ha]") {
        bail!("refusing to publish a config without an [ha] section");
    }
    put_secret(kube, CONFIG_SECRET, files).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_roundtrip() {
        for t in [0u64, 1_765_000_000, 1_796_545_390, 951_782_400 /* 2000-02-29 */] {
            assert_eq!(parse_time(&fmt_micro(t)), Some(t), "{}", fmt_micro(t));
        }
        assert_eq!(fmt_micro(951_782_400), "2000-02-29T00:00:00.000000Z");
        assert_eq!(parse_time("2026-12-06T10:00:00.123456Z"), Some(1_796_551_200));
    }

    #[test]
    fn election_rules() {
        let now = 1_796_551_200;
        // no lease -> create
        assert!(matches!(decide(None, "a", Some("http://a"), 15, now), Step::Create(_)));
        let Step::Create(lease) = decide(None, "a", Some("http://a"), 15, now) else { unreachable!() };
        // holder renews
        assert!(matches!(decide(Some(&lease), "a", Some("http://a"), 15, now + 5), Step::Renew(_)));
        // other replica follows while lease is live, and learns the leader URL
        assert_eq!(decide(Some(&lease), "b", Some("http://b"), 15, now + 10), Step::Follow { leader_id: "a".into(), leader_url: Some("http://a".into()) });
        // after expiry, other replica takes over
        let Step::TakeOver(v) = decide(Some(&lease), "b", Some("http://b"), 15, now + 16) else { panic!("expected takeover") };
        assert_eq!(v["spec"]["holderIdentity"], "b");
        assert_eq!(v["spec"]["leaseTransitions"], 1);
        assert_eq!(v["metadata"]["annotations"]["pf/url"], "http://b");
    }
}
