# PentaFrame Engines

Language models on the farm's computers behind one OpenAI-compatible address. PentaFrame does
not run models itself: every engine is a separate program on a computer of the farm, driven
through an adapter (`pf-engine`'s `EngineAdapter`). Stage 1: llama.cpp, a whole model per
computer (federated mode).

## How it works

```
programs (Open WebUI, scripts, agents)
        │  https://<farm>:7700/v1  (a program key)
        ▼
control node: pf-registry ── scheduler ── store (engine build + GGUF models, SHA-256)
        │  heartbeats: what each computer should run
        ▼
computers: pf-agent ── pf-engine (llama-server, its own user, port closed to strangers)
```

1. The owner brings the engine build and a model into the farm's store: by a file
   (no internet) or by a button with the `allow_downloads` switch on. The build comes from the
   farm's own release and is checked against its signed `SHA256SUMS`.
2. The owner turns the engine on per computer and picks the model. Nothing starts by itself.
3. The computer fetches the build and the model from the farm (never from the internet),
   checks their SHA-256 and starts `llama-server` as the hardened service `pf-engine`.
4. With the `gateway` switch on, `/v1/chat/completions` with the model's name goes to a
   computer that has it ready: the least busy for its measured speed. A computer that fails
   is skipped and the request goes to another (at most 2 more tries); with none free, the
   request waits in line up to a minute. Answers that are not streamed are sent only once
   whole, so a computer pulled out midway loses nothing.
   Other model names on `/v1` go to the farm's AI chat, as before.

## Switches (all off by default)

| Switch | Stage 1 | What it does |
| --- | --- | --- |
| `gateway` | yes | The engines' side of the `/v1` address |
| `allow_downloads` | yes | Download buttons for the engine build and models |
| `cloud_fallback` | later | An outside AI when the farm is busy |
| `shard_mode` | stage 3 | One model over several computers |
| `public_swarm` | stage 3+ | Internet swarms (Petals, Parallax) |

Per computer: on/off, pause (panel), and on the computer itself `pf-agent pause` (the engine
stops at once, its memory is free within 10 seconds, and the farm cannot start it again until
`pf-agent resume`). Every change is written to the farm's log.

## Security

- The engine runs as a systemd service under a user of its own (`DynamicUser`), with the
  system read-only, its own `/tmp`, no new privileges, a memory limit, low CPU and disk
  priority, and is stopped (or killed) within 10 seconds.
- Its port (7710 by default) is closed by nftables to everyone but the farm's computers.
- It answers only with its own key, which only the gateway knows; the key is read from a
  systemd credential and never appears on a command line or in the panel.
- Programs reach the models only through the gateway, with a program key or the admin's.

## API

| | |
| --- | --- |
| `GET /api/v1/engines` | state: switches, store, computers, recommendations |
| `PUT /api/v1/engines/switches` | `{"name": "gateway", "on": true}` |
| `PUT /api/v1/engines/nodes/{id}` | `{"on": true, "model": "qwen3-0.6b", "paused": false, "ctx": 0, "parallel": 0, "port": 0}` |
| `POST /api/v1/engines/local` | `{"kind": "model"\|"build", "name": "...", "path": "<a file in the farm's files>"}` |
| `POST /api/v1/engines/models` | `{"name": "...", "url": "https://.../x.gguf"}` (allow_downloads) |
| `POST /api/v1/engines/build` | the build from the farm's signed release (allow_downloads) |
| `DELETE /api/v1/engines/models/{name}` | |
| `GET /v1/models`, `POST /v1/chat/completions` | OpenAI-compatible |

Console and Telegram: `/engines`.

## Engines

- [llama.cpp](engines/llama.cpp.md) — stage 1.

## Measurements

Only numbers measured on real computers go here.

| Date | Computer | Engine | Model | Generation | Prompt | Engine memory |
| --- | --- | --- | --- | --- | --- | --- |
| 2026-12-09 | the ready farm VM (VirtualBox, 1 thread, 2.4 GB, AVX2) | llama.cpp b13119, cpu-avx2 | Qwen3 0.6B Q4_K_M | 4.5–6.3 tok/s | 15.7 tok/s | 680–770 MB |

CI (GitHub runner, two engines on one machine, Qwen3 0.6B): 20 requests at once answered by
both; one engine paused in the middle of 20 requests stopped in 0.5 s with none lost.
