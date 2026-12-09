//! PENTAFRAME Engines: the contract between the farm and an inference engine.
//!
//! PentaFrame does not run models itself. Every engine (llama.cpp first) is a separate program
//! on a computer of the farm, driven through an [`EngineAdapter`]. The scheduler and the
//! gateway know only this trait; a new engine is a new `pf-engine-<name>` crate, the core does
//! not change.
//!
//! The adapter has two sides that run on different computers:
//! - on the node (pf-agent): [`EngineAdapter::probe`], [`EngineAdapter::prepare`],
//!   [`EngineAdapter::start`], [`EngineAdapter::health`], [`EngineAdapter::stop`];
//! - on the control node (the gateway): [`EngineAdapter::infer`], with the [`EngineHandle`]
//!   the node reported (its address and the engine's own key).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::pin::Pin;

pub use pf_proto::{EngineFile, EngineReport, EngineWant};

pub mod mock;

/// An engine and its version, e.g. "llama.cpp" "b8064".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineId {
    pub name: String,
    pub version: String,
}

impl std::fmt::Display for EngineId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.name, self.version)
    }
}

/// The hardware an engine has to work with on one computer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub os: String,
    pub arch: String,
    pub cpu_threads: u32,
    pub ram_mb: u64,
    /// "avx2", "avx512f", "fma", "f16c", "neon".
    pub cpu_features: Vec<String>,
    /// Graphics cards by maker ("nvidia", "amd", "intel") and their memory.
    pub gpus: Vec<String>,
    pub vram_mb: u64,
}

impl HardwareProfile {
    pub fn has(&self, feature: &str) -> bool {
        self.cpu_features.iter().any(|f| f == feature)
    }
}

impl From<&pf_proto::Passport> for HardwareProfile {
    fn from(p: &pf_proto::Passport) -> Self {
        HardwareProfile {
            os: p.os.clone(),
            arch: p.arch.clone(),
            cpu_threads: p.cpu_threads,
            ram_mb: p.ram_mb,
            cpu_features: p.cpu_features.clone(),
            gpus: p.gpus.clone(),
            vram_mb: p.vram_mb,
        }
    }
}

/// How an engine takes part in the farm's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// A whole model on one computer.
    Federated,
    /// One part of a model spread over computers.
    ShardWorker,
    ShardHead,
}

/// What an engine can do on this computer; sent to the farm with the engine's report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    pub engine: String,
    pub version: String,
    pub modes: Vec<Mode>,
    /// "cpu-avx2", "cpu", "cuda", "rocm", "vulkan", "metal".
    pub backends: Vec<String>,
    pub model_formats: Vec<String>,
    /// The biggest model file that fits here, GB.
    pub max_model_gb: f64,
    /// The API the engine speaks: "openai-chat".
    pub api: String,
    pub license: String,
}

/// A model and how to run it on one computer. The files are already on this computer's disk
/// (fetched from the farm and checked by SHA-256).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ModelSpec {
    /// The name clients ask for, e.g. "qwen3-0.6b".
    pub name: String,
    pub path: PathBuf,
    pub sha256: String,
    /// The engine's programs (an unpacked build) for this computer.
    pub engine_dir: PathBuf,
    pub port: u16,
    /// The engine's own key (clients never see it: only the farm's gateway).
    pub key: String,
    pub ctx: u32,
    pub parallel: u32,
    pub threads: u32,
    pub memory_max_mb: u64,
    /// Shard workers: the address to listen on (the farm's encrypted network when there is one).
    #[serde(default)]
    pub bind: String,
    /// pf-pipe: this computer's layers (`part:I:W0,W1,…` or `A..B`).
    #[serde(default)]
    pub layers: String,
    /// pf-pipe: the group's key.
    #[serde(default)]
    pub group_key: String,
}

/// A model checked and ready to start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreparedModel {
    pub spec: ModelSpec,
    /// The program that serves it.
    pub program: PathBuf,
    /// The build chosen for this computer: "cpu-avx2", "cpu".
    pub backend: String,
}

/// Role of this computer in a model spread over several (stage 3); `Single` until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShardRole {
    Single,
    Head { workers: Vec<String> },
    Worker,
}

/// A running engine: where it answers and with what key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct EngineHandle {
    /// e.g. http://192.168.1.121:7710
    pub url: String,
    pub key: String,
    /// The engine's process, when started without systemd.
    pub pid: Option<u32>,
    /// The engine's systemd service, when started with it.
    pub unit: Option<String>,
}

/// The engine's state now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct EngineHealth {
    /// The model is in memory and requests are answered.
    pub loaded: bool,
    pub busy: u32,
    pub tokens_per_sec: f64,
    pub rss_mb: u64,
}

/// An OpenAI Chat Completions request, passed through as it came.
pub type ChatRequest = serde_json::Value;

/// The answer as it comes from the engine: JSON, or server-sent events when `"stream": true`.
pub type ChatStream = Pin<Box<dyn futures_util::Stream<Item = anyhow::Result<bytes::Bytes>> + Send>>;

/// The contract of an inference engine adapter. See the crate's documentation for which side
/// calls what.
#[async_trait]
pub trait EngineAdapter: Send + Sync {
    /// Name and version, e.g. "llama.cpp b8064".
    fn id(&self) -> EngineId;

    /// What the engine can do on THIS computer: modes, builds, model formats.
    async fn probe(&self, hw: &HardwareProfile) -> anyhow::Result<Capabilities>;

    /// Checks the engine's programs and the model (SHA-256). Starts nothing, downloads nothing.
    async fn prepare(&self, spec: &ModelSpec) -> anyhow::Result<PreparedModel>;

    /// Starts the engine's process. `role` is `Single` until shard mode (stage 3).
    async fn start(&self, m: &PreparedModel, role: ShardRole) -> anyhow::Result<EngineHandle>;

    /// Is the model loaded, how busy, how fast, how much memory.
    async fn health(&self, h: &EngineHandle) -> anyhow::Result<EngineHealth>;

    /// One OpenAI Chat Completions request (streamed when the request asks for it).
    async fn infer(&self, h: &EngineHandle, req: ChatRequest) -> anyhow::Result<ChatStream>;

    /// Stops the process and frees its memory: within 10 seconds, killed if need be.
    async fn stop(&self, h: EngineHandle) -> anyhow::Result<()>;
}

/// What the farm suggests for a computer (the owner can choose otherwise).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recommendation {
    pub engine: String,
    /// "federated": a whole model here; "worker": only small models or a part of a big one.
    pub mode: String,
    /// The biggest model size that fits, billions of parameters at 4 bits (0.6, 3, 8, 14...).
    pub max_params_b: f64,
    pub ctx: u32,
    pub parallel: u32,
    /// Plain words for the panel.
    pub note: String,
}

/// The default choice of engine for a computer (the table of PentaFrame Engines' spec).
pub fn recommend(hw: &HardwareProfile) -> Recommendation {
    let ram_gb = hw.ram_mb as f64 / 1024.0;
    let vram_gb = hw.vram_mb as f64 / 1024.0;
    let gpu = !hw.gpus.is_empty() && hw.vram_mb >= 6 * 1024;
    // A 4-bit model takes about 0.6 GB per billion parameters, plus room for the system.
    let fit = |gb: f64| ((gb / 0.6) * 10.0).floor() / 10.0;
    let (mode, max_params_b, note) = if gpu {
        let b = fit(vram_gb * 0.85);
        ("federated", b, format!("llama.cpp on the graphics card ({vram_gb:.0} GB): a whole model up to about {b:.0}B"))
    } else if ram_gb >= 8.0 {
        let b = fit(ram_gb * 0.6).min(14.0);
        ("federated", b, format!("llama.cpp on the processor: a model up to about {b:.0}B at 4 bits"))
    } else {
        let b = fit((ram_gb - 1.0).max(0.0) * 0.6).min(3.0);
        ("worker", b, format!("little memory ({ram_gb:.1} GB): small models up to about {b:.1}B, or a part of a big one (stage 3)"))
    };
    let parallel = if ram_gb >= 16.0 || gpu {
        4
    } else if ram_gb >= 8.0 {
        2
    } else {
        1
    };
    let ctx = if ram_gb >= 8.0 || gpu { 8192 } else { 2048 };
    Recommendation { engine: "llama.cpp".into(), mode: mode.into(), max_params_b, ctx, parallel, note }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(ram_gb: u64, gpus: &[&str], vram_gb: u64) -> HardwareProfile {
        HardwareProfile {
            os: "linux".into(),
            arch: "x86_64".into(),
            cpu_threads: 4,
            ram_mb: ram_gb * 1024,
            cpu_features: vec!["avx2".into()],
            gpus: gpus.iter().map(|s| s.to_string()).collect(),
            vram_mb: vram_gb * 1024,
        }
    }

    #[test]
    fn recommendations_follow_the_spec_table() {
        let tiny = recommend(&hw(16, &[], 0));
        assert_eq!((tiny.engine.as_str(), tiny.mode.as_str()), ("llama.cpp", "federated"));
        assert!(tiny.max_params_b >= 8.0 && tiny.max_params_b <= 14.0, "{tiny:?}");
        let small = recommend(&hw(2, &[], 0));
        assert_eq!(small.mode, "worker");
        assert!(small.max_params_b > 0.5 && small.max_params_b <= 3.0, "the farm VM still runs 0.6B: {small:?}");
        assert_eq!((small.ctx, small.parallel), (2048, 1));
        let gamer = recommend(&hw(16, &["nvidia"], 12));
        assert!(gamer.note.contains("graphics card") && gamer.max_params_b >= 14.0, "{gamer:?}");
        let tiny_gpu = recommend(&hw(16, &["intel"], 0));
        assert!(tiny_gpu.note.contains("processor"), "an integrated card without its own memory: {tiny_gpu:?}");
    }

    #[test]
    fn hardware_from_passport() {
        let p = pf_proto::Passport { cpu_threads: 8, ram_mb: 16384, cpu_features: vec!["avx2".into()], ..Default::default() };
        let h = HardwareProfile::from(&p);
        assert!(h.has("avx2") && !h.has("neon"));
        assert_eq!(h.ram_mb, 16384);
    }
}
