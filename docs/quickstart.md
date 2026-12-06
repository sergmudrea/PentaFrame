# Quick start: a farm from scratch

**English** · [Русский](ru/quickstart.md)

From one used Tiny PC to a farm that other computers join on their own.

## What you need

- **Control node:** any Tiny/Mini PC with 4+ GB RAM and an SSD, for example a Lenovo ThinkCentre M600 Tiny with 8 GB DDR3L.
- **Other nodes:** any x86-64 mini PCs. They need no installed system and no monitor.
- **A gigabit switch** — the station switch. Keep the farm on its own switch or VLAN: in trusted mode anything plugged into that network joins the farm by itself.
- **A free IP outside your router's DHCP range** for the floating address, e.g. `192.168.1.250`. Optional, but needed once you have more than one control node.

## 1. Control node

1. Install **Debian 13** (minimal + SSH server) and give the machine a fixed address, e.g. `192.168.1.10`.
2. In the BIOS enable:
   - **After Power Loss → Power On**;
   - **TPM 2.0**, if present;
   - **Wake-on-LAN**.

   Menu by menu for the M600: [first-unit.md](first-unit.md).
3. Get the binaries: on the [Actions](https://github.com/sergmudrea/pentaframe-pre-model/actions) page open the latest green run and download the `pentaframe-binaries` artifact (`pf-agent`, `pf-registry` and .deb packages).
4. Install:
   ```bash
   sudo dpkg -i pentaframe-registry_*.deb pentaframe-agent_*.deb
   curl -sfL https://github.com/k3s-io/k3s/releases/latest/download/k3s -o /tmp/k3s && sudo install /tmp/k3s /usr/local/bin/k3s
   git clone https://github.com/sergmudrea/pentaframe-pre-model && cd pentaframe-pre-model
   ```
5. Bootstrap the farm. The floating address and the NIC name are optional:
   ```bash
   sudo sh deploy/bootstrap-control.sh 192.168.1.10 192.168.1.250 enp1s0
   ```
   The script prints the **admin token** and an `otpauth://...` line. Add that line to an authenticator app (Google Authenticator, Aegis, FreeOTP) to get your second-factor codes.
6. Open `https://192.168.1.250:7700/` (or `https://192.168.1.10:7700/`) and sign in with the token and the 6-digit code.

   The browser warns about an unknown certificate: the farm has its own certificate authority. Install `/etc/pf/ca.crt` as trusted on your devices to remove the warning.

## 2. Farm network and network boot

**Recommended: the farm gets its own subnet behind the control node.** Plug a second network adapter (a USB-Ethernet dongle is fine) into the station switch:

```bash
sudo sh pxe/setup-farm-network.sh FARM_IF=<second NIC>     # 10.77.0.0/24, DHCP, NAT; home LAN cannot reach in
sudo sh pxe/setup-pxe.sh SERVER=10.77.0.1 MODE=farm         # iPXE + HTTP boot server
```

**Alternative: same LAN as the home router** (proxy-DHCP, the router is not touched):

```bash
sudo sh pxe/setup-pxe.sh SERVER=192.168.1.10 MODE=proxy NETWORK=192.168.1.0 REGISTRY=https://192.168.1.250:7700
```

Build the node image yourself so it carries **your** CA (a CI image carries a test CA, and nodes would refuse your registry):

```bash
sudo apt install mmdebstrap squashfs-tools
sudo sh pxe/build-image.sh OUT=/srv/pf-pxe/http CA=/etc/pf/ca.crt \
     AGENT=/usr/local/bin/pf-agent REGISTRY=/usr/local/bin/pf-registry SSH_KEY=$HOME/.ssh/id_ed25519.pub
```

Add the `[pxe]` block that `setup-pxe.sh` printed to `/etc/pf/registry.toml` and restart `pf-registry`.

## 3. Connecting nodes

Step by step with the M600 BIOS menus and troubleshooting: **[first-unit.md](first-unit.md)**.

1. In the node's BIOS: **network boot first**, disk second, **After Power Loss → Power On**, **Wake on LAN**, **TPM (Security Chip)** on, Secure Boot off.
2. Plug in the cable from the station switch and power.

The rest is automatic. A new machine loads the installer over the network, installs **Debian 13 to its own disk** (24 GB system, the rest is data encrypted with LUKS2 and a key in its TPM) and reboots. Later boots are sent to the disk. The node registers, joins k3s and appears in the panel.

> **A disk with another system is never touched**: the installer refuses. To give such a disk to the farm, set `wipe_foreign_disks = true` in `[pxe]` — the disk will be **erased**. The **Reinstall** button in the panel installs a node again.

**An ordinary Linux computer** (a big desktop, a server) joins without reinstalling — the command is in the panel, **Farm settings**:

```bash
curl -sfL http://10.77.0.1:8080/install-node.sh | sudo sh
```

**Windows, macOS, FreeBSD** join with a plugin: [other-os.md](other-os.md).

## 4. What next

- **Services** install with one button: files, media server, monitoring, local AI, ad blocker, desktop in the browser, RustDesk. Your own services: `/etc/pf/catalog/*.toml` (example: [deploy/catalog/](../deploy/catalog/)) or **Own app** in the panel (any Docker image).
- **External devices:** a NAS, printer, camera or server added in **External devices**; farm services reach them by name.
- **Shared storage:** a NAS with NFS — **Store data here** on the device. Or a farm node with a big disk: `deploy/setup-nfs-storage.sh /srv/pf 10.77.0.0/24`. Then services keep their data when they move.
- **Reliability:** promote two more nodes with **Make control** — three control nodes survive the loss of any one.
- **Power saving:** **Sleep** moves the work away and powers the node off; **Wake** powers it on over the network.
- **Remote access:** VPN, "farm online" email, desktop, RustDesk, USB — [remote-access.md](remote-access.md).
- **Farm brain:** give tasks in words, the AI does them — [brain.md](brain.md).
- **Monitoring:** Prometheus can scrape `/metrics` with `metrics_token` from `[admin]`.

## Join modes

Switched in the panel, **Farm settings → Join mode** (the config value is only the initial one).

| Mode | How it works | When |
|---|---|---|
| `trusted` (default) | any node on the farm network joins by itself; a reinstalled node is accepted with its new key | the farm has its own switch/VLAN |
| `strict` | a node waits for approval; type the 6-digit code from the node's screen into the panel | the farm shares a network with other devices |

## What is protected

- **All traffic to the registry is HTTPS** with the farm's own CA. Nodes trust only it, so a fake server on the LAN gets nowhere.
- **Traffic between cluster nodes** goes through WireGuard.
- **k3s secrets** are encrypted on disk.
- **Every node's data disk** is LUKS2-encrypted and only that machine's TPM can open it.
- **Node identity key (Ed25519):** join requests are signed; join tickets are one-time and live 10 minutes.
- **Panel login** is a token plus an authenticator code (TOTP). A code works once; 5 failures lock login for a minute.
