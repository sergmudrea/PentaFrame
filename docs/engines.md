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
| `external_brain` | stage 2 | Jobs: the farm's connected AI joins and checks (data leaves the farm) |
| `cloud_fallback` | later | An outside AI when the farm is busy |
| `shard_mode` | stage 3 | One model over several computers (shard groups, below) |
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

Console and Telegram, with a button for every switch: `/engines`, `/engine switch NAME on|off`, `/engine node @computer on [model] | off | pause | resume | model NAME`, `/engine models`, `/engine jobs`, `/engine job ID`, `/engine run split-summarize TEXT`.

## Stage 2: jobs (map-reduce)

A big job is cut into pieces, the pieces go to the free computers that have the model, their
answers are joined into one, and the result is checked on another computer.

| Recipe | Map (each piece) | Reduce | Check |
| --- | --- | --- | --- |
| `split-summarize` | a summary of each piece (pieces of ~700 tokens, 10% overlap) | one summary of the summaries (in batches when they do not fit) | another computer: every piece in, nothing invented; one more join with its remarks, then `verified: false` |
| `extract-merge` | each file to JSON by the recipe's schema | merged by code, no model | the schema by code; a piece that is not valid JSON gives `verified: false` |

Recipes are YAML files in `recipes/` (built into the farm), not code.

**The queue** is the farm's own, with what NATS JetStream would give here and no extra server:
every job and piece is kept on disk (`engines/jobs/<id>/`, pieces as `blob://<job>/chunk-007`);
after a restart the pieces that were in flight go back in line; a piece is done only when its
answer came back whole (and parsed, for JSON recipes); a failing computer is skipped for that
piece, at most 3 deliveries; pieces fill only free places, so people's own requests still get
through.

**Who joins and checks:** the farm's own model, unless the owner turns on `external_brain`
(then the farm's connected AI does it and the pieces' answers leave the farm).

**API:** `POST /pf/v1/jobs` `{"recipe": "split-summarize", "model": "qwen3-0.6b", "text": "..."}`
or `"paths": ["<files on the farm>"]` (.txt, .md, .csv, .json, .log, .pdf with pdftotext);
`GET /pf/v1/jobs`, `GET /pf/v1/jobs/{id}`, `DELETE /pf/v1/jobs/{id}`. On `/v1/chat/completions`
the model `pf/split-summarize` (or `pf/split-summarize@qwen3-0.6b`) runs a job on the last user
message and answers when it is done and checked. Panel: Computations → AI engines → Jobs.

## Stage 3: one model over several computers (shard groups)

A model that does not fit in one computer's memory is held by several: llama.cpp's RPC mode.
A **group** has a head and workers. The head loads the model and computes; each worker runs
`rpc-server` and lends the head its memory. The group's model appears on `/v1` as
`<model>@shard`.

- Nothing runs until the owner makes a group, turns it on, **and** turns on `shard_mode`.
  Turning `shard_mode` off stops every group; its computers go back to what they did before.
- A computer of a group that is on works only for that group.
- A worker listens only on the farm's encrypted network (k3s flannel over WireGuard,
  interface `flannel-wg`) when there is one, otherwise on its farm address. nftables lets only
  the head reach its port (`50052` by default). `rpc-server` has no key of its own, so this
  firewall rule is what protects it: a worker without nftables is open to its whole network.
- The head starts only when every worker is listening.
- **Plan** (panel button, `POST /api/v1/engines/groups/plan`, `/engine group plan MODEL`) picks
  computers whose free memory together holds 1.2 × the model, head's network first. It also
  names the computers that hold the model alone; for those a group is not needed.
- Speed is bounded by the network between the computers: activations cross it for every
  token. One switch and cables are better than Wi-Fi. No speed figures are given here until
  they are measured on real hardware.

| Where | How |
| --- | --- |
| Panel | AI engines → One model over several computers |
| Telegram | `/engine group`, `/engine group plan MODEL`, `/engine group new NAME MODEL @head @worker…`, `/engine group NAME on\|off\|delete` |
| API | `POST /api/v1/engines/groups`, `DELETE /api/v1/engines/groups/{name}`, `POST /api/v1/engines/groups/plan` |

The engine build in the signed release carries `rpc-server` (llama.cpp built with
`GGML_RPC=ON`). An older build answers "this engine build has no rpc-server".

## Engines

- [llama.cpp](engines/llama.cpp.md) — stage 1.

## Measurements

Only numbers measured on real computers go here.

| Date | Computer | Engine | Model | Generation | Prompt | Engine memory |
| --- | --- | --- | --- | --- | --- | --- |
| 2026-12-09 | the ready farm VM (VirtualBox, 1 thread, 2.4 GB, AVX2) | llama.cpp b13119, cpu-avx2 | Qwen3 0.6B Q4_K_M | 4.5–6.3 tok/s | 15.7 tok/s | 680–770 MB |

CI (GitHub runner, two engines on one machine, Qwen3 0.6B): 20 requests at once answered by
both; one engine paused in the middle of 20 requests stopped in 0.5 s with none lost.

Map-reduce, CI (GitHub runner, 2026-12-09, llama.cpp b13119, Qwen3 0.6B, `split-summarize`,
a fresh document each run so no prompt cache helps; engines of one thread each, all on the
same runner, so this shows the spreading of work, not a network of real computers):

| Engines | Pieces | Per engine | Map | All (map + join + check) | Verified |
| --- | --- | --- | --- | --- | --- |
| 1 | 22 | 22 | 113.8 s | 136.2 s | yes |
| 3 | 22 | 7, 7, 8 | 58.9 s | 82.6 s | yes |

Shard group (stage 3), CI: the real `rpc-server` and a head with `--rpc` on the same runner
answered `qwen3-0.6b@shard` correctly. No speed is given: a model this small needs no group,
and the speed of a real group depends on the network between its computers.
