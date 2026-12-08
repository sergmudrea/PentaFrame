#!/bin/sh
# A PENTAFRAME farm on a rented VPS (Debian 12/13, Ubuntu 22.04/24.04; x86_64 or arm64).
# The VPS becomes a farm of its own: an island in the panel of your home farm, and
# "@vps@this docker ps" / "@vps install nextcloud" from the same chat.
#
#   curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vps.sh | sudo sh
#
# A VPS has a public address, so by default only Tailscale reaches the panel and apps:
#   ACCESS=tailscale  (default) the panel, apps and the farm link only over Tailscale;
#                     TS_AUTHKEY=tskey-… signs in without a browser
#   ALLOW="203.0.113.7 198.51.100.0/24"  also these addresses (your home's public IP)
#   ACCESS=allow      only the ALLOW addresses, no Tailscale
#   ACCESS=open       the panel open to the internet (TLS + 2FA + invitations only; not advised)
#   SSH=open          (default) SSH stays reachable (it asks for the farm's 2FA code too);
#   SSH=closed        SSH only over Tailscale / ALLOW: do it only after Tailscale works
#
# What a VPS cannot do: boot other computers from the network, find devices on a LAN,
# USB. Virtual machines only where the provider gives KVM (/dev/kvm).
# Hosting rules: most providers shut a server down for scanning networks that are not
# yours. Pentest only your own targets, or pick a provider that allows it.
set -eu
[ "$(id -u)" = 0 ] || { echo "run as root (sudo)"; exit 1; }
command -v apt-get >/dev/null || { echo "Debian or Ubuntu only"; exit 1; }
ACCESS=${ACCESS:-tailscale}
SSH=${SSH:-open}
ALLOW=${ALLOW:-}
case "$ACCESS" in tailscale | allow | open) ;; *) echo "ACCESS: tailscale, allow or open"; exit 1 ;; esac
case "$SSH" in open | closed) ;; *) echo "SSH: open or closed"; exit 1 ;; esac
[ "$ACCESS" != allow ] || [ -n "$ALLOW" ] || { echo "ACCESS=allow needs ALLOW=\"your.public.ip\""; exit 1; }
[ "$SSH" != closed ] || [ "$ACCESS" != open ] || { echo "SSH=closed with ACCESS=open would lock you out"; exit 1; }
case "$(uname -m)" in x86_64 | amd64) ARCH=x86_64 ;; aarch64 | arm64) ARCH=aarch64 ;; *) echo "x86_64 or arm64 only"; exit 1 ;; esac
MEM=$(awk '/MemTotal/ {print int($2/1024)}' /proc/meminfo)
[ "$MEM" -ge 1800 ] || { echo "needs 2 GB of memory or more (k3s and the farm); this VPS has ${MEM} MB"; exit 1; }
RELEASE=${RELEASE:-https://github.com/sergmudrea/PentaFrame/releases/download/latest}
SRC=${SRC:-https://github.com/sergmudrea/PentaFrame/archive/refs/heads/main.tar.gz}

echo "== packages"
apt-get update -qq
apt-get install -y -qq curl ca-certificates nftables wireguard-tools iptables tar >/dev/null

echo "== PENTAFRAME"
HERE=$(cd "$(dirname "$0")/.." 2>/dev/null && pwd || echo /nonexistent)
if [ ! -f "$HERE/deploy/bootstrap-control.sh" ]; then
  HERE=/opt/pentaframe
  rm -rf "$HERE"; mkdir -p "$HERE"
  curl -sfL --retry 3 "$SRC" | tar -xz -C "$HERE" --strip-components=1
fi
fetch() { curl -fL --retry 3 -o "$2" "$1"; chmod 755 "$2"; }
fetch "$RELEASE/pf-registry-linux-$ARCH" /usr/local/bin/pf-registry
fetch "$RELEASE/pf-agent-linux-$ARCH" /usr/local/bin/pf-agent
if [ ! -x /usr/local/bin/k3s ]; then
  if [ "$ARCH" = aarch64 ]; then K=k3s-arm64; else K=k3s; fi
  fetch "https://github.com/k3s-io/k3s/releases/latest/download/$K" /usr/local/bin/k3s
fi
cp "$HERE"/deploy/pf-registry.service "$HERE"/deploy/pf-agent.service "$HERE"/deploy/k3s.service "$HERE"/deploy/k3s-agent.service /etc/systemd/system/
systemctl daemon-reload

if [ "$ACCESS" = tailscale ]; then
  echo "== Tailscale"
  command -v tailscale >/dev/null || curl -fsSL https://tailscale.com/install.sh | sh
  systemctl enable --now tailscaled
  if [ -n "${TS_AUTHKEY:-}" ]; then
    tailscale up --authkey="$TS_AUTHKEY" --hostname="$(hostname)"
  else
    echo "open the link below to add this VPS to your Tailscale network:"
    tailscale up --hostname="$(hostname)"
  fi
fi

# The firewall goes up before the panel does: the farm is never open for a moment.
echo "== firewall ($ACCESS, SSH $SSH)"
PUB=$(ip -4 route show default | awk '{print $5; exit}')
[ -n "$PUB" ] || { echo "no default route"; exit 1; }
SSHPORT=$(sshd -T 2>/dev/null | awk '/^port / {print $2; exit}'); SSHPORT=${SSHPORT:-22}
V4=""; V6=""
for a in $ALLOW; do case "$a" in *:*) V6="$V6${V6:+, }$a" ;; *) V4="$V4${V4:+, }$a" ;; esac; done
{
  echo "table inet pf_vps"
  echo "delete table inet pf_vps"
  echo "table inet pf_vps {"
  echo "  chain input {"
  echo "    type filter hook input priority filter - 10; policy drop;"
  echo "    ct state established,related accept"
  echo "    iifname { \"lo\", \"cni0\", \"flannel.1\", \"flannel-wg\", \"flannel-wg-v6\" } accept"
  echo "    meta l4proto { icmp, ipv6-icmp } accept"
  [ "$ACCESS" != tailscale ] || echo "    iifname \"tailscale0\" accept"
  [ "$ACCESS" != tailscale ] || echo "    udp dport 41641 accept"
  [ -z "$V4" ] || echo "    ip saddr { $V4 } accept"
  [ -z "$V6" ] || echo "    ip6 saddr { $V6 } accept"
  [ "$SSH" != open ] || echo "    tcp dport $SSHPORT accept"
  [ "$ACCESS" != open ] || echo "    tcp dport 7700 accept"
  echo "  }"
  # Apps reach the outside through k3s's port forwarding, which skips the input chain:
  # new connections from the internet to them stop here too.
  echo "  chain forward {"
  echo "    type filter hook forward priority filter - 10; policy accept;"
  echo "    iifname != \"$PUB\" accept"
  echo "    ct state established,related accept"
  [ -z "$V4" ] || echo "    ip saddr { $V4 } accept"
  [ -z "$V6" ] || echo "    ip6 saddr { $V6 } accept"
  echo "    drop"
  echo "  }"
  echo "}"
} > /etc/nftables.d-pf-vps.nft
nft -f /etc/nftables.d-pf-vps.nft
# Back after a reboot, before the farm starts.
cat > /etc/systemd/system/pf-firewall.service <<UNIT
[Unit]
Description=PENTAFRAME VPS firewall
Before=network-pre.target k3s.service pf-registry.service
Wants=network-pre.target
[Service]
Type=oneshot
ExecStart=/usr/sbin/nft -f /etc/nftables.d-pf-vps.nft
RemainAfterExit=yes
[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable pf-firewall.service >/dev/null

echo "== the farm"
IP=$(ip -4 route get 1.1.1.1 | awk '{for (i = 1; i <= NF; i++) if ($i == "src") { print $(i + 1); exit }}')
[ -n "$IP" ] || { echo "no network address found"; exit 1; }
# Reached by a public address: its CA may not be limited to local names.
PF_CA_OPEN=true sh "$HERE/deploy/bootstrap-control.sh" "$IP"
# Updates like the farm's other computers: signed releases only, a version that does not come up is rolled back.
O="$HERE/pxe/overlay"
install -m 755 "$O/usr/local/sbin/pf-update" /usr/local/sbin/pf-update
for u in pf-update.service pf-update.timer pf-update.path; do cp "$O/etc/systemd/system/$u" /etc/systemd/system/; done
mkdir -p /var/lib/pf-update /var/lib/pf-registry && date -u +%FT%TZ > /var/lib/pf-update/last
systemctl daemon-reload
systemctl enable pf-update.service pf-update.timer pf-update.path >/dev/null 2>&1 || true
systemctl start pf-update.timer pf-update.path 2>/dev/null || true
# Nothing joins by itself here: another computer is approved with its code.
sed -i 's/^approval = "trusted"/approval = "strict"/' /etc/pf/registry.toml
systemctl restart pf-registry.service

TS=""
[ "$ACCESS" != tailscale ] || TS=$(tailscale ip -4 2>/dev/null | head -1 || true)
ADDR=${TS:-$IP}
TOKEN=$(sed -n 's/^admin_token = "\(.*\)"/\1/p' /etc/pf/registry.toml)
( umask 077; printf 'url=https://%s:7700/\ntoken=%s\n' "$ADDR" "$TOKEN" > /etc/pf/panel.txt )
echo
echo "== ready"
echo "panel: https://$ADDR:7700/   (token and 2FA above; saved in /etc/pf/panel.txt)"
case "$ACCESS" in
  tailscale) echo "reachable over Tailscale only${ALLOW:+ and from $ALLOW}; apps: http://$ADDR:<port>" ;;
  allow) echo "reachable only from $ALLOW" ;;
  open) echo "the panel is open to the internet: keep 2FA on and give access only by invitations" ;;
esac
if [ -e /dev/kvm ]; then echo "virtual machines: yes (KVM)"; else echo "virtual machines: no (the provider gives no KVM)"; fi
echo "join it to your home farm: on THIS panel, Invitations -> a token with 'Another farm' and a level;"
echo "  on the home farm, Farms -> Connect a farm -> paste the connection string (address https://$ADDR:7700)."
echo "  Then in the chat: @$(hostname) /status, @$(hostname)@this docker ps"
