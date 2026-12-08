# deploy

**English** · [Русский](../docs/ru/deploy.md)

| File | What it is |
|---|---|
| `bootstrap-control.sh` | turns the first machine into the control node: k3s (etcd, WireGuard, secrets encryption), farm CA, 2FA, pf-registry, agent; optional floating IP (kube-vip) |
| `registry.example.toml` | example `/etc/pf/registry.toml` with every setting |
| `pf-registry.service`, `pf-agent.service`, `k3s.service`, `k3s-agent.service` | systemd units |
| `catalog/` | examples of your own services for `/etc/pf/catalog/` (Home Assistant, HexStrike) |
| `setup-nfs-storage.sh` | a farm node as shared NFS storage (an external NAS is added from the panel) |
| `setup-remote.sh` | the way in from the internet: WireGuard `pf-remote`, access to the farm network only ([remote-access.md](../docs/remote-access.md)) |
| `setup-hexstrike-mcp.sh` | connects HexStrike's tools to the farm brain over MCP ([brain.md](../docs/brain.md)) |
| `setup-browser.sh`, `pf-browser.py` | a real browser (headless Chromium) for the brain ([personal-agent.md](../docs/personal-agent.md#browser)) |
| `install-vm.ps1`, `install-vm.sh`, `pentaframe.vmx` | the ready farm VM in VirtualBox/VMware on Windows, Linux, Intel Mac ([vm.md](../docs/vm.md)) |
| `install-windows.ps1` | Windows from scratch (Home too): the personal agent or the first control node in WSL2 ([windows.md](../docs/windows.md)) |
| `wsl-farm.sh`, `build-wsl-rootfs.sh` | the first control node inside WSL; the Debian 13 root filesystem for WSL (built by CI) |
| `setup-toolbox.sh` | documents, OCR, sound and video tools for the brain, plus Node.js/uv for MCP servers |
| `install-vps.sh` | a farm on a rented VPS: firewall first (Tailscale / allowed addresses), strict approval, then joined to the home farm as an island ([vps.md](../docs/vps.md)) |
| `install-standalone.sh` | the brain on one ordinary computer as a personal AI agent, no farm ([personal-agent.md](../docs/personal-agent.md)) |
| `make-deb.sh` | builds the .deb packages (CI does this) |
