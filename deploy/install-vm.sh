#!/bin/sh
# A ready PENTAFRAME farm as a VirtualBox VM on Linux or macOS (Intel).
# The VM joins your home network as its own computer and becomes the farm's
# first control node by itself.
#   curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.sh | sh
# Options: PF_VM_RAM_MB, PF_VM_CPUS. Needs VirtualBox (virtualbox.org) and unzip.
set -eu
REL=${REL:-https://github.com/sergmudrea/PentaFrame/releases/download/latest}
DIR=${PF_VM_DIR:-$HOME/PENTAFRAME-VM}
NAME=PENTAFRAME
mkdir -p "$DIR/logs"
# Everything this script does (each command, traced with set -x) and prints also goes to a log file.
LOG="$DIR/logs/install-vm-$(date +%Y%m%d-%H%M%S).log"
step() { echo "[$(date +%H:%M:%S)] $*"; }

main() {
step "log: $LOG; $(uname -srm)"
command -v VBoxManage >/dev/null || { echo "install VirtualBox first (virtualbox.org), then run this again"; exit 1; }
VBoxManage --version
set -x

if [ "$(uname -s)" = Darwin ]; then
  RAM_MB=$(( $(sysctl -n hw.memsize) / 1048576 )); THREADS=$(sysctl -n hw.ncpu)
  IFACE=$(route -n get default | awk '/interface:/{print $2}')
else
  RAM_MB=$(( $(awk '/MemTotal/{print $2}' /proc/meminfo) / 1024 )); THREADS=$(nproc)
  IFACE=$(ip -4 route show default | awk '{print $5; exit}')
fi
MEM=${PF_VM_RAM_MB:-$(( RAM_MB / 2 ))}; [ "$MEM" -lt 4096 ] && MEM=4096; [ "$MEM" -gt 16384 ] && MEM=16384
CPUS=${PF_VM_CPUS:-$(( THREADS / 2 ))}; [ "$CPUS" -lt 2 ] && CPUS=2
# VirtualBox's name for the card ("en0: Wi-Fi" on a Mac, "eth0" on Linux).
BRIDGE=$(VBoxManage list bridgedifs | sed -n 's/^Name: *//p' | grep -E "^$IFACE(:|$)" | head -1)
[ -n "$BRIDGE" ] || { echo "VirtualBox does not list the network card $IFACE for bridging"; exit 1; }

TOKEN_FILE="$DIR/admin-token.txt"
[ -s "$TOKEN_FILE" ] || { od -An -tx1 -N24 /dev/urandom | tr -d ' \n' > "$TOKEN_FILE"; chmod 600 "$TOKEN_FILE"; }
TOKEN=$(cat "$TOKEN_FILE")

if [ ! -f "$DIR/pentaframe.vmdk" ]; then
  echo "downloading the farm VM (about 500 MB)..."
  curl -fL -o "$DIR/pentaframe-vm.zip" "$REL/pentaframe-vm.zip"
  (cd "$DIR" && unzip -o -q pentaframe-vm.zip && rm pentaframe-vm.zip)
fi
if ! VBoxManage list vms | grep -q "\"$NAME\""; then
  VBoxManage createvm --name "$NAME" --ostype Debian_64 --register --basefolder "$DIR" >/dev/null
  VBoxManage modifyvm "$NAME" --memory "$MEM" --cpus "$CPUS" --firmware bios --ioapic on --graphicscontroller vmsvga --vram 16 \
    --nic1 bridged --bridgeadapter1 "$BRIDGE" --nictype1 82540EM \
    --uart1 0x3F8 4 --uartmode1 file "$DIR/logs/vm-console.log"
  VBoxManage storagectl "$NAME" --name SATA --add sata --controller IntelAhci --portcount 1
  VBoxManage storageattach "$NAME" --storagectl SATA --port 0 --device 0 --type hdd --medium "$DIR/pentaframe.vmdk"
  VBoxManage setextradata "$NAME" VBoxInternal/Devices/pcbios/0/Config/DmiSystemSerial "pftoken-$TOKEN"
fi
VBoxManage startvm "$NAME" --type headless
echo "VM: $MEM MB, $CPUS threads, bridged to $BRIDGE. First start takes 5-15 minutes..."
set +x
for i in $(seq 1 180); do
  curl -sk -m 5 -o /dev/null https://pentaframe.local:7700/healthz && { step "the farm answers"; break; }
  [ $((i % 12)) -eq 0 ] && step "waiting... $((i / 12)) min"
  sleep 5
done
echo
echo "PENTAFRAME farm: https://pentaframe.local:7700/   admin token: $TOKEN  (also in $TOKEN_FILE)"
echo "Start it again after a reboot: VBoxManage startvm $NAME --type headless"
set +x
}

# Run, show and log; keep the exit code (a plain pipe would lose it).
rc_file=$(mktemp)
{ main; echo $? > "$rc_file"; } 2>&1 | tee -a "$LOG"
rc=$(cat "$rc_file" 2>/dev/null); rm -f "$rc_file"; [ -n "$rc" ] || rc=1
[ "$rc" = 0 ] || echo "FAILED (exit $rc). Send this log when asking for help: $LOG"
echo "log saved: $LOG"
exit "$rc"
