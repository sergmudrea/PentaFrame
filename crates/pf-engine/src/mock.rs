//! A pretend engine for tests: answers every request with a fixed text, as an OpenAI server
//! would (a stream of server-sent events when asked).

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct MockEngine {
    pub answer: String,
    pub running: AtomicBool,
}

impl MockEngine {
    pub fn new(answer: &str) -> Self {
        MockEngine { answer: answer.into(), running: AtomicBool::new(false) }
    }
}

/// The OpenAI shape of an answer, whole or as server-sent events.
pub fn openai_answer(model: &str, text: &str, stream: bool) -> Vec<bytes::Bytes> {
    if !stream {
        let v = serde_json::json!({
            "object": "chat.completion", "model": model,
            "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}]
        });
        return vec![bytes::Bytes::from(v.to_string())];
    }
    let mut out: Vec<bytes::Bytes> = text
        .split_inclusive(' ')
        .map(|w| {
            let v = serde_json::json!({"object": "chat.completion.chunk", "model": model, "choices": [{"index": 0, "delta": {"content": w}}]});
            bytes::Bytes::from(format!("data: {v}\n\n"))
        })
        .collect();
    out.push(bytes::Bytes::from_static(b"data: [DONE]\n\n"));
    out
}

#[async_trait]
impl EngineAdapter for MockEngine {
    fn id(&self) -> EngineId {
        EngineId { name: "mock".into(), version: "1".into() }
    }

    async fn probe(&self, hw: &HardwareProfile) -> anyhow::Result<Capabilities> {
        Ok(Capabilities {
            engine: "mock".into(),
            version: "1".into(),
            modes: vec![Mode::Federated],
            backends: vec!["cpu".into()],
            model_formats: vec!["gguf".into()],
            max_model_gb: hw.ram_mb as f64 / 1024.0,
            api: "openai-chat".into(),
            license: "Apache-2.0".into(),
        })
    }

    async fn prepare(&self, spec: &ModelSpec) -> anyhow::Result<PreparedModel> {
        Ok(PreparedModel { spec: spec.clone(), program: "mock".into(), backend: "cpu".into() })
    }

    async fn start(&self, m: &PreparedModel, _role: ShardRole) -> anyhow::Result<EngineHandle> {
        self.running.store(true, Ordering::SeqCst);
        Ok(EngineHandle { url: format!("mock://{}", m.spec.name), key: m.spec.key.clone(), pid: None, unit: None })
    }

    async fn health(&self, _h: &EngineHandle) -> anyhow::Result<EngineHealth> {
        Ok(EngineHealth { loaded: self.running.load(Ordering::SeqCst), ..Default::default() })
    }

    async fn infer(&self, _h: &EngineHandle, req: ChatRequest) -> anyhow::Result<ChatStream> {
        anyhow::ensure!(self.running.load(Ordering::SeqCst), "the engine is stopped");
        let stream = req["stream"].as_bool().unwrap_or(false);
        let model = req["model"].as_str().unwrap_or("mock").to_string();
        let parts = openai_answer(&model, &self.answer, stream);
        Ok(Box::pin(futures_util::stream::iter(parts.into_iter().map(Ok))))
    }

    async fn stop(&self, _h: EngineHandle) -> anyhow::Result<()> {
        self.running.store(false, Ordering::SeqCst);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[tokio::test]
    async fn the_contract_round_trip() {
        let e = MockEngine::new("four");
        let caps = e.probe(&HardwareProfile { ram_mb: 2048, ..Default::default() }).await.unwrap();
        assert_eq!(caps.api, "openai-chat");
        let m = e.prepare(&ModelSpec { name: "m".into(), ..Default::default() }).await.unwrap();
        let h = e.start(&m, ShardRole::Single).await.unwrap();
        assert!(e.health(&h).await.unwrap().loaded);
        let mut s = e.infer(&h, serde_json::json!({"model": "m", "stream": true})).await.unwrap();
        let mut all = String::new();
        while let Some(b) = s.next().await {
            all.push_str(std::str::from_utf8(&b.unwrap()).unwrap());
        }
        assert!(all.contains("\"four\"") && all.ends_with("data: [DONE]\n\n"));
        e.stop(h.clone()).await.unwrap();
        assert!(!e.health(&h).await.unwrap().loaded);
        assert!(e.infer(&h, serde_json::json!({})).await.is_err());
    }
}
