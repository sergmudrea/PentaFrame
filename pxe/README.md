# pxe

**English** · [Русский](../docs/ru/pxe.md)

Network boot of nodes, the Debian 13 image, installing to disk, and the installers for other computers. Step by step: [docs/first-unit.md](../docs/first-unit.md), [docs/quickstart.md](../docs/quickstart.md).

## How it works

```
node powers on → PXE (NIC) → dnsmasq hands out iPXE → boot.ipxe
→ asks the registry: GET :8081/pxe/boot/<MAC>
   ├─ new machine / "Reinstall" → installer (live Debian, pf.install=disk)
   │     → pf-install writes the system to disk, GRUB (BIOS+UEFI), tells the registry → reboot
   └─ already installed → boot from its disk
→ pf-disk: data partition (LUKS2 + TPM) → pf-agent joins the farm
```

If the registry is unreachable or unsure, the node **always boots from disk**: a mistaken reinstall could wipe data.

## Files

| File | What it does |
|---|---|
| `setup-farm-network.sh` | makes the control node the farm's router: second NIC to the station switch, subnet 10.77.0.0/24, DHCP, NAT; the home LAN cannot reach in |
| `setup-pxe.sh` | boot server: iPXE over TFTP, nginx :8080 (image, binaries, plugins, CA, installers); `farm` or `proxy` mode (sharing the LAN with the home router) |
| `dnsmasq-farm.conf.in` | DHCP + network boot in the farm subnet |
| `dnsmasq-pentaframe.conf.in` | proxy-DHCP when the farm shares the home router's network |
| `boot.ipxe.in` | the first iPXE script: ask the registry what to do with this machine |
| `build-image.sh` | builds the Debian 13 image (mmdebstrap): k3s, pf-agent, pf-registry, farm CA, units, GRUB, usbip |
| `install-node.sh` | joins any Linux computer with one command: desktops, laptops (lid, sleep, battery limit), servers, Raspberry Pi 4/5 (64-bit), Debian/Ubuntu/Fedora/Arch/openSUSE, cable or Wi-Fi |
| `make-usb.sh` | USB installer stick (BIOS/UEFI, cable or Wi-Fi) for machines that cannot boot from the network ([any-hardware.md](../docs/any-hardware.md#usb-installer-stick)) |
| `setup-gpu-node.sh` | driver and container runtime for the GPU of a node: NVIDIA, AMD, Intel ([any-hardware.md](../docs/any-hardware.md#gpus-how-they-connect-and-how-services-use-them)) |
| `check-hardware.sh` | read-only check of what a computer can be in the farm ([any-hardware.md](../docs/any-hardware.md)) |
| `install-host.ps1` | plugin for Windows: agent + Hyper-V ([docs/other-os.md](../docs/other-os.md)) |
| `install-host.sh` | plugin for macOS (Lima) and FreeBSD (bhyve) |
| `overlay/usr/local/sbin/pf-install` | the disk installer. Writes only to an empty disk or a farm disk unless `wipe_foreign_disks` allows it |
| `overlay/usr/local/sbin/pf-disk` | data partition: LUKS2 with the key in this machine's TPM 2.0 (no TPM: unencrypted, with a warning) |
| `overlay/etc/systemd/system/pf-usbipd.service` | serves shared USB devices (USB/IP, TCP 3240) |

## Node disk layout

| Partition | Size | Purpose |
|---|---|---|
| bios_grub | 1 MiB | boot loader for legacy BIOS |
| pf-efi | 512 MiB | UEFI boot loader |
| pf-root | 24 GiB | Debian 13 + k3s + agent |
| pf-data | the rest | node key, container images, data (encrypted) |

## Settings in `/etc/pf/registry.toml`

```toml
[pxe]
listen = "0.0.0.0:8081"
image_url = "http://10.77.0.1:8080"
registry_url = "https://10.77.0.1:7700"
pxe_url = "http://10.77.0.1:8081"
mode = "disk"                 # "ram": run from memory, no install
wipe_foreign_disks = false    # true: allow wiping disks that hold another system
```

Tested in CI: [lab/e2e/qemu-boot.sh](../lab/e2e/qemu-boot.sh) — the first boot installs, the second boots from disk and joins the farm.
