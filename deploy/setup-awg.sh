#!/bin/sh
# The AmneziaWG entrance next to the WireGuard one (setup-remote.sh): for networks that block
# WireGuard. Its own interface (pf-awg), port (the WireGuard one + 1) and addresses (10.78.1.x).
# The panel runs it (Access → VPN → AmneziaWG) with the disguise it made:
#   sh setup-awg.sh PORT=51831 VPN_NET=10.78.1 JC=5 JMIN=50 JMAX=1000 S1=.. S2=.. H1=.. H2=.. H3=.. H4=..
# The programs (amneziawg-go, awg, awg-quick) come from the farm's release, checked by SHA256SUMS.
set -eu
for a in "$@"; do eval "$a"; done
[ "$(id -u)" = 0 ] || { echo "run as root"; exit 1; }
PORT="${PORT:-51831}"
VPN_NET="${VPN_NET:-10.78.1}"
IF=pf-awg
D=/etc/amnezia/amneziawg
REL="${PF_RELEASE:-https://github.com/sergmudrea/PentaFrame/releases/download/latest}"
for v in JC JMIN JMAX S1 S2 H1 H2 H3 H4; do
  eval "x=\${$v:-}"
  case "$x" in ''|*[!0-9]*) echo "$v must be a number (the panel passes it)"; exit 1;; esac
done

if ! command -v awg >/dev/null || ! command -v amneziawg-go >/dev/null || ! command -v awg-quick >/dev/null; then
  case "$(uname -m)" in x86_64|amd64) ARCH=x86_64 ;; aarch64|arm64) ARCH=aarch64 ;; *) echo "no AmneziaWG build for $(uname -m)"; exit 1 ;; esac
  T=$(mktemp -d)
  echo "downloading AmneziaWG ($ARCH)..."
  curl -fsSL --retry 3 -o "$T/a.tgz" "$REL/amneziawg-linux-$ARCH.tar.gz"
  curl -fsSL --retry 3 -o "$T/SHA256SUMS" "$REL/SHA256SUMS"
  want=$(awk -v f="amneziawg-linux-$ARCH.tar.gz" '$2==f || $2=="*"f {print $1}' "$T/SHA256SUMS")
  got=$(sha256sum "$T/a.tgz" | awk '{print $1}')
  [ -n "$want" ] && [ "$want" = "$got" ] || { echo "the AmneziaWG download does not match the release's checksum"; exit 1; }
  tar -xzf "$T/a.tgz" -C "$T"
  install -m 755 "$T/amneziawg-go" "$T/awg" /usr/local/bin/
  install -m 755 "$T/awg-quick" /usr/local/bin/awg-quick
  rm -rf "$T"
fi
command -v nft >/dev/null || apt-get -o DPkg::Lock::Timeout=180 install -y -qq nftables >/dev/null

# The farm's networks: the same as the WireGuard entrance reaches.
NETS=$(cat /etc/pf/remote.routes 2>/dev/null || echo 10.77.0.0/24)
NETS=$(echo "$NETS" | xargs | tr ' ' ',')
mkdir -p "$D"; chmod 700 "$D"
[ -s "$D/$IF.key" ] || (umask 077; awg genkey > "$D/$IF.key")
(umask 077; printf '[Interface]\nPrivateKey = %s\nListenPort = %s\nJc = %s\nJmin = %s\nJmax = %s\nS1 = %s\nS2 = %s\nH1 = %s\nH2 = %s\nH3 = %s\nH4 = %s\n' \
  "$(cat "$D/$IF.key")" "$PORT" "$JC" "$JMIN" "$JMAX" "$S1" "$S2" "$H1" "$H2" "$H3" "$H4" > "$D/$IF.wg.boot")
[ -s "$D/$IF.wg" ] || cp "$D/$IF.wg.boot" "$D/$IF.wg"
cat > "$D/$IF.conf" <<CFG
[Interface]
Address = $VPN_NET.1/24
PostUp = awg setconf %i $D/$IF.wg
PostUp = nft -f /etc/pf/awg.nft
PostDown = nft delete table inet pf_awg
CFG
mkdir -p /etc/pf
cat > /etc/pf/awg.nft <<NFT
table inet pf_awg {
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
nft -c -f /etc/pf/awg.nft || { echo "firewall rules for AmneziaWG are invalid (networks: $NETS)"; exit 1; }
echo 'net.ipv4.ip_forward=1' > /etc/sysctl.d/90-pf-remote.conf
sysctl -q -p /etc/sysctl.d/90-pf-remote.conf
cat > /etc/systemd/system/pf-awg.service <<UNIT
[Unit]
Description=PENTAFRAME AmneziaWG entrance
After=network-online.target
Wants=network-online.target

[Service]
Type=oneshot
RemainAfterExit=yes
Environment=WG_QUICK_USERSPACE_IMPLEMENTATION=amneziawg-go
Environment=WG_ENDPOINT_RESOLUTION_RETRIES=infinity
ExecStart=/usr/local/bin/awg-quick up $D/$IF.conf
ExecStop=/usr/local/bin/awg-quick down $D/$IF.conf

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl restart pf-awg || { echo "--- why:"; journalctl -u pf-awg -n 15 --no-pager 2>/dev/null | tail -n 15; exit 1; }
systemctl enable pf-awg >/dev/null 2>&1
cat <<MSG

AmneziaWG entrance is up on UDP $PORT.
1. On the home router: forward UDP $PORT to this machine too.
2. Panel -> Access -> VPN: "Add device" with AmneziaWG, scan the QR in the AmneziaVPN app.
MSG
