#!/bin/sh
# The Hysteria2 entrance next to the WireGuard and AmneziaWG ones: for networks where both
# are blocked. The panel runs it (Access → VPN → Hysteria2):
#   sh setup-hy2.sh PORT=51832 DIR=/etc/pf/hy2 SBV=1.14.4
# Installs sing-box (the pinned version), makes a self-signed certificate (devices pin it)
# and the systemd unit pf-hy2. The farm writes DIR/config.json (one password per device)
# and restarts the unit itself. Prints "PIN <sha256 of the certificate>".
set -eu
for a in "$@"; do eval "$a"; done
[ "$(id -u)" = 0 ] || { echo "run as root"; exit 1; }
PORT="${PORT:-51832}"
DIR="${DIR:-/etc/pf/hy2}"
SBV="${SBV:-1.14.4}"
case "$PORT" in ''|*[!0-9]*) echo "PORT must be a number"; exit 1;; esac
B=/usr/local/bin/sing-box
if ! $B version 2>/dev/null | grep -q " $SBV"; then
  A=$(uname -m); case "$A" in x86_64) A=amd64;; aarch64|arm64) A=arm64;; armv7l) A=armv7;; esac
  T=$(mktemp -d)
  echo "downloading sing-box $SBV ($A)..."
  curl -fsSL --retry 3 "https://github.com/SagerNet/sing-box/releases/download/v$SBV/sing-box-$SBV-linux-$A.tar.gz" | tar xz -C "$T"
  install -m 755 "$T/sing-box-$SBV-linux-$A/sing-box" $B; rm -rf "$T"
fi
command -v openssl >/dev/null || apt-get -o DPkg::Lock::Timeout=180 install -y -qq openssl >/dev/null
mkdir -p "$DIR"; chmod 700 "$DIR"
if ! [ -s "$DIR/cert.pem" ] || ! [ -s "$DIR/key.pem" ]; then
  (umask 077; openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 3650 \
    -subj /CN=pentaframe -addext subjectAltName=DNS:pentaframe -keyout "$DIR/key.pem" -out "$DIR/cert.pem" 2>/dev/null)
fi
cat > /etc/systemd/system/pf-hy2.service <<UNIT
[Unit]
Description=PENTAFRAME Hysteria2 entrance
After=network-online.target
Wants=network-online.target
ConditionPathExists=$DIR/config.json

[Service]
ExecStart=$B run -c $DIR/config.json
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
echo "PIN $(openssl x509 -in "$DIR/cert.pem" -outform der | sha256sum | awk '{print $1}')"
cat <<MSG

Hysteria2 entrance is ready on UDP $PORT.
1. On the home router: forward UDP $PORT to this machine too.
2. Panel -> Access -> VPN: "Add device" with Hysteria2, scan the QR in Hiddify, v2rayNG or Streisand.
MSG
