#!/bin/sh
# Turns a control node into the farm's network boot server (iPXE + image over HTTP).
#
#   farm subnet behind the control node (recommended, after setup-farm-network.sh):
#     sudo sh pxe/setup-pxe.sh SERVER=10.77.0.1 MODE=farm
#   same LAN as the home router (proxy-DHCP, router untouched):
#     sudo sh pxe/setup-pxe.sh SERVER=192.168.1.10 MODE=proxy NETWORK=192.168.1.0
#   only the file server for install-node.sh, no network boot (e.g. a farm in WSL on Windows):
#     sudo sh pxe/setup-pxe.sh SERVER=192.168.1.10 MODE=http
#
# Then build the image into /srv/pf-pxe/http (pxe/build-image.sh OUT=/srv/pf-pxe/http ...),
# add the printed [pxe] block to /etc/pf/registry.toml, restart pf-registry, and set
# network boot first in the BIOS of every node.
set -eu
for a in "$@"; do eval "$a"; done
: "${SERVER:?SERVER=this machine's address on the farm network}"
MODE="${MODE:-farm}"
REGISTRY="${REGISTRY:-https://$SERVER:7700}"
HERE="$(cd "$(dirname "$0")" && pwd)"

apt-get update -qq || true
if [ "$MODE" = http ]; then
  apt-get install -y nginx-light
  mkdir -p /srv/pf-pxe/http
else
  apt-get install -y dnsmasq ipxe nginx-light
  mkdir -p /srv/pf-pxe/tftp /srv/pf-pxe/http
  cp /usr/lib/ipxe/undionly.kpxe /usr/lib/ipxe/ipxe.efi /srv/pf-pxe/tftp/
  sed -e "s#@PXE@#http://$SERVER:8081#g" "$HERE/boot.ipxe.in" > /srv/pf-pxe/http/boot.ipxe
fi
if [ "$MODE" = proxy ]; then
  : "${NETWORK:?NETWORK=e.g. 192.168.1.0 for proxy mode}"
  sed -e "s#@SERVER@#$SERVER#g" -e "s#@NETWORK@#$NETWORK#g" "$HERE/dnsmasq-pentaframe.conf.in" > /etc/dnsmasq.d/pentaframe.conf
fi
cat > /etc/nginx/sites-available/pf-pxe <<CFG
server {
    listen 8080;
    root /srv/pf-pxe/http;
    autoindex off;
    location / { try_files \$uri =404; }
}
CFG
ln -sf /etc/nginx/sites-available/pf-pxe /etc/nginx/sites-enabled/pf-pxe

# for ordinary computers joining without network boot (install-node.sh)
mkdir -p /srv/pf-pxe/http/bin /srv/pf-pxe/http/units
cp /usr/local/bin/pf-agent /usr/local/bin/k3s /srv/pf-pxe/http/bin/
cp "$HERE/../deploy/pf-agent.service" "$HERE/../deploy/k3s-agent.service" "$HERE/../deploy/k3s.service" \
   "$HERE/overlay/etc/systemd/system/pf-usbipd.service" /srv/pf-pxe/http/units/
cp /etc/pf/ca.crt /srv/pf-pxe/http/ca.crt
sed -e "s#@SERVER@#$SERVER#g" -e "s#@REGISTRY@#$REGISTRY#g" "$HERE/install-node.sh" > /srv/pf-pxe/http/install-node.sh
install -m 0644 "$HERE/check-hardware.sh" "$HERE/setup-gpu-node.sh" /srv/pf-pxe/http/

# Plugins for Windows, macOS, FreeBSD (and arm64 Linux for the VM on Apple Silicon):
# unpack the CI artifact "pentaframe-plugins" into $PLUGINS first.
PLUGINS="${PLUGINS:-/usr/local/share/pentaframe/plugins}"
if [ -d "$PLUGINS" ]; then
  cp "$PLUGINS"/pf-agent-* /srv/pf-pxe/http/bin/ 2>/dev/null || true
  [ -f "$PLUGINS/k3s-arm64" ] && cp "$PLUGINS/k3s-arm64" /srv/pf-pxe/http/bin/
  ls /srv/pf-pxe/http/bin/
else
  echo "note: no plugins in $PLUGINS: Windows/macOS/FreeBSD computers cannot join yet"
fi
for f in install-host.sh install-host.ps1; do
  sed -e "s#@SERVER@#$SERVER#g" -e "s#@REGISTRY@#$REGISTRY#g" "$HERE/$f" > "/srv/pf-pxe/http/$f"
done
if [ "$MODE" = http ]; then
  systemctl restart nginx
  echo "file server ready: other computers join with  curl -sfL http://$SERVER:8080/install-node.sh | sudo sh"
  exit 0
fi
systemctl restart nginx dnsmasq

cat <<CFG

Add to /etc/pf/registry.toml and restart pf-registry:

[pxe]
listen = "0.0.0.0:8081"
image_url = "http://$SERVER:8080"
registry_url = "$REGISTRY"
pxe_url = "http://$SERVER:8081"
mode = "disk"                 # install Debian on each node's disk; "ram" = run from memory
wipe_foreign_disks = false    # true: allow wiping disks that hold other data (old Windows etc.)

CFG
[ -f /srv/pf-pxe/http/filesystem.squashfs ] || echo "next: build the image into /srv/pf-pxe/http with pxe/build-image.sh"
