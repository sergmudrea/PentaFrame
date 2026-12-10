#!/bin/sh
# Connects any computer that already runs Linux to the farm as a node:
# a big desktop, a laptop, a server, a Raspberry Pi 4/5 (64-bit OS), a VM.
# No network boot needed; Wi-Fi works too (a cable is faster).
#
#   curl -sfL http://10.77.0.1:8080/install-node.sh | sudo sh
#
# Options (environment): PF_IFACE=eth1 (the NIC on the farm network, when there
# are several), PF_BATTERY_LIMIT=80 (laptops: charge limit, 0 = leave as is),
# PF_REBOOT=0 (do not reboot a Raspberry Pi automatically after enabling cgroups).
#
# Files come from the control node's boot server (setup-pxe.sh puts them there).
set -eu
SERVER="${SERVER:-@SERVER@}"
REGISTRY="${REGISTRY:-@REGISTRY@}"
BASE="http://$SERVER:8080"
[ "$(id -u)" = 0 ] || { echo "run as root (sudo)"; exit 1; }
command -v systemctl >/dev/null || { echo "needs a systemd Linux"; exit 1; }
echo "PENTAFRAME: connecting $(hostname) to the farm at $REGISTRY"
if command -v apt-get >/dev/null; then
  apt-get update -qq && apt-get install -y -qq curl ca-certificates nfs-common wireguard-tools iptables >/dev/null
  apt-get install -y -qq usbip >/dev/null 2>&1 || apt-get install -y -qq linux-tools-generic >/dev/null 2>&1 || true
  apt-get install -y -qq python3-minimal >/dev/null 2>&1 || true  # shares of the farm's pool computations
elif command -v dnf >/dev/null; then
  dnf install -y -q curl nfs-utils wireguard-tools iptables usbip >/dev/null || true
elif command -v pacman >/dev/null; then
  pacman -Sy --noconfirm --needed curl nfs-utils wireguard-tools iptables usbip >/dev/null || true
elif command -v zypper >/dev/null; then
  zypper -n install curl nfs-client wireguard-tools iptables usbip >/dev/null || true
fi
mkdir -p /etc/pf /usr/local/bin /etc/systemd/system
case "$(uname -m)" in
  x86_64) AGENT=pf-agent; K3S=k3s ;;
  aarch64|arm64) AGENT=pf-agent-linux-aarch64; K3S=k3s-arm64 ;;  # Raspberry Pi 4/5, ARM servers, the farm VM on an Apple Silicon Mac
  armv7l|armv6l) echo "32-bit ARM system: install a 64-bit OS (Raspberry Pi OS 64-bit or Debian arm64) and run this again"; exit 1 ;;
  *) echo "unsupported CPU $(uname -m)"; exit 1 ;;
esac
# Raspberry Pi and other boards: k3s needs the memory cgroup on the kernel command line.
REBOOT_NEEDED=
if [ -r /proc/device-tree/model ] && ! grep -q "cgroup_enable=memory" /proc/cmdline; then
  for f in /boot/firmware/cmdline.txt /boot/cmdline.txt; do
    if [ -f "$f" ]; then
      grep -q "cgroup_enable=memory" "$f" || sed -i '1 s/$/ cgroup_memory=1 cgroup_enable=memory/' "$f"
      REBOOT_NEEDED=1
      echo "board: memory cgroup enabled in $f (takes effect after a reboot)"
      break
    fi
  done
fi
curl -sfL "$BASE/bin/$AGENT" -o /usr/local/bin/pf-agent
curl -sfL "$BASE/bin/$K3S" -o /usr/local/bin/k3s
chmod 755 /usr/local/bin/pf-agent /usr/local/bin/k3s
for u in pf-agent.service k3s-agent.service k3s.service; do curl -sfL "$BASE/units/$u" -o "/etc/systemd/system/$u"; done
curl -sfL "$BASE/ca.crt" -o /etc/pf/ca.crt
echo "farm CA fingerprint: $(sha256sum /etc/pf/ca.crt | cut -c1-16) (compare with the panel, Settings)"
printf 'PF_REGISTRY=%s\n' "$REGISTRY" > /etc/default/pf-agent
# Several NICs (the farm VM on a Mac): PF_IFACE names the one on the farm network.
[ -n "${PF_IFACE:-}" ] && printf 'PF_IFACE=%s\n' "$PF_IFACE" >> /etc/default/pf-agent
[ -n "${PF_BATTERY_LIMIT:-}" ] && printf 'PF_BATTERY_LIMIT=%s\n' "$PF_BATTERY_LIMIT" >> /etc/default/pf-agent
date -u +%FT%TZ > /etc/pf/installed
# USB devices of this computer can be shared from the panel (USB/IP).
if command -v usbipd >/dev/null || [ -x /usr/sbin/usbipd ]; then
  echo usbip-host > /etc/modules-load.d/pf-usbip.conf
  curl -sfL "$BASE/units/pf-usbipd.service" -o /etc/systemd/system/pf-usbipd.service && USBIP=pf-usbipd.service || USBIP=
fi
systemctl daemon-reload
[ -n "${USBIP:-}" ] && systemctl enable --now "$USBIP" || true
# Its identity and pairing code before it first speaks to the farm (the panel asks for this code
# when the farm lets new computers in only with approval).
CODE=$(/usr/local/bin/pf-agent --pairing-code 2>/dev/null || true)
systemctl enable --now pf-agent.service
echo "done: the computer appears in the panel in a minute"
[ -z "$CODE" ] || echo "its code: $(echo "$CODE" | cut -c1-3) $(echo "$CODE" | cut -c4-)  (Approve it in the panel with this code, when asked)"
if [ -n "$REBOOT_NEEDED" ]; then
  if [ "${PF_REBOOT:-1}" = 1 ]; then echo "rebooting in 10 s to turn on the memory cgroup (PF_REBOOT=0 to skip)"; sleep 10; reboot
  else echo "reboot this board once so k3s can start"; fi
fi
echo "to leave the farm: Retire it in the panel, then: systemctl disable --now pf-agent k3s-agent"
