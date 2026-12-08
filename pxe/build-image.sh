#!/bin/sh
# Builds the PENTAFRAME node image: a Debian 13 live system that boots over the
# network, installs itself to the node's disk (pxe.mode = "disk", default) or
# runs from RAM ("ram"), and starts pf-agent. Output (in OUT): vmlinuz, initrd.img,
# filesystem.squashfs — served over HTTP by setup-pxe.sh.
#
#   sudo sh pxe/build-image.sh OUT=/srv/pf-pxe/http CA=/etc/pf/ca.crt \
#        AGENT=target/x86_64-unknown-linux-musl/release/pf-agent \
#        REGISTRY=target/x86_64-unknown-linux-musl/release/pf-registry [K3S=/path/k3s] [SSH_KEY=~/.ssh/id_ed25519.pub]
#
# Needs: mmdebstrap, squashfs-tools, and network access to deb.debian.org (and github.com if K3S is not given).
set -eu
for a in "$@"; do eval "$a"; done
: "${OUT:?OUT=dir}" "${CA:?CA=farm ca.crt}" "${AGENT:?AGENT=pf-agent binary}" "${REGISTRY:?REGISTRY=pf-registry binary}"
SUITE="${SUITE:-trixie}"
MIRROR="${MIRROR:-http://deb.debian.org/debian}"
HERE="$(cd "$(dirname "$0")" && pwd)"
DEPLOY="$HERE/../deploy"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

if [ -z "${K3S:-}" ]; then
  K3S="$WORK/k3s"
  echo "downloading k3s..."
  curl -sfL -o "$K3S" https://github.com/k3s-io/k3s/releases/latest/download/k3s
fi
chmod +x "$K3S"
# The tunnel program for one-time download links: in the image, so a slow line never waits for it.
CLOUDFLARED_BIN="$WORK/cloudflared"
curl -sfL -o "$CLOUDFLARED_BIN" https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64 && chmod +x "$CLOUDFLARED_BIN" || CLOUDFLARED_BIN=""

PKGS="linux-image-amd64,live-boot,busybox,systemd-sysv,systemd-resolved,dbus,udev,kmod,iproute2,iputils-ping,\
openssh-server,ca-certificates,curl,nfs-common,iptables,wireguard-tools,cryptsetup,tpm2-tools,\
e2fsprogs,util-linux,parted,ethtool,less,nano,systemd-timesyncd,usbip,usbutils,firmware-realtek,firmware-atheros,wpasupplicant,iw,wireless-regdb,avahi-daemon,open-vm-tools,\
grub-pc-bin,grub-efi-amd64-bin,grub-common,grub2-common,rsync,dosfstools,cloud-guest-utils,gdisk,restic,exfatprogs,python3-minimal"

echo "building root filesystem ($SUITE)..."
mmdebstrap --variant=minbase --components=main,contrib,non-free-firmware \
  --include="$PKGS,firmware-realtek,firmware-misc-nonfree,firmware-bnx2,firmware-bnx2x,firmware-linux-free,firmware-iwlwifi,firmware-atheros,firmware-brcm80211" \
  --customize-hook="mkdir -p \$1/usr/local/bin \$1/etc/pf \$1/etc/systemd/system" \
  --customize-hook="copy-in $AGENT $REGISTRY $K3S $CLOUDFLARED_BIN /usr/local/bin" \
  --customize-hook="copy-in $CA /etc/pf" \
  --customize-hook="copy-in $DEPLOY/pf-agent.service $DEPLOY/pf-registry.service $DEPLOY/k3s.service $DEPLOY/k3s-agent.service /etc/systemd/system" \
  --customize-hook="sync-in $HERE/overlay /" \
  --customize-hook="mkdir -p \$1/opt/pentaframe/deploy \$1/opt/pentaframe/pxe" \
  --customize-hook="sync-in $DEPLOY /opt/pentaframe/deploy" \
  --customize-hook="sync-in $HERE /opt/pentaframe/pxe" \
  --customize-hook="chroot \$1 sh -c 'chmod 755 /usr/local/bin/* /usr/local/sbin/*; \
      ln -sf k3s /usr/local/bin/kubectl; echo pf-node > /etc/hostname; \
      systemctl enable systemd-networkd systemd-resolved ssh pf-install.service pf-disk.service pf-agent.service pf-usbipd.service pf-wifi.service pf-firstboot.service pf-update.service pf-update.timer pf-update.path; \
      passwd -l root'" \
  ${SSH_KEY:+--customize-hook="mkdir -p \$1/root/.ssh" --customize-hook="copy-in $SSH_KEY /root/.ssh"} \
  ${SSH_KEY:+--customize-hook="chroot \$1 sh -c 'mv /root/.ssh/$(basename "$SSH_KEY") /root/.ssh/authorized_keys; chmod 600 /root/.ssh/authorized_keys'"} \
  "$SUITE" "$WORK/rootfs" "$MIRROR"

echo "packing..."
mkdir -p "$OUT"
cp "$(ls "$WORK"/rootfs/boot/vmlinuz-* | tail -1)" "$OUT/vmlinuz"
cp "$(ls "$WORK"/rootfs/boot/initrd.img-* | tail -1)" "$OUT/initrd.img"
# /boot stays inside: the installer copies it to the disk.
mksquashfs "$WORK/rootfs" "$OUT/filesystem.squashfs" -noappend -comp zstd -quiet
ls -lh "$OUT"
echo "image ready in $OUT"
