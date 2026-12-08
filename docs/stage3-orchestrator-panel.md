# Design notes, stage 3: orchestrator and web panel

**English** · [Русский](ru/stage3-orchestrator-panel.md)

> Design notes from this stage. The catalog has grown since (desktop, RustDesk, own apps), storage can be NFS, and the panel uses HTTPS with 2FA. Current behaviour: [README](../README.md).

Both live inside `pf-registry`: one binary on the control node; the panel is at `https://<control node>:7700/`.

## Who decides what

| Layer | Decides |
|---|---|
| **k3s** | which exact node gets a container, restarts on failure, moving off a dead node |
| **PENTAFRAME orchestrator** | *what* to run and *where it may run*: resources, node requirements, role preference |

The orchestrator does not invent its own scheduler. It turns "install the media server" or "run this job in 12 pieces" into Kubernetes manifests with placement rules on the `pf/*` labels nodes got when they joined:

- **hard rule**: the node must have at least N GB of memory (`pf/ram-gb`);
- **soft rule**: prefer a node with the given role (`pf/role`: storage, heavy, compute…);
- **resource requests**: CPU and memory, so k3s does not overload weak nodes.

Manifests are built as JSON objects in code, not templates, so user input cannot inject YAML.

## One-click services (initial set)

| Service | What it is | Requires | Prefers | Port |
|---|---|---|---|---|
| Files | FileBrowser Quantum | 2 GB RAM | storage | 30080 |
| Media server | Jellyfin | 4 GB RAM | storage | 30096 |
| Monitoring | Uptime Kuma | 2 GB RAM | — | 30301 |
| Local AI | Ollama | 8 GB RAM | heavy | 31434 |

Service data lives on the node's disk in `/var/lib/pf-data/<service>` (or on NFS). Removing a service keeps its data.

## Jobs: distributed computing

A job is a container run N times (pieces), M at a time, spread across nodes. Each piece gets its number in `$JOB_COMPLETION_INDEX` and uses it to pick its share of the work: video frames, a range of numbers, a slice of files.

Example: render 12 frames, 3 at a time —

```json
{ "name": "render-frames", "image": "alpine:3",
  "command": ["sh", "-c", "echo frame $JOB_COMPLETION_INDEX on $(hostname)"],
  "completions": 12, "parallelism": 3 }
```

## API

The full list is in [crates/README.md](../crates/README.md#registry-api).

## Panel

- tiles: nodes up, threads, free memory, disks, waiting for approval, offline
- node table: model, CPU, role, memory, live load, address; approve and retire buttons (with a second-press confirmation)
- service cards: install/remove, which node runs it, link
- job form and per-piece progress
- refreshes every 5 seconds, works on a phone

## The control node can work too

Labels `pf/*` are set by the agent. If the control node should also take work, give it labels when installing k3s:

```bash
curl -sfL https://get.k3s.io | sh -s - server \
  --node-label pf/role=compute --node-label pf/ram-gb=8 --node-label pf/cpu-threads=4
```

Without labels it only manages — fine for a farm of several machines.
