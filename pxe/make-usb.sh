#!/bin/sh
# USB installer stick for computers that cannot boot from the network
# (laptops without an Ethernet port, USB network adapters, Wi-Fi only).
# Boots in BIOS and UEFI mode, installs Debian + the farm agent to the disk,
# joins the farm over a cable or Wi-Fi. Leave the stick in: once a computer is
# installed, the stick boots its disk (menu: reinstall / run from the stick).
#
#   sh pxe/make-usb.sh IMG=/srv/pf-pxe/http REGISTRY=https://192.168.1.10:7700 \
#      WIFI_SSID="Home" WIFI_PSK="password" OUT=pentaframe-usb.iso
#   then write the .iso to a stick: balenaEtcher or Rufus ("DD mode"), or
#   sudo dd if=pentaframe-usb.iso of=/dev/sdX bs=4M status=progress
#
# IMG: the node image (pxe/build-image.sh output: vmlinuz, initrd.img, filesystem.squashfs).
# WIPE=1 lets it erase a disk that holds another system (old Windows) — off by default.
set -eu
for a; do case "$a" in *=*) export "$a" ;; esac; done
: "${IMG:?IMG=folder with vmlinuz, initrd.img, filesystem.squashfs}"
: "${REGISTRY:?REGISTRY=https://<control node>:7700}"
OUT="${OUT:-pentaframe-usb.iso}"
for f in vmlinuz initrd.img filesystem.squashfs; do [ -f "$IMG/$f" ] || { echo "missing $IMG/$f (build the image first)"; exit 1; }; done
if ! command -v grub-mkrescue >/dev/null || ! command -v xorriso >/dev/null; then
  if [ "$(id -u)" = 0 ] && command -v apt-get >/dev/null; then
    apt-get install -y -qq grub-pc-bin grub-efi-amd64-bin grub-common xorriso mtools >/dev/null
  else
    echo "needs: grub-pc-bin grub-efi-amd64-bin grub-common xorriso mtools (sudo apt-get install them)"; exit 1
  fi
fi

W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
mkdir -p "$W/iso/live" "$W/iso/boot/grub" "$W/iso/pentaframe"
cp "$IMG/vmlinuz" "$IMG/initrd.img" "$IMG/filesystem.squashfs" "$W/iso/live/"
if [ -n "${WIFI_SSID:-}" ]; then
  printf 'SSID="%s"\nPSK="%s"\n' "$WIFI_SSID" "${WIFI_PSK:-}" > "$W/iso/pentaframe/wifi.conf"
  echo "Wi-Fi: $WIFI_SSID (the password is stored on the stick: keep it safe)"
fi
ARGS="boot=live components pf.registry=$REGISTRY console=ttyS0,115200 console=tty0"
WIPEARG=""; [ "${WIPE:-0}" = 1 ] && WIPEARG=" pf.disk=wipe"
cat > "$W/iso/boot/grub/grub.cfg" <<CFG
# PENTAFRAME USB installer
set timeout=5
insmod part_gpt
insmod part_msdos
insmod ext2
serial --unit=0 --speed=115200
terminal_input console serial
terminal_output console serial
if search --no-floppy --label --set=pfroot pf-root; then
  set default=0
  menuentry "PENTAFRAME: start the installed system" {
    set root=\$pfroot
    configfile /boot/grub/grub.cfg
  }
  menuentry "PENTAFRAME: reinstall this computer (erases its farm disk)" {
    linux /live/vmlinuz $ARGS pf.install=disk$WIPEARG
    initrd /live/initrd.img
  }
else
  set default=0
  menuentry "PENTAFRAME: install this computer into the farm" {
    linux /live/vmlinuz $ARGS pf.install=disk$WIPEARG
    initrd /live/initrd.img
  }
fi
menuentry "PENTAFRAME: run from the stick only (changes nothing on the disk)" {
  linux /live/vmlinuz $ARGS
  initrd /live/initrd.img
}
CFG
grub-mkrescue -o "$OUT" "$W/iso" -- -volid PENTAFRAME >/dev/null 2>&1 || grub-mkrescue -o "$OUT" "$W/iso"
ls -lh "$OUT"
echo "write it to a USB stick (all data on the stick is erased), boot the computer from it."
