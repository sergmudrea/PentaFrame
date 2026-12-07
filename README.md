# PENTAFRAME

**English** · [Русский](README.ru.md)

**A self-healing home lab from retired office PCs for about $200.**
Plug a computer into the farm switch and it installs itself and joins. Give the farm a task in plain words and its AI does it.

[![ci](https://github.com/sergmudrea/PentaFrame/actions/workflows/ci.yml/badge.svg)](https://github.com/sergmudrea/PentaFrame/actions)

📖 **[Full reference](docs/reference.md)**: every part, panel section, button, console rule, Telegram command, installer option, config key and API call.

---

## Contents

- [Why PENTAFRAME](#why-pentaframe)
- [Why](#why)
- [What you can do with it](#what-you-can-do-with-it)
- [A $200 home lab](#a-200-home-lab)
- [How it works](#how-it-works)
- [Features](#features)
- [Getting started](#getting-started)
- [Documentation](#documentation)
- [Repository layout](#repository-layout)
- [Status and testing](#status-and-testing)
- [Relation to PENTAFRAME](#relation-to-pentaframe)

---

## Why PENTAFRAME

**What it is.** PENTAFRAME turns any computers you have into one home server that installs, heals and runs itself, and that you manage by talking to an AI. Old office PCs, laptops, a gaming desktop, a Raspberry Pi: plug them in, and they become one pool of power, storage and services.

**Why it is needed.**
- **Good computers end up in the bin.** A 5-year-old office PC is retired while it still has a working CPU, memory and disk. Alone it is weak; ten of them are a serious server. Nobody joins them because it takes days of expert work.
- **Computing moved to rented clouds.** Files, photos, AI, backups and work tools live on someone else's servers, paid monthly, under someone else's rules. Running your own was possible, but only for administrators.
- **Clustering is solved, but only for experts.** Kubernetes, network boot, certificates and VPNs already do everything needed. They are just too hard to put together at home.

**How PENTAFRAME does it.**
- **Plug and play.** A machine boots from the network or a USB stick, installs itself and joins. No setup screens, no per-machine configuration.
- **The administrator is an AI.** You write "set up a cloud for the family photos with a nightly backup" in a chat, Telegram or the panel. One AI does the work, a second one checks it, and risky steps wait for your "yes".
- **Any hardware, any OS.** x86 and ARM, laptops with a battery as a UPS, GPUs used by AI and video services, Windows and macOS computers lending a VM.
- **It survives failures.** Three control nodes, services move off a dead machine, and data disks are encrypted with each machine's own TPM.
- **Open and private.** Apache-2.0, everything runs at home, and AI can be fully local.

**How it should change computing.**
1. **Power you own adds up.** A new task does not mean a new computer or a bigger subscription: you plug in one more used machine and the farm grows. Computing becomes like building blocks, not appliances.
2. **Nothing useful is thrown away.** Every retired PC, laptop or board stays useful for years as part of the farm.
3. **You state the goal, not the steps.** Installing, updating, fixing and wiring services together stop being skills a person needs. People state goals; the farm's AI carries them out and shows its work.
4. **Your data and your AI stay at home.** A family, a small business, a school or a lab gets its own cloud, its own AI and its own remote access, without renting them.
5. **Computing for everyone, for about $200.** What used to need a server room and an administrator fits on a shelf and is run from a phone.

**Honest limits.** One ordinary program does not get faster by spreading over machines: the farm shares services and jobs, not a single app. The project is young; it is checked in CI on emulated hardware, not yet at scale on real machines.

## Why

Used office mini PCs — Lenovo ThinkCentre Tiny, Dell OptiPlex Micro, HP EliteDesk Mini — sell for a fraction of their price. One is weak. Several are a real server, but joining them today means days of manual configuration: installing systems, keys, Kubernetes, networks, storage, remote access.

**PENTAFRAME Pre-Model** does all of that for you:

1. **Plug and play.** A computer plugged into the farm switch boots over the network, installs Debian 13 to its disk, joins the cluster, and shows up in the web panel with its CPU, memory and disks.
2. **One server out of many machines.** The farm decides where each service runs, moves work off a failed node, and survives the loss of a control node.
3. **Any computer.** Tiny PCs, laptops (lid closed, battery as a UPS), big desktops with GPUs, rack servers, Raspberry Pi 4/5; Windows, macOS and FreeBSD computers join through a plugin and lend the farm a VM. → [docs/any-hardware.md](docs/any-hardware.md)
4. **Reachable from anywhere.** VPN with a QR code, a daily "farm is online" email, a desktop in the browser, RustDesk, USB over the network.
5. **A brain.** An AI orchestrator (DeepSeek by default) carries out tasks on the farm — installs, configures, builds documents — while a second AI checks the result and risky steps wait for your approval.
6. **Talk to it from anywhere, through anything.** The panel chat, any OpenAI-compatible chat app (Open WebUI, LibreChat, Chatbox) and a Telegram bot, all at once; several AI providers with automatic fallback. The same brain also runs **on one ordinary computer** as a personal AI agent (an OpenClaw alternative) that hands work to the farm.

> The farm is not "one big computer": an ordinary program does not run on the cores of other machines. Work is shared at the level of services and jobs.

## What you can do with it

| Goal | How |
|---|---|
| **Your own cloud and media library** instead of paid services | **Files** and **Media server** from the catalog; data on a NAS or on node disks |
| **A remote workstation** | VPN + **Desktop**: open it from a café, everything runs at home |
| **Reach home computers and hardware from anywhere** | VPN + own **RustDesk** (screen, files) + **USB over the network** (dongles, programmers, PLC adapters) + RDP to Windows |
| **A personal AI agent on your PC** that does things, like OpenClaw | `deploy/install-standalone.sh` on any Linux PC; chat from the browser, Open WebUI or Telegram |
| **Delegate work in plain words** | **Farm brain**: "install X", "configure a backup", "build a report from these files"; one AI works, another verifies |
| **Your own AI without subscriptions** | **Local AI** (Ollama) lands on the strongest node |
| **A home lab**: test benches, CI, a pentest range, an OT/ICS stand | your own Docker images from the panel, HexStrike tools for the brain, jobs across N nodes |
| **Heavy computing**: rendering, transcoding, data processing | **Jobs**: N pieces in parallel on different nodes |
| **Ad blocking and monitoring for the whole home** | **Ad blocker** (AdGuard) and **Monitoring** (Uptime Kuma) |
| **Use hardware that gathers dust** | every old Tiny, laptop, Windows desktop or Mac gives the farm its power |

Typical path: **a Tiny as control node → 2–3 more Tiny PCs → a NAS → VPN on your phone → the daily email → desktop, services and the brain.** Then you just plug in more machines.

## A $200 home lab

An example; used prices vary a lot by country — check your local market.

| Part | Example | Typical used price |
|---|---|---|
| 3 × mini PC | Lenovo M700/M900 Tiny, i5-6500T, 8 GB, SSD | $40–70 each |
| Gigabit switch, 8 ports | any unmanaged | $15–20 |
| USB-Ethernet adapter | for the control node's second network | $10 |
| Patch cables | | $5–10 |
| **Total** | 12 threads, 24 GB RAM, 3 disks | **≈ $150–220** |

The farm itself is free (Apache-2.0). The AI brain uses the DeepSeek API: cents per task (see [docs/brain.md](docs/brain.md#what-it-costs)). A Lenovo M600 (Celeron J3710) is cheaper but weak: fine as a control node or storage, not for heavy work or a local AI.

## How it works

```
                    home router ── internet (VPN in: UDP 51820)
                          │
            ┌─────────────┴──────────────┐
            │  control node(s)            │  pf-registry: panel, API, orchestrator, brain,
            │  e.g. a Tiny PC             │    leader election, network-boot decisions
            │                             │  k3s server · dnsmasq · nginx · WireGuard · NAT
            └─────────────┬──────────────┘
                          │ station switch = the farm "bus" (10.77.0.0/24)
      ┌──────────────┬────┴─────────┬──────────────┬────────────────┐
   Tiny node      Tiny node     Linux PC       Windows/Mac       NAS / printer
   pf-agent       pf-agent      pf-agent       plugin + VM       external device
   k3s agent      k3s agent     (one command)  node
```

| Piece | Runs on | Role |
|---|---|---|
| [`pf-agent`](crates/README.md) | every node | hardware passport → join → heartbeat; promote/demote, sleep, USB sharing; on other OSes: runs the farm VM |
| [`pf-registry`](crates/README.md) | every control node | node registry, leader election, orchestrator, web panel `:7700`, network-boot decisions `:8081`, remote access, farm brain |
| [k3s](https://k3s.io) | every node | Kubernetes: runs containers, moves them off failed nodes |
| [`pxe/`](pxe/README.md) | control node | DHCP/TFTP (dnsmasq), Debian 13 image, disk installer, installers for other computers |
| [`hardware/dock/`](hardware/dock/README.md) | — | a dock for 3/6/9 nodes: trays, coiled cables, 48 V power, two networks |

A node's life: power on → network boot → the registry decides *install* or *boot from disk* by MAC → the agent sends its passport → trusted mode approves at once (strict mode: approve in the panel with the code on the node's screen) → a signed one-time ticket → join k3s → heartbeats, whose replies carry directives (promote, power off, start the VM, share USB…). More: [docs/architecture.md](docs/architecture.md).

## Features

### Nodes: plug and play
- **Network boot** (PXE → iPXE → HTTP). A new machine installs **Debian 13 to its disk**; an installed one boots locally. A RAM-only mode exists too. → [pxe/](pxe/README.md)
- **Join mode switch in the panel:** *trusted* (nodes join by themselves, default) or *strict* (approve with a 6-digit code from the node's screen).
- **The farm's own subnet** on the station switch: the control node is its router; the home LAN cannot reach in.
- **Ordinary Linux computers** join with one command; **Reinstall** a node with a button.
- **Step-by-step BIOS guide** for the first Tiny PC → [docs/first-unit.md](docs/first-unit.md)
- **USB installer stick** (`pxe/make-usb.sh`) for laptops without Ethernet: installs over Wi-Fi, then hands over to the installed disk.
- **GPUs inside services:** `setup-gpu-node.sh` installs the driver (NVIDIA, AMD, Intel); Local AI, media and speech services land on the node with the card and get it in their container.
- **Any hardware** → [docs/any-hardware.md](docs/any-hardware.md): laptops keep working with the lid closed, never sleep, hold the battery at 80% and report power cuts (the battery is the farm's UPS); GPUs are detected and preferred by AI and media services; Raspberry Pi 4/5 and ARM servers join with one command; server NIC firmware is in the image; `check-hardware.sh` tells what a machine can be. Every node shows its kind, ARM64, GPU and battery in the panel.

### Windows, macOS, FreeBSD
**Start on a Windows computer** (Home too): one PowerShell line downloads a **ready farm VM** (VirtualBox/VMware) that becomes the first control node by itself → [docs/vm.md](docs/vm.md); or the personal agent / first control node in WSL2 → [docs/windows.md](docs/windows.md).

A plugin (the agent built for that OS) lists the computer in the panel. Choose **Worker** or **Control**, and the farm runs a small VM on it (Hyper-V, Lima, bhyve) that joins as an ordinary node; **None** gives the computer back to its owner. → [docs/other-os.md](docs/other-os.md)

### Orchestrator, services, devices
- **One-click services** on k3s with placement rules by memory and role:

  | Service | What | Port |
  |---|---|---|
  | Files | File Browser | 30080 |
  | Media server | Jellyfin | 30096 |
  | Monitoring | Uptime Kuma | 30301 |
  | Local AI | Ollama | 31434 |
  | Ad blocker | AdGuard Home | 30053 |
  | Desktop | Linux desktop (XFCE) in the browser, generated password | 30300 |
  | Own RustDesk | RustDesk server (an AnyDesk alternative) | host network |
  | Speech to text | Speaches (Whisper) | 30800 |
  | Video surveillance | Frigate: recorder and viewer for IP cameras, motion and object detection | 30971 (https) |
  | Camera viewer | go2rtc: live view of IP cameras, light enough for a Raspberry Pi | 31984 |
  | Camera recorder | ring recording in a fixed space: overwrites the oldest, or pauses and asks (`/recorder`) | 30880 |
  | HexStrike | 150+ pentest tools for the assistant (MCP) | 30888 |

- **Your own apps:** any Docker image from the panel, or TOML files in `/etc/pf/catalog/` ([examples](deploy/catalog/)).
- **Divide and rule:** one big computation (a list of hosts, a range of numbers, many files) is cut into parts over every computer and gathered into one result: the Compute form, `/split` in the console and Telegram, or the AI does it itself. → [docs/reference.md](docs/reference.md#18-options-and-divide-and-rule)
- **External devices:** NAS, printers, cameras, servers reachable by name from farm services; service data on an external NAS (NFS).
- **Sleep and wake:** **Sleep** moves the work away and powers a node off; **Wake** uses Wake-on-LAN. **Autosleep** (opt-in): idle wired workers sleep and are woken when work comes; control computers never sleep.
- **Options page:** everything the farm does by itself and what is on, in one place.
- **Any language**: Russian and English built in; any other language is one JSON file ([lang/](lang/README.md)) — the panel, Telegram, the console and the `pf` terminal command use it. `pf` gives the farm console over SSH.
- **Farm view**: a tile per computer with its state, apps and program windows; click one for a command line on it. **Short names** (`@laptop`) and `@this` for the orchestrator.
- **Windows full mode** (`PF_FULL=1`, after a plain warning): Windows itself becomes a farm member — PowerShell commands and programs (background, interactive console, on the user's screen), with or without the farm VM. → [docs/other-os.md](docs/other-os.md#windows-in-full-mode)
- **One console for everything** (the panel's main page and the Telegram bot): `/help` for the farm, `df -h` for the main computer, `@pc1 apt install -y htop` for that computer, `@pc1 /help` about it, plain text for the AI; the input shows where a line goes before Enter. → [docs/personal-agent.md](docs/personal-agent.md#one-line-for-everything-where-it-goes)
- **Log:** every line sent from the panel or Telegram, where it went and the answer, with ✅/❌; keys masked (`/log` in Telegram).
- **Disk running full** on the ready VM: the panel says so and gives the one command that grows the disk (`PF_DISK_GB`). → [docs/vm.md](docs/vm.md#disk-running-full)
- **Panel:** sections for the console (with file attachments), farm, apps, compute, devices, access and settings; light and dark theme; ready mail settings for 24 services. Nodes, load, temperature, service logs, Prometheus metrics. Design notes: [docs/stage3-orchestrator-panel.md](docs/stage3-orchestrator-panel.md)

### Reliability
- **Any node becomes a control node** with one button. With three, the farm survives the loss of any one; a new leader is elected in ~10 seconds.
- **Floating address** (kube-vip): the panel and the join address stay on one IP. → [docs/stage4-control-nodes.md](docs/stage4-control-nodes.md)

### Security
- **HTTPS with the farm's own CA** — a fake server on the LAN gets nowhere.
- **WireGuard** between nodes, **encrypted k3s secrets**.
- **Every node's data disk:** LUKS2 with the key in that machine's **TPM 2.0**, no external hardware needed.
- **Node identity key (Ed25519):** signed requests, one-time join tickets.
- **Panel login:** token + authenticator code (TOTP).

### Remote access → [docs/remote-access.md](docs/remote-access.md)
- **VPN (WireGuard):** add a device in the panel and scan the QR code. The key is shown once; a lost phone is cut off with one button.
- **"Farm is online" email** on start and daily: public address, nodes up, how to get in.
- **Desktop in the browser**, **own RustDesk**, **RDP** to Windows computers.
- **USB over the network (USB/IP):** a dongle or programmer on a node attaches to your laptop as if local.

### Farm brain: our own AI orchestrator → [docs/brain.md](docs/brain.md)
- **What:** you write a task in the panel; the worker AI (**DeepSeek** `deepseek-flash` by default, any OpenAI-compatible API) plans it and runs commands, reads and writes files.
- **Where:** on the control node through `systemd-run`, or on any Linux node through the `pf-brain-exec` pod. The AI knows the node list and picks where to work.
- **Checked:** a second AI — **DeepSeek Pro** or **the farm's local model** — verifies the result. If rejected, the worker fixes it (up to 2 rounds).
- **Safe without nagging:** ordinary steps run by themselves; risky ones (disks, mass deletion, network, passwords, the farm's core, reboot) wait for **Allow**. Every step and its output is in the log.
- **Private mode:** *local AI only* — nothing leaves home.
- **External tools over MCP**, e.g. **HexStrike** (150+ pentest tools) for your own lab; each call waits for approval.
- **Why not OpenClaw:** it is a messenger assistant with a long vulnerability record, not a server orchestrator; HexStrike is a toolset, not a brain.

### Personal agent and "spider" mode → [docs/personal-agent.md](docs/personal-agent.md)
- **Chat, not just tasks:** every task is a conversation — follow-ups, corrections, "yes/no" to approvals.
- **Several chat windows at once:** the panel (also over RustDesk), an **OpenAI-compatible API** (`/v1/chat/completions`, per-app keys) for Open WebUI, LibreChat, Chatbox, phone apps and editors, and a **Telegram bot** with Allow/Deny buttons. Streaming shows the steps as they happen.
- **Several AI providers at once:** DeepSeek, OpenRouter, OpenAI, Groq, Mistral, a local model — a chain per role (worker, verifier); if one fails, the next takes over.
- **On one computer:** `sudo sh deploy/install-standalone.sh` — the brain without a farm (no k3s, no PXE) as a personal agent for that PC.
- **Spider:** the personal agent hands tasks to the farm's brain (`farm_task`) and gets the report back in the same chat.
- **Alerts:** "node offline", "power lost / back / battery low" to Telegram and email.
- **Memory** between conversations, **scheduled tasks** ("03:00 | check the backup") with results in Telegram, **voice messages** (speech to text at home or in the cloud), **its own browser** (headless Chromium; paying, ordering and passwords wait for approval).
- **Chat keys work with 2FA:** a personal agent hands tasks to a farm whose panel is behind 2FA.
- **MCP tools from the panel:** local servers (`npx`, `uvx`: ElevenLabs, filesystem…) and remote ones over Streamable HTTP with tokens (GitHub…); OAuth servers such as Canva through `mcp-remote`.
- **Documents and media:** OCR, PDF, Word/Excel/PowerPoint editing, ffmpeg, speech to text; the agent installs what it needs (`setup-toolbox.sh`).
- **Files travel with tasks:** your computer sends inputs to the farm, the farm works on the right node (GPU, many threads), results come back.

> The panel speaks **English and Russian** — the **EN / RU** button in its header switches, and the choice is remembered. The farm brain answers in the panel's language; the "farm is online" email comes in both.

## Getting started

1. **First computer → control node:** set the BIOS ([first-unit.md](docs/first-unit.md), part A), install Debian 13, run `deploy/bootstrap-control.sh` ([quickstart.md](docs/quickstart.md), step 1).
2. **Farm network and boot server:** `pxe/setup-farm-network.sh`, `pxe/setup-pxe.sh`, build the image ([quickstart.md](docs/quickstart.md), step 2).
3. **Every next node:** check it with `check-hardware.sh`, BIOS once, plug in the cable ([first-unit.md](docs/first-unit.md), part B); laptops without Ethernet, Raspberry Pi and servers: [any-hardware.md](docs/any-hardware.md).
4. **Other computers:** Linux — one command; Windows/macOS/FreeBSD — plugin ([other-os.md](docs/other-os.md)).
5. **Services:** install from the panel; add a NAS under **External devices**.
6. **From outside:** `deploy/setup-remote.sh`, VPN QR code, the email ([remote-access.md](docs/remote-access.md)).
7. **Brain:** paste a DeepSeek key into **Brain settings** and write your first task ([brain.md](docs/brain.md)).
8. **Chat windows and your PC:** chat keys for Open WebUI & co, a Telegram bot, the personal agent on your computer ([personal-agent.md](docs/personal-agent.md)).

**Only want the AI agent on one computer, no farm?** `sudo sh deploy/install-standalone.sh` — see [personal-agent.md](docs/personal-agent.md).
**Fastest start on any computer — a ready farm VM** (VirtualBox/VMware, Windows 10/11 Home or Pro, Linux, Intel Mac): `irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.ps1 | iex` — see [vm.md](docs/vm.md).
**Starting on a Windows laptop?** `irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-windows.ps1 | iex` in PowerShell as administrator — see [windows.md](docs/windows.md).

Binaries and packages: the **[latest release](https://github.com/sergmudrea/PentaFrame/releases/tag/latest)** (rebuilt by every green CI run on main): Linux x86_64/arm64 programs, plugins for Windows/macOS/FreeBSD, the WSL root filesystem, `install-windows.ps1`, checksums. The node image is an artifact of the latest [Actions](https://github.com/sergmudrea/PentaFrame/actions) run.

## Documentation

| Document | What it covers |
|---|---|
| **[docs/reference.md](docs/reference.md)** | **everything, part by part: installers and options, every panel section and button, console rules, Telegram commands, AI and MCP, apps, Windows full mode, updates, disk, log, config, agent flags, API, files** |
| [docs/quickstart.md](docs/quickstart.md) | a farm from scratch: control node, network, image, join modes, security |
| [docs/first-unit.md](docs/first-unit.md) | the first unit: BIOS settings step by step (Lenovo M600), troubleshooting |
| [docs/other-os.md](docs/other-os.md) | Windows, macOS, FreeBSD: plugin, roles, VMs |
| [docs/remote-access.md](docs/remote-access.md) | VPN, "farm is online" email, desktop, RustDesk, USB over IP, RDP |
| [docs/brain.md](docs/brain.md) | the farm brain: settings, risk rules, nodes, MCP/HexStrike, costs, examples |
| [docs/vm.md](docs/vm.md) | a ready farm VM for VirtualBox/VMware: one command, it becomes the first control node by itself |
| [docs/windows.md](docs/windows.md) | Windows: from scratch through WSL2 (agent or first control node), or the plugin for an existing farm |
| [docs/any-hardware.md](docs/any-hardware.md) | laptops, desktops, servers, Raspberry Pi: how each joins, what the farm does for it, the hardware check, the first real launch |
| [docs/personal-agent.md](docs/personal-agent.md) | personal AI agent on one PC; chat windows (Open WebUI, LibreChat, Chatbox, Telegram); several AI providers; handing work to a farm |
| [docs/architecture.md](docs/architecture.md) | architecture overview |
| [docs/roadmap.md](docs/roadmap.md) | what is done and what is next |
| [docs/stage2-autojoin.md](docs/stage2-autojoin.md) · [stage3](docs/stage3-orchestrator-panel.md) · [stage4](docs/stage4-control-nodes.md) | design notes |
| [crates/README.md](crates/README.md) | Rust workspace, join flow, full API, building, trying without hardware |
| [pxe/README.md](pxe/README.md) · [deploy/README.md](deploy/README.md) | network boot, image, installers; deployment scripts |
| [hardware/dock/README.md](hardware/dock/README.md) | the dock station: drawings, trays, power, two networks |
| [lab/README.md](lab/README.md) | test scripts |

Russian versions of everything: [docs/ru/](docs/ru/) · [README.ru.md](README.ru.md).

## Repository layout

| Folder | Contents |
|---|---|
| [`crates/`](crates/README.md) | Rust: `pf-registry`, `pf-agent`, `pf-proto` |
| [`deploy/`](deploy/README.md) | first control node script, systemd units, example config, catalog examples, NFS, remote access, HexStrike MCP, .deb |
| [`pxe/`](pxe/README.md) | network boot, image build, disk installer, farm subnet, installers for other computers |
| [`docs/`](docs/) | guides and design notes; [`docs/ru/`](docs/ru/) — Russian |
| [`hardware/`](hardware/README.md) | the dock and compatible models |
| [`orchestrator/`](orchestrator/README.md) | where the orchestrator code lives |
| [`lab/`](lab/README.md) | end-to-end tests |

## Status and testing

Every push is checked in [GitHub Actions](https://github.com/sergmudrea/PentaFrame/actions):

- unit tests;
- **end-to-end on a real k3s:** 2FA, leader election, signed join, services, jobs, placement, leader failover, the brain's command on a node as root;
- **the Debian 13 image booted in QEMU like a real machine:** the first boot installs, the second boots from disk and joins;
- **Windows/macOS/FreeBSD hosts:** the whole role flow with a simulated hypervisor, on Linux and on a real Mac;
- **remote access:** VPN devices, QR, email settings, service passwords, USB sharing;
- **farm brain:** a scripted fake AI and a fake MCP server — steps, approval, denial, verifier rejection and fix;
- **spider mode:** provider fallback, panel chat, the OpenAI-compatible API (keys, conversations, streaming, approval by "yes"), Telegram with a fake Bot API (also voice), memory, schedules, the browser in real Chromium, a standalone agent delegating to a farm;
- **any hardware:** machine kind, GPUs and battery from a simulated `/sys`, node labels, power alerts, the hardware check script; the USB installer stick booted in QEMU (installs, then boots the disk);
- **Windows from scratch:** the installers parse in real PowerShell; the WSL root filesystem is built and published;
- **the ready farm VM:** built by the installer, a fresh copy boots in QEMU with the token in its BIOS serial and becomes a control node by itself; packed for VirtualBox/VMware and published;
- plugin builds on real Windows, macOS, FreeBSD and arm64 Linux; static binaries and .deb packages.

**Not yet run on real hardware** — including Hyper-V/Lima/bhyve, a real router with WireGuard, a real mailbox, USB devices, the real DeepSeek and Telegram, and real chat apps. The first step is a Lenovo M600 following [first-unit.md](docs/first-unit.md).

License: [Apache-2.0](LICENSE).

## Relation to PENTAFRAME

Pre-Model is the first step of the bigger PENTAFRAME idea: modular computers a person assembles with simple moves. Here the same idea is tested on hardware that already exists, without custom electronics.
