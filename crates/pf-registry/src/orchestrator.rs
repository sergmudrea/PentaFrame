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
    /// Extra service definitions (*.toml), see catalog/builtin.toml for the format.
    #[serde(default = "default_catalog_dir")]
    pub catalog_dir: PathBuf,
    #[serde(default)]
    pub storage: Storage,
}

/// Where app data lives.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Storage {
    /// On the local disk of whichever node runs the app (data stays there if it moves).
    #[default]
    Local,
    /// On an NFS export (e.g. a storage node): apps keep their data when they move.
    Nfs { server: String, path: String },
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self { kubectl: default_kubectl(), dry_run_dir: None, data_root: default_data_root(), catalog_dir: default_catalog_dir(), storage: Storage::Local }
    }
}

fn default_kubectl() -> Vec<String> {
    vec!["k3s".into(), "kubectl".into()]
}
fn default_data_root() -> String {
    "/var/lib/pf-data".into()
}
fn default_catalog_dir() -> PathBuf {
    "/etc/pf/catalog".into()
}

// ---------- catalog ----------

/// The part of an app that runs on every computer (a DaemonSet "<app>-worker").
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct EveryNode {
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub host_network: bool,
    #[serde(default)]
    pub mem_mb: u32,
    /// A folder of the app (its data_path or one of extra_data, by its path in the app) the
    /// workers see at the same path: a render farm's shared storage. Over NFS from the
    /// computer that runs the app (or from the farm's NFS storage).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shared: String,
    /// A folder each worker keeps on its own computer (downloads it does once).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cache: String,
}

/// The folder (under the data root, or the NFS export) behind an app path: data_path is the
/// app's own name, extra_data are "<app>-2", "<app>-3"...
pub fn data_dir_of(app: &App, path: &str) -> Option<String> {
    if app.data_path.as_deref() == Some(path) {
        return Some(app.name.clone());
    }
    app.extra_data.iter().position(|p| p == path).map(|i| format!("{}-{}", app.name, i + 2))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct App {
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Russian title and description for the panel (English is the base).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_ru: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_ru: Option<String>,
    pub image: String,
    pub container_port: u16,
    pub node_port: u16,
    /// Container path for persistent data (kept per app on local disk or NFS).
    pub data_path: Option<String>,
    #[serde(default = "default_app_cpu")]
    pub cpu_millis: u32,
    #[serde(default = "default_app_mem")]
    pub mem_mb: u32,
    /// Only nodes with at least this much RAM.
    #[serde(default)]
    pub min_node_ram_gb: u32,
    /// Prefer nodes with this pf/role (soft rule).
    pub prefer_role: Option<String>,
    /// Prefer nodes with a graphics card (soft rule; AI, transcoding).
    #[serde(default)]
    pub prefer_gpu: bool,
    /// Use a graphics card: "nvidia", "amd" or "intel" (the registry picks one
    /// for prefer_gpu apps when a node with a ready card exists). Empty: no GPU.
    #[serde(default)]
    pub gpu: String,
    /// One card of the computer for this app (several cards); None: all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_card: Option<u32>,
    /// Another image per GPU maker ("amd" = "ollama/ollama:rocm").
    #[serde(default)]
    pub gpu_images: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Size of /dev/shm (desktops and browsers need more than the default 64 MB).
    #[serde(default)]
    pub shm_mb: u32,
    /// Use the node's network directly (many ports, UDP: RustDesk).
    #[serde(default)]
    pub host_network: bool,
    /// A worker on every computer of the farm next to the app (icecream's daemons, Ray's
    /// workers): the farm's power behind one address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_node: Option<EveryNode>,
    /// More ports of the app for the farm inside (Ray's 6379 for its workers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inner_ports: Vec<u16>,
    /// Env vars the farm fills with a generated password at install; shown in the panel.
    #[serde(default)]
    pub secret_env: Vec<String>,
    /// More container paths to keep (each its own folder next to data_path's): recordings, media.
    #[serde(default)]
    pub extra_data: Vec<String>,
    /// Files written into data_path on the first start, only if they are not there yet
    /// (a starter config the user edits later).
    #[serde(default)]
    pub init_files: std::collections::BTreeMap<String, String>,
    /// Where init_files go: one of data_path / extra_data (default: data_path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_dir: Option<String>,
    /// The image runs as this user id (FileBrowser Quantum: 1000): its data folders are handed to
    /// it once, or it may not create anything there ("403 Forbidden").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_uid: Option<u32>,
    /// Sees the computer's devices (USB cameras /dev/video*, serial adapters): /dev of the
    /// node is handed in, the container is privileged.
    #[serde(default)]
    pub host_dev: bool,
    /// Not a web page (a RustDesk server speaks its own protocol): the panel shows how to
    /// connect (`connect`, {host} = the farm's address) instead of a link.
    #[serde(default)]
    pub no_web: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_ru: Option<String>,
    /// The app serves HTTPS on its port (the panel links with https://).
    #[serde(default)]
    pub tls: bool,
    /// Demo on a small computer: no minimum RAM, tiny reservations (it may run slowly).
    #[serde(default)]
    pub lite: bool,
    /// The container's command instead of the image's own (a small app made of a script).
    #[serde(default)]
    pub command: Vec<String>,
    /// Run it on this node (the owner's choice); empty: the farm picks.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pin_node: String,
    /// Set by the farm at install (local storage): the address of the computer that exports
    /// the workers' shared folder over NFS.
    #[serde(skip)]
    pub share_from: Option<String>,
}

fn default_app_cpu() -> u32 {
    200
}
fn default_app_mem() -> u32 {
    256
}

#[derive(Deserialize)]
struct CatalogFile {
    #[serde(default)]
    app: Vec<App>,
}

pub fn validate_app(a: &App) -> Result<()> {
    if !valid_k8s_name(&a.name) {
        bail!("app name {:?}: lowercase letters, digits and '-'", a.name);
    }
    if a.image.is_empty() || a.image.chars().any(char::is_whitespace) {
        bail!("app {}: invalid image", a.name);
    }
    if !(30000..=32767).contains(&a.node_port) {
        bail!("app {}: node_port must be 30000-32767", a.name);
    }
    if a.env.keys().any(|k| k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
        bail!("app {}: env names must be [A-Za-z0-9_]", a.name);
    }
    Ok(())
}

/// Built-in catalog plus *.toml files from `dir`; same name replaces built-in.
pub fn load_catalog(dir: Option<&std::path::Path>) -> Result<Vec<App>> {
    let mut apps: Vec<App> = toml::from_str::<CatalogFile>(include_str!("../catalog/builtin.toml")).context("built-in catalog")?.app;
    if let Some(dir) = dir {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
            files.sort();
            for f in files {
                let text = std::fs::read_to_string(&f)?;
                let cf: CatalogFile = toml::from_str(&text).with_context(|| format!("catalog file {}", f.display()))?;
                for a in cf.app {
                    validate_app(&a).with_context(|| format!("catalog file {}", f.display()))?;
                    apps.retain(|x| x.name != a.name);
                    apps.push(a);
                }
            }
        }
    }
    for a in &apps {
        validate_app(a)?;
    }
    let mut ports: Vec<u16> = apps.iter().map(|a| a.node_port).collect();
    ports.sort();
    if ports.windows(2).any(|w| w[0] == w[1]) {
        bail!("two catalog apps use the same node_port");
    }
    Ok(apps)
}

/// Placement: hard rule on minimum node RAM, soft preference for a role.
fn affinity(min_ram_gb: u32, prefer_role: Option<&str>, prefer_gpu: bool) -> Value {
    // pf/ram-gb is a string label; "Gt" compares it as an integer. With no minimum there is
    // no hard rule at all: a computer without the label (a control node set up by hand, the
    // ready VM) must still be able to run the app.
    let mut a = json!({ "nodeAffinity": {} });
    if min_ram_gb > 0 {
        a["nodeAffinity"]["requiredDuringSchedulingIgnoredDuringExecution"] = json!({
            "nodeSelectorTerms": [{
                "matchExpressions": [{
                    "key": "pf/ram-gb", "operator": "Gt",
                    "values": [(min_ram_gb.saturating_sub(1)).to_string()]
                }]
            }]
        });
    }
    let mut prefs = vec![];
    if let Some(role) = prefer_role {
        prefs.push(json!({ "weight": 50, "preference": { "matchExpressions": [{ "key": "pf/role", "operator": "In", "values": [role] }]}}));
    }
    if prefer_gpu {
        prefs.push(json!({ "weight": 100, "preference": { "matchExpressions": [{ "key": "pf/gpu", "operator": "In", "values": ["true"] }]}}));
    }
    if !prefs.is_empty() {
        a["nodeAffinity"]["preferredDuringSchedulingIgnoredDuringExecution"] = json!(prefs);
    }
    a
}

fn namespace(name: &str) -> Value {
    json!({ "apiVersion": "v1", "kind": "Namespace", "metadata": { "name": name } })
}

pub const EXEC_NS: &str = "pf-system";

/// A privileged pod on every Linux node: the farm brain's hands there.
/// Admin-only by construction: only pf-registry (cluster admin) can exec into it.
pub fn brain_exec_manifests() -> Vec<Value> {
    let labels = json!({ "app": "pf-brain-exec", "pf/managed": "true" });
    vec![
        namespace(EXEC_NS),
        json!({
            "apiVersion": "apps/v1",
            "kind": "DaemonSet",
            "metadata": { "name": "pf-brain-exec", "namespace": EXEC_NS, "labels": labels },
            "spec": {
                "selector": { "matchLabels": { "app": "pf-brain-exec" } },
                "template": {
                    "metadata": { "labels": labels },
                    "spec": {
                        "hostPID": true,
                        "terminationGracePeriodSeconds": 1,
                        "nodeSelector": { "kubernetes.io/os": "linux" },
                        "tolerations": [{ "operator": "Exists" }],
                        "containers": [{
                            "name": "exec",
                            "image": "debian:trixie-slim",
                            "command": ["sleep", "infinity"],
                            "securityContext": { "privileged": true },
                            "resources": { "requests": { "cpu": "1m", "memory": "8Mi" } }
                        }]
                    }
                }
            }
        }),
    ]
}

/// The one-shot download server in a share pod: /s/<token> (checked by its SHA-256) gives the
/// file, or the folder as .tar.gz, USES times until SECS pass, then the program ends. Prints
/// "DOWNLOAD <address> <left>" and "REFUSED <address>" for the farm's log.
pub const SHARE_SERVER: &str = r#"
import hashlib, http.server, os, shutil, tarfile, threading, time, urllib.parse
H = os.environ["TH"]; P = os.environ["FP"]; END = time.time() + int(os.environ["SECS"]); left = [int(os.environ["USES"])]
lock = threading.Lock()
def bye(): time.sleep(3); os._exit(0)
class S(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def no(self, ip):
        print("REFUSED", ip, flush=True)
        self.send_response(410); self.send_header("content-type", "text/plain; charset=utf-8"); self.end_headers()
        self.wfile.write("This link has expired or was already used. / Ссылка истекла или уже использована.".encode())
    def do_GET(self):
        ip = self.headers.get("cf-connecting-ip") or self.client_address[0]
        tok = self.path.split("?")[0].rsplit("/", 1)[-1]
        with lock:
            ok = self.path.startswith("/s/") and hashlib.sha256(tok.encode()).hexdigest() == H and left[0] > 0 and time.time() < END and os.path.exists(P)
            if ok: left[0] -= 1
        if not ok: return self.no(ip)
        print("DOWNLOAD", ip, left[0], flush=True)
        name = os.path.basename(P.rstrip("/")) or "data"
        d = os.path.isdir(P)
        fn = name + (".tar.gz" if d else "")
        self.send_response(200)
        self.send_header("content-type", "application/gzip" if d else "application/octet-stream")
        self.send_header("content-disposition", "attachment; filename*=UTF-8''" + urllib.parse.quote(fn))
        if not d: self.send_header("content-length", str(os.path.getsize(P)))
        self.end_headers()
        try:
            if d:
                with tarfile.open(fileobj=self.wfile, mode="w|gz") as t: t.add(P, arcname=name)
            else:
                with open(P, "rb") as f: shutil.copyfileobj(f, self.wfile, 1 << 20)
        finally:
            if left[0] <= 0: threading.Thread(target=bye).start()
threading.Thread(target=lambda: (time.sleep(max(1, END - time.time())), os._exit(0)), daemon=True).start()
http.server.ThreadingHTTPServer(("127.0.0.1", 8080), S).serve_forever()
"#;

/// From `kubectl get pods -o json`: apps in a crash loop, or restarted 5+ times.
pub fn crashing_from(pods: &Value) -> Vec<(String, u64, String)> {
    let mut out = vec![];
    for p in pods["items"].as_array().into_iter().flatten() {
        let app = p["metadata"]["labels"]["app.kubernetes.io/name"].as_str().unwrap_or("").to_string();
        if app.is_empty() {
            continue;
        }
        for c in p["status"]["containerStatuses"].as_array().into_iter().flatten() {
            let restarts = c["restartCount"].as_u64().unwrap_or(0);
            let waiting = c["state"]["waiting"]["reason"].as_str().unwrap_or("");
            let last = c["lastState"]["terminated"]["reason"].as_str().unwrap_or("");
            if waiting == "CrashLoopBackOff" || restarts >= 5 {
                let why = [waiting, last].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(", ");
                out.push((app.clone(), restarts, why));
            }
        }
    }
    out
}

pub fn app_manifests(app: &App, data_root: &str, storage: &Storage) -> Vec<Value> {
    let labels = json!({ "app.kubernetes.io/name": app.name, "pf/managed": "true" });
    let env: Vec<Value> = app.env.iter().map(|(k, v)| json!({ "name": k, "value": v })).collect();
    let mut container = json!({
        "name": app.name,
        "image": app.image,
        "ports": [{ "containerPort": app.container_port }],
        "env": env,
        "resources": {
            "requests": if app.lite {
                json!({ "cpu": "50m", "memory": "64Mi" })
            } else {
                json!({ "cpu": format!("{}m", cpu_reserve(app.cpu_millis)), "memory": format!("{}Mi", app.mem_mb) })
            },
            // Reservations stay small; the ceiling leaves room for bursts (transcoding, scans).
            "limits":   { "memory": format!("{}Mi", (app.mem_mb * 4).max(1024)) }
        }
    });
    if !app.command.is_empty() {
        container["command"] = json!(app.command);
    }
    let mut volumes = vec![];
    let mut mounts = vec![];
    if app.shm_mb > 0 {
        mounts.push(json!({ "name": "shm", "mountPath": "/dev/shm" }));
        volumes.push(json!({ "name": "shm", "emptyDir": { "medium": "Memory", "sizeLimit": format!("{}Mi", app.shm_mb) } }));
    }
    // data_path keeps the folder named after the app; extra_data paths get "<app>-2", "<app>-3"...
    let mut keep: Vec<(String, String)> = app.data_path.iter().map(|p| (p.clone(), app.name.clone())).collect();
    keep.extend(app.extra_data.iter().enumerate().map(|(i, p)| (p.clone(), format!("{}-{}", app.name, i + 2))));
    for (n, (path, dir)) in keep.iter().enumerate() {
        let vol = if n == 0 { "data".to_string() } else { format!("data{}", n + 1) };
        match storage {
            Storage::Local => {
                mounts.push(json!({ "name": vol, "mountPath": path }));
                volumes.push(json!({
                    "name": vol,
                    "hostPath": { "path": format!("{data_root}/{dir}"), "type": "DirectoryOrCreate" }
                }));
            }
            Storage::Nfs { server, path: export } => {
                // subPath: kubelet creates <export>/<dir> on first use.
                mounts.push(json!({ "name": vol, "mountPath": path, "subPath": dir }));
                volumes.push(json!({ "name": vol, "nfs": { "server": server, "path": export } }));
            }
        }
    }
    // Starter files: written by a tiny init container, never over the user's own edits.
    let mut init = vec![];
    if !app.init_files.is_empty() && app.data_path.is_some() {
        let mut script = String::new();
        for (name, body) in &app.init_files {
            let enc = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, body);
            script.push_str(&format!("[ -e '/pf-data/{name}' ] || echo '{enc}' | base64 -d > '/pf-data/{name}'; "));
        }
        let target = app.init_dir.as_deref().or(app.data_path.as_deref()).unwrap_or_default();
        let data_mount = mounts.iter().find(|m| m["mountPath"] == target).or_else(|| mounts.iter().find(|m| m["name"] == "data")).cloned().unwrap_or_default();
        let mut m = data_mount;
        m["mountPath"] = json!("/pf-data");
        init.push(json!({ "name": "pf-init-files", "image": "busybox:1.36", "command": ["sh", "-c", script], "volumeMounts": [m] }));
    }
    if app.host_dev {
        mounts.push(json!({ "name": "host-dev", "mountPath": "/dev" }));
        volumes.push(json!({ "name": "host-dev", "hostPath": { "path": "/dev" } }));
        container["securityContext"] = json!({ "privileged": true });
    }
    // Data folders owned by the image's user (once: a marker file remembers it).
    if let (Some(uid), false) = (app.data_uid, mounts.is_empty()) {
        let mut ms = vec![];
        let mut script = String::new();
        for (i, m) in mounts.iter().enumerate().filter(|(_, m)| m["name"] != "host-dev" && m["name"] != "shm") {
            let mut m = m.clone();
            let at = format!("/pf-own/{i}");
            m["mountPath"] = json!(at);
            script.push_str(&format!("[ -e {at}/.pf-owner-{uid} ] || {{ chown -R {uid}:{uid} {at} && touch {at}/.pf-owner-{uid}; }}; "));
            ms.push(m);
        }
        init.push(json!({ "name": "pf-data-owner", "image": "busybox:1.36", "command": ["sh", "-c", script], "volumeMounts": ms }));
    }
    // The graphics card stays in its node: the app is placed on that node and
    // the card's device files are handed into the container.
    let mut gpu_runtime = None;
    match app.gpu.as_str() {
        "nvidia" => {
            // nvidia-container-runtime (k3s finds it on the node) mounts the driver and /dev/nvidia*.
            gpu_runtime = Some("nvidia");
            let env = container["env"].as_array_mut().unwrap();
            let cards = app.gpu_card.map(|c| c.to_string()).unwrap_or_else(|| "all".into());
            env.push(json!({ "name": "NVIDIA_VISIBLE_DEVICES", "value": cards }));
            env.push(json!({ "name": "NVIDIA_DRIVER_CAPABILITIES", "value": "all" }));
        }
        "amd" | "intel" => {
            // Render nodes (VA-API, Vulkan, OpenCL) and, for AMD compute (ROCm), /dev/kfd.
            let mut devs = vec!["/dev/dri"];
            if app.gpu == "amd" {
                devs.push("/dev/kfd");
            }
            for (i, d) in devs.iter().enumerate() {
                mounts.push(json!({ "name": format!("gpu{i}"), "mountPath": d }));
                volumes.push(json!({ "name": format!("gpu{i}"), "hostPath": { "path": d } }));
            }
            container["securityContext"] = json!({ "privileged": true });
            if let (Some(c), Some(env)) = (app.gpu_card, container["env"].as_array_mut()) {
                // ROCm and oneAPI pick the card by these.
                for k in ["ROCR_VISIBLE_DEVICES", "HIP_VISIBLE_DEVICES", "ZE_AFFINITY_MASK"] {
                    env.push(json!({ "name": k, "value": c.to_string() }));
                }
            }
        }
        _ => {}
    }
    if let Some(img) = app.gpu_images.get(&app.gpu) {
        container["image"] = json!(img);
    }
    if !mounts.is_empty() {
        container["volumeMounts"] = json!(mounts);
    }
    let mut deployment = json!({
        "apiVersion": "apps/v1",
        "kind": "Deployment",
        "metadata": { "name": app.name, "namespace": APPS_NS, "labels": labels, "annotations": { "pf/lite": app.lite.to_string() } },
        "spec": {
            "replicas": 1,
            // Data lives on one node's disk: never run two copies at once.
            "strategy": { "type": "Recreate" },
            "selector": { "matchLabels": { "app.kubernetes.io/name": app.name } },
            "template": {
                "metadata": { "labels": labels },
                "spec": {
                    "affinity": affinity(if app.lite { 0 } else { app.min_node_ram_gb }, app.prefer_role.as_deref(), app.prefer_gpu),
                    "initContainers": init,
                    "containers": [container],
                    "volumes": volumes
                }
            }
        }
    });
    if !app.gpu.is_empty() {
        let spec = &mut deployment["spec"]["template"]["spec"];
        // Hard rule: only a node whose card is ready (driver and runtime installed).
        let rule = json!({ "key": format!("pf/gpu-ready-{}", app.gpu), "operator": "In", "values": ["true"] });
        let na = &mut spec["affinity"]["nodeAffinity"];
        match na["requiredDuringSchedulingIgnoredDuringExecution"]["nodeSelectorTerms"][0]["matchExpressions"].as_array_mut() {
            Some(list) => list.push(rule),
            None => na["requiredDuringSchedulingIgnoredDuringExecution"] = json!({ "nodeSelectorTerms": [{ "matchExpressions": [rule] }] }),
        }
        if let Some(rc) = gpu_runtime {
            spec["runtimeClassName"] = json!(rc);
        }
    }
    if !app.pin_node.is_empty() {
        deployment["spec"]["template"]["spec"]["nodeSelector"] = json!({ "kubernetes.io/hostname": app.pin_node });
    }
    if app.host_network {
        let spec = &mut deployment["spec"]["template"]["spec"];
        spec["hostNetwork"] = json!(true);
        spec["dnsPolicy"] = json!("ClusterFirstWithHostNet");
    }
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
    let mut service = service;
    if !app.inner_ports.is_empty() {
        let ports = service["spec"]["ports"].as_array_mut().unwrap();
        ports[0]["name"] = json!("main");
        for p in &app.inner_ports {
            ports.push(json!({ "name": format!("p{p}"), "port": p, "targetPort": p }));
        }
        if let Some(c) = deployment["spec"]["template"]["spec"]["containers"][0]["ports"].as_array_mut() {
            c.extend(app.inner_ports.iter().map(|p| json!({ "containerPort": p })));
        }
    }
    let mut out = vec![namespace(APPS_NS)];
    if gpu_runtime.is_some() {
        // Newer k3s creates it too; applying it again is harmless.
        out.push(json!({ "apiVersion": "node.k8s.io/v1", "kind": "RuntimeClass", "metadata": { "name": "nvidia" }, "handler": "nvidia" }));
    }
    out.extend([deployment, service]);
    if let Some(w) = &app.every_node {
        let name = format!("{}-worker", app.name);
        let wl = json!({ "app.kubernetes.io/name": name, "pf/managed": "true", "pf/app": app.name });
        let env: Vec<Value> = w.env.iter().map(|(k, v)| json!({ "name": k, "value": v })).collect();
        let mut c = json!({
            "name": "worker",
            "image": if w.image.is_empty() { app.image.clone() } else { w.image.clone() },
            "env": env,
            // A worker is a guest on its computer: small reservation, the rest when it is free.
            "resources": { "requests": { "cpu": "50m", "memory": "64Mi" }, "limits": { "memory": format!("{}Mi", w.mem_mb.max(512)) } }
        });
        if !w.command.is_empty() {
            c["command"] = json!(w.command);
        }
        let mut wvol = vec![];
        let mut wmount = vec![];
        if let Some(dir) = (!w.shared.is_empty()).then(|| data_dir_of(app, &w.shared)).flatten() {
            let vol = match (storage, &app.share_from) {
                (Storage::Nfs { server, path }, _) => {
                    wmount.push(json!({ "name": "shared", "mountPath": w.shared, "subPath": dir }));
                    json!({ "name": "shared", "nfs": { "server": server, "path": path } })
                }
                (Storage::Local, Some(ip)) => {
                    wmount.push(json!({ "name": "shared", "mountPath": w.shared }));
                    json!({ "name": "shared", "nfs": { "server": ip, "path": format!("{data_root}/{dir}") } })
                }
                // Nobody exports it: only a worker next to the app sees the folder.
                (Storage::Local, None) => {
                    wmount.push(json!({ "name": "shared", "mountPath": w.shared }));
                    json!({ "name": "shared", "hostPath": { "path": format!("{data_root}/{dir}"), "type": "DirectoryOrCreate" } })
                }
            };
            wvol.push(vol);
        }
        if !w.cache.is_empty() {
            wmount.push(json!({ "name": "cache", "mountPath": w.cache }));
            wvol.push(json!({ "name": "cache", "hostPath": { "path": format!("{data_root}/{}-cache", app.name), "type": "DirectoryOrCreate" } }));
        }
        if !wmount.is_empty() {
            c["volumeMounts"] = json!(wmount);
        }
        let mut ds = json!({
            "apiVersion": "apps/v1",
            "kind": "DaemonSet",
            "metadata": { "name": name, "namespace": APPS_NS, "labels": wl },
            "spec": {
                "selector": { "matchLabels": { "app.kubernetes.io/name": name } },
                "template": { "metadata": { "labels": wl }, "spec": { "containers": [c], "volumes": wvol, "priorityClassName": "" } }
            }
        });
        if let Some(spec) = ds["spec"]["template"]["spec"].as_object_mut() {
            spec.remove("priorityClassName");
            if w.host_network {
                spec.insert("hostNetwork".into(), json!(true));
                spec.insert("dnsPolicy".into(), json!("ClusterFirstWithHostNet"));
            }
        }
        out.push(ds);
    }
    out
}

// ---------- jobs ----------

#[derive(Debug, Clone, Default, Deserialize)]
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
    /// A command line (run with sh -c) that gets its part of the work in variables:
    /// PF_PART (0…), PF_PARTS; with `items`: PF_ITEMS — a file with this part's lines;
    /// with a range: PF_FROM, PF_TO (this part's numbers, both included: "seq $PF_FROM $PF_TO").
    #[serde(default)]
    pub shell: String,
    /// The list to divide (hosts, files, URLs…), one item per part of the work.
    #[serde(default)]
    pub items: Vec<String>,
    /// The numbers to divide: from…to (both included); both 0: no range.
    #[serde(default)]
    pub range_from: i64,
    #[serde(default)]
    pub range_to: i64,
    /// Split over the farm's computers: the farm picks the number of parts.
    #[serde(default)]
    pub auto: bool,
    /// "pentest": every part goes out only through the pentest VPN point.
    #[serde(default)]
    pub vpn: String,
    /// Set by the farm (never taken from a request): where the pentest parts may run.
    #[serde(skip)]
    pub pentest: Option<crate::vpn::PentestNet>,
}

/// A pentest part: inside the computer's namespace pfpt, whose only way out is the pentest
/// tunnel. No namespace or no nsenter: the part stops instead of going out directly.
const PENTEST_WRAP: &str = r#"[ -e /run/netns/pfpt ] || { echo "the pentest VPN is not on $(hostname): this part does not run without it"; exit 1; }
command -v nsenter >/dev/null || { echo "this image has no nsenter (util-linux): it can not go through the pentest VPN"; exit 1; }
exec nsenter --net=/run/netns/pfpt -- "$@""#;

/// What every part runs first: works out its share, then the command.
const SPLIT_PRELUDE: &str = r#"PF_PART=${JOB_COMPLETION_INDEX:-0}; export PF_PART
if [ -f /pf/items.txt ]; then t=$(wc -l < /pf/items.txt); c=$(( (t + PF_PARTS - 1) / PF_PARTS )); awk -v a=$((PF_PART * c)) -v b=$(((PF_PART + 1) * c)) 'NR>a && NR<=b' /pf/items.txt > /tmp/pf-items.txt; PF_ITEMS=/tmp/pf-items.txt; export PF_ITEMS; fi
if [ -n "${PF_RANGE_TO:-}" ]; then s=$((PF_RANGE_TO - PF_RANGE_FROM + 1)); c=$(( (s + PF_PARTS - 1) / PF_PARTS )); PF_FROM=$((PF_RANGE_FROM + PF_PART * c)); PF_TO=$((PF_FROM + c - 1)); [ $PF_TO -gt $PF_RANGE_TO ] && PF_TO=$PF_RANGE_TO; export PF_FROM PF_TO; fi
echo "[part $((PF_PART + 1)) of $PF_PARTS on $(hostname)]"
"#;

/// The number of parts for `workers` computers: two each (fast ones take more), never
/// more than the items or numbers there are.
pub fn auto_parts(j: &JobRequest, workers: u32) -> (u32, u32) {
    let w = workers.clamp(1, 100);
    let mut parts = w * 2;
    if !j.items.is_empty() {
        parts = parts.min(j.items.len() as u32);
    }
    if j.range_to > j.range_from {
        parts = parts.min((j.range_to - j.range_from + 1).min(1000) as u32);
    }
    let parts = parts.clamp(1, 1000);
    (parts, w.min(parts))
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
    !s.is_empty() && s.len() <= 50 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !s.starts_with('-') && !s.ends_with('-')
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
    if j.command.len() > 64 || j.command.iter().any(|a| a.len() > 4096) || j.shell.len() > 16_000 {
        bail!("command too long");
    }
    if j.items.len() > 100_000 || j.items.iter().map(|i| i.len() + 1).sum::<usize>() > 900_000 {
        bail!("the list is too big (up to 100 000 lines, 900 KB)");
    }
    if j.items.iter().any(|i| i.contains('\n')) {
        bail!("one item per line");
    }
    if j.range_to < j.range_from {
        bail!("range: from must not be bigger than to");
    }
    Ok(())
}

/// CPU is shared, not used up: a program that asks for half a core still runs on a
/// one-core computer, just slower. So the farm reserves at most a tenth of a core per
/// program; otherwise a single-core laptop would refuse to start anything at all.
pub fn cpu_reserve(millis: u32) -> u32 {
    millis.clamp(10, 100)
}

pub fn job_manifests(j: &JobRequest) -> Vec<Value> {
    let mut container = json!({
        "name": "task",
        "image": j.image,
        "resources": {
            "requests": { "cpu": format!("{}m", cpu_reserve(j.cpu_millis)), "memory": format!("{}Mi", j.mem_mb) },
            "limits":   { "memory": format!("{}Mi", j.mem_mb) }
        }
    });
    if !j.shell.is_empty() {
        container["command"] = json!(["sh", "-c", format!("{SPLIT_PRELUDE}{}", j.shell)]);
    } else if !j.command.is_empty() {
        container["command"] = json!(j.command);
    }
    if j.pentest.is_some() {
        let inner = container["command"].as_array().cloned().unwrap_or_default();
        let mut cmd = vec![json!("sh"), json!("-c"), json!(PENTEST_WRAP), json!("pf-pentest")];
        cmd.extend(inner);
        container["command"] = json!(cmd);
        container["securityContext"] = json!({ "privileged": true });
    }
    let mut env = vec![json!({"name": "PF_PARTS", "value": j.completions.to_string()})];
    if j.range_to > j.range_from {
        env.push(json!({"name": "PF_RANGE_FROM", "value": j.range_from.to_string()}));
        env.push(json!({"name": "PF_RANGE_TO", "value": j.range_to.to_string()}));
    }
    container["env"] = json!(env);
    let labels = json!({ "pf/managed": "true", "pf/job": j.name });
    let mut volumes = vec![];
    let mut extra = vec![];
    if !j.items.is_empty() {
        let cm = format!("pfjob-{}", j.name);
        extra.push(json!({
            "apiVersion": "v1", "kind": "ConfigMap",
            "metadata": { "name": cm, "namespace": JOBS_NS, "labels": labels },
            "data": { "items.txt": format!("{}\n", j.items.join("\n")) }
        }));
        volumes.push(json!({"name": "pf-items", "configMap": {"name": cm}}));
        container["volumeMounts"] = json!([{"name": "pf-items", "mountPath": "/pf", "readOnly": true}]);
    }
    if j.pentest.is_some() {
        volumes.push(json!({"name": "pf-netns", "hostPath": {"path": "/run/netns", "type": "DirectoryOrCreate"}}));
        let m = json!({"name": "pf-netns", "mountPath": "/run/netns", "mountPropagation": "HostToContainer"});
        match container["volumeMounts"].as_array_mut() {
            Some(list) => list.push(m),
            None => container["volumeMounts"] = json!([m]),
        }
    }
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
                    "affinity": affinity(j.min_node_ram_gb, j.prefer_role.as_deref(), false),
                    // Spread pieces over different nodes when possible.
                    "topologySpreadConstraints": [{
                        "maxSkew": 1,
                        "topologyKey": "kubernetes.io/hostname",
                        "whenUnsatisfiable": "ScheduleAnyway",
                        "labelSelector": { "matchLabels": { "pf/job": j.name } }
                    }],
                    "containers": [container],
                    "volumes": volumes
                }
            }
        }
    });
    let mut job = job;
    if let Some(p) = &j.pentest {
        let spec = &mut job["spec"]["template"]["spec"];
        // Only on the computers that reach the pentest point; names from the VPN's DNS.
        let rule = json!({ "key": "kubernetes.io/hostname", "operator": "In", "values": p.nodes });
        let na = &mut spec["affinity"]["nodeAffinity"];
        let terms = na.pointer_mut("/requiredDuringSchedulingIgnoredDuringExecution/nodeSelectorTerms/0/matchExpressions").and_then(|v| v.as_array_mut());
        match terms {
            Some(list) => list.push(rule),
            None => na["requiredDuringSchedulingIgnoredDuringExecution"] = json!({ "nodeSelectorTerms": [{ "matchExpressions": [rule] }] }),
        }
        spec["dnsPolicy"] = json!("None");
        spec["dnsConfig"] = json!({ "nameservers": [if p.dns.is_empty() { "1.1.1.1" } else { p.dns.as_str() }] });
        job["metadata"]["labels"]["pf/vpn"] = json!("pentest");
    }
    let mut out = vec![namespace(JOBS_NS)];
    out.extend(extra);
    out.push(job);
    out
}

// ---------- kubectl ----------

#[derive(Debug, Clone, Serialize)]
pub struct AppStatus {
    #[serde(flatten)]
    pub app: App,
    pub installed: bool,
    pub ready: bool,
    pub node: Option<String>,
    /// Generated passwords (secret_env) of an installed app.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub secrets: std::collections::BTreeMap<String, String>,
    /// Why it is not running yet: "no_memory", "no_node", "pulling", "crash", "starting" (empty: running or not installed).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// The scheduler's or the container's own words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Installed as a demo with small reservations.
    pub lite_installed: bool,
}

/// Why a pod is not running: (code, detail).
fn pod_reason(p: &Value) -> (String, String) {
    let sched = p["status"]["conditions"].as_array().into_iter().flatten().find(|c| c["type"] == "PodScheduled" && c["status"] == "False");
    if let Some(c) = sched {
        let msg = c["message"].as_str().unwrap_or("").to_string();
        let code = if msg.contains("disk-pressure") || msg.contains("ephemeral-storage") {
            "no_disk"
        } else if msg.contains("Insufficient memory") || msg.contains("Insufficient cpu") || msg.contains("memory-pressure") {
            "no_memory"
        } else {
            "no_node"
        };
        return (code.into(), msg);
    }
    if p["status"]["reason"] == "Evicted" {
        let msg = p["status"]["message"].as_str().unwrap_or("").to_string();
        let code = if msg.contains("ephemeral-storage") || msg.contains("DiskPressure") || msg.contains("nodefs") || msg.contains("imagefs") {
            "no_disk"
        } else {
            "no_memory"
        };
        return (code.into(), msg);
    }
    let waiting = p["status"]["containerStatuses"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(p["status"]["initContainerStatuses"].as_array().into_iter().flatten())
        .find_map(|c| c["state"]["waiting"].as_object().cloned());
    if let Some(w) = waiting {
        let r = w.get("reason").and_then(|r| r.as_str()).unwrap_or("");
        let msg = w.get("message").and_then(|r| r.as_str()).unwrap_or(r).to_string();
        let code = match r {
            "ContainerCreating" | "PodInitializing" => "pulling",
            "ErrImagePull" | "ImagePullBackOff" if msg.contains("no space left") => "no_disk",
            "ErrImagePull" | "ImagePullBackOff" => "pull_failed",
            "CrashLoopBackOff" | "CreateContainerError" | "CreateContainerConfigError" => "crash",
            _ => "starting",
        };
        return (code.into(), msg);
    }
    ("starting".into(), String::new())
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
    catalog: Vec<App>,
    /// pf-brain-exec DaemonSet applied once.
    exec_ready: std::sync::atomic::AtomicBool,
    /// The farm's name of a computer → its node name in k3s, where they differ (the first
    /// control node keeps the hostname it had when k3s was installed; the farm renames the
    /// computer later). See [`Kube::refresh_names`].
    names: std::sync::RwLock<std::collections::HashMap<String, String>>,
}

/// A computer as the farm knows it, to find it among k3s's nodes.
pub struct KnownNode {
    pub name: String,
    /// DMI product UUID (what k3s reports as systemUUID), board serial or MAC.
    pub machine_id: String,
    pub ips: Vec<String>,
    /// The pf/* labels its k3s node should carry (RAM, threads, role…).
    pub labels: std::collections::BTreeMap<String, String>,
}

/// `kubectl label` arguments for the pf/* labels a node lacks or has with another value.
pub fn missing_labels(want: &std::collections::BTreeMap<String, String>, node: &Value) -> Vec<String> {
    want.iter()
        .filter(|(k, v)| k.starts_with("pf/") && node["metadata"]["labels"][k.as_str()].as_str() != Some(v.as_str()))
        .map(|(k, v)| format!("{k}={v}"))
        .collect()
}

/// The farm's name → the k3s node name, for computers whose names differ. A computer is
/// found by its system UUID, else by its address.
pub fn match_names(known: &[KnownNode], nodes: &Value) -> std::collections::HashMap<String, String> {
    let list: Vec<(String, String, Vec<String>)> = nodes["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|n| {
            let name = n["metadata"]["name"].as_str().unwrap_or_default().to_string();
            let uuid = n["status"]["nodeInfo"]["systemUUID"].as_str().unwrap_or_default().to_lowercase();
            let ips = n["status"]["addresses"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|a| a["type"] == "InternalIP")
                .filter_map(|a| a["address"].as_str().map(String::from))
                .collect();
            (name, uuid, ips)
        })
        .collect();
    let mut m = std::collections::HashMap::new();
    for k in known {
        if k.name.is_empty() || list.iter().any(|(n, _, _)| *n == k.name) {
            continue;
        }
        let id = k.machine_id.to_lowercase();
        let by_uuid = list.iter().find(|(_, u, _)| !u.is_empty() && *u == id);
        let by_ip = || list.iter().find(|(_, _, ips)| k.ips.iter().any(|ip| ips.contains(ip)));
        if let Some((n, _, _)) = by_uuid.or_else(by_ip) {
            m.insert(k.name.clone(), n.clone());
        }
    }
    m
}

impl Kube {
    pub fn new(cfg: OrchestratorConfig) -> Result<Self> {
        let catalog = load_catalog(Some(&cfg.catalog_dir))?;
        Ok(Self { cfg, catalog, exec_ready: Default::default(), names: Default::default() })
    }

    /// The k3s node name of a computer the farm calls `name`.
    pub fn k8s_name(&self, name: &str) -> String {
        self.names.read().unwrap().get(name).cloned().unwrap_or_else(|| name.to_string())
    }

    /// The farm's name of a k3s node.
    pub fn farm_name(&self, node: &str) -> String {
        self.names.read().unwrap().iter().find(|(_, v)| v.as_str() == node).map(|(k, _)| k.clone()).unwrap_or_else(|| node.to_string())
    }

    /// Learns which k3s node each computer is (see [`match_names`]).
    pub async fn refresh_names(&self, known: &[KnownNode]) {
        if self.dry_run() {
            return;
        }
        let Ok(out) = self.kubectl(&["get", "nodes", "-o", "json"], None).await else { return };
        let Ok(v) = serde_json::from_str::<Value>(&out) else { return };
        let m = match_names(known, &v);
        {
            let mut cur = self.names.write().unwrap();
            if *cur != m {
                tracing::info!(names = ?m, "computers whose k3s node name differs from the farm's");
                *cur = m.clone();
            }
        }
        // A control node set up by hand (bootstrap-control.sh) joined k3s without the farm's
        // labels: apps that need a minimum of RAM would never be placed on it.
        for k in known {
            let name = m.get(&k.name).cloned().unwrap_or_else(|| k.name.clone());
            let Some(node) = v["items"].as_array().into_iter().flatten().find(|n| n["metadata"]["name"] == name.as_str()) else { continue };
            let add = missing_labels(&k.labels, node);
            if add.is_empty() {
                continue;
            }
            let mut args = vec!["label".to_string(), "node".to_string(), name.clone(), "--overwrite".to_string()];
            args.extend(add.iter().cloned());
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            match self.kubectl(&args, None).await {
                Ok(_) => tracing::info!(node = %name, labels = ?add, "the farm's labels set on the node"),
                Err(e) => tracing::warn!(node = %name, "could not label the node: {e:#}"),
            }
        }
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
            let e = String::from_utf8_lossy(&out.stderr);
            // Right after power-on the cluster's API is not up yet: say so plainly.
            if e.contains(":6443") && (e.contains("connection refused") || e.contains("EOF")) {
                bail!("the farm's cluster (k3s) is still starting after power-on: 1-3 minutes, then try again / кластер фермы (k3s) ещё запускается после включения: 1–3 минуты, потом повторите");
            }
            bail!("kubectl {}: {}", args.join(" "), e.trim());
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

    /// Runs a script on a node's host (as root) through the privileged
    /// pf-brain-exec pod there: `nsenter` into PID 1's namespaces.
    /// Returns (exit code, combined output). Dry-run: runs it here instead.
    pub async fn exec_on_node(&self, node: &str, script: &str, stdin: Option<&str>, timeout_secs: u64) -> Result<(i32, String)> {
        use tokio::io::AsyncWriteExt;
        let wrapped = format!("{script} 2>&1");
        let mut args: Vec<String> = Vec::new();
        let (cmd, pre): (String, Vec<String>) = if self.dry_run() {
            tracing::info!(node, "[dry-run] would run on the node; running locally");
            ("bash".into(), vec!["-c".into(), wrapped])
        } else {
            if !self.exec_ready.load(std::sync::atomic::Ordering::Relaxed) {
                self.apply("brain-exec", "pf", brain_exec_manifests()).await?;
                self.exec_ready.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let pod = self.exec_pod(node).await?;
            let (k, kpre) = self.cfg.kubectl.split_first().context("kubectl command is empty")?;
            args.extend(kpre.iter().cloned());
            args.extend(["-n", EXEC_NS, "exec"].map(String::from));
            if stdin.is_some() {
                args.push("-i".into());
            }
            args.extend([pod.as_str(), "--", "nsenter", "-t", "1", "-m", "-u", "-i", "-n", "-p", "--", "bash", "-lc"].map(String::from));
            args.push(wrapped);
            (k.clone(), std::mem::take(&mut args))
        };
        let mut child = tokio::process::Command::new(&cmd)
            .args(&pre)
            .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting {cmd}"))?;
        if let (Some(data), Some(mut si)) = (stdin, child.stdin.take()) {
            si.write_all(data.as_bytes()).await?;
            drop(si);
        }
        let out = tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), child.wait_with_output()).await.context("command timed out")??;
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok((out.status.code().unwrap_or(-1), text))
    }

    /// The running pf-brain-exec pod on `node` (waits for it after a fresh rollout).
    async fn exec_pod(&self, node: &str) -> Result<String> {
        let node = &self.k8s_name(node);
        for _ in 0..30 {
            let out = self.kubectl(&["-n", EXEC_NS, "get", "pods", "-l", "app=pf-brain-exec", "-o", "json"], None).await?;
            let v: Value = serde_json::from_str(&out)?;
            let pod = v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|p| p["spec"]["nodeName"].as_str() == Some(node) && p["status"]["phase"].as_str() == Some("Running"));
            if let Some(name) = pod.and_then(|p| p["metadata"]["name"].as_str()) {
                return Ok(name.to_string());
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
        bail!("no pf-brain-exec pod running on node {node} (is it a Linux node of the farm?)")
    }

    /// Built-in + /etc/pf/catalog apps.
    pub fn catalog(&self) -> &[App] {
        &self.catalog
    }

    /// Apps whose program keeps crashing: (app, restarts, reason, last lines of its log).
    pub async fn crashing_apps(&self) -> Vec<(String, u64, String)> {
        if self.cfg.dry_run_dir.is_some() {
            return vec![];
        }
        let Ok(out) = self.kubectl(&["get", "pods", "-n", APPS_NS, "-o", "json"], None).await else { return vec![] };
        let v: Value = serde_json::from_str(&out).unwrap_or_default();
        crashing_from(&v)
    }

    /// A download link served from where the data is (another computer, a NAS share): a pod
    /// on that computer with the data mounted, a one-shot web server and a Cloudflare quick
    /// tunnel beside it. Kubernetes ends it at the deadline at the latest.
    #[allow(clippy::too_many_arguments)]
    pub async fn share_pod(&self, id: &str, node: Option<&str>, app: &str, storage: &Storage, sub: &str, token_hash: &str, secs: u64, uses: u32) -> Result<()> {
        let volume = match storage {
            Storage::Local => json!({ "name": "data", "hostPath": { "path": format!("{}/{app}", self.cfg.data_root), "type": "Directory" } }),
            Storage::Nfs { server, path } => json!({ "name": "data", "nfs": { "server": server, "path": path, "readOnly": true } }),
        };
        let mount = match storage {
            Storage::Local => json!({ "name": "data", "mountPath": "/data", "readOnly": true }),
            Storage::Nfs { .. } => json!({ "name": "data", "mountPath": "/data", "readOnly": true, "subPath": app }),
        };
        let mut spec = json!({
            "restartPolicy": "Never",
            "activeDeadlineSeconds": secs + 60,
            "terminationGracePeriodSeconds": 1,
            "containers": [
                {
                    "name": "serve", "image": "python:3.12-alpine",
                    "command": ["python3", "-c", SHARE_SERVER],
                    "env": [
                        {"name": "TH", "value": token_hash},
                        {"name": "FP", "value": format!("/data/{sub}")},
                        {"name": "USES", "value": uses.to_string()},
                        {"name": "SECS", "value": secs.to_string()}
                    ],
                    "volumeMounts": [mount],
                    "resources": { "requests": { "cpu": "20m", "memory": "32Mi" }, "limits": { "memory": "256Mi" } }
                },
                {
                    "name": "tunnel", "image": "cloudflare/cloudflared:latest",
                    "args": ["tunnel", "--no-autoupdate", "--url", "http://127.0.0.1:8080"],
                    "resources": { "requests": { "cpu": "20m", "memory": "32Mi" }, "limits": { "memory": "256Mi" } }
                }
            ],
            "volumes": [volume]
        });
        if let Some(n) = node {
            spec["nodeName"] = json!(self.k8s_name(n));
        }
        let pod = json!({
            "apiVersion": "v1", "kind": "Pod",
            "metadata": { "name": format!("pf-share-{id}"), "namespace": APPS_NS, "labels": { "pf/share": id } },
            "spec": spec
        });
        self.apply("share", id, vec![pod]).await
    }

    /// The share pod's output: the tunnel's address, the downloads.
    pub async fn share_logs(&self, id: &str, container: &str) -> String {
        self.kubectl(&["logs", "-n", APPS_NS, &format!("pf-share-{id}"), "-c", container], None).await.unwrap_or_default()
    }

    /// Has the one-shot server ended (every use taken, or the time is up)?
    pub async fn share_done(&self, id: &str) -> bool {
        let out = self
            .kubectl(
                &[
                    "get",
                    "pod",
                    "-n",
                    APPS_NS,
                    &format!("pf-share-{id}"),
                    "-o",
                    "jsonpath={.status.phase} {.status.containerStatuses[?(@.name==\"serve\")].state.terminated.reason}",
                ],
                None,
            )
            .await;
        match out {
            Ok(o) => {
                let o = o.trim();
                o.is_empty() || o.starts_with("Succeeded") || o.starts_with("Failed") || o.contains("Completed") || o.contains("Error")
            }
            Err(_) => true,
        }
    }

    pub async fn delete_share(&self, id: &str) {
        let _ = self.kubectl(&["delete", "pod", "-n", APPS_NS, &format!("pf-share-{id}"), "--ignore-not-found", "--wait=false"], None).await;
    }

    /// Where apps keep their data on a computer's disk ("/var/lib/pf-data").
    pub fn data_root(&self) -> &str {
        &self.cfg.data_root
    }

    /// Stops (0) or starts (1) an app without removing it: around a restore.
    pub async fn scale_app(&self, name: &str, replicas: u32) -> Result<()> {
        if self.dry_file("app", name).is_some() {
            return Ok(());
        }
        self.kubectl(&["scale", "-n", APPS_NS, &format!("deployment/{name}"), &format!("--replicas={replicas}")], None).await?;
        if replicas == 0 {
            // Wait until its pod is gone: the data must not be written while it is restored.
            for _ in 0..60 {
                let out = self
                    .kubectl(&["get", "pods", "-n", APPS_NS, "-l", &format!("app.kubernetes.io/name={name}"), "-o", "name"], None)
                    .await
                    .unwrap_or_default();
                if out.trim().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }
        Ok(())
    }

    pub fn default_storage(&self) -> &Storage {
        &self.cfg.storage
    }

    pub async fn install_app(&self, app: &App, storage: &Storage) -> Result<()> {
        let mut app = app.clone();
        if !app.pin_node.is_empty() {
            app.pin_node = self.k8s_name(&app.pin_node);
        }
        let app = &app;
        match self.apply("app", &app.name, app_manifests(app, &self.cfg.data_root, storage)).await {
            // A second click while the first install still creates the service: the port is
            // "already allocated" to it. Once it exists, applying again just updates it.
            Err(e) if format!("{e:#}").contains("already allocated") => {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                self.apply("app", &app.name, app_manifests(app, &self.cfg.data_root, storage)).await
            }
            r => r,
        }
    }

    /// Registers a LAN device in the cluster DNS (Service + EndpointSlice).
    pub async fn apply_device(&self, d: &crate::settings::ExternalDevice) -> Result<()> {
        self.apply("device", &d.name, crate::settings::device_manifests(d)).await
    }

    pub async fn remove_device(&self, name: &str) -> Result<()> {
        if let Some(path) = self.dry_file("device", name) {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        let slice = format!("{name}-lan");
        self.kubectl(&["delete", "-n", crate::settings::EXT_NS, "service", name, "--ignore-not-found"], None).await?;
        self.kubectl(&["delete", "-n", crate::settings::EXT_NS, "endpointslice", &slice, "--ignore-not-found"], None).await?;
        Ok(())
    }

    /// Last lines of the app's log.
    pub async fn app_logs(&self, app: &App, lines: u32) -> Result<String> {
        if self.dry_run() {
            return Ok(format!("[dry-run] no logs for {}", app.name));
        }
        let tail = format!("--tail={}", lines.clamp(10, 2000));
        let target = format!("deployment/{}", app.name);
        self.kubectl(&["logs", "-n", APPS_NS, &target, &tail, "--timestamps"], None).await
    }

    pub async fn remove_app(&self, app: &App) -> Result<()> {
        if let Some(path) = self.dry_file("app", &app.name) {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        // Data on the node's disk is kept on purpose.
        self.kubectl(&["delete", "-n", APPS_NS, "deployment,service", &app.name, "--ignore-not-found"], None).await?;
        if app.every_node.is_some() {
            self.kubectl(&["delete", "-n", APPS_NS, "daemonset", &format!("{}-worker", app.name), "--ignore-not-found"], None).await?;
        }
        Ok(())
    }

    /// Gets the newest image of an installed app: the catalog's tag if it moved on, and a fresh
    /// pull of the same tag (latest) — the data stays. Returns the image now running.
    pub async fn update_app(&self, app: &App) -> Result<String> {
        if self.dry_file("app", &app.name).is_some() {
            return Ok(app.image.clone());
        }
        let dep = format!("deployment/{}", app.name);
        let cur = self.kubectl(&["get", "-n", APPS_NS, &dep, "-o", "jsonpath={.spec.template.spec.containers[0].image}"], None).await?;
        let repo = |i: &str| i.rsplit_once(':').filter(|(_, t)| !t.contains('/')).map(|(r, _)| r.to_string()).unwrap_or_else(|| i.to_string());
        let mut image = cur.trim().to_string();
        if repo(&image) == repo(&app.image) && image != app.image {
            self.kubectl(&["set", "image", "-n", APPS_NS, &dep, &format!("{}={}", app.name, app.image)], None).await?;
            image = app.image.clone();
        }
        let patch = r#"[{"op":"replace","path":"/spec/template/spec/containers/0/imagePullPolicy","value":"Always"}]"#;
        self.kubectl(&["patch", "-n", APPS_NS, &dep, "--type=json", "-p", patch], None).await?;
        self.kubectl(&["rollout", "restart", "-n", APPS_NS, &dep], None).await?;
        Ok(image)
    }

    pub async fn run_job(&self, j: &JobRequest) -> Result<()> {
        let mut j = j.clone();
        if let Some(p) = j.pentest.as_mut() {
            p.nodes = p.nodes.iter().map(|n| self.k8s_name(n)).collect();
        }
        let j = &j;
        self.apply("job", &j.name, job_manifests(j)).await
    }

    pub async fn delete_job(&self, name: &str) -> Result<()> {
        if let Some(path) = self.dry_file("job", name) {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        self.kubectl(&["delete", "-n", JOBS_NS, "job", name, "--ignore-not-found", "--cascade=foreground"], None).await?;
        let _ = self.kubectl(&["delete", "-n", JOBS_NS, "configmap", &format!("pfjob-{name}"), "--ignore-not-found"], None).await;
        Ok(())
    }

    /// Every part's output, in order, each under a header saying where it ran.
    pub async fn job_result(&self, name: &str, tail: u32) -> Result<String> {
        if self.dry_run() {
            return Ok(String::new());
        }
        let v: Value = serde_json::from_str(&self.kubectl(&["get", "pods", "-n", JOBS_NS, "-l", &format!("pf/job={name}"), "-o", "json"], None).await?)?;
        // One pod per part: the one that succeeded, else the newest try.
        let mut best: std::collections::BTreeMap<u64, Value> = Default::default();
        for p in v["items"].as_array().into_iter().flatten() {
            let idx: u64 = p["metadata"]["annotations"]["batch.kubernetes.io/job-completion-index"].as_str().and_then(|x| x.parse().ok()).unwrap_or(0);
            let ok = p["status"]["phase"] == "Succeeded";
            let newer =
                |a: &Value, b: &Value| a["metadata"]["creationTimestamp"].as_str().unwrap_or("") > b["metadata"]["creationTimestamp"].as_str().unwrap_or("");
            let keep = match best.get(&idx) {
                None => true,
                Some(cur) => (ok && cur["status"]["phase"] != "Succeeded") || (cur["status"]["phase"] != "Succeeded" && newer(p, cur)),
            };
            if keep {
                best.insert(idx, p.clone());
            }
        }
        let mut out = String::new();
        for (idx, p) in &best {
            let pod = p["metadata"]["name"].as_str().unwrap_or("");
            let node = self.farm_name(p["spec"]["nodeName"].as_str().unwrap_or("?"));
            let phase = p["status"]["phase"].as_str().unwrap_or("?");
            let mut logs = self.kubectl(&["logs", "-n", JOBS_NS, pod, &format!("--tail={tail}")], None).await.unwrap_or_default();
            if logs.trim().is_empty() && phase == "Pending" {
                // Not started: why (no computer fits, image still downloading…).
                let why = p["status"]["conditions"]
                    .as_array()
                    .and_then(|c| c.iter().find(|x| x["status"] == "False"))
                    .and_then(|c| c["message"].as_str())
                    .or_else(|| p["status"]["containerStatuses"][0]["state"]["waiting"]["reason"].as_str())
                    .unwrap_or("waiting for its turn / ждёт очереди");
                logs = format!("(not started yet / ещё не запущено: {why})");
            }
            out.push_str(&format!("===== part {} · {node} · {phase} =====\n{}\n", idx + 1, logs.trim_end()));
        }
        Ok(out)
    }

    pub async fn app_statuses(&self, catalog: &[App]) -> Result<Vec<AppStatus>> {
        let mut out = Vec::new();
        if self.cfg.dry_run_dir.is_some() {
            for app in catalog {
                let installed = self.dry_file("app", &app.name).is_some_and(|p| p.exists());
                out.push(AppStatus {
                    app: app.clone(),
                    installed,
                    ready: installed,
                    node: None,
                    secrets: Default::default(),
                    reason: String::new(),
                    detail: String::new(),
                    lite_installed: false,
                });
            }
            return Ok(out);
        }
        let deps: Value =
            serde_json::from_str(&self.kubectl(&["get", "deployments", "-n", APPS_NS, "-o", "json"], None).await.unwrap_or_else(|_| "{\"items\":[]}".into()))?;
        let pods: Value =
            serde_json::from_str(&self.kubectl(&["get", "pods", "-n", APPS_NS, "-o", "json"], None).await.unwrap_or_else(|_| "{\"items\":[]}".into()))?;
        for app in catalog {
            let dep = deps["items"].as_array().into_iter().flatten().find(|d| d["metadata"]["name"] == app.name.as_str());
            let ready = dep.is_some_and(|d| d["status"]["readyReplicas"].as_u64().unwrap_or(0) > 0);
            let pod = pods["items"].as_array().into_iter().flatten().find(|p| p["metadata"]["labels"]["app.kubernetes.io/name"] == app.name.as_str());
            let node = pod.and_then(|p| p["spec"]["nodeName"].as_str().map(|n| self.farm_name(n)));
            let (reason, detail) = match (dep.is_some(), ready, pod) {
                (true, false, Some(p)) => pod_reason(p),
                (true, false, None) => ("starting".into(), String::new()),
                _ => (String::new(), String::new()),
            };
            let lite_installed = dep.is_some_and(|d| d["metadata"]["annotations"]["pf/lite"] == "true");
            out.push(AppStatus { app: app.clone(), installed: dep.is_some(), ready, node, secrets: Default::default(), reason, detail, lite_installed });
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

    /// Cordon the node and evict its pods so k3s runs them elsewhere.
    pub async fn drain(&self, name: &str) -> Result<()> {
        if self.dry_run() {
            tracing::info!(node = name, "[dry-run] would drain node");
            return Ok(());
        }
        self.kubectl(&["drain", name, "--ignore-daemonsets", "--delete-emptydir-data", "--force", "--timeout=120s"], None).await?;
        Ok(())
    }

    pub async fn uncordon(&self, name: &str) -> Result<()> {
        if self.dry_run() {
            tracing::info!(node = name, "[dry-run] would uncordon node");
            return Ok(());
        }
        self.kubectl(&["uncordon", name], None).await?;
        Ok(())
    }

    /// Running or starting pods of apps and computations, per node (for autosleep).
    pub async fn pods_per_node(&self) -> Result<std::collections::HashMap<String, usize>> {
        let mut m = std::collections::HashMap::new();
        for ns in [APPS_NS, JOBS_NS] {
            let v: Value =
                serde_json::from_str(&self.kubectl(&["get", "pods", "-n", ns, "-o", "json"], None).await.unwrap_or_else(|_| "{\"items\":[]}".into()))?;
            for p in v["items"].as_array().into_iter().flatten() {
                let phase = p["status"]["phase"].as_str().unwrap_or("");
                if phase == "Succeeded" || phase == "Failed" {
                    continue;
                }
                if let Some(n) = p["spec"]["nodeName"].as_str() {
                    *m.entry(self.farm_name(n)).or_insert(0) += 1;
                }
            }
        }
        Ok(m)
    }

    /// Apps and computations waiting because no computer has room.
    pub async fn unschedulable_pods(&self) -> Result<usize> {
        let mut n = 0;
        for ns in [APPS_NS, JOBS_NS] {
            let v: Value =
                serde_json::from_str(&self.kubectl(&["get", "pods", "-n", ns, "-o", "json"], None).await.unwrap_or_else(|_| "{\"items\":[]}".into()))?;
            n += v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["status"]["conditions"].as_array().into_iter().flatten().any(|c| c["type"] == "PodScheduled" && c["reason"] == "Unschedulable"))
                .count();
        }
        Ok(n)
    }

    /// What waits for room, with Kubernetes' reason ("Insufficient memory"…): (pod, reason).
    pub async fn waiting_for_room(&self) -> Vec<(String, String)> {
        let mut out = vec![];
        for ns in [APPS_NS, JOBS_NS] {
            let v: Value = serde_json::from_str(&self.kubectl(&["get", "pods", "-n", ns, "-o", "json"], None).await.unwrap_or_default()).unwrap_or(json!({}));
            for p in v["items"].as_array().into_iter().flatten() {
                if let Some(c) =
                    p["status"]["conditions"].as_array().into_iter().flatten().find(|c| c["type"] == "PodScheduled" && c["reason"] == "Unschedulable")
                {
                    let who = p["metadata"]["labels"]["app.kubernetes.io/name"]
                        .as_str()
                        .or_else(|| p["metadata"]["labels"]["job-name"].as_str())
                        .or_else(|| p["metadata"]["name"].as_str())
                        .unwrap_or("?");
                    out.push((who.to_string(), c["message"].as_str().unwrap_or("").to_string()));
                }
            }
        }
        out.sort();
        out.dedup();
        out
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
                            succeeded: 0,
                            failed: 0,
                            active: 0,
                        });
                    }
                }
            }
            return Ok(out);
        }
        let jobs: Value =
            serde_json::from_str(&self.kubectl(&["get", "jobs", "-n", JOBS_NS, "-o", "json"], None).await.unwrap_or_else(|_| "{\"items\":[]}".into()))?;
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
        let cat = load_catalog(None).unwrap();
        let m = app_manifests(cat.iter().find(|a| a.name == "ai").unwrap(), "/var/lib/pf-data", &Storage::Local);
        let aff = &m[1]["spec"]["template"]["spec"]["affinity"]["nodeAffinity"];
        assert_eq!(aff["requiredDuringSchedulingIgnoredDuringExecution"]["nodeSelectorTerms"][0]["matchExpressions"][0]["values"][0], "7");
        assert_eq!(aff["preferredDuringSchedulingIgnoredDuringExecution"][0]["preference"]["matchExpressions"][0]["values"][0], "heavy");
        assert_eq!(m[1]["spec"]["template"]["spec"]["volumes"][0]["hostPath"]["path"], "/var/lib/pf-data/ai");
        assert_eq!(m[2]["spec"]["ports"][0]["nodePort"], 31434);
    }

    #[test]
    fn files_hands_its_folders_to_its_user() {
        let cat = load_catalog(None).unwrap();
        let m = app_manifests(cat.iter().find(|a| a.name == "files").unwrap(), "/var/lib/pf-data", &Storage::Local);
        let init = &m[1]["spec"]["template"]["spec"]["initContainers"][1];
        assert_eq!(init["name"], "pf-data-owner");
        let sh = init["command"][2].as_str().unwrap();
        assert!(sh.contains("chown -R 1000:1000 /pf-own/0") && sh.contains("/pf-own/1"), "{sh}");
        // FileBrowser Quantum: its starter config goes into its data folder (files-2), not among the user's files.
        let fspec = &m[1]["spec"]["template"]["spec"];
        let fi = &fspec["initContainers"][0];
        assert_eq!(fi["name"], "pf-init-files");
        assert_eq!(fi["volumeMounts"][0]["name"], "data2", "{fi}");
        assert!(fi["command"][2].as_str().unwrap().contains("/pf-data/config.yaml"));
        assert!(fspec["containers"][0]["image"].as_str().unwrap().starts_with("gtstef/filebrowser:2"));
        let dns = app_manifests(cat.iter().find(|a| a.name == "dns").unwrap(), "/var/lib/pf-data", &Storage::Local);
        assert!(dns[1]["spec"]["template"]["spec"]["containers"][0]["command"].to_string().contains("3000"));
        let cam = app_manifests(cat.iter().find(|a| a.name == "cameras").unwrap(), "/var/lib/pf-data", &Storage::Local);
        let c = &cam[1]["spec"]["template"]["spec"]["containers"][0];
        assert_eq!(c["securityContext"]["privileged"], true);
        assert!(c["volumeMounts"].to_string().contains("\"/dev\""));
    }

    #[test]
    fn cctv_keeps_recordings_and_writes_a_starter_config_once() {
        let cat = load_catalog(None).unwrap();
        let m = app_manifests(cat.iter().find(|a| a.name == "cctv").unwrap(), "/var/lib/pf-data", &Storage::Local);
        let spec = &m[1]["spec"]["template"]["spec"];
        assert_eq!(spec["volumes"][1]["hostPath"]["path"], "/var/lib/pf-data/cctv");
        assert_eq!(spec["volumes"][2]["hostPath"]["path"], "/var/lib/pf-data/cctv-2");
        let mounts = spec["containers"][0]["volumeMounts"].as_array().unwrap();
        assert!(mounts.iter().any(|v| v["mountPath"] == "/media/frigate" && v["name"] == "data2"));
        let script = spec["initContainers"][0]["command"][2].as_str().unwrap();
        assert!(script.starts_with("[ -e '/pf-data/config.yml' ] ||"), "{script}");
        assert_eq!(spec["initContainers"][0]["volumeMounts"][0]["name"], "data");
        assert!(cat.iter().find(|a| a.name == "cctv").unwrap().tls);
    }

    #[test]
    fn nfs_storage_uses_subpath() {
        let cat = load_catalog(None).unwrap();
        let st = Storage::Nfs { server: "192.168.1.20".into(), path: "/srv/pf".into() };
        let m = app_manifests(cat.iter().find(|a| a.name == "files").unwrap(), "/x", &st);
        let mut ai = cat.iter().find(|a| a.name == "ai").unwrap().clone();
        ai.gpu = "nvidia".into();
        let g = app_manifests(&ai, "/x", &Storage::Local);
        assert_eq!(g[1]["kind"], "RuntimeClass");
        let spec = &g[2]["spec"]["template"]["spec"];
        assert_eq!(spec["runtimeClassName"], "nvidia");
        assert!(spec["affinity"].to_string().contains("pf/gpu-ready-nvidia"));
        ai.gpu = "amd".into();
        let g = app_manifests(&ai, "/x", &Storage::Local);
        let c = &g[1]["spec"]["template"]["spec"]["containers"][0];
        assert_eq!(c["image"], "ollama/ollama:rocm");
        assert!(g[1]["spec"]["template"]["spec"]["volumes"].to_string().contains("/dev/kfd"));
        let spec = &m[1]["spec"]["template"]["spec"];
        assert_eq!(spec["volumes"][0]["nfs"]["server"], "192.168.1.20");
        assert_eq!(spec["containers"][0]["volumeMounts"][0]["subPath"], "files");
    }

    #[test]
    fn user_catalog_overrides_and_validates() {
        let dir = std::env::temp_dir().join(format!("pf-cat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.toml"),
            "[[app]]\nname = \"files\"\ntitle = \"Мои файлы\"\nimage = \"x:1\"\ncontainer_port = 80\nnode_port = 30080\n[app.env]\nTZ = \"UTC\"\n",
        )
        .unwrap();
        let cat = load_catalog(Some(&dir)).unwrap();
        assert_eq!(cat.iter().find(|a| a.name == "files").unwrap().title, "Мои файлы");
        std::fs::write(dir.join("b.toml"), "[[app]]\nname = \"Bad Name\"\ntitle = \"x\"\nimage = \"x\"\ncontainer_port = 1\nnode_port = 30999\n").unwrap();
        assert!(load_catalog(Some(&dir)).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pentest_parts_run_inside_the_vpn_namespace() {
        let mut j: JobRequest = serde_json::from_value(serde_json::json!({
            "name": "scan", "image": "kali:1", "shell": "nmap $X", "completions": 2, "vpn": "pentest",
            "pentest": { "nodes": ["evil"], "dns": "6.6.6.6" }
        }))
        .unwrap();
        // The request can ask for the VPN, never say where it is: that is the farm's.
        assert_eq!((j.vpn.as_str(), j.pentest.is_none()), ("pentest", true));
        assert!(!job_manifests(&j).iter().any(|m| m.to_string().contains("nsenter")));
        j.pentest = Some(crate::vpn::PentestNet { nodes: vec!["main".into(), "pc2".into()], dns: "10.8.0.1".into() });
        let m = job_manifests(&j);
        let spec = &m.last().unwrap()["spec"]["template"]["spec"];
        let c = &spec["containers"][0];
        assert_eq!((c["command"][0].as_str(), c["command"][3].as_str(), c["command"][4].as_str()), (Some("sh"), Some("pf-pentest"), Some("sh")));
        assert!(c["command"][2].as_str().unwrap().contains("exec nsenter --net=/run/netns/pfpt"));
        assert!(c["command"][6].as_str().unwrap().ends_with("nmap $X"));
        assert_eq!(c["securityContext"]["privileged"], true);
        assert_eq!(spec["dnsConfig"]["nameservers"][0], "10.8.0.1");
        assert!(spec["affinity"].to_string().contains(r#""values":["main","pc2"]"#), "{}", spec["affinity"]);
        assert!(spec["volumes"].to_string().contains("/run/netns"));
    }

    #[test]
    fn job_validation() {
        let mut j = JobRequest {
            name: "render-1".into(),
            image: "alpine:3".into(),
            command: vec!["sh".into()],
            completions: 4,
            parallelism: 2,
            cpu_millis: 500,
            mem_mb: 256,
            min_node_ram_gb: 0,
            prefer_role: None,
            ..Default::default()
        };
        assert!(validate_job(&j).is_ok());
        j.name = "Bad Name".into();
        assert!(validate_job(&j).is_err());
        j.name = "x".into();
        j.image = "alpine\nkind: Secret".into();
        assert!(validate_job(&j).is_err());
    }

    #[test]
    fn split_job_shares_items_and_ranges() {
        let mut j = JobRequest {
            name: "scan".into(),
            image: "instrumentisto/nmap".into(),
            shell: "nmap $(cat $PF_ITEMS)".into(),
            items: (1..=10).map(|i| format!("10.0.0.{i}")).collect(),
            cpu_millis: 500,
            mem_mb: 256,
            auto: true,
            vpn: String::new(),
            pentest: None,
            ..Default::default()
        };
        let (p, q) = auto_parts(&j, 3);
        assert_eq!((p, q), (6, 3));
        j.completions = p;
        j.parallelism = q;
        assert!(validate_job(&j).is_ok());
        let m = job_manifests(&j);
        assert!(m.iter().any(|x| x["kind"] == "ConfigMap" && x["data"]["items.txt"].as_str().unwrap().lines().count() == 10));
        let job = m.iter().find(|x| x["kind"] == "Job").unwrap();
        assert_eq!(job["spec"]["completions"], 6);
        assert_eq!(job["spec"]["template"]["spec"]["containers"][0]["command"][0], "sh");
        // Few items: no more parts than items.
        j.items = vec!["a".into(), "b".into()];
        assert_eq!(auto_parts(&j, 5).0, 2);
        j.items.clear();
        j.range_from = 10;
        j.range_to = 5;
        assert!(validate_job(&j).is_err());
    }

    #[test]
    fn job_manifest_is_indexed_and_spread() {
        let j = JobRequest {
            name: "calc".into(),
            image: "alpine:3".into(),
            command: vec![],
            completions: 8,
            parallelism: 4,
            cpu_millis: 500,
            mem_mb: 256,
            min_node_ram_gb: 0,
            prefer_role: Some("compute".into()),
            ..Default::default()
        };
        let m = job_manifests(&j);
        assert_eq!(m[1]["spec"]["completionMode"], "Indexed");
        assert_eq!(m[1]["spec"]["parallelism"], 4);
        assert!(m[1]["spec"]["template"]["spec"]["topologySpreadConstraints"].is_array());
        assert!(m[1]["spec"]["template"]["spec"]["containers"][0].get("command").is_none());
    }

    #[test]
    fn workers_on_every_computer() {
        let cat = load_catalog(None).unwrap();
        let ray = cat.iter().find(|a| a.name == "ray").unwrap();
        let m = app_manifests(ray, "/var/lib/pf-data", &Storage::Local);
        let ds = m.iter().find(|x| x["kind"] == "DaemonSet").expect("a worker on every computer");
        assert_eq!(ds["metadata"]["name"], "ray-worker");
        let svc = m.iter().find(|x| x["kind"] == "Service").unwrap();
        let ports: Vec<u64> = svc["spec"]["ports"].as_array().unwrap().iter().map(|p| p["port"].as_u64().unwrap()).collect();
        assert_eq!(ports, vec![10001, 6379, 8265]);
        let ice = cat.iter().find(|a| a.name == "icecream").unwrap();
        let m = app_manifests(ice, "/var/lib/pf-data", &Storage::Local);
        let ds = m.iter().find(|x| x["kind"] == "DaemonSet").unwrap();
        assert_eq!(ds["spec"]["template"]["spec"]["hostNetwork"], true);
        assert!(m.iter().all(|x| x["kind"] != "DaemonSet" || x["metadata"]["namespace"] == APPS_NS));
    }

    #[test]
    fn farm_names_find_their_k3s_nodes() {
        let nodes = json!({ "items": [
            { "metadata": { "name": "pentaframe" }, "status": { "nodeInfo": { "systemUUID": "4C4C4544-0001" }, "addresses": [{ "type": "InternalIP", "address": "192.168.1.121" }] } },
            { "metadata": { "name": "pf-tiny-ab12" }, "status": { "nodeInfo": { "systemUUID": "x" }, "addresses": [{ "type": "InternalIP", "address": "192.168.1.30" }] } },
            { "metadata": { "name": "oldname" }, "status": { "nodeInfo": { "systemUUID": "" }, "addresses": [{ "type": "InternalIP", "address": "192.168.1.40" }] } }
        ]});
        let k = |name: &str, id: &str, ip: &str| KnownNode { name: name.into(), machine_id: id.into(), ips: vec![ip.into()], labels: Default::default() };
        let m = match_names(
            &[
                k("pf-virtualbox-02b4ea", "4c4c4544-0001", "127.0.0.1"),
                k("pf-tiny-ab12", "x", "192.168.1.30"),
                k("pf-m600-cd34", "mac-aa", "192.168.1.40"),
                k("gone", "y", "10.0.0.9"),
            ],
            &nodes,
        );
        assert_eq!(m.get("pf-virtualbox-02b4ea").map(String::as_str), Some("pentaframe"), "by its system UUID");
        assert_eq!(m.get("pf-m600-cd34").map(String::as_str), Some("oldname"), "by its address");
        assert!(!m.contains_key("pf-tiny-ab12") && !m.contains_key("gone"));
        let kube = Kube::new(OrchestratorConfig::default()).unwrap();
        *kube.names.write().unwrap() = m;
        assert_eq!((kube.k8s_name("pf-virtualbox-02b4ea"), kube.k8s_name("pf-tiny-ab12")), ("pentaframe".to_string(), "pf-tiny-ab12".to_string()));
        assert_eq!(kube.farm_name("pentaframe"), "pf-virtualbox-02b4ea");
        // The control node set up by hand has only pf/control: it gets the rest.
        let want: std::collections::BTreeMap<String, String> =
            [("pf/ram-gb", "2"), ("pf/role", "worker"), ("pf/cpu-threads", "1")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let node = json!({ "metadata": { "labels": { "pf/control": "true", "pf/role": "worker", "kubernetes.io/hostname": "pentaframe" } } });
        assert_eq!(missing_labels(&want, &node), vec!["pf/cpu-threads=1", "pf/ram-gb=2"]);
    }

    #[test]
    fn render_farm_workers_share_the_managers_folder() {
        let cat = load_catalog(None).unwrap();
        let mut fl = cat.iter().find(|a| a.name == "flamenco").unwrap().clone();
        assert_eq!(data_dir_of(&fl, "/shared").as_deref(), Some("flamenco-2"));
        assert_eq!(data_dir_of(&fl, "/data").as_deref(), Some("flamenco"));
        assert!(fl.init_files["flamenco-manager.yaml"].contains("shared_storage_path: /shared"));
        let ds_of = |m: &[Value]| m.iter().find(|x| x["kind"] == "DaemonSet").unwrap()["spec"]["template"]["spec"].clone();
        // Local storage, exported by the manager's computer.
        fl.share_from = Some("192.168.1.10".into());
        let m = app_manifests(&fl, "/var/lib/pf-data", &Storage::Local);
        let dep = &m.iter().find(|x| x["kind"] == "Deployment").unwrap()["spec"]["template"]["spec"];
        assert!(dep["volumes"].to_string().contains("/var/lib/pf-data/flamenco-2"), "{}", dep["volumes"]);
        let ds = ds_of(&m);
        let vols = ds["volumes"].as_array().unwrap();
        let shared = vols.iter().find(|v| v["name"] == "shared").unwrap();
        assert_eq!((shared["nfs"]["server"].as_str(), shared["nfs"]["path"].as_str()), (Some("192.168.1.10"), Some("/var/lib/pf-data/flamenco-2")));
        assert_eq!(vols.iter().find(|v| v["name"] == "cache").unwrap()["hostPath"]["path"], "/var/lib/pf-data/flamenco-cache");
        let mounts = ds["containers"][0]["volumeMounts"].to_string();
        assert!(mounts.contains(r#""mountPath":"/shared""#) && mounts.contains(r#""mountPath":"/cache""#), "{mounts}");
        assert_eq!(ds["hostNetwork"], true);
        // The farm's NFS storage: the same export, the app's folder.
        fl.share_from = None;
        let ds = ds_of(&app_manifests(&fl, "/x", &Storage::Nfs { server: "10.0.0.5".into(), path: "/srv/pf".into() }));
        let shared = ds["volumes"].as_array().unwrap().iter().find(|v| v["name"] == "shared").unwrap().clone();
        assert_eq!(shared["nfs"]["server"], "10.0.0.5");
        assert!(ds["containers"][0]["volumeMounts"].to_string().contains(r#""subPath":"flamenco-2""#));
        // Nobody exports it: only the worker next to the manager sees it.
        let ds = ds_of(&app_manifests(&fl, "/x", &Storage::Local));
        assert!(ds["volumes"].to_string().contains(r#""hostPath":{"path":"/x/flamenco-2""#), "{}", ds["volumes"]);
    }
}
