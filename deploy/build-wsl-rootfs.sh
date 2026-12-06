#!/bin/sh
# Debian 13 root filesystem for WSL2 with systemd: what the PENTAFRAME agent
# or the first control node runs in on Windows (Home edition too).
#   sh deploy/build-wsl-rootfs.sh pentaframe-wsl-x86_64.tar.gz     (needs mmdebstrap, root)
set -eu
OUT="${1:?usage: build-wsl-rootfs.sh <out.tar.gz>}"
mmdebstrap --variant=minbase --components=main,contrib,non-free-firmware \
  --include="systemd,systemd-sysv,systemd-resolved,dbus,udev,ca-certificates,curl,git,iproute2,iptables,\
nftables,wireguard-tools,procps,sudo,nano,less,openssl,kmod,nfs-common,python3" \
  --customize-hook='cat > "$1/etc/wsl.conf" <<CFG
# PENTAFRAME on Windows: systemd runs the agent / the farm services.
[boot]
systemd=true
[user]
default=root
[network]
hostname=pentaframe
generateResolvConf=true
[interop]
appendWindowsPath=false
CFG' \
  --customize-hook='echo pentaframe > "$1/etc/hostname"' \
  --customize-hook='rm -f "$1/etc/machine-id"; touch "$1/etc/machine-id"' \
  trixie "$OUT"
echo "built $OUT"
