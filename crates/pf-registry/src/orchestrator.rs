//! Orchestrator layer on top of k3s.
//!
//! k3s does the actual scheduling. This module decides *what* runs and *where it
//! may run*: it turns catalog apps and user jobs into Kubernetes manifests with
//! resource requests and placement rules built from the `pf/*` node labels, and
//! applies them with `kubectl`. Manifests are built as JSON values, never by
//! string templating, so user input cannot inject YAML.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

pub const APPS_NS: &str = "pf-apps";
pub const JOBS_NS: &str = "pf-jobs";

#[derive(Debug, Clone, Deserialize)]
pub struct OrchestratorConfig {
    /// Command that runs kubectl, e.g. ["k3s", "kubectl"].
    #[serde(default = "default_kubectl")]
    pub kubectl: Vec<String>,
    /// If set, manifests are written here instead of being applied (testing without k3s).
    pub dry_run_dir: Option<PathBuf>,
    /// Host directory on nodes for app data (the node's local disk is mounted here).
    #[serde(default = "default_data_root")]
    pub data_root: String,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self { kubectl: default_kubectl(), dry_run_dir: None, data_root: default_data_root() }
    }
}

fn default_kubectl() -> Vec<String> {
    vec!["k3s".into(), "kubectl".into()]
}
fn default_data_root() -> String {
    "/var/lib/pf-data".into()
}

// ---------- catalog ----------

#[derive(Debug, Clone, Serialize)]
pub struct App {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub image: &'static str,
    pub container_port: u16,
    pub node_port: u16,
    /// Container path for persistent data, kept under data_root/<app> on the node.
    pub data_path: Option<&'static str>,
    pub cpu_millis: u32,
    pub mem_mb: u32,
    /// Only nodes with at least this much RAM.
    pub min_node_ram_gb: u32,
    /// Prefer nodes with this pf/role (soft rule).
    pub prefer_role: Option<&'static str>,
    pub env: &'static [(&'static str, &'static str)],
}

pub const CATALOG: &[App] = &[
    App {
        name: "files",
        title: "Файловое хранилище (NAS)",
        description: "File Browser: файлы фермы через браузер, загрузка и раздача",
        image: "filebrowser/filebrowser:v2",
        container_port: 80,
        node_port: 30080,
        data_path: Some("/srv"),
        cpu_millis: 100,
        mem_mb: 128,
        min_node_ram_gb: 2,
        prefer_role: Some("storage"),
        env: &[],
    },
    App {
        name: "media",
        title: "Медиасервер",
        description: "Jellyfin: фильмы и музыка на все устройства дома",
        image: "jellyfin/jellyfin:10",
        container_port: 8096,
        node_port: 30096,
        data_path: Some("/config"),
        cpu_millis: 1000,
        mem_mb: 1024,
        min_node_ram_gb: 4,
        prefer_role: Some("storage"),
        env: &[],
    },
    App {
        name: "monitor",
        title: "Мониторинг",
        description: "Uptime Kuma: следит, что сайты и сервисы живы, шлёт уведомления",
        image: "louislam/uptime-kuma:1",
        container_port: 3001,
        node_port: 30301,
        data_path: Some("/app/data"),
        cpu_millis: 100,
        mem_mb: 192,
        min_node_ram_gb: 2,
        prefer_role: None,
        env: &[],
    },
    App {
        name: "ai",
        title: "Локальная нейросеть",
        description: "Ollama: языковые модели без интернета и подписок",
        image: "ollama/ollama:latest",
        container_port: 11434,
        node_port: 31434,
        data_path: Some("/root/.ollama"),
        cpu_millis: 2000,
        mem_mb: 6144,
        min_node_ram_gb: 8,
        prefer_role: Some("heavy"),
        env: &[],
    },
];

pub fn find_app(name: &str) -> Option<&'static App> {
    CATALOG.iter().find(|a| a.name == name)
}

/// Placement: hard rule on minimum node RAM, soft preference for a role.
fn affinity(min_ram_gb: u32, prefer_role: Option<&str>) -> Value {
    // pf/ram-gb is a string label; "Gt" compares it as an integer.
    let mut a = json!({
        "nodeAffinity": {
            "requiredDuringSchedulingIgnoredDuringExecution": {
                "nodeSelectorTerms": [{
                    "matchExpressions": [{
                        "key": "pf/ram-gb", "operator": "Gt",
                        "values": [(min_ram_gb.saturating_sub(1)).to_string()]
                    }]
                }]
            }
        }
    });
    if let Some(role) = prefer_role {
        a["nodeAffinity"]["preferredDuringSchedulingIgnoredDuringExecution"] = json!([{
            "weight": 100,
            "preference": { "matchExpressions": [{
                "key": "pf/role", "operator": "In", "values": [role]
            }]}
        }]);
    }
    a
}

fn namespace(name: &str) -> Value {
    json!({ "apiVersion": "v1", "kind": "Namespace", "metadata": { "name": name } })
}

pub fn app_manifests(app: &App, data_root: &str) -> Vec<Value> {
    let labels = json!({ "app.kubernetes.io/name": app.name, "pf/managed": "true" });
    let env: Vec<Value> = app.env.iter().map(|(k, v)| json!({ "name": k, "value": v })).collect();
    let mut container = json!({
        "name": app.name,
        "image": app.image,
        "ports": [{ "containerPort": app.container_port }],
        "env": env,
        "resources": {
            "requests": { "cpu": format!("{}m", app.cpu_millis), "memory": format!("{}Mi", app.mem_mb) },
            "limits":   { "memory": format!("{}Mi", app.mem_mb * 2) }
        }
    });
    let mut volumes = vec![];
    if let Some(path) = app.data_path {
        container["volumeMounts"] = json!([{ "name": "data", "mountPath": path }]);
        volumes.push(json!({
            "name": "data",
            "hostPath": { "path": format!("{data_root}/{}", app.name), "type": "DirectoryOrCreate" }
        }));
    }
    let deployment = json!({
        "apiVersion": "apps/v1",
        "kind": "Deployment",
        "metadata": { "name": app.name, "namespace": APPS_NS, "labels": labels },
        "spec": {
            "replicas": 1,
            // Data lives on one node's disk: never run two copies at once.
            "strategy": { "type": "Recreate" },
            "selector": { "matchLabels": { "app.kubernetes.io/name": app.name } },
            "template": {
                "metadata": { "labels": labels },
                "spec": {
                    "affinity": affinity(app.min_node_ram_gb, app.prefer_role),
                    "containers": [container],
                    "volumes": volumes
                }
            }
        }
    });
    let service = json!({
        "apiVersion": "v1",
        "kind": "Service",
        "metadata": { "name": app.name, "namespace": APPS_NS, "labels": labels },
        "spec": {
            "type": "NodePort",
            "selector": { "app.kubernetes.io/name": app.name },
            "ports": [{ "port": app.container_port, "targetPort": app.container_port, "nodePort": app.node_port }]
        }
    });
    vec![namespace(APPS_NS), deployment, service]
}

// ---------- jobs ----------

#[derive(Debug, Clone, Deserialize)]
pub struct JobRequest {
    pub name: String,
    pub image: String,
    #[serde(default)]
    pub command: Vec<String>,
    /// How many pieces the task is split into in total.
    #[serde(default = "one")]
    pub completions: u32,
    /// How many pieces run at the same time (spread across nodes).
    #[serde(default = "one")]
    pub parallelism: u32,
    #[serde(default = "default_job_cpu")]
    pub cpu_millis: u32,
    #[serde(default = "default_job_mem")]
    pub mem_mb: u32,
    #[serde(default)]
    pub min_node_ram_gb: u32,
    pub prefer_role: Option<String>,
}

fn one() -> u32 {
    1
}
fn default_job_cpu() -> u32 {
    500
}
fn default_job_mem() -> u32 {
    256
}

/// RFC 1123 label: lowercase alphanumerics and '-', 1..=50 chars (room for suffixes).
pub fn valid_k8s_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 50
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

pub fn validate_job(j: &JobRequest) -> Result<()> {
    if !valid_k8s_name(&j.name) {
        bail!("name: lowercase letters, digits and '-', up to 50 characters");
    }
    if j.image.is_empty() || j.image.len() > 255 || j.image.chars().any(|c| c.is_whitespace()) {
        bail!("invalid image");
    }
    if !(1..=1000).contains(&j.completions) || !(1..=100).contains(&j.parallelism) {
        bail!("completions 1..1000, parallelism 1..100");
    }
    if !(10..=64_000).contains(&j.cpu_millis) || !(16..=262_144).contains(&j.mem_mb) {
        bail!("cpu_millis 10..64000, mem_mb 16..262144");
    }
    if j.command.len() > 64 || j.command.iter().any(|a| a.len() > 4096) {
        bail!("command too long");
    }
    Ok(())
}

pub fn job_manifests(j: &JobRequest) -> Vec<Value> {
    let mut container = json!({
        "name": "task",
        "image": j.image,
        "resources": {
            "requests": { "cpu": format!("{}m", j.cpu_millis), "memory": format!("{}Mi", j.mem_mb) },
            "limits":   { "memory": format!("{}Mi", j.mem_mb) }
        }
    });
    if !j.command.is_empty() {
        container["command"] = json!(j.command);
    }
    let labels = json!({ "pf/managed": "true", "pf/job": j.name });
    let job = json!({
        "apiVersion": "batch/v1",
        "kind": "Job",
        "metadata": { "name": j.name, "namespace": JOBS_NS, "labels": labels },
        "spec": {
            "completions": j.completions,
            "parallelism": j.parallelism,
            // Indexed: each piece gets JOB_COMPLETION_INDEX to know its part of the work.
            "completionMode": "Indexed",
            "backoffLimit": 3,
            "ttlSecondsAfterFinished": 86400,
            "template": {
                "metadata": { "labels": labels },
                "spec": {
                    "restartPolicy": "Never",
                    "affinity": affinity(j.min_node_ram_gb, j.prefer_role.as_deref()),
                    // Spread pieces over different nodes when possible.
                    "topologySpreadConstraints": [{
                        "maxSkew": 1,
                        "topologyKey": "kubernetes.io/hostname",
                        "whenUnsatisfiable": "ScheduleAnyway",
                        "labelSelector": { "matchLabels": { "pf/job": j.name } }
                    }],
                    "containers": [container]
                }
            }
        }
    });
    vec![namespace(JOBS_NS), job]
}

// ---------- kubectl ----------

#[derive(Debug, Clone, Serialize)]
pub struct AppStatus {
    #[serde(flatten)]
    pub app: App,
    pub installed: bool,
    pub ready: bool,
    pub node: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobStatus {
    pub name: String,
    pub image: String,
    pub completions: u64,
    pub succeeded: u64,
    pub failed: u64,
    pub active: u64,
}

pub struct Kube {
    cfg: OrchestratorConfig,
}

impl Kube {
    pub fn new(cfg: OrchestratorConfig) -> Self {
        Self { cfg }
    }

    fn list(items: &[Value]) -> String {
        json!({ "apiVersion": "v1", "kind": "List", "items": items }).to_string()
    }

    pub fn dry_run(&self) -> bool {
        self.cfg.dry_run_dir.is_some()
    }

    pub async fn kubectl(&self, args: &[&str], stdin: Option<String>) -> Result<String> {
        use tokio::io::AsyncWriteExt;
        let (cmd, pre) = self.cfg.kubectl.split_first().context("kubectl command is empty")?;
        let mut child = tokio::process::Command::new(cmd)
            .args(pre)
            .args(args)
            .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {cmd}"))?;
        if let Some(input) = stdin {
            let mut s = child.stdin.take().unwrap();
            s.write_all(input.as_bytes()).await?;
            drop(s);
        }
        let out = child.wait_with_output().await?;
        if !out.status.success() {
            bail!("kubectl {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn dry_file(&self, kind: &str, name: &str) -> Option<PathBuf> {
        self.cfg.dry_run_dir.as_ref().map(|d| d.join(format!("{kind}-{name}.json")))
    }

    async fn apply(&self, kind: &str, name: &str, items: Vec<Value>) -> Result<()> {
        if let Some(path) = self.dry_file(kind, name) {
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(&path, serde_json::to_string_pretty(&json!({ "kind": "List", "items": items }))?)?;
            tracing::info!(file = %path.display(), "[dry-run] manifests written");
            return Ok(());
        }
        self.kubectl(&["apply", "-f", "-"], Some(Self::list(&items))).await?;
        Ok(())
    }

    pub async fn install_app(&self, app: &App) -> Result<()> {
        self.apply("app", app.name, app_manifests(app, &self.cfg.data_root)).await
    }

    pub async fn remove_app(&self, app: &App) -> Result<()> {
        if let Some(path) = self.dry_file("app", app.name) {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        // Data on the node's disk is kept on purpose.
        self.kubectl(
            &["delete", "-n", APPS_NS, "deployment,service", app.name, "--ignore-not-found"],
            None,
        )
        .await?;
        Ok(())
    }

    pub async fn run_job(&self, j: &JobRequest) -> Result<()> {
        self.apply("job", &j.name, job_manifests(j)).await
    }

    pub async fn delete_job(&self, name: &str) -> Result<()> {
        if let Some(path) = self.dry_file("job", name) {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        self.kubectl(
            &["delete", "-n", JOBS_NS, "job", name, "--ignore-not-found", "--cascade=foreground"],
            None,
        )
        .await?;
        Ok(())
    }

    pub async fn app_statuses(&self) -> Result<Vec<AppStatus>> {
        let mut out = Vec::new();
        if self.cfg.dry_run_dir.is_some() {
            for app in CATALOG {
                let installed = self.dry_file("app", app.name).map_or(false, |p| p.exists());
                out.push(AppStatus { app: app.clone(), installed, ready: installed, node: None });
            }
            return Ok(out);
        }
        let deps: Value = serde_json::from_str(
            &self.kubectl(&["get", "deployments", "-n", APPS_NS, "-o", "json"], None).await
                .unwrap_or_else(|_| "{\"items\":[]}".into()),
        )?;
        let pods: Value = serde_json::from_str(
            &self.kubectl(&["get", "pods", "-n", APPS_NS, "-o", "json"], None).await
                .unwrap_or_else(|_| "{\"items\":[]}".into()),
        )?;
        for app in CATALOG {
            let dep = deps["items"].as_array().into_iter().flatten()
                .find(|d| d["metadata"]["name"] == app.name);
            let ready = dep.map_or(false, |d| d["status"]["readyReplicas"].as_u64().unwrap_or(0) > 0);
            let node = pods["items"].as_array().into_iter().flatten()
                .find(|p| p["metadata"]["labels"]["app.kubernetes.io/name"] == app.name)
                .and_then(|p| p["spec"]["nodeName"].as_str().map(str::to_string));
            out.push(AppStatus { app: app.clone(), installed: dep.is_some(), ready, node });
        }
        Ok(out)
    }

    /// Removes a k3s node object; for a server this also drops its etcd member.
    pub async fn delete_node(&self, name: &str) -> Result<()> {
        if self.dry_run() {
            tracing::info!(node = name, "[dry-run] would delete node object");
            return Ok(());
        }
        self.kubectl(&["delete", "node", name, "--ignore-not-found", "--wait=false"], None).await?;
        Ok(())
    }

    pub async fn job_statuses(&self) -> Result<Vec<JobStatus>> {
        let mut out = Vec::new();
        if let Some(dir) = &self.cfg.dry_run_dir {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if let Some(name) = n.strip_prefix("job-").and_then(|s| s.strip_suffix(".json")) {
                        let v: Value = serde_json::from_str(&std::fs::read_to_string(e.path())?)?;
                        let spec = &v["items"][1]["spec"];
                        out.push(JobStatus {
                            name: name.into(),
                            image: spec["template"]["spec"]["containers"][0]["image"].as_str().unwrap_or("").into(),
                            completions: spec["completions"].as_u64().unwrap_or(1),
                            succeeded: 0, failed: 0, active: 0,
                        });
                    }
                }
            }
            return Ok(out);
        }
        let jobs: Value = serde_json::from_str(
            &self.kubectl(&["get", "jobs", "-n", JOBS_NS, "-o", "json"], None).await
                .unwrap_or_else(|_| "{\"items\":[]}".into()),
        )?;
        for j in jobs["items"].as_array().into_iter().flatten() {
            out.push(JobStatus {
                name: j["metadata"]["name"].as_str().unwrap_or("").into(),
                image: j["spec"]["template"]["spec"]["containers"][0]["image"].as_str().unwrap_or("").into(),
                completions: j["spec"]["completions"].as_u64().unwrap_or(1),
                succeeded: j["status"]["succeeded"].as_u64().unwrap_or(0),
                failed: j["status"]["failed"].as_u64().unwrap_or(0),
                active: j["status"]["active"].as_u64().unwrap_or(0),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_manifest_places_by_ram_and_role() {
        let m = app_manifests(find_app("ai").unwrap(), "/var/lib/pf-data");
        let aff = &m[1]["spec"]["template"]["spec"]["affinity"]["nodeAffinity"];
        assert_eq!(
            aff["requiredDuringSchedulingIgnoredDuringExecution"]["nodeSelectorTerms"][0]["matchExpressions"][0]["values"][0],
            "7"
        );
        assert_eq!(
            aff["preferredDuringSchedulingIgnoredDuringExecution"][0]["preference"]["matchExpressions"][0]["values"][0],
            "heavy"
        );
        assert_eq!(m[1]["spec"]["template"]["spec"]["volumes"][0]["hostPath"]["path"], "/var/lib/pf-data/ai");
        assert_eq!(m[2]["spec"]["ports"][0]["nodePort"], 31434);
    }

    #[test]
    fn job_validation() {
        let mut j = JobRequest {
            name: "render-1".into(), image: "alpine:3".into(), command: vec!["sh".into()],
            completions: 4, parallelism: 2, cpu_millis: 500, mem_mb: 256,
            min_node_ram_gb: 0, prefer_role: None,
        };
        assert!(validate_job(&j).is_ok());
        j.name = "Bad Name".into();
        assert!(validate_job(&j).is_err());
        j.name = "x".into();
        j.image = "alpine\nkind: Secret".into();
        assert!(validate_job(&j).is_err());
    }

    #[test]
    fn job_manifest_is_indexed_and_spread() {
        let j = JobRequest {
            name: "calc".into(), image: "alpine:3".into(), command: vec![],
            completions: 8, parallelism: 4, cpu_millis: 500, mem_mb: 256,
            min_node_ram_gb: 0, prefer_role: Some("compute".into()),
        };
        let m = job_manifests(&j);
        assert_eq!(m[1]["spec"]["completionMode"], "Indexed");
        assert_eq!(m[1]["spec"]["parallelism"], 4);
        assert!(m[1]["spec"]["template"]["spec"]["topologySpreadConstraints"].is_array());
        assert!(m[1]["spec"]["template"]["spec"]["containers"][0].get("command").is_none());
    }
}
