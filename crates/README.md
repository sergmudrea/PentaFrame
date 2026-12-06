# Rust workspace

**English** · [Русский](../docs/ru/crates.md)

| Crate | Runs on | What it does |
|---|---|---|
| `pf-proto` | everywhere | shared types: node passport, API messages, directives |
| `pf-registry` | every control node | registration, approval, one-time tickets, orchestrator, web panel on `:7700`, leader election, network-boot decisions, remote access, farm brain |
| `pf-agent` | every node (Linux, and as a plugin on Windows/macOS/FreeBSD) | hardware passport → registration → ticket → k3s join → heartbeat; promote/demote; USB sharing; host mode with a farm VM |

## Join flow

```
pf-agent                                   pf-registry
   │ POST /api/v1/nodes/register (passport)   │  → pending (strict) / approved (trusted)
   │ GET  /api/v1/nodes/{id}/ticket  … waits ← │  admin: POST /api/v1/nodes/{id}/approve?code=
   │ ← one-time ticket (10 min), signed request│
   │ POST /api/v1/join/redeem (signed)        │  ticket burns
   │ ← JoinConfig: name, address, role, labels,│
   │   k3s server+token, node key, registries │
   │ applies: hostname, systemd-networkd,     │
   │   /etc/rancher/k3s/config.yaml, k3s-agent│
   │ POST /api/v1/nodes/{id}/heartbeat        │  3 misses → offline; reply carries directives
```

## Registry API

All admin calls need `Authorization: Bearer <session>` (token + TOTP via `/api/v1/login`).

| Path | What |
|---|---|
| `POST /api/v1/login` · `/logout` · `GET /api/v1/auth` | sign in: token + 2FA code → session |
| `GET /api/v1/nodes` · `/cluster` · `/leader` · `/settings` | farm state |
| `POST /api/v1/nodes/{id}/approve?code=` · `retire` · `promote` · `demote` · `sleep` · `wake` · `reinstall` | node actions |
| `POST /api/v1/nodes/{id}/role` `{"role":"none|worker|control"}` | role of a Windows/macOS/FreeBSD computer (its VM) |
| `POST /api/v1/nodes/{id}/usb` `{"busid","share"}` | share a node's USB device over the network |
| `GET /api/v1/brain` · `PUT .../settings` · `POST .../tasks` · `GET .../tasks/{id}` · `POST .../tasks/{id}/approve` `{"allow"}` · `.../cancel` · `POST .../tasks/{id}/message` `{"text"}` | farm brain: AI tasks and conversations (tasks also with a chat key) |
| `PUT/GET /api/v1/brain/files/{path}` (admin or chat key) | files for brain tasks: upload inputs, list a folder, download results |
| `GET/POST /api/v1/chat/keys` · `DELETE .../{name}` · `GET/PUT /api/v1/telegram` · `DELETE /api/v1/telegram/chats/{id}` | chat windows: keys for chat apps, the Telegram bot |
| `GET /v1/models` · `POST /v1/chat/completions` (Bearer `pfk_…`) | OpenAI-compatible API for Open WebUI, LibreChat, Chatbox and others |
| `GET /api/v1/remote` · `PUT .../endpoint` · `POST/DELETE .../peers` · `PUT .../notify` · `POST .../notify/test` | remote access: VPN devices, email |
| `PUT /api/v1/settings/approval` · `/settings/storage` | join mode, storage |
| `POST/DELETE /api/v1/devices` | external devices (NAS, printer, camera…) |
| `POST/DELETE /api/v1/custom-apps` | own apps |
| `GET /api/v1/apps` · `POST .../install` · `remove` · `GET .../logs` | services |
| `GET/POST/DELETE /api/v1/jobs` | distributed jobs |
| `GET /metrics` | Prometheus |
| `GET :8081/pxe/boot/{mac}` · `POST :8081/pxe/installed/{mac}` | network-boot decisions |

Node endpoints (`register`, `ticket`, `redeem`, `heartbeat`) are authenticated by the node's identity key and node key.

## Build

```bash
cargo build --release
cargo test
```

For old Tiny PCs build a static binary on your main computer (CI does this too):

```bash
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
```

## Try it without hardware

```bash
# terminal 1
cp deploy/registry.example.toml /tmp/reg.toml   # fix paths and admin_token, set [tls] enabled = false
target/release/pf-registry -c /tmp/reg.toml

# terminal 2 — the agent changes nothing on the system, it writes under ./state/dry-run
target/release/pf-agent --registry http://127.0.0.1:7700 --dry-run --state-dir ./state --once

# a Windows "host" with a simulated hypervisor
target/release/pf-agent --registry http://127.0.0.1:7700 --host-mode --vm-backend fake --os windows --dry-run --state-dir ./host
```

This machine's hardware passport: `pf-agent --passport`. The end-to-end scripts in [lab/e2e/](../lab/e2e/) show complete scenarios.
