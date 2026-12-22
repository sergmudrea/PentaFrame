//! pf-agent — runs on every node at boot.
//!
//! passport -> register -> wait for approval -> one-time ticket -> redeem ->
//! apply hostname/address/k3s -> heartbeat forever. Heartbeat replies can tell
//! the node to become a control node or to step down. The agent knows every
//! registry replica and fails over between them.
//!
//! On Windows, macOS and FreeBSD (or with --host-mode) the agent runs as a
//! **host**: it joins without k3s and runs the farm VM the panel asks for.

mod apply;
mod desk;
mod engine;
mod host;
mod links;
mod net;
mod passport;
mod platform;
mod power;
mod usb;

use anyhow::{bail, Context, Result};
use clap::Parser;
use pf_proto::*;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Parser)]
#[command(version = concat!(env!("PF_VERSION"), " (", env!("PF_COMMIT"), ")"), about = "PENTAFRAME node agent")]
struct Cli {
    /// Registry URL(s), comma separated. Also from the kernel command line: pf.registry=http://…
    #[arg(long, env = "PF_REGISTRY")]
    registry: Option<String>,
    /// Default depends on the OS (/var/lib/pf-agent on Linux, C:\\ProgramData\\Pentaframe\\agent on Windows...).
    #[arg(long, env = "PF_STATE_DIR")]
    state_dir: Option<PathBuf>,
    /// The farm CA: the only authority trusted for https registries.
    #[arg(long, env = "PF_CA")]
    ca: Option<PathBuf>,
    /// Run as a host for a farm VM (default on Windows, macOS, FreeBSD).
    #[arg(long)]
    host_mode: bool,
    /// Hypervisor in host mode: hyperv, lima, bhyve, fake (default: by OS).
    #[arg(long, env = "PF_VM_BACKEND")]
    vm_backend: Option<String>,
    /// Report this OS instead of the real one (tests).
    #[arg(long, hide = true)]
    os: Option<String>,
    /// Add a NIC with this MAC to the passport (tests: pretend to be a host's VM).
    #[arg(long, hide = true)]
    extra_mac: Option<String>,
    /// Print this computer's pairing code (creating its identity key) and exit.
    #[arg(long)]
    pairing_code: bool,
    /// Log to this file instead of the console (Windows scheduled task, launchd).
    #[arg(long, env = "PF_LOG_FILE")]
    log_file: Option<PathBuf>,
    /// Do not touch the system: write files under <state_dir>/dry-run, log commands.
    #[arg(long)]
    dry_run: bool,
    /// Hosts (Windows, macOS): let the farm run commands on this computer (off by default:
    /// the computer stays the owner's). Linux nodes of the farm always run its commands.
    #[arg(long, env = "PF_ALLOW_COMMANDS")]
    allow_commands: bool,
    /// Join, send one heartbeat and exit (for tests).
    #[arg(long)]
    once: bool,
    /// The owner's own computer: open the farm's panel signed in as the owner (run at the user's
    /// logon; does nothing unless the owner marked this computer as theirs in the panel).
    #[arg(long)]
    open_panel: bool,
    /// Only print the hardware passport as JSON and exit.
    #[arg(long)]
    passport: bool,
    /// Mark this node as an already running control node (used by the bootstrap script).
    #[arg(long)]
    bootstrap_control: bool,
    /// Override the detected machine id (cloned VMs with identical UUIDs, tests).
    #[arg(long, env = "PF_MACHINE_ID")]
    machine_id: Option<String>,
    #[arg(long, default_value_t = 5)]
    poll_secs: u64,
    /// Exit after this many heartbeats (for tests; 0 = run forever).
    #[arg(long, default_value_t = 0)]
    heartbeats: u64,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(clap::Subcommand, Clone)]
enum Cmd {
    /// Take this computer's inference engine out of work now (its memory is freed within
    /// 10 seconds) and keep it out, whatever the farm asks.
    Pause,
    /// Let the farm run the engine here again.
    Resume,
    /// The farm's desk (the panel starts these): one mouse and keyboard, files between computers.
    #[command(subcommand)]
    Desk(desk::Cmd),
}

#[derive(Serialize, Deserialize)]
struct State {
    node_id: String,
    node_key: String,
    hostname: String,
    heartbeat_secs: u64,
    #[serde(default)]
    registries: Vec<String>,
}

/// Asks the farm for an owner's session (this computer's node key) and opens the panel with it.
async fn open_panel(http: &reqwest::Client, bases: &[String], sys: &apply::System, state_dir: &std::path::Path) -> Result<()> {
    let st: State = serde_json::from_str(&sys.read(&state_dir.join("state.json").to_string_lossy()).context("this computer has not joined the farm yet")?)?;
    for base in bases.iter().chain(st.registries.iter()) {
        let base = base.trim_end_matches('/');
        let r = match http.post(format!("{base}/api/v1/nodes/{}/owner-session", st.node_id)).bearer_auth(&st.node_key).send().await {
            Ok(r) => r,
            Err(e) => {
                tracing::info!("{base}: {e}");
                continue;
            }
        };
        if r.status() == reqwest::StatusCode::FORBIDDEN {
            tracing::info!("not marked as the owner's computer in the panel: nothing to open");
            return Ok(());
        }
        let v: serde_json::Value = r.error_for_status()?.json().await?;
        let s = v["session"].as_str().filter(|s| s.starts_with("pfs_")).context("no session in the answer")?;
        let url = format!("{base}/#pfs={s}");
        let (cmd, args): (String, Vec<String>) = match std::env::var("PF_BROWSER_OPEN") {
            Ok(c) if !c.is_empty() => (c, vec![url]),
            _ if cfg!(windows) => ("cmd".into(), vec!["/C".into(), "start".into(), String::new(), url]),
            _ if cfg!(target_os = "macos") => ("open".into(), vec![url]),
            _ => ("xdg-open".into(), vec![url]),
        };
        std::process::Command::new(&cmd).args(&args).status().with_context(|| format!("opening the browser with {cmd}"))?;
        tracing::info!("the panel opened, signed in as the owner");
        return Ok(());
    }
    bail!("the farm does not answer")
}

/// The one farm VM a host runs.
const VM_NAME: &str = "pf-node";

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

/// Loads the node identity key, creating it on first start. It must live on
/// persistent storage: a new key makes the registry ask for approval again.
fn load_identity(sys: &apply::System, path: &str) -> Result<ed25519_dalek::SigningKey> {
    if let Some(hexkey) = sys.read(path) {
        let bytes = hex::decode(hexkey.trim()).context("identity key is not hex")?;
        let seed: [u8; 32] = bytes.as_slice().try_into().context("identity key must be 32 bytes")?;
        return Ok(ed25519_dalek::SigningKey::from_bytes(&seed));
    }
    let key = ed25519_dalek::SigningKey::generate(&mut rand::rngs::OsRng);
    sys.write(path, &hex::encode(key.to_bytes()), 0o600)?;
    tracing::info!("generated new node identity key");
    Ok(key)
}

/// pf.registry=… from /proc/cmdline, set by the iPXE script.
fn registry_from_cmdline() -> Option<String> {
    std::fs::read_to_string("/proc/cmdline").ok()?.split_whitespace().find_map(|a| a.strip_prefix("pf.registry=").map(str::to_string))
}

struct Agent {
    /// Some in host mode: the hypervisor, or why there is none.
    host: Option<Result<host::Backend, String>>,
    state_dir: PathBuf,
    metrics: Mutex<platform::Metrics>,
    http: reqwest::Client,
    /// Node identity, kept on the node's disk in <state_dir>/identity.key.
    key: ed25519_dalek::SigningKey,
    /// Known registry replicas; index of the one in use.
    bases: Mutex<(Vec<String>, usize)>,
    cli: Cli,
    sys: apply::System,
    /// Results of the farm's commands, sent with the next heartbeat.
    exec_out: std::sync::Arc<Mutex<Vec<ExecResult>>>,
    /// Heartbeat every 2 s until then (a command is running or was just asked for).
    fast_until: Mutex<Option<std::time::Instant>>,
    /// The inference engine (Linux computers of the farm; None on hosts and in dry runs).
    engine: Option<std::sync::Arc<engine::EngineCtl>>,
}

/// Runs one of the farm's commands (PowerShell on Windows, sh elsewhere), at most 2 minutes.
/// PF_REGISTRY and PF_CA tell it where the farm is (a program that sends its results back).
async fn run_command(command: &str, registry: &str, ca: &std::path::Path) -> (i32, String) {
    let mut c = if cfg!(windows) {
        let mut c = tokio::process::Command::new("powershell.exe");
        // UTF-8 out, so Cyrillic and other letters reach the farm intact.
        let command = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; {command}");
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &command]);
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };
    c.kill_on_drop(true).stdin(std::process::Stdio::null()).env("PF_REGISTRY", registry).env("PF_CA", ca);
    match tokio::time::timeout(Duration::from_secs(120), c.output()).await {
        Ok(Ok(o)) => {
            let mut text = String::from_utf8_lossy(&o.stdout).to_string();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            if text.len() > 20_000 {
                let mut cut = text.len() - 20_000;
                while !text.is_char_boundary(cut) {
                    cut += 1;
                }
                text = text[cut..].to_string();
            }
            (o.status.code().unwrap_or(-1), text)
        }
        Ok(Err(e)) => (-1, format!("could not start: {e}")),
        Err(_) => (-1, "stopped after 2 minutes; long programs belong in /run windows".into()),
    }
}

impl Agent {
    fn base(&self) -> String {
        let b = self.bases.lock().unwrap();
        b.0[b.1 % b.0.len()].clone()
    }

    /// Switch to the next replica after a connection failure.
    fn rotate(&self) {
        let mut b = self.bases.lock().unwrap();
        if b.0.len() > 1 {
            b.1 = (b.1 + 1) % b.0.len();
            tracing::warn!(registry = %b.0[b.1], "switching to another registry replica");
        }
    }

    /// Learn the current replica list, keeping the one in use if it is still listed.
    fn update_bases(&self, list: &[String]) {
        if list.is_empty() {
            return;
        }
        let mut b = self.bases.lock().unwrap();
        let cur = b.0[b.1 % b.0.len()].clone();
        let mut next: Vec<String> = list.to_vec();
        for old in &b.0 {
            if !next.contains(old) {
                next.push(old.clone()); // keep the bootstrap address as a last resort
            }
        }
        let idx = next.iter().position(|u| *u == cur).unwrap_or(0);
        *b = (next, idx);
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/{API_VERSION}{path}", self.base().trim_end_matches('/'))
    }

    fn sign(&self, msg: &str) -> String {
        use ed25519_dalek::Signer;
        hex::encode(self.key.sign(msg.as_bytes()).to_bytes())
    }

    fn control_marker(&self) -> String {
        self.state_dir.join("control").to_string_lossy().into_owned()
    }

    /// A Windows computer running the plugin (or one the tests pretend is).
    fn windows_host(&self) -> bool {
        self.host.is_some() && (cfg!(windows) || self.cli.os.as_deref() == Some("windows"))
    }

    fn is_control(&self) -> bool {
        self.sys.exists(&self.control_marker())
    }

    fn backend(&self) -> Result<&host::Backend> {
        match &self.host {
            Some(Ok(b)) => Ok(b),
            Some(Err(why)) => bail!("no hypervisor: {why}"),
            None => bail!("VM directive sent to a Linux node"),
        }
    }

    async fn register(&self, p: &Passport) -> Result<RegisterResponse> {
        let r = self.http.post(self.url("/nodes/register")).json(p).send().await?;
        if !r.status().is_success() {
            bail!("register: {} {}", r.status(), r.text().await.unwrap_or_default());
        }
        Ok(r.json().await?)
    }

    /// Polls until the node is approved and gets a ticket.
    async fn wait_ticket(&self, node_id: &str, machine_id: &str) -> Result<String> {
        let mut announced = false;
        loop {
            let ts = now_secs();
            let r = self
                .http
                .get(self.url(&format!("/nodes/{node_id}/ticket")))
                .query(&[("machine_id", machine_id.to_string()), ("ts", ts.to_string()), ("sig", self.sign(&ticket_message(node_id, ts)))])
                .send()
                .await?;
            if !r.status().is_success() {
                bail!("ticket: {} {}", r.status(), r.text().await.unwrap_or_default());
            }
            let t: TicketResponse = r.json().await?;
            match (t.status, t.ticket) {
                (_, Some(ticket)) => return Ok(ticket),
                (NodeStatus::Retired, _) => bail!("this node is retired in the registry"),
                (s, None) => {
                    if !announced {
                        tracing::info!(status = s.as_str(), "waiting for approval in the panel");
                        announced = true;
                    }
                    tokio::time::sleep(Duration::from_secs(self.cli.poll_secs)).await;
                }
            }
        }
    }

    async fn redeem(&self, node_id: &str, ticket: String) -> Result<JoinConfig> {
        let signature = self.sign(&redeem_message(node_id, &ticket));
        let req = RedeemRequest { node_id: node_id.into(), ticket, signature, control: self.is_control() };
        let r = self.http.post(self.url("/join/redeem")).json(&req).send().await?;
        if !r.status().is_success() {
            bail!("redeem: {} {}", r.status(), r.text().await.unwrap_or_default());
        }
        Ok(r.json().await?)
    }

    fn save_state(&self, s: &State) -> Result<()> {
        self.sys.write(&self.state_dir.join("state.json").to_string_lossy(), &serde_json::to_string_pretty(s)?, 0o600)
    }

    /// Full join. Returns the state needed for heartbeats.
    fn passport(&self) -> Passport {
        let mut p = match &self.host {
            Some(b) if platform::os() != "linux" => platform::host_passport(b.as_ref().ok().map(|b| b.name().to_string())),
            Some(b) => {
                // Host mode on Linux (tests): the Linux passport, reported as a host.
                let mut p = passport::collect();
                p.vm_backend = b.as_ref().ok().map(|b| b.name().to_string());
                p.installed = true;
                p
            }
            // A node on a non-Linux OS (only in tests): no /sys, ask the OS.
            None if platform::os() != "linux" => platform::host_passport(None),
            None => passport::collect(),
        };
        if let Some(os) = &self.cli.os {
            p.os = os.clone();
        } else if self.host.is_some() && p.os == "linux" {
            p.os = "linux-host".into();
        }
        if let Some(id) = &self.cli.machine_id {
            p.machine_id = id.clone();
        }
        if let Some(mac) = &self.cli.extra_mac {
            p.nics.push(Nic { name: "test0".into(), mac: mac.to_lowercase() });
        }
        p
    }

    async fn join(&self) -> Result<State> {
        let mut p = self.passport();
        p.public_key = Some(hex::encode(self.key.verifying_key().to_bytes()));
        tracing::info!(
            machine_id = %p.machine_id, model = %p.model, cpu = %p.cpu_model,
            threads = p.cpu_threads, ram_mb = p.ram_mb, "passport collected"
        );
        let reg = self.register(&p).await?;
        tracing::info!(node = %reg.name, status = reg.status.as_str(), "registered");
        let ticket = self.wait_ticket(&reg.node_id, &p.machine_id).await?;
        let jc = self.redeem(&reg.node_id, ticket).await?;
        tracing::info!(hostname = %jc.hostname, role = %jc.role,
            address = ?jc.address.as_ref().map(|a| &a.address_cidr),
            registries = jc.registries.len(), "join config received");
        if self.host.is_some() {
            tracing::info!("host computer: no k3s here; the farm VM is chosen in the panel");
        } else {
            apply::apply(&self.sys, &jc, self.is_control()).await?;
        }
        self.update_bases(&jc.registries);
        let st = State { node_id: jc.node_id, node_key: jc.node_key, hostname: jc.hostname, heartbeat_secs: jc.heartbeat_secs, registries: jc.registries };
        self.save_state(&st)?;
        Ok(st)
    }

    async fn heartbeat(&self, st: &State) -> Result<(StatusCode, Option<HeartbeatReply>)> {
        let (load1, mem_available_mb, uptime_secs) = self.metrics.lock().unwrap().sample();
        let vm = match &self.host {
            Some(Ok(b)) => Some(b.status(&self.sys, VM_NAME).await),
            Some(Err(why)) => Some(VmReport { state: VmState::Error, detail: why.clone() }),
            None => None,
        };
        let hb = Heartbeat {
            load1,
            mem_available_mb,
            uptime_secs,
            control: self.is_control(),
            temp_c: if self.host.is_some() { None } else { passport::max_temp_c() },
            vm,
            usb: if self.host.is_none() {
                Some(usb::list())
            } else if self.windows_host() {
                usb::list_windows().await
            } else {
                None
            },
            links: if self.host.is_none() { Some(links::list()) } else { None },
            battery: if self.host.is_none() { passport::battery_state(std::path::Path::new("/sys/class/power_supply")) } else { None },
            gpus_ready: self.host.is_none().then(|| passport::gpus_ready(std::path::Path::new("/"))),
            rustdesk_id: platform::rustdesk_id(),
            disk: if self.host.is_some() { None } else { disk_use(if std::path::Path::new("/var/lib/rancher").exists() { "/var/lib/rancher" } else { "/" }) },
            accepts_commands: self.host.is_none() || self.cli.allow_commands,
            exec_results: std::mem::take(&mut *self.exec_out.lock().unwrap()),
            engine: self.engine.as_ref().map(|e| e.report()),
        };
        let r = self.http.post(self.url(&format!("/nodes/{}/heartbeat", st.node_id))).bearer_auth(&st.node_key).json(&hb).send().await?;
        let status = r.status();
        let reply = if status.is_success() { r.json::<HeartbeatReply>().await.ok() } else { None };
        Ok((status, reply))
    }

    /// The owner's options that this computer carries out: packages pf-update may install, and
    /// the laptop's lid and sleep settings. Only a change does anything.
    async fn apply_options(&self, o: pf_proto::NodeOptions) {
        let flag = |name: &str, on: bool| -> bool {
            let p = self.state_dir.join(name);
            let was = p.exists();
            if on && !was {
                let _ = std::fs::write(&p, "off in the farm's Options\n");
            } else if !on && was {
                let _ = std::fs::remove_file(&p);
            }
            was != on
        };
        if self.cli.dry_run {
            return;
        }
        flag("no-auto-packages", !o.auto_packages);
        if !flag("laptop-power-off", !o.laptop_power) {
            return;
        }
        let p = passport::collect();
        if p.form == "laptop" || p.battery {
            let bat = passport::battery_dir();
            if o.laptop_power {
                power::prepare_laptop(&self.sys, bat.as_deref(), power::limit_from_env()).await;
            } else {
                power::release_laptop(&self.sys, bat.as_deref()).await;
            }
        }
    }

    async fn obey(&self, d: Directive) -> Result<()> {
        match d {
            Directive::PromoteToControl { server_url, token, node_name, labels, advertise_url } => {
                apply::promote(&self.sys, &server_url, &token, &node_name, &labels, &advertise_url).await?;
                self.sys.write(&self.control_marker(), "1\n", 0o644)?;
            }
            Directive::Reboot => {
                tracing::warn!("reboot requested by the farm (reinstall)");
                let (cmd, args) = platform::power_command(true);
                self.sys.run(cmd, &args).await?;
            }
            Directive::PowerOff => {
                tracing::warn!("power-off requested by the farm: shutting down");
                if let Some(Ok(b)) = &self.host {
                    if let Err(e) = b.stop(&self.sys, VM_NAME).await {
                        tracing::warn!("stopping the farm VM before power-off: {e:#}");
                    }
                }
                let (cmd, args) = platform::power_command(false);
                self.sys.run(cmd, &args).await?;
            }
            Directive::EnsureVm { spec } => {
                let b = self.backend()?;
                tracing::info!(vm = %spec.name, cpus = spec.cpus, mem_mb = spec.mem_mb, backend = b.name(), "starting the farm VM");
                b.ensure(&self.sys, &spec).await?;
            }
            Directive::StopVm { name } => {
                tracing::info!(vm = %name, "stopping the farm VM: the computer is yours again");
                self.backend()?.stop(&self.sys, &name).await?;
            }
            Directive::RemoveVm { name } => {
                tracing::warn!(vm = %name, "removing the farm VM and its disk");
                self.backend()?.remove(&self.sys, &name).await?;
            }
            Directive::DemoteToWorker { server_url, token, node_name, labels } => {
                apply::demote(&self.sys, &server_url, &token, &node_name, &labels).await?;
                self.sys.remove_file(&self.control_marker())?;
            }
        }
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    let _log_guard = match &cli.log_file {
        Some(path) => {
            let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
            std::fs::create_dir_all(dir)?;
            let file = path.file_name().context("log file name")?;
            let (w, guard) = tracing_appender::non_blocking(tracing_appender::rolling::never(dir, file));
            tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false).with_writer(w).init();
            Some(guard)
        }
        None => {
            // The log goes to stderr: stdout is for answers (--pairing-code, --passport).
            tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
            None
        }
    };
    let state_dir = cli.state_dir.clone().unwrap_or_else(platform::default_state_dir);
    let ca = cli.ca.clone().unwrap_or_else(platform::default_ca);
    // `--os linux` on another OS: act as a Linux node (tests on a Mac).
    let host_mode = cli.host_mode || (platform::os() != "linux" && cli.os.as_deref() != Some("linux"));
    let host = host_mode.then(|| host::Backend::detect(cli.vm_backend.as_deref(), &state_dir));

    if cli.passport {
        let p = match &host {
            Some(b) if platform::os() != "linux" => platform::host_passport(b.as_ref().ok().map(|b| b.name().into())),
            _ => passport::collect(),
        };
        println!("{}", serde_json::to_string_pretty(&p)?);
        return Ok(());
    }
    match cli.cmd {
        Some(Cmd::Pause) => return engine::pause(&state_dir).await,
        Some(Cmd::Resume) => return engine::resume(&state_dir),
        Some(Cmd::Desk(c)) => return desk::run(c),
        None => {}
    }
    let sys = apply::System::new(cli.dry_run, &state_dir.join("dry-run"));
    if cli.pairing_code {
        let key = load_identity(&sys, &state_dir.join("identity.key").to_string_lossy())?;
        let pk = hex::encode(key.verifying_key().to_bytes());
        println!("{}", pairing_code(&pk).unwrap_or_default());
        return Ok(());
    }
    if let Some(Err(why)) = &host {
        tracing::warn!("host mode without a hypervisor: {why}");
    }

    let bases: Vec<String> = cli
        .registry
        .clone()
        .or_else(registry_from_cmdline)
        .context("registry URL not set: use --registry, PF_REGISTRY or pf.registry= on the kernel command line")?
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if bases.is_empty() {
        bail!("empty registry list");
    }
    let mut http = reqwest::Client::builder().timeout(Duration::from_secs(15));
    if bases.iter().any(|b| b.starts_with("https://")) {
        let pem = std::fs::read(&ca).with_context(|| format!("https registry needs the farm CA at {}", ca.display()))?;
        // Trust only the farm CA: a fake registry on the LAN cannot present a valid certificate.
        http = http.tls_built_in_root_certs(false).add_root_certificate(reqwest::Certificate::from_pem(&pem)?);
    } else {
        tracing::warn!("registry over plain http: tokens travel in clear text");
    }
    // Models are big: no overall time limit for fetching them, only for connecting.
    let mut files_http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(60));
    if let Ok(pem) = std::fs::read(&ca) {
        if bases.iter().any(|b| b.starts_with("https://")) {
            files_http = files_http.tls_built_in_root_certs(false).add_root_certificate(reqwest::Certificate::from_pem(&pem)?);
        }
    }
    let files_http = files_http.build()?;
    let http = http.build()?;
    if cli.open_panel {
        return open_panel(&http, &bases, &sys, &state_dir).await;
    }
    let key = load_identity(&sys, &state_dir.join("identity.key").to_string_lossy())?;
    // Shown in the panel next to a pending node: compare before approving.
    let pk = hex::encode(key.verifying_key().to_bytes());
    let code = pairing_code(&pk).unwrap_or_default();
    tracing::info!(fingerprint = %&pk[..12], pairing_code = %code, "node identity: enter this code in the panel to approve");
    // Also on the node's own login screen (monitor or serial console).
    if platform::os() == "linux" && host.is_none() {
        let _ = sys.write(
            "/etc/issue.d/pentaframe.issue",
            &format!("PENTAFRAME: node pairing code / код подтверждения узла: {} {} (key / ключ {})\n\n", &code[..3], &code[3..], &pk[..12]),
            0o644,
        );
    }
    // Laptops: lid closed, no sleep, battery charge limit.
    if platform::os() == "linux" && host.is_none() && !cli.passport {
        let p = passport::collect();
        if (p.form == "laptop" || p.battery) && !state_dir.join("laptop-power-off").exists() {
            power::prepare_laptop(&sys, passport::battery_dir().as_deref(), power::limit_from_env()).await;
        }
    }
    // PF_ENGINE_DIR: where builds and models go (tests run the engine next to a dry-run agent).
    let engine_dir = std::env::var_os("PF_ENGINE_DIR").map(PathBuf::from);
    let engine = (platform::os() == "linux" && host.is_none() && (!cli.dry_run || engine_dir.is_some())).then(|| {
        let root = std::process::Command::new("id").arg("-u").output().map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0").unwrap_or(false);
        let files = engine_dir.clone().unwrap_or_else(|| if root { PathBuf::from("/var/lib/pf-engine") } else { state_dir.join("engine-files") });
        std::sync::Arc::new(engine::EngineCtl::new(files, state_dir.clone(), files_http))
    });
    let agent = Agent {
        engine,
        host,
        state_dir,
        metrics: Mutex::new(platform::Metrics::new()),
        http,
        key,
        bases: Mutex::new((bases, 0)),
        cli,
        sys,
        exec_out: Default::default(),
        fast_until: Mutex::new(None),
    };

    if agent.cli.bootstrap_control {
        agent.sys.write(&agent.control_marker(), "1\n", 0o644)?;
        tracing::info!("marked as bootstrap control node");
    }

    let mut backoff = 2u64;
    loop {
        let st = match agent.join().await {
            Ok(st) => {
                backoff = 2;
                st
            }
            Err(e) => {
                if e.to_string().contains("retired") {
                    return Err(e);
                }
                if e.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_connect() || r.is_timeout()) {
                    agent.rotate();
                }
                tracing::error!("join failed: {e:#}; retrying in {backoff}s");
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(60);
                continue;
            }
        };

        // Heartbeat loop; leave it only to rejoin.
        let mut sent = 0u64;
        loop {
            match agent.heartbeat(&st).await {
                Ok((s, reply)) if s.is_success() => {
                    if let Some(reply) = reply {
                        agent.update_bases(&reply.registries);
                        if let (Some(on), true, true) = (reply.net_tune, agent.host.is_none(), cfg!(target_os = "linux")) {
                            net::apply(&agent.sys, on).await;
                        }
                        if let (Some(want), true) = (&reply.usb_share, agent.host.is_none()) {
                            if let Err(e) = usb::reconcile(&agent.sys, want, &usb::list()).await {
                                tracing::warn!("USB sharing: {e:#}");
                            }
                        }
                        if let (Some(want), true) = (&reply.usb_share, agent.windows_host()) {
                            if let Err(e) = usb::reconcile_windows(&agent.sys, want).await {
                                tracing::warn!("USB sharing (usbipd-win): {e:#}");
                            }
                        }
                        if let (Some(want), true, true) = (&reply.gateways, agent.host.is_none(), cfg!(target_os = "linux")) {
                            links::reconcile(&agent.sys, want, &links::list()).await;
                        }
                        if let (Some(a), true) = (&reply.usb_attach, agent.host.is_none()) {
                            if let Err(e) = usb::attach_from(&agent.sys, &a.host, &a.busids).await {
                                tracing::warn!("USB from the host: {e:#}");
                            }
                        }
                        if let (Some(o), true, true) = (reply.options, agent.host.is_none(), cfg!(target_os = "linux")) {
                            agent.apply_options(o).await;
                        }
                        if let (Some(want), Some(e)) = (reply.engine.clone(), agent.engine.clone()) {
                            let (base, key) = (agent.base(), st.node_key.clone());
                            tokio::spawn(async move { e.reconcile(want, base, key).await });
                        }
                        for x in reply.exec {
                            *agent.fast_until.lock().unwrap() = Some(std::time::Instant::now() + Duration::from_secs(150));
                            let out = agent.exec_out.clone();
                            let allowed = agent.host.is_none() || agent.cli.allow_commands;
                            let (base, ca) = (agent.base(), agent.cli.ca.clone().unwrap_or_else(platform::default_ca));
                            tracing::info!(id = %x.id, command = %x.command, "running a command from the farm");
                            tokio::spawn(async move {
                                let (code, output) = if allowed {
                                    run_command(&x.command, &base, &ca).await
                                } else {
                                    (-1, "commands from the farm are switched off here".into())
                                };
                                out.lock().unwrap().push(ExecResult { id: x.id, code, output });
                            });
                        }
                        if let Some(d) = reply.directive {
                            if let Err(e) = agent.obey(d).await {
                                tracing::error!("directive failed: {e:#}; will retry on next heartbeat");
                            }
                        }
                    }
                }
                Ok((StatusCode::GONE, _)) => {
                    if let Some(Ok(b)) = &agent.host {
                        // Removed from the farm: leave nothing of it on the owner's computer.
                        if let Err(e) = b.remove(&agent.sys, VM_NAME).await {
                            tracing::warn!("removing the farm VM: {e:#}");
                        }
                    }
                    bail!("node retired by admin; stopping")
                }
                Ok((StatusCode::UNAUTHORIZED | StatusCode::NOT_FOUND, _)) => {
                    tracing::warn!("registry no longer knows this node key; rejoining");
                    break;
                }
                Ok((s, _)) => tracing::warn!(status = %s, "heartbeat rejected"),
                Err(e) => {
                    tracing::warn!("heartbeat failed: {e:#}");
                    agent.rotate();
                }
            }
            sent += 1;
            if agent.cli.once || (agent.cli.heartbeats > 0 && sent >= agent.cli.heartbeats) {
                tracing::info!(heartbeats = sent, "test mode: exiting");
                return Ok(());
            }
            let fast = agent.fast_until.lock().unwrap().is_some_and(|t| std::time::Instant::now() < t);
            tokio::time::sleep(Duration::from_secs(if fast { 2 } else { st.heartbeat_secs })).await;
        }
    }
}
