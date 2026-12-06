#!/bin/sh
# Packs pf-agent and pf-registry into .deb packages.
#   sh deploy/make-deb.sh VERSION BIN_DIR OUT_DIR
set -eu
VER="${1:?version}"; BIN="${2:?dir with pf-agent and pf-registry}"; OUT="${3:?out dir}"
HERE="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$OUT"
pkg() { # name binary units description depends
  D="$(mktemp -d)"
  mkdir -p "$D/DEBIAN" "$D/usr/local/bin" "$D/lib/systemd/system"
  install -m755 "$BIN/$2" "$D/usr/local/bin/$2"
  for u in $3; do install -m644 "$HERE/$u" "$D/lib/systemd/system/$u"; done
  cat > "$D/DEBIAN/control" <<CTL
Package: $1
Version: ${VER#v}
Architecture: amd64
Maintainer: PENTAFRAME <noreply@pentaframe.io>
Depends: $5
Description: $4
CTL
  dpkg-deb --root-owner-group --build "$D" "$OUT/$1_${VER#v}_amd64.deb" >/dev/null
  rm -rf "$D"
}
pkg pentaframe-agent pf-agent "pf-agent.service k3s.service k3s-agent.service" \
  "PENTAFRAME node agent: joins a farm and keeps the node in it" "systemd, ca-certificates"
pkg pentaframe-registry pf-registry "pf-registry.service" \
  "PENTAFRAME registry: node registration, orchestrator and web panel" "systemd"
ls -l "$OUT"
