#!/usr/bin/env bash
# The USB installer in QEMU: a blank machine boots the stick, installs itself
# and joins; on the next boot the stick hands over to the installed disk.
# Usage: lab/e2e/usb-boot.sh IMAGE_DIR
set -euo pipefail
IMG="$1"; W=/tmp/pf-usb; rm -rf "$W"; mkdir -p "$W"
B=target/x86_64-unknown-linux-musl/release
TOKEN=admintoken-0123456789abcdef
fail() { echo "FAIL $*"; tail -n 60 "$W/console.log" || true; exit 1; }
cat > "$W/reg.toml" <<CFG
listen = "0.0.0.0:7701"
db_path = "$W/reg.db"
approval = "trusted"
admin_token = "$TOKEN"
heartbeat_secs = 5
[k3s]
server_url = "https://10.0.2.2:6443"
token_file = "$W/node-token"
[orchestrator]
dry_run_dir = "$W/manifests"
[tls]
ca_cert = "$IMG/../ca.crt"
ca_key = "$IMG/../ca.key"
extra_sans = ["10.0.2.2"]
[admin]
require_pairing_code = false
CFG
echo "K10qemu::server:test" > "$W/node-token"
$B/pf-registry -c "$W/reg.toml" > "$W/registry.log" 2>&1 &
sh pxe/make-usb.sh IMG="$IMG" REGISTRY=https://10.0.2.2:7701 WIFI_SSID=TestNet WIFI_PSK=secret123 OUT="$W/stick.iso"
xorriso -indev "$W/stick.iso" -osirrox on -extract /pentaframe/wifi.conf "$W/wifi.conf" >/dev/null 2>&1
grep -q 'SSID="TestNet"' "$W/wifi.conf" || fail "Wi-Fi settings on the stick"
qemu-img create -f qcow2 "$W/disk.qcow2" 24G >/dev/null
ACCEL=tcg; [ -w /dev/kvm ] && ACCEL=kvm
qemu-system-x86_64 -machine q35,accel=$ACCEL -m 3072 -smp 2 -display none -serial file:"$W/console.log" \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0,romfile= \
  -device qemu-xhci -drive file="$W/stick.iso",if=none,id=stick,format=raw,readonly=on -device usb-storage,drive=stick,bootindex=0 \
  -drive file="$W/disk.qcow2",if=none,id=d0 -device virtio-blk-pci,drive=d0,bootindex=1 &
QEMU=$!
for i in $(seq 1 225); do
  N=$(curl -s --cacert "$IMG/../ca.crt" -H "Authorization: Bearer $TOKEN" https://127.0.0.1:7701/api/v1/nodes || true)
  echo "$N" | grep -q '"installed":true' && echo "$N" | grep -q '"status":"active"' && break
  kill -0 $QEMU 2>/dev/null || fail "qemu exited"
  sleep 4
done
echo "$N" | grep -q '"installed":true' || fail "node did not come back from its own disk"
[ "$(grep -c 'pf-install: installing to' "$W/console.log")" = 1 ] || fail "installed more than once (the stick should hand over to the disk)"
grep -q "start the installed system" "$W/console.log" || fail "second boot should offer the installed system"
echo "PASS the stick installed a blank machine and handed over to its disk on the next boot"
kill $QEMU || true
