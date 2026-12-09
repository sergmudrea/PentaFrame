//! A decoder-only transformer read from a GGUF file, of which one computer holds only a range of
//! layers. The head holds the token embedding and the output; workers hold only their layers.
//! Supported: Qwen3 and Llama-style models (Llama 2/3, Mistral and the like), quantized or not.

use anyhow::{bail, Context, Result};
use candle_core::quantized::{ggml_file::qtensor_from_ggml, gguf_file, GgmlDType, QMatMul, QTensor};
use candle_core::{DType, Device, Module, Tensor};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    /// Per-head q/k norms, rotary embedding over halves (NEOX).
    Qwen3,
    /// Rotary embedding over interleaved pairs (GGUF stores Llama's q/k that way).
    Llama,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // hidden and vocab: read by checks
pub struct Config {
    pub arch: Arch,
    pub layers: usize,
    pub hidden: usize,
    pub heads: usize,
    pub kv_heads: usize,
    pub head_dim: usize,
    pub eps: f32,
    pub rope_theta: f32,
    pub context: usize,
    pub vocab: usize,
}

impl Config {
    pub fn from_gguf(ct: &gguf_file::Content) -> Result<Self> {
        let arch_name = ct.metadata.get("general.architecture").context("no general.architecture")?.to_string()?.clone();
        let arch = match arch_name.as_str() {
            "qwen3" => Arch::Qwen3,
            "llama" | "mistral" => Arch::Llama,
            other => bail!("model architecture {other} is not supported by pf-pipe yet (qwen3, llama)"),
        };
        let p = arch_name.as_str();
        let u = |k: &str| -> Result<usize> { Ok(ct.metadata.get(&format!("{p}.{k}")).with_context(|| format!("no {p}.{k}"))?.to_u32()? as usize) };
        let f = |k: &str, d: f32| -> f32 { ct.metadata.get(&format!("{p}.{k}")).and_then(|v| v.to_f32().ok()).unwrap_or(d) };
        let hidden = u("embedding_length")?;
        let heads = u("attention.head_count")?;
        let kv_heads = u("attention.head_count_kv").unwrap_or(heads);
        let head_dim = u("attention.key_length").unwrap_or(hidden / heads);
        let vocab = ct.tensor_infos.get("token_embd.weight").context("no token_embd.weight")?.shape.dims()[0];
        Ok(Config {
            arch,
            layers: u("block_count")?,
            hidden,
            heads,
            kv_heads,
            head_dim,
            eps: f("attention.layer_norm_rms_epsilon", 1e-6),
            rope_theta: f("rope.freq_base", 10000.0),
            context: u("context_length").unwrap_or(4096),
            vocab,
        })
    }
}

/// The GGUF file, read lazily: only the tensors a part needs are loaded.
pub struct Gguf {
    pub ct: gguf_file::Content,
    file: File,
    dev: Device,
}

impl Gguf {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        let ct = gguf_file::Content::read(&mut file).map_err(|e| anyhow::anyhow!("{} is not a GGUF model: {e}", path.display()))?;
        Ok(Gguf { ct, file, dev: Device::Cpu })
    }
    fn q(&mut self, name: &str) -> Result<QTensor> {
        self.ct.tensor(&mut self.file, name, &self.dev).with_context(|| format!("tensor {name}"))
    }
    fn has(&self, name: &str) -> bool {
        self.ct.tensor_infos.contains_key(name)
    }
    fn mm(&mut self, name: &str) -> Result<QMatMul> {
        Ok(QMatMul::from_qtensor(self.q(name)?)?)
    }
    fn vec(&mut self, name: &str) -> Result<Tensor> {
        Ok(self.q(name)?.dequantize(&self.dev)?.to_dtype(DType::F32)?)
    }
    /// Rows of a 2-D tensor (the token embedding), dequantized one by one: the whole table
    /// would take gigabytes as f32.
    fn rows(&mut self, name: &str, ids: &[u32]) -> Result<Tensor> {
        let info = self.ct.tensor_infos.get(name).with_context(|| format!("tensor {name}"))?;
        let dims = info.shape.dims().to_vec();
        let (n_rows, cols) = (dims[0], dims[1]);
        let dt: GgmlDType = info.ggml_dtype;
        let row_bytes = cols / dt.block_size() * dt.type_size();
        let mut out = Vec::with_capacity(ids.len());
        let mut buf = vec![0u8; row_bytes];
        for &id in ids {
            anyhow::ensure!((id as usize) < n_rows, "token {id} is outside the vocabulary");
            self.file.seek(SeekFrom::Start(self.ct.tensor_data_offset + info.offset + id as u64 * row_bytes as u64))?;
            self.file.read_exact(&mut buf)?;
            let q = qtensor_from_ggml(dt, &buf, vec![1, cols], &self.dev)?;
            out.push(q.dequantize(&self.dev)?.to_dtype(DType::F32)?);
        }
        Ok(Tensor::cat(&out, 0)?)
    }
}

struct Layer {
    attn_norm: Tensor,
    wq: QMatMul,
    wk: QMatMul,
    wv: QMatMul,
    wo: QMatMul,
    q_norm: Option<Tensor>,
    k_norm: Option<Tensor>,
    ffn_norm: Tensor,
    gate: QMatMul,
    up: QMatMul,
    down: QMatMul,
    /// Keys and values seen so far: (1, kv_heads, t, head_dim).
    cache: Option<(Tensor, Tensor)>,
}

/// The part of a model one computer holds.
pub struct Part {
    pub cfg: Config,
    layers: Vec<Layer>,
    gguf: Gguf,
    /// The head: the final norm and the output projection.
    head: Option<(Tensor, QMatMul)>,
    cos: Tensor,
    sin: Tensor,
}

fn rms(x: &Tensor, w: &Tensor, eps: f32) -> Result<Tensor> {
    Ok(candle_nn::ops::rms_norm(&x.contiguous()?, w, eps)?)
}

impl Part {
    /// Load layers `range`; `head` also loads the output (the head computer, or a single one).
    pub fn load(path: &Path, range: Range<usize>, head: bool) -> Result<Self> {
        let mut g = Gguf::open(path)?;
        let cfg = Config::from_gguf(&g.ct)?;
        anyhow::ensure!(range.start <= range.end && range.end <= cfg.layers, "layers {}..{} are outside the model's 0..{}", range.start, range.end, cfg.layers);
        let mut layers = Vec::with_capacity(range.len());
        for i in range.clone() {
            let p = format!("blk.{i}");
            let qk = cfg.arch == Arch::Qwen3;
            layers.push(Layer {
                attn_norm: g.vec(&format!("{p}.attn_norm.weight"))?,
                wq: g.mm(&format!("{p}.attn_q.weight"))?,
                wk: g.mm(&format!("{p}.attn_k.weight"))?,
                wv: g.mm(&format!("{p}.attn_v.weight"))?,
                wo: g.mm(&format!("{p}.attn_output.weight"))?,
                q_norm: if qk { Some(g.vec(&format!("{p}.attn_q_norm.weight"))?) } else { None },
                k_norm: if qk { Some(g.vec(&format!("{p}.attn_k_norm.weight"))?) } else { None },
                ffn_norm: g.vec(&format!("{p}.ffn_norm.weight"))?,
                gate: g.mm(&format!("{p}.ffn_gate.weight"))?,
                up: g.mm(&format!("{p}.ffn_up.weight"))?,
                down: g.mm(&format!("{p}.ffn_down.weight"))?,
                cache: None,
            });
        }
        let head = if head {
            let norm = g.vec("output_norm.weight")?;
            let out = if g.has("output.weight") { g.mm("output.weight")? } else { g.mm("token_embd.weight")? };
            Some((norm, out))
        } else {
            None
        };
        // Rotary tables for every position the context allows.
        let half = cfg.head_dim / 2;
        let inv: Vec<f32> = (0..half).map(|i| 1.0 / cfg.rope_theta.powf((2 * i) as f32 / cfg.head_dim as f32)).collect();
        let n = cfg.context.min(32768);
        let mut fr = Vec::with_capacity(n * half);
        for t in 0..n {
            for f in &inv {
                fr.push(t as f32 * f);
            }
        }
        let fr = Tensor::from_vec(fr, (n, half), &Device::Cpu)?;
        Ok(Part { cos: fr.cos()?, sin: fr.sin()?, cfg, layers, gguf: g, head })
    }

    /// Token ids → hidden states (1, t, hidden). Only on the head.
    pub fn embed(&mut self, ids: &[u32]) -> Result<Tensor> {
        Ok(self.gguf.rows("token_embd.weight", ids)?.unsqueeze(0)?)
    }

    /// Hidden states through this part's layers. `pos` is the position of the first one.
    pub fn forward(&mut self, x: &Tensor, pos: usize) -> Result<Tensor> {
        let (_, t, _) = x.dims3()?;
        anyhow::ensure!(pos + t <= self.cos.dims()[0], "the conversation is longer than the context ({})", self.cos.dims()[0]);
        let cos = self.cos.narrow(0, pos, t)?;
        let sin = self.sin.narrow(0, pos, t)?;
        let c = self.cfg.clone();
        let mask = if t > 1 {
            // Causal over the new tokens; everything cached before is visible.
            let m: Vec<f32> = (0..t).flat_map(|i| (0..pos + t).map(move |j| if j > pos + i { f32::NEG_INFINITY } else { 0.0 })).collect();
            Some(Tensor::from_vec(m, (t, pos + t), &Device::Cpu)?)
        } else {
            None
        };
        let mut x = x.clone();
        for l in &mut self.layers {
            let h = rms(&x, &l.attn_norm, c.eps)?;
            let q = l.wq.forward(&h)?.reshape((1, t, c.heads, c.head_dim))?;
            let k = l.wk.forward(&h)?.reshape((1, t, c.kv_heads, c.head_dim))?;
            let v = l.wv.forward(&h)?.reshape((1, t, c.kv_heads, c.head_dim))?.transpose(1, 2)?.contiguous()?;
            let (q, k) = match (&l.q_norm, &l.k_norm) {
                (Some(qn), Some(kn)) => (rms(&q, qn, c.eps)?, rms(&k, kn, c.eps)?),
                _ => (q, k),
            };
            let q = q.transpose(1, 2)?.contiguous()?;
            let k = k.transpose(1, 2)?.contiguous()?;
            let (q, k) = match c.arch {
                Arch::Qwen3 => (candle_nn::rotary_emb::rope(&q, &cos, &sin)?, candle_nn::rotary_emb::rope(&k, &cos, &sin)?),
                Arch::Llama => (candle_nn::rotary_emb::rope_i(&q, &cos, &sin)?, candle_nn::rotary_emb::rope_i(&k, &cos, &sin)?),
            };
            let (k, v) = match l.cache.take() {
                Some((pk, pv)) => (Tensor::cat(&[&pk, &k], 2)?, Tensor::cat(&[&pv, &v], 2)?),
                None => (k, v),
            };
            l.cache = Some((k.clone(), v.clone()));
            // Grouped heads: each key/value head serves heads / kv_heads query heads.
            let rep = c.heads / c.kv_heads;
            let kt = pos + t;
            let k = k.unsqueeze(2)?.expand((1, c.kv_heads, rep, kt, c.head_dim))?.reshape((1, c.heads, kt, c.head_dim))?;
            let v = v.unsqueeze(2)?.expand((1, c.kv_heads, rep, kt, c.head_dim))?.reshape((1, c.heads, kt, c.head_dim))?;
            let mut s = (q.matmul(&k.t()?.contiguous()?)? * (1.0 / (c.head_dim as f64).sqrt()))?;
            if let Some(m) = &mask {
                s = s.broadcast_add(m)?;
            }
            let p = candle_nn::ops::softmax_last_dim(&s)?;
            let a = p.matmul(&v.contiguous()?)?.transpose(1, 2)?.reshape((1, t, c.heads * c.head_dim))?;
            x = (x + l.wo.forward(&a)?)?;
            let h = rms(&x, &l.ffn_norm, c.eps)?;
            let g = l.gate.forward(&h)?.silu()?;
            let u = l.up.forward(&h)?;
            x = (x + l.down.forward(&(g * u)?)?)?;
        }
        Ok(x)
    }

    /// The last position's hidden state → logits over the vocabulary. Only on the head.
    pub fn logits(&self, x: &Tensor) -> Result<Vec<f32>> {
        let (norm, out) = self.head.as_ref().context("this part has no output layer")?;
        let t = x.dim(1)?;
        let last = x.narrow(1, t - 1, 1)?;
        let h = rms(&last, norm, self.cfg.eps)?;
        Ok(out.forward(&h)?.flatten_all()?.to_vec1::<f32>()?)
    }

    /// Keep only the first `n` positions (a new turn that shares the start of the last one
    /// reuses it; anything else starts over).
    pub fn truncate(&mut self, n: usize) -> Result<()> {
        for l in &mut self.layers {
            if let Some((k, v)) = l.cache.take() {
                let have = k.dims()[2];
                if n > 0 && n <= have {
                    l.cache = Some((k.narrow(2, 0, n)?.contiguous()?, v.narrow(2, 0, n)?.contiguous()?));
                }
            }
        }
        Ok(())
    }

    /// How many positions are cached.
    pub fn cached(&self) -> usize {
        self.layers.first().and_then(|l| l.cache.as_ref()).map(|(k, _)| k.dims()[2]).unwrap_or(0)
    }

    pub fn metadata(&self) -> &std::collections::HashMap<String, gguf_file::Value> {
        &self.gguf.ct.metadata
    }
}

/// Greedy or temperature sampling with top-p, from a seed (no outside randomness).
pub struct Sampler {
    pub temperature: f32,
    pub top_p: f32,
    state: u64,
}

impl Sampler {
    pub fn new(temperature: f32, top_p: f32, seed: u64) -> Self {
        Sampler { temperature, top_p, state: seed | 1 }
    }
    fn rand(&mut self) -> f32 {
        // xorshift64*
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        ((self.state.wrapping_mul(0x2545F4914F6CDD1D) >> 40) as f32) / (1u64 << 24) as f32
    }
    pub fn pick(&mut self, logits: &[f32]) -> u32 {
        if self.temperature <= 0.0 {
            return argmax(logits);
        }
        let max = logits.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let mut p: Vec<(u32, f32)> = logits.iter().enumerate().map(|(i, &l)| (i as u32, ((l - max) / self.temperature).exp())).collect();
        p.sort_by(|a, b| b.1.total_cmp(&a.1));
        let sum: f32 = p.iter().map(|x| x.1).sum();
        let mut acc = 0.0;
        let mut keep = p.len();
        for (i, x) in p.iter().enumerate() {
            acc += x.1 / sum;
            if acc >= self.top_p {
                keep = i + 1;
                break;
            }
        }
        let p = &p[..keep];
        let total: f32 = p.iter().map(|x| x.1).sum();
        let mut r = self.rand() * total;
        for x in p {
            r -= x.1;
            if r <= 0.0 {
                return x.0;
            }
        }
        p[p.len() - 1].0
    }
}

pub fn argmax(v: &[f32]) -> u32 {
    v.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i as u32).unwrap_or(0)
}

/// Split `n` layers into `parts` ranges, in proportion to `weights` (free memory, say).
pub fn split_layers(n: usize, weights: &[f64]) -> Vec<Range<usize>> {
    let total: f64 = weights.iter().sum::<f64>().max(f64::MIN_POSITIVE);
    let mut out = vec![];
    let mut start = 0;
    let mut acc = 0.0;
    for (i, w) in weights.iter().enumerate() {
        acc += w;
        let end = if i + 1 == weights.len() { n } else { ((acc / total) * n as f64).round() as usize }.clamp(start, n);
        out.push(start..end);
        start = end;
    }
    out
}

/// Hidden states as plain little-endian f32 bytes and back (what travels between computers).
pub fn to_bytes(x: &Tensor) -> Result<(usize, usize, Vec<u8>)> {
    let (_, t, h) = x.dims3()?;
    let v = x.flatten_all()?.to_dtype(DType::F32)?.to_vec1::<f32>()?;
    let mut b = Vec::with_capacity(v.len() * 4);
    for f in v {
        b.extend_from_slice(&f.to_le_bytes());
    }
    Ok((t, h, b))
}

pub fn from_bytes(t: usize, h: usize, b: &[u8]) -> Result<Tensor> {
    anyhow::ensure!(b.len() == t * h * 4, "hidden states of a wrong size");
    let v: Vec<f32> = b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    Ok(Tensor::from_vec(v, (1, t, h), &Device::Cpu)?)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use candle_core::quantized::gguf_file::Value;

    /// A tiny random model of the given architecture, written as a real GGUF file.
    pub fn tiny(path: &Path, arch: &str, layers: usize) -> Result<()> {
        let (hidden, heads, kv, hd, ffn, vocab) = (64usize, 4usize, 2usize, 16usize, 128usize, 96usize);
        let dev = Device::Cpu;
        let mut seed = 7u64;
        let mut rnd = |shape: &[usize], scale: f32| -> Result<Tensor> {
            let n: usize = shape.iter().product();
            let v: Vec<f32> = (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    ((seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * scale
                })
                .collect();
            Ok(Tensor::from_vec(v, shape, &dev)?)
        };
        let q8 = |t: Tensor| -> Result<QTensor> { Ok(QTensor::quantize(&t, GgmlDType::Q8_0)?) };
        let f32q = |t: Tensor| -> Result<QTensor> { Ok(QTensor::quantize(&t, GgmlDType::F32)?) };
        let mut ts: Vec<(String, QTensor)> = vec![];
        ts.push(("token_embd.weight".into(), q8(rnd(&[vocab, hidden], 1.0)?)?));
        for i in 0..layers {
            let p = format!("blk.{i}");
            ts.push((format!("{p}.attn_norm.weight"), f32q((rnd(&[hidden], 0.2)? + 1.0)?)?));
            ts.push((format!("{p}.attn_q.weight"), q8(rnd(&[heads * hd, hidden], 0.3)?)?));
            ts.push((format!("{p}.attn_k.weight"), q8(rnd(&[kv * hd, hidden], 0.3)?)?));
            ts.push((format!("{p}.attn_v.weight"), q8(rnd(&[kv * hd, hidden], 0.3)?)?));
            ts.push((format!("{p}.attn_output.weight"), q8(rnd(&[hidden, heads * hd], 0.3)?)?));
            if arch == "qwen3" {
                ts.push((format!("{p}.attn_q_norm.weight"), f32q((rnd(&[hd], 0.2)? + 1.0)?)?));
                ts.push((format!("{p}.attn_k_norm.weight"), f32q((rnd(&[hd], 0.2)? + 1.0)?)?));
            }
            ts.push((format!("{p}.ffn_norm.weight"), f32q((rnd(&[hidden], 0.2)? + 1.0)?)?));
            ts.push((format!("{p}.ffn_gate.weight"), q8(rnd(&[ffn, hidden], 0.3)?)?));
            ts.push((format!("{p}.ffn_up.weight"), q8(rnd(&[ffn, hidden], 0.3)?)?));
            ts.push((format!("{p}.ffn_down.weight"), q8(rnd(&[hidden, ffn], 0.3)?)?));
        }
        ts.push(("output_norm.weight".into(), f32q((rnd(&[hidden], 0.2)? + 1.0)?)?));
        ts.push(("output.weight".into(), q8(rnd(&[vocab, hidden], 1.0)?)?));
        // A byte-level vocabulary: the 94 printable bytes plus two control tokens.
        let mut toks: Vec<Value> = (33u8..=126).map(|b| Value::String((b as char).to_string())).collect();
        toks.push(Value::String("<|im_start|>".into()));
        toks.push(Value::String("<|im_end|>".into()));
        let types: Vec<Value> = (0..vocab).map(|i| Value::I32(if i >= 94 { 3 } else { 1 })).collect();
        let a = arch.to_string();
        let md: Vec<(String, Value)> = vec![
            ("general.architecture".into(), Value::String(a.clone())),
            (format!("{a}.block_count"), Value::U32(layers as u32)),
            (format!("{a}.embedding_length"), Value::U32(hidden as u32)),
            (format!("{a}.attention.head_count"), Value::U32(heads as u32)),
            (format!("{a}.attention.head_count_kv"), Value::U32(kv as u32)),
            (format!("{a}.attention.key_length"), Value::U32(hd as u32)),
            (format!("{a}.attention.layer_norm_rms_epsilon"), Value::F32(1e-6)),
            (format!("{a}.rope.freq_base"), Value::F32(10000.0)),
            (format!("{a}.context_length"), Value::U32(256)),
            ("tokenizer.ggml.model".into(), Value::String("gpt2".into())),
            ("tokenizer.ggml.pre".into(), Value::String("qwen2".into())),
            ("tokenizer.ggml.tokens".into(), Value::Array(toks)),
            ("tokenizer.ggml.merges".into(), Value::Array(vec![])),
            ("tokenizer.ggml.token_type".into(), Value::Array(types)),
            ("tokenizer.ggml.eos_token_id".into(), Value::U32(95)),
        ];
        let mdr: Vec<(&str, &Value)> = md.iter().map(|(k, v)| (k.as_str(), v)).collect();
        let tsr: Vec<(&str, &QTensor)> = ts.iter().map(|(k, v)| (k.as_str(), v)).collect();
        let mut f = File::create(path)?;
        gguf_file::write(&mut f, &mdr, &tsr)?;
        Ok(())
    }

    fn close(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    /// The same tokens through one part and through three: the same logits, step after step.
    fn split_matches(arch: &str) -> Result<()> {
        let dir = std::env::temp_dir().join(format!("pf-pipe-test-{arch}-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let m = dir.join("tiny.gguf");
        tiny(&m, arch, 6)?;
        let mut one = Part::load(&m, 0..6, true)?;
        let mut a = Part::load(&m, 0..2, true)?;
        let mut b = Part::load(&m, 2..5, false)?;
        let mut c = Part::load(&m, 5..6, false)?;
        let prompt = [3u32, 17, 40, 5, 61];
        let run_one = |p: &mut Part, ids: &[u32], pos: usize| -> Result<Vec<f32>> {
            let x = p.embed(ids)?;
            let x = p.forward(&x, pos)?;
            p.logits(&x)
        };
        let mut run_three = |ids: &[u32], pos: usize| -> Result<Vec<f32>> {
            let x = a.embed(ids)?;
            let x = a.forward(&x, pos)?;
            // Through the bytes that travel between computers.
            let (t, h, by) = to_bytes(&x)?;
            let x = b.forward(&from_bytes(t, h, &by)?, pos)?;
            let x = c.forward(&x, pos)?;
            a.logits(&x)
        };
        let mut l1 = run_one(&mut one, &prompt, 0)?;
        let mut l3 = run_three(&prompt, 0)?;
        assert!(close(&l1, &l3) < 1e-4, "prefill differs by {}", close(&l1, &l3));
        let mut pos = prompt.len();
        for _ in 0..4 {
            let t1 = argmax(&l1);
            assert_eq!(t1, argmax(&l3));
            l1 = run_one(&mut one, &[t1], pos)?;
            l3 = run_three(&[t1], pos)?;
            assert!(close(&l1, &l3) < 1e-4, "step at {pos} differs by {}", close(&l1, &l3));
            pos += 1;
        }
        // Going back: forget the last two positions and feed them again.
        one.truncate(pos - 2)?;
        let again = run_one(&mut one, &[3, 4], pos - 2)?;
        let mut fresh = Part::load(&m, 0..6, true)?;
        let x = fresh.embed(&prompt)?;
        fresh.forward(&x, 0)?;
        assert_eq!(one.cached(), pos);
        assert!(again.iter().all(|v| v.is_finite()));
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }

    #[test]
    fn qwen3_split_matches_whole() -> Result<()> {
        split_matches("qwen3")
    }

    #[test]
    fn llama_split_matches_whole() -> Result<()> {
        split_matches("llama")
    }

    #[test]
    fn layers_split_by_weight() {
        assert_eq!(split_layers(28, &[1.0, 1.0]), vec![0..14, 14..28]);
        assert_eq!(split_layers(28, &[3.0, 1.0]), vec![0..21, 21..28]);
        assert_eq!(split_layers(10, &[1.0, 1.0, 1.0]), vec![0..3, 3..7, 7..10]);
    }

    #[test]
    fn prefill_equals_token_by_token() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("pf-pipe-test-pre-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let m = dir.join("tiny.gguf");
        tiny(&m, "qwen3", 3)?;
        let ids = [10u32, 20, 30, 40];
        let mut a = Part::load(&m, 0..3, true)?;
        let x = a.embed(&ids)?;
        let y = a.forward(&x, 0)?;
        let la = a.logits(&y)?;
        let mut b = Part::load(&m, 0..3, true)?;
        let mut lb = vec![];
        for (i, id) in ids.iter().enumerate() {
            let x = b.embed(&[*id])?;
            let y = b.forward(&x, i)?;
            lb = b.logits(&y)?;
        }
        assert!(close(&la, &lb) < 1e-3, "differs by {}", close(&la, &lb));
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }
}
