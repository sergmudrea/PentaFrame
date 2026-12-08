# PENTAFRAME

**English** · [Русский](README.ru.md)

**Plug in any old computer and it becomes part of your home lab: your own hardware, your own AI, no cloud and no expensive kit. A pentest machine, team access and an AI admin come with it.**

No weekends lost to Kubernetes, VPNs and certificates, no zoo of tools, subscriptions and logins. Plug it in and it rolls.

[![ci](https://github.com/sergmudrea/PentaFrame/actions/workflows/ci.yml/badge.svg)](https://github.com/sergmudrea/PentaFrame/actions) · Apache-2.0 · written in Rust · 📖 **[Full reference](docs/reference.md)** · ✅ **[Checklist: done, to do, ideas](CHECKLIST.md)**

---

## Sound familiar?

- **Old PCs and laptops gather dust,** and turning them into a lab means days of installing systems, Kubernetes, networks, keys and storage by hand.
- **Your pentest lab is a zoo.** Kali in one VM, scanners somewhere else, a VPN from one vendor, remote access from another, each with its own price, login and update schedule.
- **One laptop is not enough.** A scan of a whole subnet, a wordlist, a render or a pile of files takes all night on one machine, while the other computers in the room sit idle.
- **Your team needs the lab machines** from anywhere, without handing out passwords and without guessing who did what.
- **You would rather say what you want** — "scan this network", "install Nextcloud", "why is pc2 slow?" — from your phone or Telegram than type it out by hand.

PENTAFRAME is one thing instead of all of that.

## Try it in 5 minutes

A ready farm in a VM (VirtualBox or VMware) on Windows 10/11, Linux or an Intel Mac. No admin rights needed on Windows:

```powershell
irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.ps1 | iex
```

The panel opens in the browser. Then plug in real computers: each one boots from the network or a USB stick, installs itself and appears in the panel. → [docs/vm.md](docs/vm.md) · [all ways to start](#getting-started)

## What you get

**1. A home lab from any hardware: plug it in and it rolls.**
Office mini PCs, laptops (lid closed, battery as a UPS), gaming desktops with GPUs, servers, Raspberry Pi; Windows, macOS and FreeBSD join with a plugin. The farm decides where each service runs, moves work off a dead machine and survives the loss of a control computer. Ready services in one click (files, media, local AI, monitoring, ad blocking, desktops, cameras), plus any Docker image of your own.

**2. A pentest machine.**
- Kali, Parrot, Ubuntu, Debian, Fedora, Arch and Alpine consoles on any farm computer in one click, in the panel, in Telegram or over SSH.
- **Many farms, one panel:** other farms as islands; tap one and the whole panel works with it. Access by an invitation token with a level, one way or both ways.
- **Password manager:** encrypted in the browser (AES-256-GCM, PBKDF2 600k), the farm sees only ciphertext; showing a password needs a 2FA code.
- **Virtual machines on farm computers:** `@tiny1 /vm kali` — Kali, Debian, Ubuntu, a cloud image or your own ISO (Windows, Parrot) on QEMU/KVM; the screen in the browser, SSH through a port, snapshots for labs. → [docs/reference.md](docs/reference.md#27-virtual-machines-on-farm-computers)
- **Divide and rule:** one big job is split over every computer at once and comes back as one result. A subnet scan with nmap on four machines is one line: `/split items=… image=instrumentisto/nmap nmap -sV $(cat $PF_ITEMS)`.
- USB over the network: Wi-Fi adapters, SDRs, dongles and PLC adapters plugged into one computer work on another.
- The AI drives the tools (shell, program windows, the HexStrike MCP server) and asks before every risky step.

**3. One unit for a team, with distributed access.**
- One console for everything, four kinds of line: `@pc2 df -h` — a command on that computer, `@pc2 /install files` — a farm command for it, `/status` — the farm (the main computer, or the freest one when it is busy), plain words — the AI, which picks the computer itself. The same rules work in the panel, Telegram and the `pf` terminal command.
- WireGuard VPN with a QR code per device, your own RustDesk server, desktops in the browser, a daily "farm is online" email. SSH on every farm computer asks for the 2FA code too. The panel opens without the red warning once the farm's certificate is installed (the VM installer does it).
- **Safe to leave running:** nightly encrypted backups (restic) with one-button restore, signed updates that roll back a version that does not come up, alerts for a filling disk, a crashing app or an expiring certificate, and the owner's hidden, hash-chained log. → [SECURITY.md](SECURITY.md)
- **A tunnel out** (Tailscale by default, your own Headscale, or Cloudflare Tunnel): the panel, SSH and RustDesk by name from any network — a hotel, mobile data — with no public IP and no forwarded ports.
- An outside VPN (NordVPN, Proton, Mullvad, your own server; AmneziaWG or **VLESS with Reality** for networks with DPI, and a button that sets up your own Xray server on a VPS) for the whole farm, or a separate point that Kali and Parrot can only go out through.
- A way into the farm over VLESS through your own VPS (no public IP at home; a two-server chain for whitelisted networks): a link and QR per phone, the farm at 10.77.77.77.
- Family mode: a page `/me` for each person at home with a PIN — a chat-only AI (cheap or local, safe for children), their apps (NAS, cameras, media), their VLESS way in and Telegram; switching people is a tap.
- Accounts for a team (admin, operator, operator of some computers, viewer), each with a password and their own 2FA; the log says who did what; sign-in with company accounts (OpenID Connect: Google Workspace, Microsoft, Keycloak, Okta); nobody but the owner gets in without an invitation token (role, computers, panel or Telegram, uses, expiry).
- Every line anyone sends and every answer goes into the log (TXT/CSV/PDF), with keys masked. Two-factor sign-in; dangerous commands from Telegram need a fresh 2FA code each time.

**And an AI admin over all of it:** DeepSeek, OpenAI, Anthropic, Gemini and 16 other cloud services, or a fully local AI (Ollama) on your own hardware. One AI works, a second one checks the result.

## How it started: a project born of pain

This is not a toy. PENTAFRAME was started to close one person's pain, and it keeps going the same way.

It began as a **pen**etration testing **frame**work, written by a working OT/ICS penetration tester. The work had to be done now, and every road was blocked:
- **Proper lab hardware is expensive.** Most people who need a lab cannot buy one, and the author could not either.
- **The cloud is far, rented and fragile.** It costs money every month, it is somewhere else, it goes down, it can be cut off, and someone else sees your data.
- **Cloud AI services hold back on security work** and see everything you send them. An AI on your own hardware works for you, and your data stays home.
- **Every tool is a separate product** with its own price and login, and none of them is whole. Gluing them together eats the time meant for the work.
- **Testing someone else's network means collecting permissions.** At home the rule is simple: your hardware, your permission. For anyone else's, ask first.

So the first rule was **easy and fast**, and the second was **modular**: one core, everything else plugged in.

Along the way it grew, and every piece answered a real need. A lab needs computers, so the farm learned to take any hardware and install itself. Several computers need an orchestrator, so it learned to place services and survive failures. A team needs access, so VPN, remote desktops, 2FA and the log came along. Typing everything by hand gets old, so an AI admin and a Telegram bot came too. Big jobs are slow on one machine, so came divide and rule.

What came out is a home lab that builds itself from whatever you have. **The goal:** plug anything into the switch — a computer, a NAS, a camera recorder — and the farm sees it, sets it up and puts it to work. Computers already work this way. Once you confirm the network is yours, cameras, recorders, NAS, printers and controllers are found on it within a minute, identified, announced in the panel and Telegram, and connected with one button or `/adopt`. → [docs/reference.md](docs/reference.md#19-devices-found-on-the-farm-network)

## Where it is going

**Anything with a "brain" joins the farm.** An old TV box, a board, a phone with a broken screen, a router, a microcontroller: if it has a processor and a little memory (think 64 MB of RAM and 1 GB of storage), the farm should take it in, learn what it can do and give it matching work. A router scans Wi-Fi, a phone lends its camera and GSM, an FPGA computes, a PC runs services. And a dead network card should not stop it: USB, serial lines, PCI Express and M.2 slots, Thunderbolt and management ports (IPMI, JTAG) — anything that carries signals — can become the device's link to the farm. The plan is in the [roadmap](docs/roadmap.md#next-big-step-plan-not-started-a-hub-for-everything-with-a-brain). It is not started yet, so ideas and help are welcome.

## Use it responsibly

PENTAFRAME has real offensive security tools in it. Use them only on systems you own or have written permission to test. Risky steps wait for your approval, and every action is logged.

## Honest limits

One ordinary program does not get faster by spreading over machines: the farm shares services and jobs, not a single app. The project is young and has one author. Every change is checked in CI (unit tests, a real k3s cluster, emulated hardware), and testing on real hardware is under way. Bug reports from real hardware are the most useful contribution.

---

## Contents

- [What you can do with it](#what-you-can-do-with-it)
- [A $200 home lab](#a-200-home-lab)
- [How it works](#how-it-works)
- [Features](#features)
- [Getting started](#getting-started)
- [Documentation](#documentation)
- [Repository layout](#repository-layout)
- [Status and testing](#status-and-testing)
- [The bigger idea](#the-bigger-idea)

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
                    home router ── internet (VPN in: UDP 51830)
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
  | Files | FileBrowser Quantum (login: admin and the password from the panel) | 30080 |
  | Media server | Jellyfin | 30096 |
  | Monitoring | Uptime Kuma 2 | 30301 |
  | Local AI | Ollama | 31434 |
  | Ad blocker | AdGuard Home | 30053 |
  | Desktop | Linux desktop (XFCE) in the browser, generated password | 30300 |
  | Own RustDesk | RustDesk server (an AnyDesk alternative); not a web page: the panel shows what to put into the RustDesk app (server, key) | host network, 21115–21119 |
  | Speech to text | Speaches (Whisper) | 30800 |
  | Video surveillance | Frigate: recorder and viewer for IP cameras, motion and object detection | 30971 (https) |
  | Camera viewer | go2rtc: live view of IP and USB cameras, light enough for a Raspberry Pi | 31984 |
  | Camera recorder | ring recording in a fixed space: overwrites the oldest, or pauses and asks (`/recorder`) | 30880 |
  | HexStrike | 150+ pentest tools for the assistant (MCP) | 30888 |
  | AI chat | Open WebUI: a ChatGPT-like chat in the browser and the Open WebUI phone app, wired to the farm's Local AI and any OpenAI-compatible service | 30380 |
  | Metrics / Dashboards | Prometheus and Grafana | 30090 / 30031 |
  | SFTP | file transfer in and out of the farm (FileZilla, WinSCP, scp), generated password | 30222 |
  | DVWA / Juice Shop | deliberately vulnerable training targets for web pentesting (never expose them) | 30081 / 30042 |

  An app too big for the farm's memory gets an **Install light** button; when programs wait for room, the farm says what is short and asks for more RAM (panel, Telegram, email).

- **Your own apps:** any Docker image from the panel, or TOML files in `/etc/pf/catalog/` ([examples](deploy/catalog/)).
- **Divide and rule:** one big computation (a list of hosts, a range of numbers, many files) is cut into parts over every computer and gathered into one result: the Compute form, `/split` in the console and Telegram, or the AI does it itself. → [docs/reference.md](docs/reference.md#18-options-and-divide-and-rule)
- **Common pool**: one function over a range or a list is cut into parts that everything takes: the farm's computers (Python, lowest priority), routers, phones, ESP32s and any browser at `/m` (JavaScript); `/pool run py range=1-1000000 sum def f(x): return x * x`.
- **Micro-agents** → [agents/micro](agents/micro/README.md): an ESP32, a router, a Pi Zero, an old phone or an MQTT plug joins with a one-time code and a passport of what it can do; the farm picks the device for a task (`/micro do relay kitchen {"on":true}`).
- **External devices:** NAS, printers, cameras, servers reachable by name from farm services; service data on an external NAS (NFS).
- **Sleep and wake:** **Sleep** moves the work away and powers a node off; **Wake** uses Wake-on-LAN. **Autosleep** (opt-in): idle wired workers sleep and are woken when work comes; control computers never sleep.
- **Options page:** every automatic action has its own switch, and **Everything by hand** turns all of it off at once. Device finding is off until you confirm the network is yours.
- **Any language**: Russian and English built in; any other language is one JSON file ([lang/](lang/README.md)) — the panel, Telegram, the console and the `pf` terminal command use it. `pf` gives the farm console over SSH.
- **Farm view**: a tile per computer with its state, apps and program windows; click one for a command line on it. **Short names** (`@laptop`) and `@this` for the orchestrator.
- **Windows full mode** (`PF_FULL=1`, after a plain warning): Windows itself becomes a farm member — PowerShell commands and programs (background, interactive console, on the user's screen), with or without the farm VM. → [docs/other-os.md](docs/other-os.md#windows-in-full-mode)
- **One console for everything** (the panel's main page and the Telegram bot): `@pc1 apt install htop` for that computer, `@pc1 /help` or `@pc1 /install files` — farm commands for it, `/status` for the farm, plain words for the AI; the computer always goes first; the input shows where a line goes before Enter. → [docs/personal-agent.md](docs/personal-agent.md#one-line-for-everything-where-it-goes)
- **Log:** every line sent from the panel or Telegram, where it went and the answer, with ✅/❌; keys masked (`/log` in Telegram). Show and download by period (new since the last download, today, 24 h, 7 days, a day), grouped by day.
- **Versions:** every change is a new number, `0.5.N` plus the commit (`/version` or `/v`): the farm's, each computer's agent and the newest release on GitHub, with `/update` when there is a newer one.
- **`/status`:** the farm and every computer in one screen (system, memory, disk, battery, apps with their ports, windows); `@pc /status` adds disks, address, USB devices and open ports. `/clear` clears the console screen.
- **Telegram:** the menu has **Options** with a tap-to-switch button per automatic action; `/apps` gives a link under every running app; `/mcps check` tests every connected MCP tool server.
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

**A farm on a rented VPS** (its own island, joined to the home farm, firewall first): `curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vps.sh | sudo sh` — see [vps.md](docs/vps.md).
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

### Checked on a live farm (8 December 2026, 1.0.0-rc)

The ready farm VM in VirtualBox on a Windows laptop: 1 core, 2.4 GB of memory, a 64 GB disk, no nested virtualization, a slow internet line (about 50 KB/s). Checked through the panel in a browser, the console and a real Telegram bot; every bug found was fixed, released and checked again. Details and numbers: [CHECKLIST.md](CHECKLIST.md).

1. The ready VM installed with one command, panel sign-in with 2FA, every panel section with no errors in the browser.
2. The console: about 40 farm commands, every addressing form, commands for a computer, the full log as it runs (`-v`, `--log`).
3. Signed updates: "signature: good", unsigned ones are refused from then on; an update shows "⏳ in progress" and its result as an entry of its own; sign-ins survive an update; an open panel reloads itself.
4. The Telegram bot: menu, buttons, commands, the log, the live log in one message, dangerous things refused without 2FA.
5. SSH with 2FA: a key or password and the code from the app.
6. The Tailscale tunnel: the panel, SSH and RustDesk from another network; the certificate has the 100.x address and the `.ts.net` name.
7. The WireGuard VPN: a device, its config, the QR code.
8. Apps: files, RustDesk (server, ports, key), the camera viewer with a password and a USB camera; earlier on the same VM: media, monitoring, the ad blocker, the desktop, the recorder, Frigate.
9. Flash drives: `/usb`, mount and eject, nothing is formatted.
10. A backup to a flash drive (restic, encrypted) and an app restored from it.
11. One-time file links: in the farm's network and through the internet (Cloudflare), working once, then 410; the tunnel closes by itself; a message on each download.
12. Split computations: the sum of 1…1000 in 4 parts is 500500.
13. Invitations: a token is shown once, a wrong one is refused.
14. Virtual machines: what they need installs in the background, the machine boots from its disk. A full guest boot cannot be checked on this VM: it has no KVM.
15. Device finding, battery and power messages, versions (checked earlier on the same VM).

**Found and fixed in this check:** SSH did not start on a farm from the image (no host keys); every update signed everyone out, and a used 2FA code worked again after a restart; the camera page had no password; `/split` parts overlapped; virtual machines did not boot on QEMU 10 (wrong image format); on a slow line VMs, the tunnel and backups waited for downloads and were cut off; the browser showed the old panel after an update; file links took a local file for a remote one; the main computer's address was 127.0.0.1; `/version` said "no internet". Flash drives and the live log were added on the way.

**Not yet checked live** (covered by CI): the AI with a real key, MCP tools and `/translate`; family and colleagues' accounts, SSO; two farms together; the VLESS entrance and the outside VPN; the "farm is online" mail; Let's Encrypt; RustDesk clients on a phone.

**Not yet checked on hardware:** Tiny PCs and the Lenovo M600 ([first-unit.md](docs/first-unit.md)), network boot, Wake-on-LAN, autosleep, several computers in one farm, Hyper-V/Lima/bhyve, USB over the network; added on 8 December and covered by CI only: the USB-serial console, IPMI, sharing one graphics card, USB from a Windows host (usbipd-win), reinstalling a computer with another system over the network, micro-agents on an ESP32. The plan: [docs/hardware-test.md](docs/hardware-test.md); version 1.0 after it.

License: [Apache-2.0](LICENSE).

## The bigger idea

PENTAFRAME has a bigger idea behind it: modular computers a person assembles with simple moves. This software tests that idea on hardware that already exists, without custom electronics.
