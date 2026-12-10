# PENTAFRAME

**English** · [Русский](README.ru.md)

**Plug in any old computer and it joins your home farm: one panel, one console, all the machines' power together. Everything else (apps, a pentest lab, an AI admin, remote access, a team) is a module you switch on when you need it.**

[![ci](https://github.com/sergmudrea/PentaFrame/actions/workflows/ci.yml/badge.svg)](https://github.com/sergmudrea/PentaFrame/actions) · Apache-2.0 · Rust · 📖 [Full reference](docs/reference.md) · 🧾 [Everything it does](docs/features.md) · ✅ [Checklist](CHECKLIST.md)

---

## Sound familiar?

- **Old PCs and laptops gather dust,** and turning them into a lab means days of systems, Kubernetes, networks and keys by hand.
- **One machine is not enough.** A subnet scan, a render or a pile of files takes all night while the other computers in the room sit idle.
- **Every tool is a separate product** with its own price, login and updates, and gluing them together eats the time meant for the work.

## Try it in 5 minutes

A ready farm in a VM (VirtualBox or VMware) on Windows 10/11, Linux or an Intel Mac. No admin rights needed on Windows:

```powershell
irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.ps1 | iex
```

The panel opens in the browser. Then plug in real computers: each one boots from the network or a USB stick, installs itself and appears in the panel. → [docs/vm.md](docs/vm.md) · [all ways to start](#getting-started)

## The core: what every farm does

- **Any computer joins by itself.** Mini PCs, laptops, desktops with GPUs, servers, Raspberry Pi; Windows, macOS and FreeBSD with a plugin. It boots from the network or a stick, installs itself and shows up in the panel.
- **All the power works together.** One job is split over every computer and comes back as one result (`/split`, the shared pool). Small devices with a processor (an old phone, a TV box, an ESP32, a browser tab) take their share too.
- **Farms join farms.** Two farms start as equals; with the other owner's 2FA code one becomes senior, and the junior farm works as one computer of the senior one.
- **Services find a place.** The farm puts each service on a fitting computer and moves it off a machine that died.
- **More power for your own computer:** `pentaframe run` sends a heavy program to the farm's freest computer and brings its files back; `pentaframe.map` spreads your Python over every computer; icecream, Ray and Flamenco apps for builds, Python workers and Blender renders. → [docs/your-computer.md](docs/your-computer.md)
- **AI engines (PentaFrame Engines):** llama.cpp on the farm's computers behind one OpenAI-compatible `/v1` address: models from the farm's own store checked by SHA-256, each request to the least busy computer, nothing on until the owner switches it on. → [docs/engines.md](docs/engines.md)
- **One console** in the panel, Telegram or the terminal: `@pc2 df -h` for a computer, `/status` for the farm.
- **Safe to leave running:** 2FA, signed updates that roll back, nightly encrypted backups, alerts, and a hash-chained log of who did what.

## Modules: switch on what you need

Options → **Modules** in the panel, or `/module NAME on|off` in the console. A module that is off leaves the menu and its commands; its data and settings stay. A fresh install starts with the core and **Apps**.

| Module | What it gives | More |
|---|---|---|
| **Apps** | One-click catalog: files, media, local AI, monitoring, ad blocking, desktops, cameras, your own Docker images; one-time file links | [reference](docs/reference.md) |
| **AI admin** | Say what you want in plain words; one AI works, a second checks. DeepSeek, OpenAI, Anthropic, Gemini and others, or a local model | [brain.md](docs/brain.md) |
| **Pentest** | Kali, Parrot and other consoles on any computer, virtual machines, USB over the network, a VPN point Kali goes out through | [reference](docs/reference.md#27-virtual-machines-on-farm-computers) |
| **Remote access** | WireGuard with a QR code, a tunnel without a public IP, VLESS through your VPS, an outside VPN, your own RustDesk, the "farm is online" email | [remote-access.md](docs/remote-access.md) |
| **Team** | Sign-in with Google Workspace, Microsoft, Keycloak, Okta | [reference](docs/reference.md) |
| **Family** | A `/me` page with a PIN for everyone at home: a safe AI chat, their apps, their way in | [reference](docs/reference.md) |
| **Passwords** | A password manager encrypted in the browser; the farm sees only ciphertext | [reference](docs/reference.md) |
| **Several farms** | Other farms as islands in one panel; senior, junior or equals | [reference](docs/reference.md) |
| **Devices** | Micro-agents for anything with a processor, links for devices without a network card (USB, serial, CAN, Bluetooth, JTAG), cameras and printers found on the network, OT only with your consent | [agents/micro](agents/micro/README.md) |
| **Telegram** | The farm's bot: every command, buttons, alerts; dangerous steps need a fresh 2FA code | [personal-agent.md](docs/personal-agent.md) |

## How it works

```
            control computer: pf-registry (panel, API, orchestrator, AI) + k3s server
                          │ the farm network (a switch)
      ┌──────────────┬────┴─────────┬──────────────┬────────────────┐
   mini PC        laptop         Linux PC      Windows/Mac        NAS, camera,
   pf-agent       pf-agent       pf-agent      plugin             phone, ESP32…
```

A computer powers on, boots from the network, the farm decides "install" or "boot from disk", the agent sends its passport, gets a signed ticket and joins. Details: [docs/architecture.md](docs/architecture.md).

## Getting started

- **Fastest:** the ready farm VM above. → [vm.md](docs/vm.md)
- **Three computers in an hour (beginners):** Debian on each, then `curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-home.sh | sudo sh` on the first and the command it prints on the others. → [three-pcs.md](docs/three-pcs.md)
- **On real hardware:** the first computer becomes the control node (`deploy/bootstrap-control.sh`), then plug in the rest. → [quickstart.md](docs/quickstart.md) · [first-unit.md](docs/first-unit.md) · [any-hardware.md](docs/any-hardware.md)
- **A Windows laptop:** `irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-windows.ps1 | iex` → [windows.md](docs/windows.md)
- **A farm on a VPS:** `curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vps.sh | sudo sh` → [vps.md](docs/vps.md)
- **Only the AI agent on one computer:** `sudo sh deploy/install-standalone.sh` → [personal-agent.md](docs/personal-agent.md)

Binaries, plugins and installers: the **[latest release](https://github.com/sergmudrea/PentaFrame/releases/tag/latest)**, rebuilt by every green CI run.

## How it started

PENTAFRAME began as a **pen**etration testing **frame**work written by a working OT/ICS penetration tester. Lab hardware was expensive, the cloud was rented and someone else saw the data, and every tool was a separate product. So the first rule was **easy and fast**, and the second was **modular**: one core, everything else plugged in. Every piece since then answered a real need: a lab needs computers, computers need an orchestrator, a team needs access, typing gets old, big jobs are slow on one machine.

## Use it responsibly

The Pentest module has real offensive tools. Use them only on systems you own or have written permission to test. Risky steps wait for your approval, and every action is logged.

## Honest limits

One ordinary program does not get faster by spreading over machines: the farm shares services and jobs, not a single app. The project is young and has one author. Every change is checked in CI (unit tests, a real k3s cluster, emulated hardware, two farms talking to each other); testing on real hardware is under way. Reports from real hardware are the most useful contribution. What was checked live: [docs/features.md](docs/features.md#status-and-testing).

## Documentation

[docs/reference.md](docs/reference.md) has everything part by part. Also: [features](docs/features.md) · [roadmap](docs/roadmap.md) · [architecture](docs/architecture.md) · [the dock for 3/6/9 nodes](hardware/dock/README.md) · [Rust crates and the API](crates/README.md) · [tests](lab/README.md) · Russian: [docs/ru/](docs/ru/), [README.ru.md](README.ru.md). Questions and ideas: [Discussions](https://github.com/sergmudrea/PentaFrame/discussions).

License: [Apache-2.0](LICENSE). The bigger idea behind it: modular computers a person assembles with simple moves; this software tests that idea on hardware that already exists.
