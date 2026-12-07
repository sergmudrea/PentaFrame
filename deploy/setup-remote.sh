#!/bin/sh
# Remote access from outside the home: a WireGuard entrance on this control node.
# Devices (phone, laptop) are then added in the panel: Remote access -> Add device
# gives a QR code for the WireGuard app.
#
#   sudo sh deploy/setup-remote.sh [FARM_NET="192.168.1.0/24 10.77.0.0/24"] [VPN_NET=10.78.0] [PORT=51830]  (not 51820: the farm's own network uses it)
#
# The panel runs it too (Access -> VPN -> Switch on). Without FARM_NET the devices reach the
# home network this computer is on (and the farm network, if there is one).
# Then on the home router forward UDP PORT to this machine's home address.
set -eu
for a in "$@"; do eval "$a"; done
if [ -z "${FARM_NET:-}" ]; then
  DEV=$(ip -4 route show default | awk '{print $5; exit}')
  FARM_NET=$(ip -4 route show dev "$DEV" scope link proto kernel 2>/dev/null | awk '{print $1; exit}')
  ip -4 route | grep -q '^10\.77\.0\.0/24' && FARM_NET="$FARM_NET 10.77.0.0/24"
  FARM_NET=$(echo "${FARM_NET:-10.77.0.0/24}" | xargs)
fi
[ -n "$FARM_NET" ] || FARM_NET=10.77.0.0/24
NETS=$(echo "$FARM_NET" | tr ' ' ',')
VPN_NET="${VPN_NET:-10.78.0}"
PORT="${PORT:-51830}"
IF=pf-remote
D=/etc/wireguard
[ "$(id -u)" = 0 ] || { echo "run as root"; exit 1; }

# Another install may hold the package lock (updates, an app): wait for it up to 3 minutes.
command -v wg >/dev/null && command -v nft >/dev/null || apt-get -o DPkg::Lock::Timeout=180 install -y -qq wireguard-tools nftables >/dev/null
mkdir -p "$D"; chmod 700 "$D"
[ -s "$D/$IF.key" ] || (umask 077; wg genkey > "$D/$IF.key")
# Peers are managed by pf-registry in $IF.wg (wg syncconf); start with none.
# Before: the entrance was on 51820, which the farm's own network (flannel, WireGuard) uses:
# both on one port break each other ("flannel-wg: Could not create IPv4 socket"). Move it.
[ -s "$D/$IF.wg" ] && grep -q '^ListenPort = 51820$' "$D/$IF.wg" && sed -i "s/^ListenPort = 51820$/ListenPort = $PORT/" "$D/$IF.wg" \
  && echo "moved the VPN entrance from UDP 51820 (used by the farm's own network) to $PORT: change the port forward on the router"
[ -s "$D/$IF.wg" ] || (umask 077; printf '[Interface]\nPrivateKey = %s\nListenPort = %s\n' "$(cat "$D/$IF.key")" "$PORT" > "$D/$IF.wg")
cat > "$D/$IF.conf" <<CFG
# PENTAFRAME remote access. Peers: $D/$IF.wg (managed from the panel).
[Interface]
Address = $VPN_NET.1/24
PostUp = wg setconf %i $D/$IF.wg
PostUp = nft -f /etc/pf/remote.nft
PostDown = nft delete table inet pf_remote
CFG

# Devices on the VPN may reach the farm network and this node; nothing else.
mkdir -p /etc/pf
cat > /etc/pf/remote.nft <<NFT
table inet pf_remote {
  chain input {
    type filter hook input priority 0; policy accept;
    udp dport $PORT accept
  }
  chain forward {
    type filter hook forward priority 0; policy accept;
    iifname "$IF" ip daddr { $NETS } accept
    iifname "$IF" drop
  }
  chain postrouting {
    type nat hook postrouting priority 100; policy accept;
    iifname "$IF" ip saddr $VPN_NET.0/24 ip daddr { $NETS } masquerade
  }
}
NFT
# The registry reads the networks from here (no [remote] block needed in registry.toml).
echo "$FARM_NET" > /etc/pf/remote.routes
echo 'net.ipv4.ip_forward=1' > /etc/sysctl.d/90-pf-remote.conf
sysctl -q -p /etc/sysctl.d/90-pf-remote.conf
nft -c -f /etc/pf/remote.nft || { echo "firewall rules for the VPN are invalid (networks: $FARM_NET)"; exit 1; }
if ! systemctl enable --now "wg-quick@$IF"; then
  echo "--- why (journal of wg-quick@$IF):"
  journalctl -u "wg-quick@$IF" -n 15 --no-pager 2>/dev/null | tail -n 15
  exit 1
fi

HOME_IP=$(ip -4 route get 1.1.1.1 | awk '{for(i=1;i<=NF;i++) if($i=="src") print $(i+1)}')
cat <<MSG

WireGuard entrance is up on UDP $PORT.

1. On the home router: forward UDP $PORT to $HOME_IP (this machine).
   No public address (CGNAT)? Ask the provider for one, or use a VPS relay.
2. Devices on the VPN reach: $FARM_NET
3. Panel -> Access -> VPN: set the farm's internet address (a DDNS name is best,
   e.g. myfarm.duckdns.org:$PORT), then "Add device" and scan the QR code.
MSG
