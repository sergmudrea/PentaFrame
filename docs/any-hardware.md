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
| **Laptop** | network boot if it has an Ethernet port; otherwise the **USB installer stick** (cable or Wi-Fi), or its own Linux + `install-node.sh` | keeps working with the **lid closed**, never sleeps, **holds the battery at 80%** where the firmware allows; the battery becomes a **UPS**: "power lost / power back / battery low" alerts go to Telegram and email |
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
- **Network boot needs a cable.** Most USB Ethernet adapters cannot boot from the network. Without a built-in port, use the [USB installer stick](#usb-installer-stick): it installs over Wi-Fi.
- **Wi-Fi works** for a node that already runs Linux. It is slower and less stable than a cable, so keep control nodes on cable.
- **Charge limit:** `PF_BATTERY_LIMIT=80` by default. Set `PF_BATTERY_LIMIT=60` in `/etc/default/pf-agent` for laptops that are always plugged in, or `0` to leave the firmware's setting. Where the kernel has no charge control (many budget laptops), set it in the BIOS if it offers one.
- **Screen:** the lid can stay closed. With the lid open, add the kernel option `consoleblank=60` to turn the backlight off after a minute.

### Raspberry Pi in detail
- **Pi 4 or Pi 5** with 4–8 GB; a 64-bit OS is required (32-bit Pi OS is refused with a message).
- `install-node.sh` adds `cgroup_memory=1 cgroup_enable=memory` to `cmdline.txt` and reboots once (`PF_REBOOT=0` to do it yourself).
- Many images exist for ARM64; some are x86-only and will not start there. The farm places them on x86 nodes if you set `prefer_role`, or use multi-arch images.

## USB installer stick

For machines that cannot boot from the network: laptops without Ethernet, USB adapters, Wi-Fi only. Make the stick once on the control node:

```bash
sudo sh pxe/make-usb.sh IMG=/srv/pf-pxe/http REGISTRY=https://<control node>:7700 \
     WIFI_SSID="Home" WIFI_PSK="password" OUT=pentaframe-usb.iso
```

Write the `.iso` to a stick with balenaEtcher, Rufus (DD mode) or `dd`, then boot each machine from it (F12 / Esc / F9 boot menu). It works in BIOS and UEFI mode.
- **Blank machine:** "install this computer into the farm" starts by itself after 5 s. It writes Debian to the internal disk (never to the stick), keeps the Wi-Fi settings and joins the farm.
- **Installed machine:** the stick finds the farm's disk and starts it. You can leave the stick in.
- **Menu:** reinstall, or run from the stick only (changes nothing).
- **A disk with another system** (old Windows) is not touched unless the stick was made with `WIPE=1`.
- **The Wi-Fi password is stored on the stick:** keep the stick at home.

## GPUs: how they connect and how services use them

**Where the card is.** A graphics card always works inside the computer it is plugged into: a PCIe slot in a desktop or server, the built-in GPU of a laptop or mini PC, or an external card (eGPU) through Thunderbolt/USB4 or an M.2-to-OCuLink adapter on a Tiny PC. A card is not shared over the network to other machines. Instead, the **work goes to the machine with the card.**

**Driver.** The driver turns the card into device files: `/dev/nvidia*` for NVIDIA, `/dev/dri/renderD128` for Intel and AMD, plus `/dev/kfd` for AMD compute. Run once on the node with the card:

```bash
curl -sfL http://<control node>:8080/setup-gpu-node.sh | sudo sh
```

You can also ask the brain: "prepare the GPU on node pf-x". The script installs the right driver and reboots once:
- **NVIDIA:** the proprietary driver plus the NVIDIA container runtime, which k3s picks up;
- **AMD:** firmware, VA-API and Vulkan;
- **Intel:** firmware and Quick Sync.

**Ready.** The agent reports which cards are ready (`pf/gpu-ready-nvidia`, `-amd`, `-intel`). The panel shows `NVIDIA ✓`.

**Services.** When you install **Local AI**, **Media server** or **Speech to text** and a node with a ready card exists, the farm:
1. places the service on that node;
2. hands the card to its container. NVIDIA goes through the `nvidia` runtime class: the driver and `/dev/nvidia*` appear inside. AMD and Intel get their device files mounted.
3. picks the image for the maker where one is needed: `ollama/ollama:rocm` for AMD, `speaches:latest-cuda` for NVIDIA.

Your own apps get the same with `gpu = "nvidia"` (or `amd`, `intel`), or `prefer_gpu = true` to use a card only when there is one.

**How the data flows.**
- A service on the GPU node reads and writes its data folder, on that node's disk or on the NAS.
- From your PC, a task with files goes to the farm (`farm_task` with `send`). The brain runs the heavy part on the GPU node, for example `ffmpeg -c:v h264_nvenc`, and the result comes back to your PC. See [personal-agent.md](personal-agent.md#files-heavy-work-on-the-farm).

**Several cards, several nodes.** Each service gets the cards of its node. Two GPU nodes can run two GPU services side by side. One AI model split across the cards of different machines is not supported (that needs fast interconnects).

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

- **The USB stick, in QEMU:** it installs a blank machine, then hands over to the installed disk on the next boot.
- **GPU services:** the container definitions for each maker, and readiness detection on a simulated `/dev` and `/sys`.

**Not yet checked on real hardware:** laptops, Raspberry Pi, rack servers, real GPUs and drivers, Wi-Fi from the stick.
