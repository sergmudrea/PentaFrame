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
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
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
}

/// Registry's answer to a heartbeat: current registry list and, if the admin
/// changed the node's control role, what to do.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeartbeatReply {
    pub directive: Option<Directive>,
    #[serde(default)]
    pub registries: Vec<String>,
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
    DemoteToWorker {
        server_url: String,
        token: String,
        node_name: String,
        labels: BTreeMap<String, String>,
    },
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}
