#!/bin/sh
# PENTAFRAME at home in one command: the first computer becomes the farm.
#
#   curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-home.sh | sudo sh
#
# On a computer with Debian 12/13 or Ubuntu 22.04/24.04 (x86_64 or arm64, 4 GB of memory or more is
# comfortable, 2 GB is the least), plugged into your home network by cable. It installs the farm
# (k3s, the registry with the panel, the agent), signed updates, and a small file server on port
# 8080 from which your other computers join with one command:
#
#   curl -sfL http://THIS-COMPUTER:8080/install-node.sh | sudo sh
#
# Each new computer then waits in the panel until you approve it with the code it shows
# (APPROVAL=trusted lets every computer of the network in by itself: only on a network of yours
# alone). Network boot of computers without a system: docs/quickstart.md.
set -eu
[ "$(id -u)" = 0 ] || { echo "run as root: curl … | sudo sh"; exit 1; }
command -v apt-get >/dev/null || { echo "Debian or Ubuntu only"; exit 1; }
APPROVAL=${APPROVAL:-strict}
case "$APPROVAL" in strict | trusted) ;; *) echo "APPROVAL: strict or trusted"; exit 1 ;; esac
case "$(uname -m)" in x86_64 | amd64) ARCH=x86_64 ;; aarch64 | arm64) ARCH=aarch64 ;; *) echo "x86_64 or arm64 only"; exit 1 ;; esac
MEM=$(awk '/MemTotal/ {print int($2/1024)}' /proc/meminfo)
[ "$MEM" -ge 1800 ] || { echo "needs 2 GB of memory or more; this computer has ${MEM} MB"; exit 1; }
RELEASE=${RELEASE:-https://github.com/sergmudrea/PentaFrame/releases/download/latest}
SRC=${SRC:-https://github.com/sergmudrea/PentaFrame/archive/refs/heads/main.tar.gz}
IP=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for (i = 1; i <= NF; i++) if ($i == "src") { print $(i + 1); exit }}')
[ -n "$IP" ] || { echo "no network address: plug in the cable (or connect to the network) and run this again"; exit 1; }
echo "PENTAFRAME: this computer ($(hostname), $IP) becomes the farm"

echo "== 1/5 packages"
apt-get update -qq
apt-get install -y -qq curl ca-certificates nftables wireguard-tools iptables tar >/dev/null

echo "== 2/5 the farm's programs"
HERE=$(cd "$(dirname "$0")/.." 2>/dev/null && pwd || echo /nonexistent)
if [ ! -f "$HERE/deploy/bootstrap-control.sh" ]; then
  HERE=/opt/pentaframe
  rm -rf "$HERE"; mkdir -p "$HERE"
  curl -sfL --retry 3 "$SRC" | tar -xz -C "$HERE" --strip-components=1
fi
fetch() { curl -fsL --retry 3 -o "$2" "$1"; chmod 755 "$2"; }
fetch "$RELEASE/pf-registry-linux-$ARCH" /usr/local/bin/pf-registry
fetch "$RELEASE/pf-agent-linux-$ARCH" /usr/local/bin/pf-agent
if [ ! -x /usr/local/bin/k3s ]; then
  if [ "$ARCH" = aarch64 ]; then K=k3s-arm64; else K=k3s; fi
  fetch "https://github.com/k3s-io/k3s/releases/latest/download/$K" /usr/local/bin/k3s
fi
cp "$HERE"/deploy/pf-registry.service "$HERE"/deploy/pf-agent.service "$HERE"/deploy/k3s.service "$HERE"/deploy/k3s-agent.service /etc/systemd/system/
systemctl daemon-reload

echo "== 3/5 the farm (k3s, the panel, this computer as its first member)"
sh "$HERE/deploy/bootstrap-control.sh" "$IP"
O="$HERE/pxe/overlay"
install -m 755 "$O/usr/local/sbin/pf-update" /usr/local/sbin/pf-update
for u in pf-update.service pf-update.timer pf-update.path; do cp "$O/etc/systemd/system/$u" /etc/systemd/system/; done
mkdir -p /var/lib/pf-update /var/lib/pf-registry && date -u +%FT%TZ > /var/lib/pf-update/last
systemctl daemon-reload
systemctl enable pf-update.service pf-update.timer pf-update.path >/dev/null 2>&1 || true
systemctl start pf-update.timer pf-update.path 2>/dev/null || true
if [ "$APPROVAL" = strict ]; then
  sed -i 's/^approval = "trusted"/approval = "strict"/' /etc/pf/registry.toml
fi
systemctl restart pf-registry.service

echo "== 4/5 the file server other computers join from (port 8080)"
sh "$HERE/pxe/setup-pxe.sh" SERVER="$IP" MODE=http >/dev/null

echo "== 5/5 check"
ok=
for i in $(seq 1 60); do
  if curl -sfk "https://127.0.0.1:7700/healthz" >/dev/null && curl -sf "http://$IP:8080/install-node.sh" >/dev/null; then ok=1; break; fi
  sleep 2
done
[ -n "$ok" ] || { echo "the panel or the file server did not come up: journalctl -u pf-registry -u nginx"; exit 1; }
TOKEN=$(sed -n 's/^admin_token = "\(.*\)"/\1/p' /etc/pf/registry.toml)
( umask 077; printf 'url=https://%s:7700/\ntoken=%s\n' "$IP" "$TOKEN" > /etc/pf/panel.txt )
echo
echo "== ready"
echo "1. Panel: https://$IP:7700/  — sign in with the token and the 6-digit code (both above; the token"
echo "   is also in /etc/pf/panel.txt). The browser warns about the certificate: the farm has its own."
echo "2. On each other computer (Debian, Ubuntu, Fedora, Arch, Raspberry Pi OS 64-bit), by cable:"
echo "     curl -sfL http://$IP:8080/install-node.sh | sudo sh"
if [ "$APPROVAL" = strict ]; then
  echo "3. It appears in the panel within a minute and waits: check its code and press Approve."
else
  echo "3. It appears in the panel within a minute and joins by itself (APPROVAL=trusted)."
fi
echo "Guide: https://github.com/sergmudrea/PentaFrame/blob/main/docs/three-pcs.md"
