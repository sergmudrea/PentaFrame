#!/bin/sh
# Makes this Debian node the farm's shared storage (NFS export for app data).
# Then set in /etc/pf/registry.toml on control nodes:
#   [orchestrator.storage]  kind = "nfs"  server = "<this IP>"  path = "/srv/pf"
set -eu
DIR="${1:-/srv/pf}"
NET="${2:?usage: setup-nfs-storage.sh [dir] <farm network, e.g. 192.168.1.0/24>}"
apt-get install -y nfs-kernel-server
mkdir -p "$DIR"
LINE="$DIR $NET(rw,sync,no_subtree_check,no_root_squash)"
grep -qxF "$LINE" /etc/exports || echo "$LINE" >> /etc/exports
exportfs -ra
systemctl enable --now nfs-kernel-server
echo "exported $DIR to $NET"
