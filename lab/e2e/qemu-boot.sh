#!/usr/bin/env bash
# Boots the built node image in QEMU exactly like a real machine on the LAN:
# PXE -> iPXE script -> kernel/initrd/squashfs over HTTP -> Debian in RAM ->
# pf-disk prepares the blank disk -> pf-agent registers over https.
# Usage: lab/e2e/qemu-boot.sh IMAGE_DIR
set -euo pipefail
IMG="$1"; W=/tmp/pf-qemu; rm -rf "$W"; mkdir -p "$W"
B=target/x86_64-unknown-linux-musl/release
TOKEN=admintoken-0123456789abcdef
fail() { echo "FAIL $*"; tail -n 60 "$W/console.log" || true; exit 1; }

cat > "$W/reg.toml" <<CFG
listen = "0.0.0.0:7700"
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
sed -e "s#@SERVER@#10.0.2.2#g" -e "s#@REGISTRY@#https://10.0.2.2:7700#g" pxe/boot.ipxe.in > "$IMG/boot.ipxe"
(cd "$IMG" && python3 -m http.server 8080 > "$W/http.log" 2>&1 &)
qemu-img create -f qcow2 "$W/disk.qcow2" 4G >/dev/null
ACCEL=tcg; [ -w /dev/kvm ] && ACCEL=kvm
echo "booting with $ACCEL"
qemu-system-x86_64 -machine q35,accel=$ACCEL -m 3072 -smp 2 -display none -serial file:"$W/console.log" \
  -netdev user,id=n0,tftp="$IMG",bootfile=boot.ipxe -device virtio-net-pci,netdev=n0 \
  -drive file="$W/disk.qcow2",if=virtio -boot n &
QEMU=$!
for i in $(seq 1 150); do
  N=$(command curl -s --cacert "$IMG/../ca.crt" -H "Authorization: Bearer $TOKEN" https://127.0.0.1:7700/api/v1/nodes || true)
  echo "$N" | grep -q '"status":"active"' && break
  kill -0 $QEMU 2>/dev/null || fail "qemu exited"
  sleep 4
done
echo "$N" | python3 -c 'import sys,json;n=json.load(sys.stdin)[0];p=n["passport"];print("node",n["name"],"status",n["status"],"model",p["model"],"cpu",p["cpu_model"],"ram_mb",p["ram_mb"],"disks",p["disks"])' \
  || fail "node never became active"
grep -q "data disk mounted" "$W/console.log" && echo "PASS blank disk prepared and mounted" || echo "WARN no disk message on console"
echo "PASS node image booted over the network and joined the farm"
kill $QEMU || true
