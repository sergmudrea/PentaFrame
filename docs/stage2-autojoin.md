# Design notes, stage 2: nodes join by themselves

**English** · [Русский](ru/stage2-autojoin.md)

> Design notes written while building this stage. Some details have moved on since (for example the default join mode is now **trusted**, nodes install Debian to disk by default, and the registry uses rusqlite). Current behaviour: [README](../README.md), [quickstart.md](quickstart.md).

**Goal:** plug in a computer with a network cable, and within 1–2 minutes it is in the cluster taking work. No keyboard, no monitor, not a single manual command.

**Base:** Debian 13 (trixie) everywhere: on the control node and in the worker image.

## 0. The plug-and-play model: like Linux udev, not like Windows

Windows PnP and Linux udev solve the same problem: a device appears, and the system recognises and connects it. We take the **Linux model**: it is native on Debian (Ubuntu is built on the same udev and systemd), open, and driven by small rule files rather than a closed driver registry.

The farm works like udev, at the level of whole computers:

| udev inside one PC | PENTAFRAME at farm level |
|---|---|
| a device is plugged in → `add` event | a node booted over PXE → `discovered` event |
| the kernel reads the device's VID/PID | pf-agent sends a passport: DMI UUID, CPU, RAM, disks |
| a rule in `/etc/udev/rules.d/` decides what to do | a rule decides the node's role |
| a driver or script runs | join k3s, labels, role (compute, storage, GPU) |
| the device is unplugged → `remove` event | heartbeats stop → `offline`, work moves away |

Rule example (draft format):

```yaml
# role rules
match:
  disk_total_gb: ">= 1000"
action:
  role: storage
  labels: { pf/role: storage }
```

So anyone can "explain" to the farm what to do with new hardware with one small file, without programming. (Today the rules live in `[[rules]]` in `registry.toml`.)

## 1. Components

```
Control node (Debian 13)                    Worker (any Tiny/Mini)
┌───────────────────────────────┐           ┌──────────────────────────┐
│ dnsmasq   — DHCP/proxy + TFTP │◄── PXE ───│ BIOS: network boot       │
│ nginx     — kernel, initrd, FS│── HTTP ──►│ Debian (installer / disk)│
│ k3s server — scheduler        │◄─ join ───│ k3s agent                │
│ pf-registry — registry + API  │◄─ REST ───│ pf-agent — node passport │
│ SQLite    — node database     │           │ local disk = data        │
└───────────────────────────────┘           └──────────────────────────┘
```

## 2. Network boot

- **dnsmasq**: either full DHCP for the farm's own subnet, or **proxy-DHCP** next to the home router (the router keeps handing out addresses; dnsmasq only tells nodes where to boot from; no DHCP conflict).
- **iPXE** for both boot modes: `undionly.kpxe` for Legacy BIOS (older Tiny PCs like the M600) and `ipxe.efi` for UEFI.
- **Kernel, initrd and squashfs** over HTTP via nginx — many times faster than TFTP.

## 3. Node image

| Mode | How it works | When |
|---|---|---|
| **Install to disk** (default now) | the installer puts Debian on the node's disk; later boots are local | normal nodes |
| **Diskless (live)** | Debian runs entirely in RAM via `live-boot`; the local disk holds only data and cache | experiments, one image for all |

Built with `mmdebstrap` → squashfs. Inside: Debian 13 minimal, systemd, openssh-server, nfs-common, the k3s binary (nothing is downloaded at boot), `pf-agent`, and **no secrets**: the cluster token is never baked into the image.

## 4. How a node joins the cluster

1. The node boots over PXE and Debian comes up.
2. `pf-agent` collects the passport: MAC, DMI UUID, model, CPU, RAM, disks, network.
3. `POST /api/v1/nodes/register` to pf-registry.
4. pf-registry identifies the node by DMI UUID (MAC as fallback) and names it `pf-<model>-<short id>`.
5. **Approval:** trusted mode approves at once; strict mode keeps it `pending` until approved in the panel.
6. Once approved, pf-registry issues a **one-time ticket** to join k3s.
7. `k3s agent` joins the cluster with automatic labels: `pf/cpu-threads`, `pf/ram-gb`, `pf/model`, `pf/role`.
8. `pf-agent` sends a heartbeat every 30 seconds.

## 5. Node lifecycle

| State | Meaning |
|---|---|
| `pending` | waiting for approval |
| `approved` | may join |
| `active` | in the cluster, taking work |
| `offline` | heartbeats stopped; work moved to other nodes |
| `retired` | removed from the farm |

A node that comes back after a power-off is recognised by its DMI UUID and returns to `active` without approval.

## 6. BIOS settings on every node (once)

- network boot enabled and first in the boot order
- After Power Loss → **Power On**
- **Wake-on-LAN** on, so the orchestrator can wake sleeping nodes

Step by step for the M600: [first-unit.md](first-unit.md).

## 7. Security (at the time of this stage)

- proxy-DHCP answers only PXE requests and leaves other devices alone
- join tickets are one-time and live 10 minutes
- the registry API listens on the local network only; the panel is protected
- SSH to nodes by key only

(Since then: HTTPS with the farm CA, signed requests, TOTP, TPM disk encryption — see [quickstart.md](quickstart.md#what-is-protected).)

## 8. Decisions

- **pf-registry and pf-agent in Rust.** One static binary each (`x86_64-unknown-linux-musl`), no runtime in the image, little RAM and CPU for weak nodes, memory safety for a network service. Stack: `tokio` + `axum`, SQLite, `serde`, `reqwest` + `rustls`. Built in CI, not on the Tiny PCs (compiling Rust on a J3710 is very slow). One Cargo workspace: `pf-registry`, `pf-agent`, and `pf-proto` with the shared types.
