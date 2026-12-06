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
    pub passport: Passport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}
