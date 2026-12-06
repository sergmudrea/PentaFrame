#!/bin/sh
# Puts the farm on its own subnet behind the control node:
#
#   home router ── [HOME_IF] control node [FARM_IF] ── station switch ── nodes
#
# The control node gets a second NIC (the station's data switch plugs into it;
# a USB-Ethernet adapter is fine), hands out addresses and network boot on the
# farm subnet only, and routes (NAT) the farm to the internet through the home LAN.
# In trusted (plug-and-play) mode only machines on the station switch can join.
#
#   sudo sh pxe/setup-farm-network.sh FARM_IF=enx00e04c680001 [HOME_IF=enp1s0] [FARM_PREFIX=10.77.0]
set -eu
for a in "$@"; do eval "$a"; done
: "${FARM_IF:?FARM_IF=the NIC connected to the station switch}"
HOME_IF="${HOME_IF:-$(ip -4 route show default | awk '{print $5; exit}')}"
FARM_PREFIX="${FARM_PREFIX:-10.77.0}"
FARM_GW="$FARM_PREFIX.1"
HERE="$(cd "$(dirname "$0")" && pwd)"
[ "$FARM_IF" != "$HOME_IF" ] || { echo "FARM_IF must be a second NIC, not the one to the home router"; exit 1; }

apt-get install -y dnsmasq ipxe nginx-light nftables

# farm side: static gateway address
mkdir -p /etc/systemd/network
cat > /etc/systemd/network/20-pf-farm.network <<CFG
[Match]
Name=$FARM_IF

[Network]
Address=$FARM_GW/24
ConfigureWithoutCarrier=yes
CFG
systemctl enable --now systemd-networkd
networkctl reload || systemctl restart systemd-networkd

# routing + NAT farm -> home LAN / internet; nothing from home into the farm
echo 'net.ipv4.ip_forward=1' > /etc/sysctl.d/90-pf-farm.conf
sysctl -p /etc/sysctl.d/90-pf-farm.conf
# Own nft table only: never flush the ruleset, k3s keeps its rules there too.
mkdir -p /etc/pf
cat > /etc/pf/farm-nat.nft <<CFG
table inet pf_farm
delete table inet pf_farm
table inet pf_farm {
  chain forward {
    type filter hook forward priority 0; policy accept;
    # home network cannot open connections into the farm
    iifname "$HOME_IF" oifname "$FARM_IF" ct state new drop
  }
  chain postrouting {
    type nat hook postrouting priority 100;
    iifname "$FARM_IF" oifname "$HOME_IF" masquerade
  }
}
CFG
cat > /etc/systemd/system/pf-farm-nat.service <<CFG
[Unit]
Description=PENTAFRAME farm subnet NAT
After=network-pre.target
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/sbin/nft -f /etc/pf/farm-nat.nft
ExecStop=/usr/sbin/nft delete table inet pf_farm
[Install]
WantedBy=multi-user.target
CFG
systemctl daemon-reload
systemctl enable --now pf-farm-nat.service

# DHCP + DNS + network boot on the farm subnet only
mkdir -p /srv/pf-pxe/tftp /srv/pf-pxe/http
cp /usr/lib/ipxe/undionly.kpxe /usr/lib/ipxe/ipxe.efi /srv/pf-pxe/tftp/
rm -f /etc/dnsmasq.d/pentaframe.conf
sed -e "s#@FARM_IF@#$FARM_IF#g" -e "s#@FARM_PREFIX@#$FARM_PREFIX#g" -e "s#@FARM_GW@#$FARM_GW#g" \
  "$HERE/dnsmasq-farm.conf.in" > /etc/dnsmasq.d/pentaframe-farm.conf
systemctl restart dnsmasq

echo "farm subnet $FARM_PREFIX.0/24 on $FARM_IF, gateway $FARM_GW, NAT via $HOME_IF"
echo "next: sudo sh pxe/setup-pxe.sh SERVER=$FARM_GW MODE=farm   (boot scripts and image server)"
echo "      registry for nodes: https://$FARM_GW:7700   (add $FARM_GW to tls.extra_sans)"
