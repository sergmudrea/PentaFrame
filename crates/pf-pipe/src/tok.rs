//! The model's own tokenizer and chat template, read from its GGUF file (no separate files).

use anyhow::{bail, Context, Result};
use candle_core::quantized::gguf_file::Value;
use std::collections::HashMap;
use tokenizers::decoders::byte_level::ByteLevel as ByteLevelDecoder;
use tokenizers::models::bpe::BPE;
use tokenizers::pre_tokenizers::byte_level::ByteLevel;
use tokenizers::pre_tokenizers::sequence::Sequence;
use tokenizers::pre_tokenizers::split::{Split, SplitPattern};
use tokenizers::{AddedToken, PreTokenizerWrapper, SplitDelimiterBehavior, Tokenizer};

/// The splitting rules of the byte-level BPE tokenizers GGUF names (as llama.cpp does).
fn pattern(pre: &str) -> &'static str {
    match pre {
        // Qwen2/Qwen3: digits one by one.
        "qwen2" | "qwen3" | "deepseek-r1-qwen" => {
            r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+"
        }
        // Llama 3 and most others: digits up to three at a time.
        _ => r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}{1,3}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+",
    }
}

pub struct Tok {
    pub inner: Tokenizer,
    pub eos: Vec<u32>,
    pub bos: Option<u32>,
    pub template: Option<String>,
    /// The beginning-of-text token's text, for templates that write it themselves.
    pub bos_text: String,
}

fn strings(md: &HashMap<String, Value>, key: &str) -> Result<Vec<String>> {
    let v = md.get(key).with_context(|| format!("no {key} in the model"))?.to_vec()?;
    v.iter().map(|x| Ok(x.to_string()?.clone())).collect()
}

impl Tok {
    pub fn from_gguf(md: &HashMap<String, Value>) -> Result<Self> {
        let model = md.get("tokenizer.ggml.model").map(|v| v.to_string().cloned()).transpose()?.unwrap_or_default();
        if model != "gpt2" {
            bail!("tokenizer {model} is not supported by pf-pipe yet (byte-level BPE models: Qwen, Llama 3)");
        }
        let tokens = strings(md, "tokenizer.ggml.tokens")?;
        let merges = strings(md, "tokenizer.ggml.merges")?;
        let types: Vec<i32> =
            md.get("tokenizer.ggml.token_type").and_then(|v| v.to_vec().ok()).map(|v| v.iter().map(|x| x.to_i32().unwrap_or(1)).collect()).unwrap_or_default();
        let pre = md.get("tokenizer.ggml.pre").and_then(|v| v.to_string().ok()).cloned().unwrap_or_default();
        let vocab: tokenizers::models::bpe::Vocab = tokens.iter().enumerate().map(|(i, t)| (t.clone(), i as u32)).collect();
        let merges: Vec<(String, String)> = merges.iter().filter_map(|m| m.split_once(' ').map(|(a, b)| (a.to_string(), b.to_string()))).collect();
        let bpe = BPE::builder().vocab_and_merges(vocab, merges).ignore_merges(pre.starts_with("llama")).build().map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut t = Tokenizer::new(bpe);
        let split = Split::new(SplitPattern::Regex(pattern(&pre).into()), SplitDelimiterBehavior::Isolated, false).map_err(|e| anyhow::anyhow!("{e}"))?;
        t.with_pre_tokenizer(Some(PreTokenizerWrapper::Sequence(Sequence::new(vec![
            PreTokenizerWrapper::Split(split),
            PreTokenizerWrapper::ByteLevel(ByteLevel::new(false, false, false)),
        ]))));
        t.with_decoder(Some(ByteLevelDecoder::default()));
        // Control tokens (<|im_start|>, <|eot_id|> …) are matched whole in the text.
        let special: Vec<AddedToken> =
            tokens.iter().enumerate().filter(|(i, _)| matches!(types.get(*i), Some(3) | Some(4))).map(|(_, s)| AddedToken::from(s.clone(), true)).collect();
        t.add_special_tokens(&special);
        let id = |k: &str| md.get(k).and_then(|v| v.to_u32().ok());
        let mut eos: Vec<u32> = id("tokenizer.ggml.eos_token_id").into_iter().collect();
        // End-of-turn tokens also stop a chat answer.
        for s in ["<|im_end|>", "<|eot_id|>", "<|end_of_text|>", "<|endoftext|>", "<end_of_turn>"] {
            if let Some(i) = tokens.iter().position(|x| x == s) {
                if !eos.contains(&(i as u32)) {
                    eos.push(i as u32);
                }
            }
        }
        let bos_text = id("tokenizer.ggml.bos_token_id").and_then(|i| tokens.get(i as usize)).cloned().unwrap_or_default();
        let add_bos = md.get("tokenizer.ggml.add_bos_token").and_then(|v| v.to_bool().ok()).unwrap_or(false);
        Ok(Tok {
            inner: t,
            eos,
            bos: if add_bos { id("tokenizer.ggml.bos_token_id") } else { None },
            template: md.get("tokenizer.chat_template").and_then(|v| v.to_string().ok()).cloned(),
            bos_text,
        })
    }

    /// Text → token ids; the model's beginning-of-text token in front when it wants one and the
    /// text (a rendered template) has not written it already.
    pub fn encode(&self, text: &str) -> Result<Vec<u32>> {
        let e = self.inner.encode(text, false).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut ids = e.get_ids().to_vec();
        if let Some(b) = self.bos {
            if ids.first() != Some(&b) {
                ids.insert(0, b);
            }
        }
        Ok(ids)
    }

    /// A chat as the model expects it, as token ids.
    pub fn chat(&self, msgs: &[Msg], think: bool) -> Result<Vec<u32>> {
        self.encode(&chat_prompt(self.template.as_deref(), msgs, &self.bos_text, think))
    }

    pub fn decode(&self, ids: &[u32]) -> String {
        self.inner.decode(ids, true).unwrap_or_default()
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct Msg {
    pub role: String,
    #[serde(default, deserialize_with = "content_text")]
    pub content: String,
}

/// OpenAI content may be a string or a list of parts; the text parts are kept.
fn content_text<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<String, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::String(s) => s,
        serde_json::Value::Array(a) => a.iter().filter_map(|p| p.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    })
}
use serde::Deserialize;

/// The model's own chat template (Jinja, from the GGUF file); ChatML when it has none or the
/// template cannot be run.
pub fn chat_prompt(template: Option<&str>, msgs: &[Msg], bos: &str, think: bool) -> String {
    if let Some(tpl) = template {
        let mut env = minijinja::Environment::new();
        minijinja_contrib::add_to_environment(&mut env);
        env.set_unknown_method_callback(minijinja_contrib::pycompat::unknown_method_callback);
        if env.add_template("chat", tpl).is_ok() {
            if let Ok(t) = env.get_template("chat") {
                let ctx = minijinja::context! {
                    messages => msgs,
                    add_generation_prompt => true,
                    enable_thinking => think,
                    bos_token => bos,
                };
                if let Ok(s) = t.render(ctx) {
                    return s;
                }
            }
        }
    }
    let mut s = String::new();
    for m in msgs {
        s.push_str(&format!("<|im_start|>{}\n{}<|im_end|>\n", m.role, m.content));
    }
    s.push_str("<|im_start|>assistant\n");
    s
}
