# Any hardware: laptops, desktops, servers, Raspberry Pi

**English** · [Русский](ru/any-hardware.md)

The farm is not tied to one model. Any computer that can run 64-bit Linux becomes a node, and together they work as one pool. Typical cases: two or ten cheap laptops that sit idle, an old office desktop, a used rack server, a Raspberry Pi.

## What you get from many cheap machines

- **Many services at once.** Cloud, media server, local AI, backups and a desktop in the browser each run on their own machine. When one machine dies, its services move to another.
- **Work that splits into pieces runs N times faster:**
  - rendering frames;
  - transcoding a video library;
  - processing a folder of files;
  - builds;
  - scans.

  Ten laptops do it roughly ten times faster than one. See **Jobs** in the panel.
- **A strong "workhorse" without buying one.** Your everyday computer stays light; heavy and background work goes to the farm. You reach it through the **Desktop** service, the brain or the jobs.
- **What it does not do:** one ordinary program (Photoshop, a game, a browser) does not get faster. It cannot split itself across machines, and no cluster changes that.

## Check a machine first

```bash
curl -sfL http://<control-node>:8080/check-hardware.sh | sh     # from the farm
sh pxe/check-hardware.sh                                       # from the repository, or a live USB
```

The script is read-only. It shows:
- CPU architecture, RAM and disks (it warns about SD cards);
- network: cable or Wi-Fi only, and USB adapters that cannot boot from the network;
- battery and charge-limit support;
- graphics cards and virtualization;
- a verdict: worker, or also a control node.

## How each kind of machine joins

| Machine | How it joins | What the farm does for it |
|---|---|---|
| **Desktop, office mini PC** (Tiny, Micro, Mini) | network boot with a cable: it installs itself ([first-unit.md](first-unit.md)) | — |
| **Laptop** | network boot if it has an Ethernet port; otherwise Linux from a USB stick + `install-node.sh` | keeps working with the **lid closed**, never sleeps, **holds the battery at 80%** where the firmware allows; the battery becomes a **UPS**: "power lost / power back / battery low" alerts go to Telegram and email |
| **Big desktop / workstation** | network boot, or `install-node.sh` on its existing Linux | its **GPU** is detected: **Local AI**, **Media server** and **Speech to text** prefer it |
| **Rack server** (Dell PowerEdge, HP ProLiant…) | network boot (server NIC firmware is in the image); several NICs: pick the farm one with `PF_IFACE` | labelled `pf/form=server`; lots of RAM and disks go to heavy services and storage |
| **Raspberry Pi 4/5** and other ARM boards | Raspberry Pi OS **64-bit** (or Debian arm64), then `install-node.sh` | enables the memory cgroup k3s needs and reboots once; runs ARM64 images; use a USB SSD rather than the SD card |
| **Windows / macOS / FreeBSD computer** | the plugin ([other-os.md](other-os.md)) | a small Debian VM becomes the node; the computer keeps working as usual |
| **A VM anywhere** | `install-node.sh` | labelled `pf/form=vm` |

In the panel every node shows its kind (💻 🖥 🗄 🍓 ☁), ARM64, GPUs and, on laptops, the battery level (🔌 on mains, 🔋 on battery).

Apps and jobs can target hardware through the labels:
- `pf/form` (`laptop`, `desktop`, `server`, `sbc`, `vm`);
- `pf/gpu=true` and `pf/gpu-nvidia=true`;
- `pf/ram-gb`, `pf/cpu-threads`, `pf/disk-gb`;
- `kubernetes.io/arch`.

### Laptops in detail
- **Network boot needs a cable.** Most USB Ethernet adapters cannot boot from the network. Without a built-in port: install Debian from a USB stick, connect the cable or Wi-Fi, then `curl -sfL http://<control-node>:8080/install-node.sh | sudo sh`.
- **Wi-Fi works** for a node that already runs Linux. It is slower and less stable than a cable, so keep control nodes on cable.
- **Charge limit:** `PF_BATTERY_LIMIT=80` by default. Set `PF_BATTERY_LIMIT=60` in `/etc/default/pf-agent` for laptops that are always plugged in, or `0` to leave the firmware's setting. Where the kernel has no charge control (many budget laptops), set it in the BIOS if it offers one.
- **Screen:** the lid can stay closed. With the lid open, add the kernel option `consoleblank=60` to turn the backlight off after a minute.

### Raspberry Pi in detail
- **Pi 4 or Pi 5** with 4–8 GB; a 64-bit OS is required (32-bit Pi OS is refused with a message).
- `install-node.sh` adds `cgroup_memory=1 cgroup_enable=memory` to `cmdline.txt` and reboots once (`PF_REBOOT=0` to do it yourself).
- Many images exist for ARM64; some are x86-only and will not start there. The farm places them on x86 nodes if you set `prefer_role`, or use multi-arch images.

## First real launch on your own hardware

Use whatever you have; an M600 is only one example.

1. **Control node:** the strongest machine with a cable and ≥ 4 GB RAM. Debian 13 + `deploy/bootstrap-control.sh` ([quickstart.md](quickstart.md)). A laptop is fine: its battery keeps the farm alive through short power cuts.
2. **Boot server:** `pxe/setup-farm-network.sh` (a separate switch for the farm) or proxy mode on your home network, then `pxe/setup-pxe.sh`.
3. **Each next machine:** `check-hardware.sh`, then network boot (BIOS once: network boot first, Wake-on-LAN on) or `install-node.sh`.
4. **Three control nodes** once you have three machines on cable: the farm then survives the loss of any one.
5. **Brain:** paste the DeepSeek key, connect Telegram, try: "install Nextcloud with data on the NAS".
6. **Report what you saw:** the panel's node list (kind, battery, GPU), `journalctl -u pf-agent` on a node that misbehaved.

**Checked in CI:**
- kind-of-machine detection, GPUs, battery and charge state (with simulated `/sys`);
- node labels and power alerts;
- the hardware check script on the CI machine.

**Not yet checked on real hardware:** laptops, Raspberry Pi, rack servers, real GPUs.
