#!/bin/sh
# The FIRST control node of a farm inside WSL2 on Windows (called by
# install-windows.ps1 with PF_MODE=farm). Needs WSL's mirrored networking
# (Windows 11 22H2+) so the other computers on the LAN can reach it.
# Other computers join with install-node.sh (network boot is not served from WSL).
set -eu
HERE=$(cd "$(dirname "$0")/.." && pwd)
RELEASE=${RELEASE:-https://github.com/sergmudrea/pentaframe-pre-model/releases/download/latest}
MODE=$(wslinfo --networking-mode 2>/dev/null || echo unknown)
if [ "$MODE" != mirrored ]; then
  echo "WSL networking is '$MODE', not 'mirrored': other computers could not reach the farm."
  echo "Needs Windows 11 22H2 or newer (install-windows.ps1 sets networkingMode=mirrored), then: wsl --shutdown and run again."
  exit 1
fi
IP=$(ip -4 route get 1.1.1.1 | awk '{for (i = 1; i <= NF; i++) if ($i == "src") { print $(i + 1); exit }}')
[ -n "$IP" ] || { echo "no network address found"; exit 1; }
echo "== farm control node at $IP"

fetch() { curl -fL --retry 3 -o "$2" "$1"; chmod 755 "$2"; }
fetch "$RELEASE/pf-registry-linux-x86_64" /usr/local/bin/pf-registry
fetch "$RELEASE/pf-agent-linux-x86_64" /usr/local/bin/pf-agent
[ -x /usr/local/bin/k3s ] || fetch https://github.com/k3s-io/k3s/releases/latest/download/k3s /usr/local/bin/k3s
cp "$HERE"/deploy/pf-registry.service "$HERE"/deploy/pf-agent.service "$HERE"/deploy/k3s.service "$HERE"/deploy/k3s-agent.service /etc/systemd/system/
# Plugins, so Windows/macOS/FreeBSD computers can join this farm too.
P=/usr/local/share/pentaframe/plugins; mkdir -p "$P"
for f in pf-agent-windows-x86_64.exe pf-agent-macos-aarch64 pf-agent-macos-x86_64 pf-agent-freebsd-x86_64 pf-agent-linux-aarch64; do
  curl -sfL -o "$P/$f" "$RELEASE/$f" || rm -f "$P/$f"
done

sh "$HERE/deploy/bootstrap-control.sh" "$IP"
sh "$HERE/pxe/setup-pxe.sh" SERVER="$IP" MODE=http
TOKEN=$(sed -n 's/^admin_token = "\(.*\)"/\1/p' /etc/pf/registry.toml)
( umask 077; printf 'url=https://%s:7700/\ntoken=%s\n' "$IP" "$TOKEN" > /etc/pf/panel.txt )
echo "farm ready: panel https://$IP:7700/  ·  join a Linux computer: curl -sfL http://$IP:8080/install-node.sh | sudo sh"
