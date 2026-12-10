#!/usr/bin/env bash
# The Hysteria2 entrance for real: setup-hy2.sh installs sing-box and the unit, the panel adds
# a device, and a sing-box client with that device's link reaches the farm's network (here a
# dummy 10.201.0.0/24) and nothing else; a wrong password gets nowhere; a removed device is out.
# Runs as root (CI: sudo).
set -euo pipefail
B=${B:-target/debug}
[ "$(id -u)" = 0 ] || exec sudo -E env "PATH=$PATH" B="$B" bash "$0" "$@"
W=$(mktemp -d)
T=hy2-admin-token-0123456789abcdef
R=http://127.0.0.1:7826
A="Authorization: Bearer $T"; J="Content-Type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; tail -n 30 "$W/reg.log"; journalctl -u pf-hy2 -n 20 --no-pager 2>/dev/null || true; exit 1; }
cleanup() {
  kill $(jobs -p) 2>/dev/null || true
  systemctl disable --now pf-hy2 >/dev/null 2>&1 || true
  ip link del pfd1 2>/dev/null || true; ip link del pfd2 2>/dev/null || true
}
trap cleanup EXIT

# The farm's network and one that is not the farm's, each with a web server.
ip link add pfd1 type dummy; ip addr add 10.201.0.1/24 dev pfd1; ip link set pfd1 up
ip link add pfd2 type dummy; ip addr add 10.202.0.1/24 dev pfd2; ip link set pfd2 up
mkdir -p "$W/www"; echo farm-page > "$W/www/index.html"
python3 -m http.server 18080 --bind 0.0.0.0 --directory "$W/www" > /dev/null 2>&1 &

echo "k3s-token" > "$W/node-token"
mkdir -p "$W/wg"
python3 -c "import os,base64; print(base64.b64encode(os.urandom(32)).decode())" > "$W/wg/pf-remote.key"
cat > "$W/reg.toml" <<CFG
listen = "127.0.0.1:7826"
db_path = "$W/reg.db"
admin_token = "$T"
[k3s]
server_url = "https://127.0.0.1:6443"
token_file = "$W/node-token"
[orchestrator]
kubectl = ["false"]
dry_run_dir = "$W/manifests"
[tls]
enabled = false
[remote]
dir = "$W/wg"
wg = ["true"]
routes = ["10.201.0.0/24"]
[brain]
runner = ["bash", "-c"]
command_timeout_secs = 300
CFG
PF_HY2_SETUP="$PWD/deploy/setup-hy2.sh" $B/pf-registry -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.3; done
code() { curl -s -o "$W/out" -w "%{http_code}" -H "$A" -H "$J" "$@"; }

[ "$(code -X PUT -d '{"endpoint":"127.0.0.1:51830"}' $R/api/v1/remote/endpoint)" = 204 ] || fail "set the farm's address"
[ "$(code -X POST -d '{"name":"phone","proto":"hy2"}' $R/api/v1/remote/peers)" = 409 ] || fail "no Hysteria2 device before it is switched on"
[ "$(code -X POST $R/api/v1/remote/hy2)" = 200 ] && grep -q '"port":51832' "$W/out" || fail "Hysteria2 on: $(cat $W/out)"
[ "$(code $R/api/v1/remote)" = 200 ] && grep -q '"hy2":true' "$W/out" || fail "the panel sees Hysteria2 on"
[ "$(code -X POST -d '{"name":"phone","proto":"hy2"}' $R/api/v1/remote/peers)" = 200 ] || fail "a Hysteria2 device: $(cat $W/out)"
LINK=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["config"])' "$W/out")
case "$LINK" in hysteria2://*@127.0.0.1:51832/?obfs=salamander*pinSHA256=*) ;; *) fail "the device's link: $LINK" ;; esac
grep -q '<svg' "$W/out" || fail "the QR code"
curl -sf -H "$A" $R/api/v1/remote | grep -q "$(echo "$LINK" | sed 's|hysteria2://\([^@]*\)@.*|\1|')" && fail "the device's password is never shown again"
sleep 2; systemctl is-active --quiet pf-hy2 || fail "the pf-hy2 unit runs"
pass "Hysteria2 entrance: set up, a device with its link and QR"

SB=/usr/local/bin/sing-box
client() { # link, socks port
  python3 - "$1" "$2" > "$W/client-$2.json" <<'PY'
import json, sys, urllib.parse as u
link, port = sys.argv[1], int(sys.argv[2])
p = u.urlparse(link); q = dict(u.parse_qsl(p.query))
print(json.dumps({
  "log": {"level": "warn"},
  "inbounds": [{"type": "mixed", "listen": "127.0.0.1", "listen_port": port}],
  "outbounds": [{"type": "hysteria2", "tag": "hy", "server": p.hostname, "server_port": p.port, "password": u.unquote(p.username),
                 "obfs": {"type": "salamander", "password": q["obfs-password"]},
                 "tls": {"enabled": True, "server_name": q["sni"], "insecure": True, "alpn": ["h3"]}}]
}))
PY
  $SB run -c "$W/client-$2.json" > "$W/client-$2.log" 2>&1 &
  for i in $(seq 1 20); do (echo > /dev/tcp/127.0.0.1/$2) 2>/dev/null && break; sleep 0.3; done
}
client "$LINK" 11081
curl -s --max-time 10 --socks5 127.0.0.1:11081 http://10.201.0.1:18080/ | grep -q farm-page || fail "the device reaches the farm's network"
curl -s --max-time 6 --socks5 127.0.0.1:11081 http://10.202.0.1:18080/ | grep -q farm-page && fail "the device reaches only the farm's network"
pass "through Hysteria2: the farm's network yes, anything else no"

client "$(echo "$LINK" | sed 's|hysteria2://[^@]*@|hysteria2://wrongpassword@|')" 11082
curl -s --max-time 6 --socks5 127.0.0.1:11082 http://10.201.0.1:18080/ | grep -q farm-page && fail "a wrong password gets nowhere"
pass "a wrong password gets nowhere"

[ "$(code -X DELETE $R/api/v1/remote/peers/phone)" = 204 ] || fail "remove the device"
sleep 3
curl -s --max-time 6 --socks5 127.0.0.1:11081 http://10.201.0.1:18080/ | grep -q farm-page && fail "a removed device is out"
pass "a removed device is out"
echo "ALL HYSTERIA2 TESTS PASSED"
