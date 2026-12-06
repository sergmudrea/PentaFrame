#!/bin/sh
# Turns a control node into the farm's network boot server.
#
#   sudo sh pxe/setup-pxe.sh SERVER=192.168.1.10 NETWORK=192.168.1.0 [REGISTRY=https://192.168.1.250:7700]
#
# Then build the image into /srv/pf-pxe/http (pxe/build-image.sh OUT=/srv/pf-pxe/http ...)
# and switch any machine to network boot in its BIOS.
set -eu
for a in "$@"; do eval "$a"; done
: "${SERVER:?SERVER=this machine's LAN IP}" "${NETWORK:?NETWORK=e.g. 192.168.1.0}"
REGISTRY="${REGISTRY:-https://$SERVER:7700}"
HERE="$(cd "$(dirname "$0")" && pwd)"

apt-get install -y dnsmasq ipxe nginx-light
mkdir -p /srv/pf-pxe/tftp /srv/pf-pxe/http
cp /usr/lib/ipxe/undionly.kpxe /usr/lib/ipxe/ipxe.efi /srv/pf-pxe/tftp/
sed -e "s#@SERVER@#$SERVER#g" -e "s#@REGISTRY@#$REGISTRY#g" "$HERE/boot.ipxe.in" > /srv/pf-pxe/http/boot.ipxe
sed -e "s#@SERVER@#$SERVER#g" -e "s#@NETWORK@#$NETWORK#g" "$HERE/dnsmasq-pentaframe.conf.in" > /etc/dnsmasq.d/pentaframe.conf
cat > /etc/nginx/sites-available/pf-pxe <<CFG
server {
    listen 8080;
    root /srv/pf-pxe/http;
    autoindex off;
    location / { try_files \$uri =404; }
}
CFG
ln -sf /etc/nginx/sites-available/pf-pxe /etc/nginx/sites-enabled/pf-pxe
systemctl restart nginx dnsmasq
echo "network boot server ready: http://$SERVER:8080/boot.ipxe -> registry $REGISTRY"
[ -f /srv/pf-pxe/http/filesystem.squashfs ] || echo "next: build the image into /srv/pf-pxe/http with pxe/build-image.sh"
