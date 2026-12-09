//! Shared types between `pf-agent` (on every node) and `pf-registry` (on the control node).
//!
//! Join flow:
//! 1. agent -> `POST /api/v1/nodes/register` with a [`Passport`]   -> [`RegisterResponse`]
//! 2. agent -> `GET  /api/v1/nodes/{id}/ticket?machine_id=..`        -> [`TicketResponse`]
//!    (waits while the node is `pending`; gets a one-time ticket once approved)
//! 3. agent -> `POST /api/v1/join/redeem` with a [`RedeemRequest`]   -> [`JoinConfig`]
//! 4. agent applies hostname, address, k3s config, starts k3s agent
//! 5. agent -> `POST /api/v1/nodes/{id}/heartbeat` every N seconds (Bearer node_key)

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const API_VERSION: &str = "v1";

/// Hardware passport a node sends when it boots.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Passport {
    /// Stable identity: DMI product UUID, falling back to the first MAC address.
    pub machine_id: String,
    pub vendor: String,
    pub model: String,
    pub cpu_model: String,
    /// Logical CPUs (threads).
    pub cpu_threads: u32,
    pub ram_mb: u64,
    pub disks: Vec<Disk>,
    pub nics: Vec<Nic>,
    pub agent_version: String,
    /// Node identity: Ed25519 public key (hex). Kept on the node's disk; a new
    /// key for a known machine means a reinstall or an impostor, so the node
    /// goes back to `pending` and must be approved again.
    #[serde(default)]
    pub public_key: Option<String>,
    /// Debian is installed on the node's disk (it boots locally, not into RAM).
    #[serde(default)]
    pub installed: bool,
    /// Operating system: "linux", "windows", "macos", "freebsd".
    /// Anything but Linux joins as a **host**: it cannot run k3s itself, so the
    /// farm runs a small Debian VM on it (see [`Directive::EnsureVm`]).
    #[serde(default = "linux")]
    pub os: String,
    #[serde(default)]
    pub os_version: String,
    /// Hypervisor the host can use: "hyperv", "lima", "bhyve" (None: not found).
    #[serde(default)]
    pub vm_backend: Option<String>,
    /// USB devices plugged into the node (updated with heartbeats).
    #[serde(default)]
    pub usb: Vec<UsbDevice>,
    /// What kind of machine: "laptop", "desktop", "server", "sbc" (Raspberry Pi
    /// and other boards), "vm", or "" when unknown.
    #[serde(default)]
    pub form: String,
    /// CPU architecture: "x86_64", "aarch64".
    #[serde(default)]
    pub arch: String,
    /// Channels devices can reach the farm through (updated with heartbeats).
    #[serde(default)]
    pub links: Vec<Link>,
    /// Graphics/compute cards: "nvidia", "amd", "intel" (one entry per card).
    #[serde(default)]
    pub gpus: Vec<String>,
    /// Has a battery (laptops): it rides through power cuts like a UPS.
    #[serde(default)]
    pub battery: bool,
    /// GPU makers whose card is usable by containers now (driver and runtime
    /// installed): "nvidia", "amd", "intel". Updated with heartbeats.
    #[serde(default)]
    pub gpus_ready: Vec<String>,
    /// RustDesk ID when the RustDesk client is installed: connect by ID through any NAT.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rustdesk_id: String,
    /// CPU features that decide which engine build runs fast here: "avx2", "avx512f", "fma",
    /// "f16c", "neon".
    #[serde(default)]
    pub cpu_features: Vec<String>,
    /// Memory of the graphics cards, MB (NVIDIA through nvidia-smi; 0: none or unknown).
    #[serde(default)]
    pub vram_mb: u64,
}

/// A USB device that can be shared over the network (USB/IP).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsbDevice {
    /// Kernel bus id, e.g. "1-2" or "3-1.4": what `usbip attach -b` takes.
    pub busid: String,
    /// "0781:5583"
    pub id: String,
    pub name: String,
}

/// A channel a device can reach the farm through, ending on this computer:
/// "usb-net" (a board or phone as a USB network card), "thunderbolt", "bluetooth-pan",
/// "bluetooth" (an adapter that can serve PAN), "serial" (UART/RS-232/RS-485 adapter),
/// "can", "jtag" (a JTAG/SWD probe), "pcie" (an accelerator or FPGA card inside).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Link {
    pub kind: String,
    /// Interface, port or bus id: "usb0", "ttyUSB0", "can0", "1-1.3", "0000:03:00.0".
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub driver: String,
}

/// The farm computer becomes the gateway of a device on one of its links.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Gateway {
    pub kind: String,
    pub id: String,
    /// "10.79.N.0/29": the computer takes .1, the device gets .2 (DHCP or PPP).
    #[serde(default)]
    pub subnet: String,
    /// The device may reach the internet too.
    #[serde(default)]
    pub internet: bool,
    /// The device may reach the farm's own networks (off: only `allow`, the farm's micro-agent port).
    #[serde(default)]
    pub farm: bool,
    /// Isolated devices reach only these "ip:port" (the farm's control computers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
    /// Serial baud rate or CAN bitrate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
    /// JTAG: the target chip's OpenOCD config, e.g. "stm32f1x".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
}

/// Link ids are interface or device names and command arguments.
pub fn valid_link_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '_'))
}

/// Bus ids are path components and command arguments: digits, '-' and '.' only.
pub fn valid_busid(b: &str) -> bool {
    !b.is_empty() && b.len() <= 32 && b.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '.')
}

fn linux() -> String {
    "linux".into()
}

/// Second factor for approving a node: a 6-digit code derived from its identity
/// key. The node shows it on its own screen/console; the admin types it in the
/// panel. Approving a node you cannot physically see is then impossible, and an
/// impostor's key yields a different code.
pub fn pairing_code(public_key_hex: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    let raw = hex::decode(public_key_hex).ok()?;
    let h = Sha256::digest([b"pf-pairing:".as_slice(), &raw].concat());
    let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000;
    Some(format!("{n:06}"))
}

/// Messages a node signs with its identity key.
pub fn ticket_message(node_id: &str, ts: u64) -> String {
    format!("pf-ticket:{node_id}:{ts}")
}
pub fn redeem_message(node_id: &str, ticket: &str) -> String {
    format!("pf-redeem:{node_id}:{ticket}")
}

impl Passport {
    /// A computer with another OS that hosts a farm VM instead of running k3s.
    pub fn is_host(&self) -> bool {
        self.os != "linux"
    }
    pub fn ram_gb(&self) -> u64 {
        (self.ram_mb + 512) / 1024
    }
    pub fn disk_total_gb(&self) -> u64 {
        self.disks.iter().map(|d| d.size_gb).sum()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Disk {
    pub name: String,
    pub size_gb: u64,
    pub rotational: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Nic {
    pub name: String,
    pub mac: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NodeStatus {
    /// Registered, waiting for an admin to approve it (strict mode).
    Pending,
    /// Approved, may request a join ticket.
    Approved,
    /// Joined the cluster and sending heartbeats.
    Active,
    /// Heartbeats stopped.
    Offline,
    /// Removed from the farm; never gets a ticket again.
    Retired,
}

impl NodeStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            NodeStatus::Pending => "pending",
            NodeStatus::Approved => "approved",
            NodeStatus::Active => "active",
            NodeStatus::Offline => "offline",
            NodeStatus::Retired => "retired",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => NodeStatus::Pending,
            "approved" => NodeStatus::Approved,
            "active" => NodeStatus::Active,
            "offline" => NodeStatus::Offline,
            "retired" => NodeStatus::Retired,
            _ => return None,
        })
    }
    /// Whether a node in this status may receive a join ticket.
    pub fn may_join(&self) -> bool {
        matches!(self, NodeStatus::Approved | NodeStatus::Active | NodeStatus::Offline)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterResponse {
    pub node_id: String,
    pub name: String,
    pub status: NodeStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketResponse {
    pub status: NodeStatus,
    /// One-time join ticket, present only when the node may join.
    pub ticket: Option<String>,
    /// Unix seconds.
    pub expires_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedeemRequest {
    pub node_id: String,
    pub ticket: String,
    /// Ed25519 signature (hex) of [`redeem_message`] by the node's identity key.
    #[serde(default)]
    pub signature: String,
    /// Node already runs as a control node (the first, bootstrapped one).
    #[serde(default)]
    pub control: bool,
}

/// Everything a node needs to become a working cluster member.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinConfig {
    pub node_id: String,
    pub hostname: String,
    /// Static address from the registry pool; `None` means keep DHCP.
    pub address: Option<AddressAssignment>,
    pub role: String,
    /// Kubernetes node labels (resources, model, role).
    pub labels: BTreeMap<String, String>,
    pub k3s: K3sJoin,
    /// Secret the node uses to authenticate its heartbeats.
    pub node_key: String,
    pub heartbeat_secs: u64,
    /// All registry endpoints (every control node). The agent fails over between them.
    #[serde(default)]
    pub registries: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddressAssignment {
    /// e.g. "192.168.1.101/24"
    pub address_cidr: String,
    pub gateway: String,
    pub dns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct K3sJoin {
    pub server_url: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Heartbeat {
    pub load1: f64,
    pub mem_available_mb: u64,
    pub uptime_secs: u64,
    /// True when this node currently runs as a control node (k3s server + registry).
    #[serde(default)]
    pub control: bool,
    /// Hottest CPU/board sensor, °C.
    #[serde(default)]
    pub temp_c: Option<f64>,
    /// Hosts only: state of the farm VM.
    #[serde(default)]
    pub vm: Option<VmReport>,
    /// USB devices plugged in now (Linux nodes).
    #[serde(default)]
    pub usb: Option<Vec<UsbDevice>>,
    /// Channels for devices on this computer now (Linux nodes).
    #[serde(default)]
    pub links: Option<Vec<Link>>,
    /// Laptops: charge and whether mains power is there.
    #[serde(default)]
    pub battery: Option<Battery>,
    /// Linux nodes: GPU makers ready for containers.
    #[serde(default)]
    pub gpus_ready: Option<Vec<String>>,
    /// RustDesk ID of this computer, if RustDesk is installed.
    #[serde(default)]
    pub rustdesk_id: Option<String>,
    /// Space of the disk the farm keeps its programs and data on.
    #[serde(default)]
    pub disk: Option<DiskUse>,
    /// The owner allowed the farm to run commands on this computer (hosts: off by default).
    #[serde(default)]
    pub accepts_commands: bool,
    /// Results of commands the farm asked this computer to run.
    #[serde(default)]
    pub exec_results: Vec<ExecResult>,
    /// The inference engine on this computer (None: an old agent).
    #[serde(default)]
    pub engine: Option<EngineReport>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct DiskUse {
    pub total_mb: u64,
    pub free_mb: u64,
}

impl DiskUse {
    pub fn used_percent(&self) -> u64 {
        (self.total_mb.saturating_sub(self.free_mb) * 100).checked_div(self.total_mb).unwrap_or(0)
    }
}

/// Space on the filesystem holding `path` (via `df`; Unix only).
pub fn disk_use(path: &str) -> Option<DiskUse> {
    if cfg!(windows) {
        return None;
    }
    let out = std::process::Command::new("df").args(["-Pk", path]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let f: Vec<&str> = text.lines().nth(1)?.split_whitespace().collect();
    let total: u64 = f.get(1)?.parse().ok()?;
    let free: u64 = f.get(3)?.parse().ok()?;
    Some(DiskUse { total_mb: total / 1024, free_mb: free / 1024 })
}

/// A command for a computer that is not a k3s node (Windows, macOS hosts), run by its agent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExecRequest {
    pub id: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExecResult {
    pub id: String,
    pub code: i32,
    pub output: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Battery {
    pub percent: u8,
    /// Mains power is connected (charging, full or held at the charge limit).
    pub on_ac: bool,
}

/// What a host reports about its farm VM.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VmReport {
    pub state: VmState,
    /// Hypervisor in use, or why it cannot run ("Hyper-V is not enabled").
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum VmState {
    /// Not created yet (or removed).
    Absent,
    Stopped,
    Running,
    /// The hypervisor is missing or failed; see `detail`.
    Error,
}

/// What the admin wants a host computer to be.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum HostRole {
    /// Only listed; the computer stays fully the owner's.
    #[default]
    None,
    /// Its VM joins as a worker and obeys the control nodes.
    Worker,
    /// Its VM becomes a control node (k3s server + registry replica).
    Control,
}

impl HostRole {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "none" => HostRole::None,
            "worker" => HostRole::Worker,
            "control" => HostRole::Control,
            _ => return None,
        })
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            HostRole::None => "none",
            HostRole::Worker => "worker",
            HostRole::Control => "control",
        }
    }
}

/// Size and identity of a host's farm VM.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VmSpec {
    pub name: String,
    pub cpus: u32,
    pub mem_mb: u64,
    pub disk_gb: u64,
    /// Fixed MAC: the farm recognises the VM by it and links it to its host.
    pub mac: String,
    /// Hypervisors that cannot boot over the network (Lima) run this
    /// installer inside a stock Debian VM instead.
    #[serde(default)]
    pub join_url: Option<String>,
}

/// Locally administered MAC for a host's VM: 02:50:46 ("PF") + 3 bytes of the host id.
pub fn vm_mac(host_node_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("pf-vm:{host_node_id}").as_bytes());
    format!("02:50:46:{:02x}:{:02x}:{:02x}", h[0], h[1], h[2])
}

/// Default VM size: half the host's threads and memory, so the computer stays usable.
/// None when the host is too small to give a VM 2 GB and keep 2 GB itself.
pub fn vm_size(p: &Passport) -> Option<(u32, u64)> {
    if p.ram_mb < 4000 {
        return None;
    }
    let cpus = (p.cpu_threads / 2).max(1);
    let mem = (p.ram_mb / 2 / 512 * 512).max(2048);
    Some((cpus, mem))
}

/// Registry's answer to a heartbeat: current registry list and, if the admin
/// changed the node's control role, what to do.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeartbeatReply {
    pub directive: Option<Directive>,
    #[serde(default)]
    pub registries: Vec<String>,
    /// Bus ids of USB devices this node shares over the network (USB/IP);
    /// everything else is unshared. None: an old registry, leave USB alone.
    #[serde(default)]
    pub usb_share: Option<Vec<String>>,
    /// Commands to run now (hosts that accept commands).
    #[serde(default)]
    pub exec: Vec<ExecRequest>,
    /// TCP/IP tuned for the farm (Options → net_tune). None: an old registry, leave it alone.
    #[serde(default)]
    pub net_tune: Option<bool>,
    /// A farm VM: the USB devices its own host shares (usbipd-win), to attach here.
    #[serde(default)]
    pub usb_attach: Option<UsbAttach>,
    /// Links this computer is the gateway of; everything else is let go. None: leave them alone.
    #[serde(default)]
    pub gateways: Option<Vec<Gateway>>,
    /// The inference engine this computer should run (run: false stops it). None: an old
    /// registry, leave the engine alone.
    #[serde(default)]
    pub engine: Option<EngineWant>,
    /// The owner's switches that act on each computer (None: an old registry, leave all as is).
    #[serde(default)]
    pub options: Option<NodeOptions>,
}

/// Options of the farm that each computer carries out itself.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct NodeOptions {
    /// Install the small programs the farm needs (python3, pdftotext) in the background.
    pub auto_packages: bool,
    /// Laptops: no sleep with the lid closed, the charge limit; off gives the laptop its own
    /// sleep settings back.
    pub laptop_power: bool,
}

/// A file the computer fetches from its farm (never from the internet), checked by SHA-256.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct EngineFile {
    /// Name in the farm's store; fetched at GET /api/v1/engines/files/{name} with the node key.
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

/// What the farm wants of a computer's engine.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct EngineWant {
    /// false: stop the engine and free its memory.
    pub run: bool,
    /// "llama.cpp".
    #[serde(default)]
    pub engine: String,
    /// The engine's build (a tar.gz with its programs) and the model (GGUF).
    #[serde(default)]
    pub binary: Option<EngineFile>,
    #[serde(default)]
    pub model: Option<EngineFile>,
    /// The model's name for clients (OpenAI "model"), e.g. "qwen3-0.6b".
    #[serde(default)]
    pub model_name: String,
    /// TCP port the engine listens on.
    #[serde(default)]
    pub port: u16,
    /// The engine's own key: only the farm's gateway knows it.
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub ctx: u32,
    #[serde(default)]
    pub parallel: u32,
    #[serde(default)]
    pub threads: u32,
    /// The most memory the engine may take, MB (0: no limit).
    #[serde(default)]
    pub memory_max_mb: u64,
    /// Addresses allowed to reach the engine's port (the farm's computers); everyone else is
    /// dropped by the firewall.
    #[serde(default)]
    pub allow: Vec<String>,
    /// Shard mode (one model over several computers): "" alone, "head" (serves the model with
    /// the workers' memory), "worker" (holds a part, driven by the head only).
    #[serde(default)]
    pub role: String,
    /// The head: its workers' addresses (host:port), in the group's order.
    #[serde(default)]
    pub rpc_workers: Vec<String>,
    /// A worker: its port; the head alone may reach it (`allow`).
    #[serde(default)]
    pub rpc_port: u16,
    /// A worker without the farm's encrypted network: the address to listen on.
    #[serde(default)]
    pub bind: String,
    /// pf-pipe: this computer's layers, `part:I:W0,W1,…` (part I of the layers split by the
    /// group's weights) or `A..B`.
    #[serde(default)]
    pub layers: String,
    /// pf-pipe: the group's key, which the head proves to its workers.
    #[serde(default)]
    pub group_key: String,
}

/// What a computer's engine is doing now.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct EngineReport {
    /// "off", "paused", "preparing", "starting", "ready", "error".
    pub state: String,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub model_name: String,
    /// SHA-256 of the model it runs (the farm checks it is the one it sent).
    #[serde(default)]
    pub model_sha256: String,
    #[serde(default)]
    pub port: u16,
    /// "cpu-avx2", "cpu", "cuda", "vulkan"...
    #[serde(default)]
    pub backend: String,
    /// Generation speed measured by the engine, tokens/s (0: not yet).
    #[serde(default)]
    pub tokens_per_sec: f64,
    /// Requests it works on now.
    #[serde(default)]
    pub busy: u32,
    /// Memory the engine process takes, MB.
    #[serde(default)]
    pub rss_mb: u64,
    /// The firewall closes the port to everyone but the farm.
    #[serde(default)]
    pub firewall: bool,
    /// Paused on this computer by its owner (pf-agent pause).
    #[serde(default)]
    pub paused_here: bool,
    /// "", "head", "worker" (shard mode).
    #[serde(default)]
    pub role: String,
    /// This computer's address on the farm's encrypted network (WireGuard, flannel-wg), if any.
    #[serde(default)]
    pub overlay_ip: String,
    /// A worker: the address and port it listens on.
    #[serde(default)]
    pub listen: String,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct UsbAttach {
    /// The host's address.
    pub host: String,
    pub busids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Directive {
    /// Become a control node: k3s server joining the existing control plane,
    /// plus a pf-registry replica that takes part in leader election.
    PromoteToControl {
        server_url: String,
        token: String,
        node_name: String,
        labels: BTreeMap<String, String>,
        /// URL this node's registry advertises to others, e.g. http://192.168.1.101:7700
        advertise_url: String,
    },
    /// Power the node off (its workloads were already moved away). Wake-on-LAN brings it back.
    PowerOff,
    /// Reboot (used for a reinstall: the next network boot installs it again).
    Reboot,
    /// Step down to a worker: stop registry and k3s server, rejoin as k3s agent.
    DemoteToWorker { server_url: String, token: String, node_name: String, labels: BTreeMap<String, String> },
    /// Hosts: create the farm VM if needed and keep it running.
    EnsureVm { spec: VmSpec },
    /// Hosts: shut the farm VM down (kept on disk; the computer is the owner's again).
    StopVm { name: String },
    /// Hosts: delete the farm VM and its disk.
    RemoveVm { name: String },
}

/// Control role, from what the admin wants and what the node reports.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ControlState {
    /// Ordinary worker.
    None,
    /// Admin asked for promotion, node not yet a control node.
    Promoting,
    /// Control node.
    Control,
    /// Admin asked for demotion, node still a control node.
    Demoting,
}

impl ControlState {
    pub fn from_flags(desired: bool, actual: bool) -> Self {
        match (desired, actual) {
            (true, true) => ControlState::Control,
            (true, false) => ControlState::Promoting,
            (false, true) => ControlState::Demoting,
            (false, false) => ControlState::None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaderInfo {
    pub ha: bool,
    pub self_id: String,
    pub is_leader: bool,
    pub leader_id: Option<String>,
    pub leader_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeInfo {
    pub node_id: String,
    pub name: String,
    pub status: NodeStatus,
    pub role: Option<String>,
    pub address: Option<String>,
    pub last_seen: Option<u64>,
    /// From the latest heartbeat.
    pub load1: Option<f64>,
    pub mem_available_mb: Option<u64>,
    pub control: ControlState,
    pub temp_c: Option<f64>,
    /// Powered off on purpose; wake it with Wake-on-LAN.
    pub asleep: bool,
    pub passport: Passport,
    /// Hosts (Windows, macOS, FreeBSD…): chosen role and VM state.
    #[serde(default)]
    pub host: Option<HostView>,
    /// VM nodes: name of the host computer they run on.
    #[serde(default)]
    pub parent: Option<String>,
    /// Address the node's heartbeats come from.
    #[serde(default)]
    pub ip: Option<String>,
    /// Bus ids of its USB devices shared over the network.
    #[serde(default)]
    pub usb_shared: Vec<String>,
    /// Laptops: latest battery report.
    #[serde(default)]
    pub battery: Option<Battery>,
    /// Latest report of the farm's disk on this computer.
    #[serde(default)]
    pub disk: Option<DiskUse>,
    /// Takes commands from the farm (hosts only when their owner allowed it).
    #[serde(default)]
    pub accepts_commands: bool,
    /// The short name its owner gave it (used as @name), empty if none.
    #[serde(default)]
    pub label: String,
    /// Its own level of the 2FA code in Telegram ("off", "risky", "all"); empty: the farm's.
    #[serde(default)]
    pub tg_2fa: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostView {
    pub role: HostRole,
    pub vm: Option<VmReport>,
    pub vm_mac: String,
    /// Name of the farm node the VM became.
    pub vm_node: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_passport_is_linux() {
        let j = r#"{"machine_id":"m","vendor":"","model":"","cpu_model":"","cpu_threads":4,
                   "ram_mb":8000,"disks":[],"nics":[],"agent_version":"0"}"#;
        let p: Passport = serde_json::from_str(j).unwrap();
        assert_eq!(p.os, "linux");
        assert!(!p.is_host());
    }

    #[test]
    fn vm_mac_is_local_and_stable() {
        let a = vm_mac("abc");
        assert!(a.starts_with("02:50:46:"));
        assert_eq!(a.len(), 17);
        assert_eq!(a, vm_mac("abc"));
        assert_ne!(a, vm_mac("abd"));
    }

    #[test]
    fn vm_size_halves() {
        let mut p: Passport = serde_json::from_str(
            r#"{"machine_id":"m","vendor":"","model":"","cpu_model":"",
            "cpu_threads":8,"ram_mb":16000,"disks":[],"nics":[],"agent_version":"0"}"#,
        )
        .unwrap();
        assert_eq!(vm_size(&p), Some((4, 7680)));
        p.ram_mb = 3000;
        assert_eq!(vm_size(&p), None);
    }

    #[test]
    fn directive_json() {
        let d = Directive::StopVm { name: "pf-node".into() };
        assert_eq!(serde_json::to_string(&d).unwrap(), r#"{"action":"stop_vm","name":"pf-node"}"#);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}
