# Roadmap

**English** · [Русский](ru/roadmap.md)

## Done

**Nodes and network**
- [x] Rust agent and registry: hardware passport, registration, one-time join tickets, heartbeats
- [x] **Network boot and Debian 13 image** (`pxe/`), checked in CI by booting it in QEMU
- [x] **Debian installed to disk over the network** (per-MAC decision: install or boot from disk), **Reinstall** button
- [x] **Farm subnet** on the station switch: DHCP, NAT, isolated from the home LAN
- [x] **Join mode switch** in the panel (trusted / strict)
- [x] **Ordinary Linux computers** join with one command
- [x] **Windows, macOS, FreeBSD:** plugin, role from the panel, VM node (Hyper-V, Lima, bhyve) — [other-os.md](other-os.md)

**Orchestrator and panel** — design notes: [stage3-orchestrator-panel.md](stage3-orchestrator-panel.md)
- [x] Web panel: nodes, resources, live load, temperature, approve/retire, sleep/wake
- [x] One-click services from TOML catalogs; own apps from the panel (any Docker image); service logs
- [x] Distributed jobs: N pieces, M at a time, spread across nodes
- [x] **External devices** (NAS, printers, cameras) and service data on an external NAS (NFS)
- [x] Prometheus metrics

**Control nodes and reliability** — design notes: [stage4-control-nodes.md](stage4-control-nodes.md)
- [x] Any node becomes a control node (k3s server + registry) with one button, and back
- [x] Leader election on a Lease, followers proxy to the leader, agents fail over between replicas
- [x] Registry state replicated through the cluster
- [x] Floating address (kube-vip)

**Security**
- [x] HTTPS with the farm's own CA, WireGuard between nodes, encrypted k3s secrets
- [x] Node identity key (Ed25519), signed join requests
- [x] Two-factor panel login (TOTP), pairing code for strict mode
- [x] Node data disks: LUKS2 with the key in the machine's TPM 2.0

**Remote access** — [remote-access.md](remote-access.md)
- [x] WireGuard devices with a QR code from the panel
- [x] "Farm is online" email on start and daily
- [x] Desktop in the browser, own RustDesk server, RDP to Windows hosts
- [x] USB over the network (USB/IP)

**Farm brain** — [brain.md](brain.md)
- [x] AI orchestrator: DeepSeek works, a second AI (external or local) verifies, risky steps need approval
- [x] Work on any Linux node; external tools over MCP (HexStrike)
- [x] MCP servers from the panel (stdio and Streamable HTTP with headers), documents/OCR/media toolbox, files sent with farm tasks and results returned
- [x] Memory between conversations, scheduled tasks, Telegram voice messages (speech to text), a browser for the agent, chat keys for agents on a 2FA farm
- [x] "Spider" mode — [personal-agent.md](personal-agent.md): chat conversations; panel + OpenAI-compatible API + Telegram at once; several AI providers with fallback; standalone personal agent on one PC that hands tasks to a farm; "node offline" alerts

**Any hardware** — [any-hardware.md](any-hardware.md)
- [x] Ready farm VM for VirtualBox/VMware (`install-vm.ps1`/`.sh`): becomes the first control node by itself
- [x] GPUs inside services (NVIDIA runtime class, AMD/Intel device files, per-maker images), `setup-gpu-node.sh`; USB installer stick with Wi-Fi; Windows from scratch through WSL2 (agent or first control node); published "latest" release
- [x] Laptops (lid, no sleep, charge limit, power-cut alerts), GPU detection and preference, Raspberry Pi 4/5 and ARM, rack servers (NIC firmware, several NICs), machine kind in the panel, `check-hardware.sh`

**Hardware** — [hardware/dock/](../hardware/dock/README.md)
- [x] Concept and drawings of the PF-3 / PF-6 / PF-9 dock line, tray, coiled cables
- [x] Power scheme (48 V bus + DC-DC per slot) and two physical networks

**Docs and tests**
- [x] Guides: [quickstart.md](quickstart.md), [first-unit.md](first-unit.md); English and Russian docs, panel, catalog, drawings and status email
- [x] CI: unit tests, end-to-end on real k3s, QEMU network install, host/remote/brain flows, plugin builds on Windows/macOS/FreeBSD/arm64, static binaries and .deb

## Next

- **Another system on a farm computer with one command:** `@tiny1 /vm kali` — a light QEMU/KVM virtual machine with a ready Kali (Parrot, Ubuntu, Windows from an ISO) on that computer's Debian, its screen in the panel, snapshots; or reinstalling the whole computer with another system over the network, with an explicit confirmation. Today `@tiny1 /shell kali` runs Kali as a container.
- **VLESS / Xray against DPI:** the farm going out through `vless://`, `vmess://`, `trojan://`, `ss://`, `hysteria2://` links or Xray JSON (sing-box, both VPN points); its own VLESS + Reality entrance on 443 next to WireGuard, a link and QR per device (Hiddify, v2rayNG, Streisand); an AmneziaWG entrance; a relay server for homes behind a grey IP. Full list: [CHECKLIST.md](../CHECKLIST.md).
- **Real hardware:** M600 + 2–3 nodes, PXE on a real network, TPM.
- **Real-world checks:** Hyper-V/Lima/bhyve plugins, WireGuard through a router, Gmail, USB/IP with a real device, DeepSeek and HexStrike.
- More panel languages (English and Russian are done).
- **Brain:** tasks by email, spoken answers, WhatsApp/Signal.
- **Any hardware, next:** IPMI power control for servers, splitting one GPU between several services (device plugins with time-slicing), a WSL farm that also serves network boot.
- **Real-world checks:** WSL install on Windows Home/Pro, the USB stick on real laptops with Wi-Fi, NVIDIA/AMD/Intel drivers and GPU services, Canva/ElevenLabs/GitHub MCP.
- **Plugins:** USB sharing from Windows/Mac hosts (usbipd-win); VPN on several control nodes at once.
- [x] Automatic sleep of idle nodes (Options → Autosleep), devices plugged into the farm switch found and connected by themselves (cameras, NAS, printers, controllers).
- Node console in the panel (through the station's USB console).
- Updating services to new versions from the panel; Prometheus + Grafana as a catalog service.
- **Dock:** test the M600 on a tail with the ID pin; first printed tray; slot board in KiCad; controller firmware; list of compatible models.
- **Community:** a video "a farm from retired PCs for $200", kits and docks for sale.

## Next big step (plan, not started): a hub for everything with a "brain"

Goal: the farm connects not only PCs but anything that computes, from a server down to a router with a 200 MHz CPU and 64 MB of memory. Each device does what it can, and the farm knows what is where.

**Device classes and how they join**
| Class | Examples | How it takes part |
|---|---|---|
| Full PCs and single-board computers | x86, Raspberry Pi, Orange Pi | as now: a k3s Linux node |
| Android phones and tablets | old smartphones | an agent app (Termux or own APK): sensors, camera, GSM/SMS, light tasks, Linux in proot |
| iPhone/iPad | | remote and sensors only (iOS limits) |
| OpenWrt routers | GL.iNet, TP-Link and the like (MIPS/ARM, 32–256 MB) | a shell/C micro-agent without k3s: network, Wi-Fi scans, VPN point, relaying, monitoring |
| Microcontrollers | ESP32, RP2040, STM32 | agent firmware (MQTT/HTTP): sensors, relays, buttons, IR, smart home |
| FPGAs | Tang Nano, iCE40, Zynq, Arty | accelerators: bitstreams loaded over the network, "compute this core" jobs (crypto, DSP, signal processing, SDR) |
| PDAs and old devices | Windows CE, Palm, old netbooks | over serial/USB/network with a minimal protocol: a remote screen, sensors |
| GPUs, NPUs, TPUs | NVIDIA, Coral, Hailo | a node resource: the farm gives them AI and compute |
| PLCs and industrial (OT) | Siemens, Modbus/OPC UA | read-only monitoring by default; writing only with explicit permission |

**Any link that carries signals (plan, later)**

A device whose network card is dead, or that has none, should still join: everything that can move bits is a possible link to the farm.
| Link | Examples | How it would work |
|---|---|---|
| USB | USB-Ethernet gadget mode (phones, Raspberry Pi Zero, many boards), USB-to-USB bridge cables, USB serial | the device appears as a network card (RNDIS/CDC-ECM/NCM) or a serial line on a farm computer; that computer routes it into the farm network |
| Serial (UART/RS-232/RS-485) | routers' console pins, PLCs, old devices | PPP/SLIP over the line: slow, but enough for a micro-agent and a console |
| PCI Express / M.2 (NVMe slot) / Thunderbolt | NTB adapters (non-transparent bridges), M.2 network/accelerator cards, Thunderbolt networking between two computers | a fast point-to-point link between two machines in one case or one rack; Thunderbolt and USB4 already carry IP between computers |
| Management ports | IPMI/BMC, Intel AMT, JTAG, SWD | power and console control, firmware recovery; JTAG/SWD for boards and microcontrollers |
| Other | CAN, Bluetooth, Wi-Fi Direct, powerline, optical | sensors and small devices: the micro-agent over whatever the device has |

The farm's side stays the same: any link ends as a network interface or a serial line on some farm computer, which becomes the device's gateway; the passport says which link it came over and how fast it is, and the farm gives it work to match.

**To think through before starting**
- **The micro-agent protocol:** passport (what it can: CPU, memory, sensors, actuators), heartbeat, commands — over MQTT or HTTP, small enough for 200 MHz / 64 MB and for ESP32 firmware.
- **Capabilities instead of roles:** a device lists what it can (`gpio`, `camera`, `sms`, `fpga:ice40`, `wifi-scan`, `relay`); the farm and the AI hand out work by capability.
- **Security:** each device its own identity; weak devices on a separate network with limited rights; OT only with explicit consent.
- **Over-the-air firmware updates** and rollback.
- **Panel:** Farm tiles for every device class with their own actions (load a bitstream, send an SMS, switch a relay).
- **Language packs** already cover every interface: new devices will speak the farm's languages.

Order, when starting: micro-agent protocol → OpenWrt agent → ESP32 → Android → FPGA.
