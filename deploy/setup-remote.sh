#!/bin/sh
# Remote access from outside the home: a WireGuard entrance on this control node.
# Devices (phone, laptop) are then added in the panel: Remote access -> Add device
# gives a QR code for the WireGuard app.
#
#   sudo sh deploy/setup-remote.sh [FARM_NET=10.77.0.0/24] [VPN_NET=10.78.0] [PORT=51820]
#
# Then on the home router forward UDP PORT to this machine's home address,
# add the printed [remote] block to /etc/pf/registry.toml and restart pf-registry.
set -eu
for a in "$@"; do eval "$a"; done
FARM_NET="${FARM_NET:-10.77.0.0/24}"
VPN_NET="${VPN_NET:-10.78.0}"
PORT="${PORT:-51820}"
IF=pf-remote
D=/etc/wireguard
[ "$(id -u)" = 0 ] || { echo "run as root"; exit 1; }

apt-get install -y -qq wireguard-tools nftables >/dev/null
mkdir -p "$D"; chmod 700 "$D"
[ -s "$D/$IF.key" ] || (umask 077; wg genkey > "$D/$IF.key")
# Peers are managed by pf-registry in $IF.wg (wg syncconf); start with none.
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
    iifname "$IF" ip daddr $FARM_NET accept
    iifname "$IF" drop
  }
  chain postrouting {
    type nat hook postrouting priority 100; policy accept;
    iifname "$IF" ip saddr $VPN_NET.0/24 ip daddr $FARM_NET masquerade
  }
}
NFT
echo 'net.ipv4.ip_forward=1' > /etc/sysctl.d/90-pf-remote.conf
sysctl -q -p /etc/sysctl.d/90-pf-remote.conf
systemctl enable --now "wg-quick@$IF"

HOME_IP=$(ip -4 route get 1.1.1.1 | awk '{for(i=1;i<=NF;i++) if($i=="src") print $(i+1)}')
cat <<MSG

WireGuard entrance is up on UDP $PORT.

1. On the home router: forward UDP $PORT to $HOME_IP (this machine).
   No public address (CGNAT)? Ask the provider for one, or use a VPS relay.
2. Add to /etc/pf/registry.toml and restart pf-registry:

[remote]
interface = "$IF"
address_prefix = "$VPN_NET"
listen_port = $PORT
routes = ["$FARM_NET"]

3. Panel -> Remote access: set the farm's internet address (a DDNS name is best,
   e.g. myfarm.duckdns.org:$PORT), then "Add device" and scan the QR code.
MSG
