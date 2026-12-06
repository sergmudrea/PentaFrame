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

- **Real hardware:** M600 + 2–3 nodes, PXE on a real network, TPM.
- **Real-world checks:** Hyper-V/Lima/bhyve plugins, WireGuard through a router, Gmail, USB/IP with a real device, DeepSeek and HexStrike.
- More panel languages (English and Russian are done).
- **Brain:** tasks by email, spoken answers, WhatsApp/Signal.
- **Any hardware, next:** IPMI power control for servers, splitting one GPU between several services (device plugins with time-slicing), a WSL farm that also serves network boot.
- **Real-world checks:** WSL install on Windows Home/Pro, the USB stick on real laptops with Wi-Fi, NVIDIA/AMD/Intel drivers and GPU services, Canva/ElevenLabs/GitHub MCP.
- **Plugins:** USB sharing from Windows/Mac hosts (usbipd-win); VPN on several control nodes at once.
- Automatic sleep of idle nodes (now by button only).
- Node console in the panel (through the station's USB console).
- Updating services to new versions from the panel; Prometheus + Grafana as a catalog service.
- **Dock:** test the M600 on a tail with the ID pin; first printed tray; slot board in KiCad; controller firmware; list of compatible models.
- **Community:** a video "a farm from retired PCs for $200", kits and docks for sale.
