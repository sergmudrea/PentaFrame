#!/usr/bin/env bash
# The sing-box configs the farm makes of VLESS links pass `sing-box check` of the pinned
# version (farm point and pentest point; Reality, WebSocket, gRPC). Runs in CI.
set -euo pipefail
B=${B:-target/debug}
V=$(sed -n 's/^pub const SINGBOX_VERSION: &str = "\(.*\)";/\1/p' crates/pf-registry/src/vpn.rs)
W=$(mktemp -d); trap 'rm -rf $W' EXIT
curl -fsSL "https://github.com/SagerNet/sing-box/releases/download/v$V/sing-box-$V-linux-amd64.tar.gz" | tar xz -C "$W"
SB=$W/sing-box-$V-linux-amd64/sing-box
"$SB" version | head -1
U=b831381d-6324-4d53-ad4f-8cda48b30811
for link in \
  "vless://$U@203.0.113.5:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.microsoft.com&fp=chrome&pbk=SbVKOEMjK0sIlbwg4akyBg5mL5KZwwB-ed4eEE7YnRc&sid=6ba85179e30d4fc2&type=tcp#home" \
  "vless://$U@cdn.example.org:443?security=tls&type=ws&path=%2Fray&host=cdn.example.org" \
  "vless://$U@[2001:db8::1]:8443?security=tls&type=grpc&serviceName=gun" \
  "trojan://secret@t.example.org:443?type=ws&path=%2Fws&sni=t.example.org" \
  "ss://YWVzLTI1Ni1nY206cGFzcw@198.51.100.7:8388#ss" \
  "hysteria2://secret@hy.example.org:443?sni=hy.example.org&obfs=salamander&obfs-password=x" \
  "vmess://$(printf '{"v":"2","add":"v.example.org","port":"443","id":"%s","aid":"0","net":"ws","host":"v.example.org","path":"/vm","tls":"tls"}' "$U" | base64 -w0)"; do
  for scope in farm pentest; do
    "$B/pf-registry" --vless-config "$link" "$scope" > "$W/c.json"
    "$SB" check -c "$W/c.json" || { cat "$W/c.json"; echo "FAIL sing-box check: $scope $link"; exit 1; }
  done
done
echo "PASS the VLESS, VMess, Trojan, Shadowsocks and Hysteria2 configs pass sing-box $V check"
