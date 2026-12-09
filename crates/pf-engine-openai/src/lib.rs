//! Engines that run as their own servers and speak OpenAI's API: the farm attaches to them,
//! checks them and sends them requests through its one `/v1` address (PentaFrame Engines,
//! stage 4). The farm does not install or start these: their owner runs them (often on a
//! computer with a graphics card, or as a cluster of its own), and the farm never ships their
//! code, so their licences stay theirs.
//!
//! | flavor | what it is | its usual address | licence |
//! | --- | --- | --- | --- |
//! | localai | LocalAI: many model formats, CPU or GPU | http://host:8080/v1 | MIT |
//! | vllm | vLLM: fast serving on NVIDIA/AMD GPUs | http://host:8000/v1 | Apache-2.0 |
//! | gpustack | GPUStack: a GPU cluster with its own scheduler | http://host/v1-openai | Apache-2.0 |
//! | exo | exo: devices of a home cluster find each other (MLX) | http://host:52415/v1 | Apache-2.0 |
//! | distributed-llama | distributed-llama: tensor parallel over computers (dllama-api) | http://host:9999/v1 | MIT |
//! | openai | any other server with the same API | its own | — |

use anyhow::Context;
use async_trait::async_trait;
use futures_util::StreamExt;
use pf_engine::*;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flavor {
    pub id: &'static str,
    pub title: &'static str,
    pub example: &'static str,
    pub license: &'static str,
    pub backends: &'static [&'static str],
    pub formats: &'static [&'static str],
}

pub const FLAVORS: &[Flavor] = &[
    Flavor {
        id: "localai",
        title: "LocalAI",
        example: "http://host:8080/v1",
        license: "MIT",
        backends: &["cpu", "cuda", "rocm", "vulkan", "metal"],
        formats: &["gguf", "safetensors"],
    },
    Flavor {
        id: "vllm",
        title: "vLLM",
        example: "http://host:8000/v1",
        license: "Apache-2.0",
        backends: &["cuda", "rocm", "cpu"],
        formats: &["safetensors", "gguf"],
    },
    Flavor {
        id: "gpustack",
        title: "GPUStack",
        example: "http://host/v1-openai",
        license: "Apache-2.0",
        backends: &["cuda", "rocm", "cpu", "metal"],
        formats: &["gguf", "safetensors"],
    },
    Flavor { id: "exo", title: "exo", example: "http://host:52415/v1", license: "Apache-2.0", backends: &["metal", "cpu"], formats: &["mlx", "safetensors"] },
    Flavor {
        id: "distributed-llama",
        title: "distributed-llama",
        example: "http://host:9999/v1",
        license: "MIT",
        backends: &["cpu", "vulkan"],
        formats: &["dllama"],
    },
    Flavor { id: "openai", title: "OpenAI-compatible server", example: "http://host:port/v1", license: "its own", backends: &["remote"], formats: &["any"] },
];

pub fn flavor(id: &str) -> Option<&'static Flavor> {
    FLAVORS.iter().find(|f| f.id == id)
}

/// The base address as given: `http(s)://host[:port]/path`, without a trailing slash.
pub fn check_base(base: &str) -> anyhow::Result<String> {
    let b = base.trim().trim_end_matches('/').to_string();
    anyhow::ensure!(b.starts_with("http://") || b.starts_with("https://"), "the address starts with http:// or https://");
    anyhow::ensure!(b.len() > 10 && !b.contains(char::is_whitespace) && !b.contains('?') && !b.contains('#'), "an address like {}", "http://host:8000/v1");
    Ok(b)
}

/// One server of a flavor. `ModelSpec.path` is not used: the server has its own models.
pub struct Endpoint {
    pub flavor: &'static Flavor,
    /// The OpenAI base address (…/v1), where `/models` and `/chat/completions` are.
    pub base: String,
    http: reqwest::Client,
}

impl Endpoint {
    pub fn new(flavor_id: &str, base: &str) -> anyhow::Result<Self> {
        let flavor =
            flavor(flavor_id).with_context(|| format!("unknown engine {flavor_id}: {}", FLAVORS.iter().map(|f| f.id).collect::<Vec<_>>().join(", ")))?;
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(5)).build()?;
        Ok(Endpoint { flavor, base: check_base(base)?, http })
    }

    /// The models the server offers now (GET …/models).
    pub async fn models(&self, key: &str) -> anyhow::Result<Vec<String>> {
        let mut r = self.http.get(format!("{}/models", self.base)).timeout(Duration::from_secs(8));
        if !key.is_empty() {
            r = r.bearer_auth(key);
        }
        let r = r.send().await.with_context(|| format!("{} does not answer", self.base))?;
        anyhow::ensure!(r.status().is_success(), "{} answered {}", self.base, r.status());
        let v: serde_json::Value = r.json().await.context("its model list is not JSON")?;
        let list = v["data"].as_array().or_else(|| v["models"].as_array()).cloned().unwrap_or_default();
        Ok(list.iter().filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str()).map(String::from)).collect())
    }
}

#[async_trait]
impl EngineAdapter for Endpoint {
    fn id(&self) -> EngineId {
        EngineId { name: self.flavor.id.into(), version: String::new() }
    }

    async fn probe(&self, _hw: &HardwareProfile) -> anyhow::Result<Capabilities> {
        Ok(Capabilities {
            engine: self.flavor.id.into(),
            version: String::new(),
            modes: vec![Mode::Federated],
            backends: self.flavor.backends.iter().map(|s| s.to_string()).collect(),
            model_formats: self.flavor.formats.iter().map(|s| s.to_string()).collect(),
            max_model_gb: 0.0,
            api: "openai-chat".into(),
            license: self.flavor.license.into(),
        })
    }

    /// Nothing to check on this computer: the server holds its own models.
    async fn prepare(&self, spec: &ModelSpec) -> anyhow::Result<PreparedModel> {
        Ok(PreparedModel { spec: spec.clone(), program: self.base.clone().into(), backend: "remote".into() })
    }

    /// Attach: the server is reached and offers the model.
    async fn start(&self, m: &PreparedModel, role: ShardRole) -> anyhow::Result<EngineHandle> {
        anyhow::ensure!(role == ShardRole::Single, "{} serves whole models; groups are its own business", self.flavor.title);
        let models = self.models(&m.spec.key).await?;
        anyhow::ensure!(
            m.spec.name.is_empty() || models.iter().any(|x| x == &m.spec.name),
            "{} does not offer {} (it offers: {})",
            self.base,
            m.spec.name,
            models.join(", ")
        );
        Ok(EngineHandle { url: self.base.clone(), key: m.spec.key.clone(), pid: None, unit: None })
    }

    async fn health(&self, h: &EngineHandle) -> anyhow::Result<EngineHealth> {
        let models = self.models(&h.key).await?;
        Ok(EngineHealth { loaded: !models.is_empty(), ..Default::default() })
    }

    async fn infer(&self, h: &EngineHandle, req: ChatRequest) -> anyhow::Result<ChatStream> {
        let mut r = self.http.post(format!("{}/chat/completions", h.url)).json(&req);
        if !h.key.is_empty() {
            r = r.bearer_auth(&h.key);
        }
        let r = r.send().await?;
        let status = r.status();
        if !status.is_success() {
            let body = r.text().await.unwrap_or_default();
            anyhow::bail!("{} answered {status}: {}", self.flavor.title, body.chars().take(300).collect::<String>());
        }
        Ok(Box::pin(r.bytes_stream().map(|b| b.map_err(anyhow::Error::from))))
    }

    /// Detach: the server is its owner's, the farm does not stop it.
    async fn stop(&self, _h: EngineHandle) -> anyhow::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flavors_and_addresses() {
        assert!(FLAVORS.iter().all(|f| !f.license.is_empty() && !f.backends.is_empty()));
        assert_eq!(check_base("http://10.0.0.5:8000/v1/").unwrap(), "http://10.0.0.5:8000/v1");
        assert!(check_base("ftp://x").is_err() && check_base("http://a b/v1").is_err() && check_base("http://h:1/v1?x=1").is_err());
        assert!(Endpoint::new("nope", "http://h:1/v1").is_err());
        assert_eq!(Endpoint::new("vllm", "http://h:8000/v1").unwrap().id().name, "vllm");
    }
}
