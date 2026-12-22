//! Settings changed from the panel at runtime (not in registry.toml):
//! approval mode, external devices (NAS, printers, cameras, any LAN device),
//! shared storage on an external NAS, and the user's own apps.
//!
//! Stored in the local database and replicated to every control node together
//! with the node table (state secret), so a new leader keeps them.

use crate::config::ApprovalMode;
use crate::orchestrator::{valid_k8s_name, App, Storage};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const EXT_NS: &str = "pf-ext";

/// What the farm does by itself; each one switched in the panel's Options.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FarmOptions {
    /// Idle worker computers power off and wake by Wake-on-LAN when work comes (off by default).
    #[serde(default)]
    pub autosleep: bool,
    /// Minutes with nothing to do before a worker sleeps.
    #[serde(default = "thirty")]
    pub sleep_after_min: u32,
    /// An app that fits nowhere installs with small reservations instead of waiting.
    #[serde(default = "yes")]
    pub auto_lite: bool,
    /// Big computations are split over every computer by default (Compute, the AI, /split).
    #[serde(default = "yes")]
    pub split_by_default: bool,
    /// Looking for devices on the network (cameras, NAS, printers…): off until the owner
    /// confirms the network is theirs or they have permission. A new field name, so a
    /// value saved by earlier versions (on by default) does not turn it on.
    #[serde(default)]
    pub discover_allowed: bool,
    /// When the owner allowed it (unix seconds) and through what (panel, telegram, console).
    #[serde(default)]
    pub discover_allowed_at: u64,
    #[serde(default)]
    pub discover_allowed_via: String,
    /// The farm picks the computer for an app; off: every install names its computer.
    #[serde(default = "yes")]
    pub auto_place: bool,
    /// Apps move to another computer when theirs fails; off: an app stays on the computer it was installed on.
    #[serde(default = "yes")]
    pub auto_move: bool,
    /// A new computer that boots from the network installs the farm system on its disk by itself;
    /// off: it boots from its own disk until "Reinstall" is pressed for it.
    #[serde(default = "yes")]
    pub auto_install: bool,
    /// "apt install x" from the console gets -y (no question that would hang).
    #[serde(default = "yes")]
    pub auto_yes: bool,
    /// The AI takes tasks (chat, Telegram, schedules, the chat API); off: commands only.
    #[serde(default = "yes")]
    pub ai_tasks: bool,
    /// Languages the AI translated are topped up by the AI after updates.
    #[serde(default = "yes")]
    pub lang_topup: bool,
    /// Ask api.maclookup.app who made a found device (only the MAC's vendor part leaves the farm).
    #[serde(default)]
    pub mac_lookup: bool,
    /// Virtual machines on farm computers (/vm).
    #[serde(default = "yes")]
    pub vms: bool,
    /// TCP/IP tuned for the farm's own network on every Linux computer (BBR, fq, bigger buffers).
    #[serde(default = "yes")]
    pub net_tune: bool,
    /// The farm writes by itself about trouble (a computer gone, an app crashing, a certificate
    /// ending, no room, an update's result) to Telegram and e-mail; off: only the logs keep it.
    #[serde(default = "yes")]
    pub alerts: bool,
    /// The farm brings the small programs it needs (python3 for the pool, pdftotext for jobs)
    /// in the background; off: nothing is installed unless asked.
    #[serde(default = "yes")]
    pub auto_packages: bool,
    /// Laptops of the farm do not sleep with the lid closed and keep the charge limit; off:
    /// their own sleep settings come back.
    #[serde(default = "yes")]
    pub laptop_power: bool,
    /// Another control computer takes over by itself when the main one is gone; off: it waits
    /// for the main one (or for the owner).
    #[serde(default = "yes")]
    pub auto_failover: bool,
    /// The task planner (/do) starts a plan without waiting for the owner's yes; a risky plan
    /// always waits.
    #[serde(default)]
    pub plan_autorun: bool,
}

/// Every automatic action with its switch: (key, Russian, English).
pub const AUTOMATIONS: &[(&str, &str, &str)] = &[
    ("ai_tasks", "ИИ берёт задачи", "The AI takes tasks"),
    ("auto_place", "Ферма сама выбирает компьютер для приложения", "The farm picks the computer for an app"),
    ("auto_move", "Приложения переезжают с упавшего компьютера", "Apps move off a failed computer"),
    ("split_by_default", "Делить вычисления по всем компьютерам", "Split computations over every computer"),
    ("auto_lite", "Облегчённая установка, если не хватает памяти", "Light install when memory is short"),
    ("auto_install", "Новые компьютеры ставят систему сами (загрузка по сети)", "New computers install the system by themselves (network boot)"),
    ("auto_yes", "Добавлять -y к установке пакетов", "Add -y to package installs"),
    ("autosleep", "Автосон рабочих компьютеров", "Autosleep for worker computers"),
    ("lang_topup", "ИИ доводит свои переводы после обновлений", "The AI tops up its translations after updates"),
    ("mac_lookup", "Узнавать производителя устройства по MAC (maclookup.app)", "Look up a device's maker by its MAC (maclookup.app)"),
    ("vms", "Виртуальные машины на компьютерах фермы (/vm)", "Virtual machines on farm computers (/vm)"),
    ("net_tune", "Быстрая сеть между компьютерами фермы (TCP: BBR, большие буферы)", "Fast network between farm computers (TCP: BBR, bigger buffers)"),
    ("alerts", "Ферма сама пишет о проблемах (Telegram, почта)", "The farm writes about trouble by itself (Telegram, e-mail)"),
    ("auto_packages", "Ферма сама ставит нужные ей программы (python3, pdftotext)", "The farm installs the small programs it needs (python3, pdftotext)"),
    ("laptop_power", "Ноутбуки фермы не засыпают с закрытой крышкой", "The farm's laptops do not sleep with the lid closed"),
    ("auto_failover", "Другой главный компьютер сам берёт управление при отказе", "Another control computer takes over by itself on failure"),
    ("plan_autorun", "Запускать план без подтверждения (рискованное — всегда с одобрением)", "Run a plan without confirmation (risky ones always ask)"),
];

impl FarmOptions {
    pub fn get(&self, key: &str) -> Option<bool> {
        Some(match key {
            "ai_tasks" => self.ai_tasks,
            "auto_place" => self.auto_place,
            "auto_move" => self.auto_move,
            "split_by_default" => self.split_by_default,
            "auto_lite" => self.auto_lite,
            "auto_install" => self.auto_install,
            "auto_yes" => self.auto_yes,
            "autosleep" => self.autosleep,
            "lang_topup" => self.lang_topup,
            "mac_lookup" => self.mac_lookup,
            "vms" => self.vms,
            "net_tune" => self.net_tune,
            "alerts" => self.alerts,
            "auto_packages" => self.auto_packages,
            "laptop_power" => self.laptop_power,
            "auto_failover" => self.auto_failover,
            "plan_autorun" => self.plan_autorun,
            _ => return None,
        })
    }

    pub fn set(&mut self, key: &str, v: bool) -> bool {
        let f = match key {
            "ai_tasks" => &mut self.ai_tasks,
            "auto_place" => &mut self.auto_place,
            "auto_move" => &mut self.auto_move,
            "split_by_default" => &mut self.split_by_default,
            "auto_lite" => &mut self.auto_lite,
            "auto_install" => &mut self.auto_install,
            "auto_yes" => &mut self.auto_yes,
            "autosleep" => &mut self.autosleep,
            "lang_topup" => &mut self.lang_topup,
            "mac_lookup" => &mut self.mac_lookup,
            "vms" => &mut self.vms,
            "net_tune" => &mut self.net_tune,
            "alerts" => &mut self.alerts,
            "auto_packages" => &mut self.auto_packages,
            "laptop_power" => &mut self.laptop_power,
            "auto_failover" => &mut self.auto_failover,
            "plan_autorun" => &mut self.plan_autorun,
            _ => return false,
        };
        *f = v;
        true
    }
}

fn risky() -> String {
    "risky".into()
}
fn thirty() -> u32 {
    30
}
fn yes() -> bool {
    true
}

impl Default for FarmOptions {
    fn default() -> Self {
        Self {
            autosleep: false,
            sleep_after_min: 30,
            auto_lite: true,
            split_by_default: true,
            discover_allowed: false,
            discover_allowed_at: 0,
            discover_allowed_via: String::new(),
            auto_place: true,
            auto_move: true,
            auto_install: true,
            auto_yes: true,
            ai_tasks: true,
            lang_topup: true,
            mac_lookup: false,
            vms: true,
            net_tune: true,
            alerts: true,
            auto_packages: true,
            laptop_power: true,
            auto_failover: true,
            plan_autorun: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Settings {
    /// Two-factor login turned on in the panel (base32); admin.totp_secret in registry.toml wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_secret: Option<String>,
    /// Outside VPNs the farm goes out through (the farm point, the pentest point).
    #[serde(default)]
    pub vpn: crate::vpn::VpnSettings,
    /// The way in from anywhere (Tailscale, Headscale, Cloudflare Tunnel).
    #[serde(default)]
    pub tunnel: crate::tunnel::TunnelSettings,
    /// The way in over VLESS through the owner's VPS (and the devices that may use it).
    #[serde(default)]
    pub entry: crate::entry::EntrySettings,
    /// The people of the home: profiles with a PIN, their apps and AI chat (/me).
    #[serde(default)]
    pub family: crate::family::FamilySettings,
    /// People who run the farm with the owner: admin, operator, viewer (own password and 2FA).
    #[serde(default)]
    pub accounts: Vec<crate::accounts::Account>,
    /// Sign-in with the company's accounts (OpenID Connect) and who gets in as what.
    #[serde(default)]
    pub sso: crate::sso::SsoSettings,
    /// Invitation tokens (only hashes): the way in for everyone but the owner.
    #[serde(default)]
    pub invites: Vec<crate::invites::Invite>,
    /// Telegram chats that came with an invitation: their name, role and computers.
    #[serde(default)]
    pub tg_members: std::collections::BTreeMap<String, crate::invites::TgMember>,
    /// Virtual machines on farm computers.
    #[serde(default)]
    pub vms: Vec<crate::vm::Vm>,
    /// A public certificate for the owner's domain (Let's Encrypt).
    #[serde(default)]
    pub acme: crate::acme::AcmeSettings,
    /// This farm's name for other farms (empty: the main computer's name).
    #[serde(default)]
    pub farm_name: String,
    /// Other farms this one is connected to (their keys never shown).
    #[serde(default)]
    pub links: Vec<crate::farms::FarmLink>,
    /// Password vaults (ciphertext only; sealed in the browser), per person.
    #[serde(default)]
    pub vaults: std::collections::BTreeMap<String, crate::vault::Vault>,
    /// The team's shared vault (sealed in the browsers; the farm cannot read it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_vault: Option<crate::vault::TeamVault>,
    /// SSH on farm computers asks for the 2FA code; which computers have it and for which secret.
    #[serde(default)]
    pub ssh_2fa: bool,
    #[serde(default)]
    pub ssh_2fa_nodes: Vec<String>,
    #[serde(default)]
    pub ssh_2fa_key: String,
    /// Overrides `approval` from registry.toml when set.
    pub approval: Option<ApprovalMode>,
    #[serde(default)]
    pub devices: Vec<ExternalDevice>,
    /// Computers to reinstall with another system on their next network boot: node id → system.
    #[serde(default)]
    pub other_system: std::collections::BTreeMap<String, String>,
    /// Apps pinned to one graphics card of their computer: app → card number.
    #[serde(default)]
    pub gpu_cards: std::collections::BTreeMap<String, u32>,
    /// The owner allowed the farm to touch industrial (OT) equipment: who and when.
    #[serde(default)]
    pub ot_consent: Option<crate::weak::OtConsent>,
    /// The small devices' networks (besides the gateways' 10.79.0.0/16): only the micro-agent calls are open to them.
    #[serde(default)]
    pub iot_networks: Vec<String>,
    /// Farm computers as gateways of devices on their links (USB network, serial PPP, CAN, JTAG…).
    #[serde(default)]
    pub gateways: Vec<crate::links::GatewayWant>,
    /// Micro-agents: small devices with a capability passport.
    #[serde(default)]
    pub micro: Vec<crate::micro::MicroDevice>,
    /// Alarms on small devices' readings.
    #[serde(default)]
    pub micro_alarms: Vec<crate::watch_micro::Alarm>,
    /// The farm's alerts spoken by devices with `say` and shown on devices with `display`.
    #[serde(default)]
    pub micro_voice: bool,
    /// The owner's own computers: their agent opens the panel signed in as the owner.
    #[serde(default)]
    pub owner_devices: Vec<String>,
    /// Servers with a management controller (IPMI): power and console.
    #[serde(default)]
    pub ipmi: Vec<crate::ipmi::IpmiHost>,
    /// Device name whose NFS export holds app data (overrides orchestrator.storage).
    pub storage_device: Option<String>,
    #[serde(default)]
    pub custom_apps: Vec<App>,
    /// Address of the farm on the internet for VPN devices, "home.example.org:51830".
    #[serde(default)]
    pub remote_endpoint: Option<String>,
    #[serde(default)]
    pub vpn_peers: Vec<crate::remote::VpnPeer>,
    /// The AmneziaWG entrance's disguise (made once when it is switched on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awg: Option<crate::remote::AwgParams>,
    /// Apps' folders shared over NFS with their workers (app -> where and to whom).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub shared_exports: std::collections::BTreeMap<String, crate::shared::SharedExport>,
    /// The desk's key (64 hex digits): seals the mouse and keyboard lane and file copies.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub desk_key: String,
    /// The running "one mouse and keyboard" row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desk_share: Option<crate::desk::DeskShare>,
    /// Computers whose screen is open in the browser (node → address).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub desk_screens: std::collections::BTreeMap<String, String>,
    /// The Hysteria2 entrance (port, disguise, certificate pin), once it is switched on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hy2: Option<crate::hy2::Hy2Settings>,
    #[serde(default)]
    pub notify: Option<crate::remote::Notify>,
    /// Generated passwords of installed apps (app -> env var -> value).
    /// AI orchestrator: API key, models, verifier, approval policy.
    #[serde(default)]
    pub brain: Option<crate::brain::BrainSettings>,
    /// USB devices shared over the network (USB/IP).
    #[serde(default)]
    pub usb_shares: Vec<UsbShare>,
    /// Short names the owner gave computers ("@laptop" instead of "@pf-virtualbox-15704f"), by node id.
    #[serde(default)]
    pub node_labels: std::collections::BTreeMap<String, String>,
    /// Farm options switched on and off in the panel (Options).
    #[serde(default)]
    pub options: FarmOptions,
    /// Found devices the owner chose to hide (their keys: MAC or ip:<address>).
    #[serde(default)]
    pub hidden_devices: Vec<String>,
    /// The farm's own identifier for messages (random, made once): emails name the farm by it, not by an address.
    #[serde(default)]
    pub farm_id: String,
    /// Modules switched on or off (a missing one is on: farms from before keep everything).
    #[serde(default)]
    pub modules: std::collections::BTreeMap<String, bool>,
    /// When Telegram asks for the 2FA code: "all" (every action on computers), "risky"
    /// (only what changes disks, packages, the system, access or the farm), "off" (never).
    #[serde(default = "risky")]
    pub tg_2fa: String,
    /// The same per computer (farm name -> level), over the farm's own.
    #[serde(default)]
    pub tg_2fa_nodes: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub app_secrets: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Keys for chat apps that talk to the brain over the OpenAI-compatible API.
    #[serde(default)]
    pub chat_keys: Vec<ChatKey>,
    /// Telegram bot as one more chat window to the brain.
    #[serde(default)]
    pub telegram: Option<Telegram>,
    /// The hidden log's newest link (sequence, hash), copied here every hour so the other
    /// control computers hold it: cutting the end off the log shows.
    #[serde(default)]
    pub forensic_anchor: Option<(u64, String)>,
    /// Nightly encrypted backups (restic): where, when, its key; each computer's last result.
    #[serde(default)]
    pub backup: crate::backup::BackupSettings,
    /// PentaFrame Engines: inference engines on the farm's computers (all switches off).
    #[serde(default)]
    pub engines: crate::engines::EngineSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatKey {
    pub name: String,
    /// sha256 of the key; the key itself is shown once.
    pub hash: String,
    pub created_at: u64,
    /// The key may also compute on the farm: run programs (pentaframe run) and pool jobs
    /// (pentaframe map). Off: chat only.
    #[serde(default)]
    pub compute: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Telegram {
    pub token: String,
    /// Chats allowed to command the brain (paired with the code).
    #[serde(default)]
    pub chats: Vec<i64>,
    /// Send this code to the bot to pair a chat.
    #[serde(default)]
    pub pair_code: String,
    /// Current conversation per chat: chat id -> task id.
    #[serde(default)]
    pub active: std::collections::BTreeMap<String, String>,
    /// For tests: another Bot API address.
    #[serde(default)]
    pub api_base: String,
    /// Language chosen with /lang per chat (chat id -> "ru" / "en"); else Telegram's.
    #[serde(default)]
    pub lang: std::collections::BTreeMap<String, String>,
    /// Switched off in Options: the bot is silent, its token and chats are kept.
    #[serde(default)]
    pub off: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsbShare {
    pub node_id: String,
    pub busid: String,
}

/// Anything on the LAN that is not a farm node: a NAS, printer, camera, a GPU
/// box, a smart-home hub. Apps in the farm reach it by a stable name:
/// `<name>.pf-ext.svc.cluster.local:<port>`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalDevice {
    pub name: String,
    /// nas | printer | camera | server | other
    pub kind: String,
    pub address: String,
    #[serde(default)]
    pub ports: Vec<u16>,
    /// NFS export path on a NAS (for shared app storage).
    pub nfs_path: Option<String>,
    #[serde(default)]
    pub note: String,
}

impl Settings {
    pub fn storage_override(&self) -> Option<Storage> {
        let name = self.storage_device.as_deref()?;
        let d = self.devices.iter().find(|d| d.name == name)?;
        Some(Storage::Nfs { server: d.address.clone(), path: d.nfs_path.clone()? })
    }
}

pub fn validate_device(d: &ExternalDevice) -> Result<()> {
    if !valid_k8s_name(&d.name) {
        bail!("device name: lowercase letters, digits and '-'");
    }
    if !["nas", "printer", "camera", "server", "other"].contains(&d.kind.as_str()) {
        bail!("kind must be nas, printer, camera, server or other");
    }
    if d.address.parse::<std::net::Ipv4Addr>().is_err() {
        bail!("address must be an IPv4 address");
    }
    if d.ports.is_empty() || d.ports.len() > 16 || d.ports.contains(&0) {
        bail!("give 1-16 ports");
    }
    if let Some(p) = &d.nfs_path {
        if !p.starts_with('/') || p.chars().any(|c| c.is_whitespace()) {
            bail!("nfs_path must be an absolute path");
        }
    }
    if d.note.len() > 200 {
        bail!("note too long");
    }
    Ok(())
}

/// A Service without selector + an EndpointSlice: cluster DNS name for a LAN device.
pub fn device_manifests(d: &ExternalDevice) -> Vec<Value> {
    let ports: Vec<Value> = d.ports.iter().map(|p| json!({ "name": format!("p{p}"), "port": p, "protocol": "TCP" })).collect();
    let ep_ports: Vec<Value> = d.ports.iter().map(|p| json!({ "name": format!("p{p}"), "port": p, "protocol": "TCP" })).collect();
    let labels = json!({ "pf/managed": "true", "pf/device-kind": d.kind });
    vec![
        json!({ "apiVersion": "v1", "kind": "Namespace", "metadata": { "name": EXT_NS } }),
        json!({
            "apiVersion": "v1", "kind": "Service",
            "metadata": { "name": d.name, "namespace": EXT_NS, "labels": labels },
            "spec": { "ports": ports }
        }),
        json!({
            "apiVersion": "discovery.k8s.io/v1", "kind": "EndpointSlice",
            "metadata": {
                "name": format!("{}-lan", d.name), "namespace": EXT_NS,
                "labels": { "kubernetes.io/service-name": d.name, "pf/managed": "true" }
            },
            "addressType": "IPv4",
            "endpoints": [{ "addresses": [d.address] }],
            "ports": ep_ports
        }),
    ]
}

pub fn approval_str(m: ApprovalMode) -> &'static str {
    match m {
        ApprovalMode::Strict => "strict",
        ApprovalMode::Trusted => "trusted",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nas() -> ExternalDevice {
        ExternalDevice {
            name: "synology".into(),
            kind: "nas".into(),
            address: "10.77.0.20".into(),
            ports: vec![2049, 5000],
            nfs_path: Some("/volume1/pf".into()),
            note: String::new(),
        }
    }

    #[test]
    fn device_service_and_storage() {
        assert!(validate_device(&nas()).is_ok());
        let m = device_manifests(&nas());
        assert_eq!(m[2]["endpoints"][0]["addresses"][0], "10.77.0.20");
        assert_eq!(m[2]["metadata"]["labels"]["kubernetes.io/service-name"], "synology");
        let s = Settings { devices: vec![nas()], storage_device: Some("synology".into()), ..Default::default() };
        assert!(matches!(s.storage_override(), Some(Storage::Nfs { .. })));
        let mut bad = nas();
        bad.address = "nas.local".into();
        assert!(validate_device(&bad).is_err());
    }
}
