#!/bin/sh
# What can this computer be in a PENTAFRAME farm? Read-only, changes nothing.
# Runs on any Linux (also a live USB): laptops, desktops, servers, Raspberry Pi.
#
#   curl -sfL http://10.77.0.1:8080/check-hardware.sh | sh
#   sh pxe/check-hardware.sh
r() { [ -r "$1" ] && tr -d '\0' < "$1" 2>/dev/null; }
ok() { printf '  [ok]   %s\n' "$*"; }
warn() { printf '  [!]    %s\n' "$*"; }
info() { printf '  [i]    %s\n' "$*"; }

ARCH=$(uname -m)
THREADS=$(grep -c ^processor /proc/cpuinfo)
RAM_MB=$(( $(awk '/MemTotal/{print $2}' /proc/meminfo) / 1024 ))
CPU=$(awk -F': ' '/model name/{print $2; exit}' /proc/cpuinfo)
MODEL=$(r /sys/class/dmi/id/product_version)
[ -z "$MODEL" ] && MODEL=$(r /sys/class/dmi/id/product_name)
[ -z "$MODEL" ] && MODEL=$(r /proc/device-tree/model)
[ -z "$CPU" ] && CPU=$ARCH
case "$(r /sys/class/dmi/id/chassis_type)" in
  8|9|10|14|30|31|32) FORM=laptop ;;
  17|23|25|28|29) FORM=server ;;
  3|4|5|6|7|13|15|16|34|35|36) FORM=desktop ;;
  *) if [ -r /proc/device-tree/model ]; then FORM=board; else FORM=unknown; fi ;;
esac
echo "PENTAFRAME hardware check: ${MODEL:-unknown} ($FORM)"
echo "  CPU: $CPU, $THREADS threads, $ARCH;  RAM: $((RAM_MB / 1024)).$(( (RAM_MB % 1024) * 10 / 1024 )) GB"

SCORE=0
case "$ARCH" in
  x86_64) ok "64-bit x86: every farm role";;
  aarch64) ok "64-bit ARM: node and control node (images for ARM are fewer)";;
  armv7l|armv6l) warn "32-bit ARM: install a 64-bit OS (Raspberry Pi OS 64-bit) — 32-bit is not supported"; SCORE=-99;;
  *) warn "unknown CPU $ARCH"; SCORE=-99;;
esac
if [ "$RAM_MB" -ge 7000 ]; then ok "RAM: enough for heavy services (local AI from 8 GB)"; SCORE=$((SCORE+2))
elif [ "$RAM_MB" -ge 3500 ]; then ok "RAM: fine for a node and a control node"; SCORE=$((SCORE+1))
elif [ "$RAM_MB" -ge 1800 ]; then warn "RAM under 4 GB: a worker for light services only"
else warn "RAM under 2 GB: too little for k3s"; SCORE=-99; fi

# Disks
for d in /sys/block/*; do
  n=${d##*/}; case "$n" in loop*|ram*|zram*|sr*|dm-*|md*|nbd*) continue;; esac
  s=$(r "$d/size"); [ -z "$s" ] || [ "$s" = 0 ] && continue
  gb=$((s * 512 / 1000000000)); [ "$gb" = 0 ] && continue; rot=$(r "$d/queue/rotational"); rm=$(r "$d/removable")
  t=SSD; [ "$rot" = 1 ] && t=HDD; [ "$rm" = 1 ] && t="removable"
  case "$n" in mmcblk*) t="SD/eMMC (slow, wears out; prefer a USB SSD)";; esac
  info "disk $n: $gb GB, $t"
done

# Network
WIRED=; WIFI=
for i in /sys/class/net/*; do
  n=${i##*/}; [ -e "$i/device" ] || continue
  st=$(r "$i/operstate"); sp=$(r "$i/speed" 2>/dev/null); case "$sp" in ""|-*|0) sp=;; esac
  if [ -d "$i/wireless" ] || [ -d "$i/phy80211" ]; then WIFI=$n; info "Wi-Fi $n ($st)"
  else WIRED=$n
    bus=$(readlink -f "$i/device" | grep -q usb && echo " USB adapter" || true)
    info "Ethernet $n${bus} ($st${sp:+, ${sp} Mb/s})"
    [ -n "$bus" ] && warn "USB network adapters usually cannot boot from the network: join with the install command instead"
  fi
done
if [ -n "$WIRED" ]; then ok "cable network: network boot (PXE) and fast cluster traffic"
elif [ -n "$WIFI" ]; then warn "Wi-Fi only: no network boot; join with install-node.sh (works, slower; a USB-Ethernet adapter helps)"
else warn "no network card found"; fi

# Battery, lid, GPU, virtualization
for b in /sys/class/power_supply/*; do
  [ "$(r "$b/type")" = Battery ] || continue
  info "battery: $(r "$b/capacity")% ($(r "$b/status")) — a built-in UPS; the farm keeps the lid from sleeping"
  if [ -e "$b/charge_control_end_threshold" ]; then ok "charge limit supported: the farm holds it at 80% (PF_BATTERY_LIMIT)"
  else info "no charge limit control: set one in the BIOS if it offers it"; fi
done
for g in /sys/bus/pci/devices/*; do
  case "$(r "$g/class")" in 0x03*) ;; *) continue;; esac
  case "$(r "$g/vendor")" in 0x10de) info "GPU: NVIDIA — local AI and transcoding prefer this node";; 0x1002) info "GPU: AMD";; 0x8086) info "GPU: Intel (Quick Sync for video)";; esac
done
grep -qE 'vmx|svm' /proc/cpuinfo && info "hardware virtualization: yes" || info "hardware virtualization: no (fine for a node; needed only to host VMs)"
if [ -r /proc/device-tree/model ] && ! grep -q cgroup_enable=memory /proc/cmdline; then
  info "board: install-node.sh enables the memory cgroup and reboots once"
fi
[ -d /sys/firmware/efi ] && info "boots in UEFI mode" || info "boots in legacy BIOS mode (network boot works in both)"

echo
if [ "$SCORE" -lt 0 ]; then echo "Verdict: not usable as a node as it is (see [!] above)."
elif [ "$SCORE" -ge 1 ] && [ -n "$WIRED" ]; then echo "Verdict: good node; can be a control node (best: 3 control nodes on cable)."
else echo "Verdict: usable as a worker node."; fi
echo "Join: network boot with a cable, or on its Linux: curl -sfL http://<control-node>:8080/install-node.sh | sudo sh"
