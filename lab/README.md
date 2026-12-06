# lab

Test bench scripts, all run in CI ([.github/workflows/ci.yml](../.github/workflows/ci.yml)):

| Script | Checks |
|---|---|
| [e2e/k3s-e2e.sh](e2e/k3s-e2e.sh) | real k3s: 2FA, leader election, signed join, services, jobs, placement, failover |
| [e2e/qemu-boot.sh](e2e/qemu-boot.sh) | the node image in QEMU: network install, then boot from disk and join |
| [e2e/host-e2e.sh](e2e/host-e2e.sh) | Windows/macOS/FreeBSD hosts with a simulated hypervisor; USB sharing |
| [e2e/remote-e2e.sh](e2e/remote-e2e.sh) | VPN devices, email settings, generated service passwords |
| [e2e/brain-e2e.sh](e2e/brain-e2e.sh) | farm brain with a scripted fake AI ([fake-llm.py](e2e/fake-llm.py)) and a fake MCP server ([fake-mcp.py](e2e/fake-mcp.py)) |
| [e2e/vm-appliance.sh](e2e/vm-appliance.sh) | the ready farm VM: writes its disk, boots a copy with a token in the BIOS serial, checks it became a control node, packs it for VirtualBox/VMware |
| [e2e/usb-boot.sh](e2e/usb-boot.sh) | the USB installer stick in QEMU: installs a blank machine, then boots its disk |
| [e2e/spider-e2e.sh](e2e/spider-e2e.sh) | "spider" mode: provider fallback, panel chat, OpenAI-compatible API, Telegram ([fake-telegram.py](e2e/fake-telegram.py)), memory, schedules, voice, the browser (real Chromium), a remote MCP server ([fake-mcp-http.py](e2e/fake-mcp-http.py)), files to and from a farm, a standalone agent delegating to a farm |
| [fake-kubectl.py](fake-kubectl.py) | a tiny kubectl stand-in for leader-election tests |
