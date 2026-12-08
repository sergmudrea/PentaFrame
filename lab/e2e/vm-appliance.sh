#!/usr/bin/env bash
# The ready farm VM: the installer writes the appliance disk, then a copy of it
# boots like a fresh VirtualBox VM (token in the BIOS serial) and must become a
# working control node by itself. Packs the pristine disk for VirtualBox/VMware.
# Usage: lab/e2e/vm-appliance.sh IMAGE_DIR OUT_DIR
set -euo pipefail
IMG="$1"; OUT="$2"; W=/tmp/pf-vm; rm -rf "$W"; mkdir -p "$W" "$OUT"
fail() { echo "FAIL $*"; tail -n 80 "$W/console.log" "$W/build.log" 2>/dev/null || true; exit 1; }
ACCEL=tcg; [ -w /dev/kvm ] && ACCEL=kvm
(cd "$IMG" && python3 -m http.server 8090 > "$W/http.log" 2>&1 &)

echo "== 1. write the appliance disk"
qemu-img create -f qcow2 "$W/disk.qcow2" 64G >/dev/null
timeout 1500 qemu-system-x86_64 -machine q35,accel=$ACCEL -m 3072 -smp 2 -display none -no-reboot -serial file:"$W/build.log" \
  -kernel "$IMG/vmlinuz" -initrd "$IMG/initrd.img" \
  -append "boot=live fetch=http://10.0.2.2:8090/filesystem.squashfs ip=dhcp pf.install=disk pf.appliance=1 console=ttyS0,115200" \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0,romfile= -drive file="$W/disk.qcow2",if=virtio || true
grep -q "appliance disk ready" "$W/build.log" || { W2=$W; tail -n 60 "$W2/build.log"; fail "appliance disk not written"; }
echo "PASS appliance disk written"

echo "== 2. a copy boots as a new VM and becomes the farm's control node"
qemu-img create -f qcow2 -b "$W/disk.qcow2" -F qcow2 "$W/test.qcow2" >/dev/null
TOKEN=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
qemu-system-x86_64 -machine q35,accel=$ACCEL -m 4096 -smp 2 -display none -serial file:"$W/console.log" \
  -smbios type=1,serial=pftoken-$TOKEN \
  -netdev user,id=n0,hostfwd=tcp::17700-:7700,hostfwd=tcp::18080-:8080,hostfwd=tcp::12222-:22 -device e1000,netdev=n0,romfile= \
  -drive file="$W/test.qcow2",if=virtio &
QEMU=$!
for i in $(seq 1 240); do
  N=$(curl -sk -H "Authorization: Bearer $TOKEN" https://127.0.0.1:17700/api/v1/nodes || true)
  echo "$N" | grep -q '"status":"active"' && break
  kill -0 $QEMU 2>/dev/null || fail "qemu exited"
  sleep 5
done
echo "$N" | grep -q '"status":"active"' || fail "the VM did not become a control node with the given token"
echo "$N" | python3 -c 'import sys,json;n=json.load(sys.stdin)[0];print("node",n["name"],"control",n["control"])'
for i in $(seq 1 60); do curl -sf http://127.0.0.1:18080/install-node.sh -o /dev/null && break; sleep 5; done
INST=$(curl -sf http://127.0.0.1:18080/install-node.sh || true)
echo "$INST" | grep -q "PENTAFRAME" || fail "install-node.sh not served"
grep -q "pf-firstboot: ready" "$W/console.log" || fail "first boot did not finish"
# SSH answers: the image has no host keys, they are made on the first start.
B=""; for i in $(seq 1 30); do B=$(timeout 5 bash -c 'exec 3<>/dev/tcp/127.0.0.1/12222; head -c 7 <&3' 2>/dev/null || true); [ "$B" = "SSH-2.0" ] && break; sleep 2; done
[ "$B" = "SSH-2.0" ] || fail "SSH does not answer on the ready VM"
echo "PASS  SSH answers on the ready VM"
grep -q "admin token:" "$W/console.log" && fail "a given token must not be shown on the screen"
U=$(curl -sk -H "Authorization: Bearer $TOKEN" https://127.0.0.1:17700/api/v1/update || true)
echo "$U" | grep -q '"available":true' || fail "pf-update installed (updates in place)"
echo "$U" | grep -q 'first start' || { echo "$U"; fail "first start keeps the image's programs"; }
echo "PASS the copy became a control node with the token from the VM settings and serves install-node.sh"
kill $QEMU || true

echo "== 3. pack for VirtualBox and VMware"
qemu-img convert -O vmdk -o subformat=monolithicSparse "$W/disk.qcow2" "$W/pentaframe.vmdk"
cp deploy/pentaframe.vmx "$W/pentaframe.vmx"
(cd "$W" && zip -q -9 "$OUT/pentaframe-vm.zip" pentaframe.vmdk pentaframe.vmx)
ls -lh "$OUT/pentaframe-vm.zip"
echo "PASS packed $OUT/pentaframe-vm.zip"
