#!/bin/sh
# Connects an ordinary computer that already runs Linux (Debian/Ubuntu) to the
# farm as a node: a big desktop, a laptop, a server. No network boot needed.
#
#   curl -sfL http://10.77.0.1:8080/install-node.sh | sudo sh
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
  apt-get update -qq && apt-get install -y -qq curl ca-certificates nfs-common wireguard-tools iptables usbip >/dev/null
fi
mkdir -p /etc/pf /usr/local/bin /etc/systemd/system
case "$(uname -m)" in
  x86_64) AGENT=pf-agent; K3S=k3s ;;
  aarch64|arm64) AGENT=pf-agent-linux-aarch64; K3S=k3s-arm64 ;;  # e.g. the farm VM on an Apple Silicon Mac
  *) echo "unsupported CPU $(uname -m)"; exit 1 ;;
esac
curl -sfL "$BASE/bin/$AGENT" -o /usr/local/bin/pf-agent
curl -sfL "$BASE/bin/$K3S" -o /usr/local/bin/k3s
chmod 755 /usr/local/bin/pf-agent /usr/local/bin/k3s
for u in pf-agent.service k3s-agent.service k3s.service; do curl -sfL "$BASE/units/$u" -o "/etc/systemd/system/$u"; done
curl -sfL "$BASE/ca.crt" -o /etc/pf/ca.crt
echo "farm CA fingerprint: $(sha256sum /etc/pf/ca.crt | cut -c1-16) (compare with the panel, Settings)"
printf 'PF_REGISTRY=%s\n' "$REGISTRY" > /etc/default/pf-agent
# Several NICs (the farm VM on a Mac): PF_IFACE names the one on the farm network.
[ -n "${PF_IFACE:-}" ] && printf 'PF_IFACE=%s\n' "$PF_IFACE" >> /etc/default/pf-agent
date -u +%FT%TZ > /etc/pf/installed
# USB devices of this computer can be shared from the panel (USB/IP).
if command -v usbipd >/dev/null || [ -x /usr/sbin/usbipd ]; then
  echo usbip-host > /etc/modules-load.d/pf-usbip.conf
  curl -sfL "$BASE/units/pf-usbipd.service" -o /etc/systemd/system/pf-usbipd.service && USBIP=pf-usbipd.service || USBIP=
fi
systemctl daemon-reload
[ -n "${USBIP:-}" ] && systemctl enable --now "$USBIP" || true
systemctl enable --now pf-agent.service
echo "done: the computer appears in the panel in a minute"
echo "to leave the farm: Retire it in the panel, then: systemctl disable --now pf-agent k3s-agent"
