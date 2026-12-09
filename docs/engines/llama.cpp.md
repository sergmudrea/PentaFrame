# llama.cpp

- **Project:** https://github.com/ggml-org/llama.cpp — **license:** MIT (its `LICENSE` ships in the build).
- **Program:** `llama-server` (OpenAI-style HTTP API), run as a separate process; nothing of
  llama.cpp is compiled into PentaFrame.
- **Build:** made in the farm's CI by `lab/ci/build-llama.sh`: two static programs,
  `llama-server-avx2` (AVX2/FMA/F16C) and `llama-server` (any x86-64); the agent picks by the
  processor. The version (tag and commit) is in the build's `VERSION` and shown in the panel.
- **Models:** GGUF.
- **Mode:** federated (a whole model on one computer). Shard mode (`rpc-server`) is stage 3.
- **Hardware:** x86-64 processors; ARM and graphics cards (CUDA, ROCm, Vulkan) come later.
- **Recommendation by hardware:** under 8 GB of memory — small models (up to ~3B) with a
  2048-token context and one request at a time; 8–16 GB — up to ~8–14B at 4 bits; a graphics
  card with 6+ GB — a model that fits its memory (once GPU builds are added).
- **Known limits:** one model per computer; no graphics card use yet; the context and the
  number of parallel requests are set per computer (panel or API).
