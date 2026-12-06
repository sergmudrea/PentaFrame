#!/bin/sh
# Makes the graphics card of THIS node usable by farm services (Local AI,
# media transcoding, speech to text). Run on the node with the card:
#   curl -sfL http://<control-node>:8080/setup-gpu-node.sh | sudo sh
# (or ask the farm brain: "prepare the GPU on node pf-x").
#
# How it works: the card stays in this computer. The driver makes it a device
# (/dev/nvidia*, /dev/dri/renderD*), and the farm places GPU services on this
# node and hands the device into their container. Within a minute of the
# reboot the node reports "GPU ready" and the panel shows it.
# Debian 12/13 and Ubuntu. NVIDIA needs Secure Boot off (or a signed module).
set -eu
[ "$(id -u)" = 0 ] || { echo "run as root (sudo)"; exit 1; }
command -v apt-get >/dev/null || { echo "this script knows Debian/Ubuntu only"; exit 1; }
export DEBIAN_FRONTEND=noninteractive
has() { for d in /sys/bus/pci/devices/*; do case "$(cat "$d/class")" in 0x03*) [ "$(cat "$d/vendor")" = "$1" ] && return 0;; esac; done; return 1; }

# Debian keeps drivers and firmware in contrib/non-free.
if [ -f /etc/apt/sources.list.d/debian.sources ]; then
  sed -i '/^Components:/{/non-free-firmware/!s/$/ non-free-firmware/; /contrib/!s/$/ contrib/; / non-free\( \|$\)/!s/$/ non-free/}' /etc/apt/sources.list.d/debian.sources
elif [ -f /etc/apt/sources.list ] && grep -q debian /etc/apt/sources.list; then
  sed -i '/^deb .*debian/{/contrib/!s/main/main contrib non-free non-free-firmware/}' /etc/apt/sources.list
fi
apt-get update -qq
REBOOT=

if has 0x10de; then
  echo "== NVIDIA: driver"
  if grep -q Ubuntu /etc/os-release; then ubuntu-drivers install || apt-get install -y -qq nvidia-driver-550
  else apt-get install -y -qq linux-headers-"$(uname -r)" nvidia-driver firmware-misc-nonfree; fi
  echo "== NVIDIA: container runtime (k3s picks it up on restart)"
  apt-get install -y -qq curl gpg >/dev/null
  curl -fsSL https://nvidia.github.io/libnvidia-container/gpgkey | gpg --batch --yes --dearmor -o /usr/share/keyrings/nvidia-container-toolkit-keyring.gpg
  curl -fsSL https://nvidia.github.io/libnvidia-container/stable/deb/nvidia-container-toolkit.list \
    | sed 's#deb https://#deb [signed-by=/usr/share/keyrings/nvidia-container-toolkit-keyring.gpg] https://#' > /etc/apt/sources.list.d/nvidia-container-toolkit.list
  apt-get update -qq && apt-get install -y -qq nvidia-container-toolkit
  [ -e /dev/nvidia0 ] || REBOOT=1
  if [ -d /sys/firmware/efi ] && command -v mokutil >/dev/null && mokutil --sb-state 2>/dev/null | grep -q enabled; then
    echo "WARNING: Secure Boot is on: the NVIDIA module will not load until you turn it off in the BIOS (or enroll the DKMS key)."
  fi
fi
if has 0x1002; then
  echo "== AMD: firmware and video acceleration (the kernel driver is built in; ROCm comes inside the app image)"
  apt-get install -y -qq firmware-amd-graphics mesa-va-drivers mesa-vulkan-drivers vainfo || true
  ls /dev/dri/renderD* >/dev/null 2>&1 || REBOOT=1
fi
if has 0x8086; then
  echo "== Intel: firmware and video acceleration (Quick Sync)"
  apt-get install -y -qq firmware-misc-nonfree intel-media-va-driver-non-free vainfo || apt-get install -y -qq intel-media-va-driver vainfo || true
fi
if ! has 0x10de && ! has 0x1002 && ! has 0x8086; then echo "no graphics card found on this node"; exit 0; fi

if [ -n "$REBOOT" ]; then
  echo "rebooting in 10 s to load the driver; the node comes back by itself"; sleep 10; reboot
else
  systemctl restart k3s-agent 2>/dev/null || systemctl restart k3s 2>/dev/null || true
  echo "done: the node reports its GPU as ready within a minute"
fi
