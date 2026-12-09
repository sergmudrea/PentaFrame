#!/usr/bin/env bash
# Remote access without a real WireGuard: VPN devices from the panel (keys,
# QR, peer file), the farm's address, the email settings (password never
# leaves the registry), and generated app passwords (desktop).
set -euo pipefail
W=$(mktemp -d /tmp/pf-remote-e2e.XXXXXX)
B=${B:-target/debug}
T=admintoken-0123456789abcdef
R=http://127.0.0.1:7792
A="Authorization: Bearer $T"
J="content-type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; tail -n 30 "$W/reg.log"; exit 1; }
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
code() { curl -s -o "$W/out" -w "%{http_code}" -H "$A" -H "$J" "$@"; }

echo "k3s-token" > "$W/node-token"
mkdir -p "$W/wg"
python3 -c "import os,base64; print(base64.b64encode(os.urandom(32)).decode())" > "$W/wg/pf-remote.key"
cat > "$W/reg.toml" <<CFG
listen = "127.0.0.1:7792"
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
[brain]
runner = ["bash", "-c"]
CFG
# AmneziaWG: a stand-in for setup-awg.sh that makes the key and records what it was given.
cat > "$W/fake-awg.sh" <<FAKE
#!/bin/sh
for a in "\$@"; do eval "\$a"; done
mkdir -p "$W/wg/awg"; echo "uHYbHXlF0J7CGI0mlGmkKcW2FtD1y4cY0iH8T2iDYlE=" > "$W/wg/awg/pf-awg.key"
echo "PORT=\$PORT JC=\$JC S1=\$S1 S2=\$S2" > "$W/awg-args"
FAKE
PF_AWG_SETUP="$W/fake-awg.sh" $B/pf-registry -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.3; done

echo "== 1. VPN devices"
[ "$(code $R/api/v1/remote)" = 200 ] && grep -q '"enabled":true' "$W/out" || fail "remote access should be on"
[ "$(code -X POST -d '{"name":"phone"}' $R/api/v1/remote/peers)" = 409 ] || fail "no device before the farm address is set"
[ "$(code -X PUT -d '{"endpoint":"x\nEndpoint = evil:1"}' $R/api/v1/remote/endpoint)" = 400 ] || fail "bad endpoint must be refused"
[ "$(code -X PUT -d '{"endpoint":"myfarm.duckdns.org:51830"}' $R/api/v1/remote/endpoint)" = 204 ] || fail "set endpoint"
[ "$(code -X POST -d '{"name":"phone"}' $R/api/v1/remote/peers)" = 200 ] || fail "add device"
python3 - "$W/out" <<'PY' || fail "device config"
import json,sys
p=json.load(open(sys.argv[1]))
c=p["config"]
assert "Endpoint = myfarm.duckdns.org:51830" in c and "Address = 10.78.0.2/32" in c, c
assert "AllowedIPs = 10.78.0.0/24, 10.77.0.0/24" in c, c
assert p["qr_svg"].startswith("<?xml"), "qr"
PY
grep -q "AllowedIPs = 10.78.0.2/32" "$W/wg/pf-remote.wg" || fail "peer file should list the device"
[ "$(code -X POST -d '{"name":"phone"}' $R/api/v1/remote/peers)" = 409 ] || fail "duplicate name"
[ "$(code -X POST -d '{"name":"Bad Name"}' $R/api/v1/remote/peers)" = 400 ] || fail "bad name"
code $R/api/v1/remote >/dev/null; grep -q '"name":"phone"' "$W/out" || fail "device listed"
grep -q "PrivateKey" "$W/out" && fail "device private key must not be stored or listed"
[ "$(code -X DELETE $R/api/v1/remote/peers/phone)" = 204 ] || fail "remove device"
grep -q "10.78.0.2" "$W/wg/pf-remote.wg" && fail "removed device must leave the peer file"
[ "$(code -X POST -d '{"name":"laptop","proto":"awg"}' $R/api/v1/remote/peers)" = 409 ] || fail "no AmneziaWG device before it is switched on"
[ "$(code -X POST $R/api/v1/remote/awg)" = 200 ] && grep -q '"port":51831' "$W/out" || fail "AmneziaWG on: $(cat $W/out)"
grep -q "PORT=51831 JC=[0-9]" "$W/awg-args" || fail "the setup got the disguise: $(cat $W/awg-args)"
[ "$(code -X POST -d '{"name":"laptop","proto":"awg"}' $R/api/v1/remote/peers)" = 200 ] || fail "an AmneziaWG device: $(cat $W/out)"
python3 - "$W/out" <<'PY' || fail "AmneziaWG device config"
import json,sys
c=json.load(open(sys.argv[1]))["config"]
assert "Endpoint = myfarm.duckdns.org:51831" in c and "Address = 10.78.1.2/32" in c, c
assert "\nJc = " in c and "\nH4 = " in c, c
PY
grep -q "AllowedIPs = 10.78.1.2/32" "$W/wg/awg/pf-awg.wg" && grep -q "^S1 = " "$W/wg/awg/pf-awg.wg" || fail "the AmneziaWG peer file: $(cat $W/wg/awg/pf-awg.wg)"
! grep -q "10.78.1.2" "$W/wg/pf-remote.wg" || fail "an AmneziaWG device stays out of the WireGuard entrance"
code $R/api/v1/remote >/dev/null; grep -q '"awg":true' "$W/out" && grep -q '"proto":"awg"' "$W/out" || fail "shown in the panel: $(cat $W/out)"
[ "$(code -X DELETE $R/api/v1/remote/peers/laptop)" = 204 ] && ! grep -q "10.78.1.2" "$W/wg/awg/pf-awg.wg" || fail "removed from AmneziaWG"
pass "devices: key + QR once, peer file follows add/remove, bad input refused; AmneziaWG: its own entrance, port, addresses and disguise"

echo "== 2. email settings"
[ "$(code -X PUT -d '{"email":"bad","smtp_host":"smtp.x","smtp_user":"u"}' $R/api/v1/remote/notify)" = 400 ] || fail "bad email"
[ "$(code -X PUT -d '{"email":"me@example.org","smtp_host":"127.0.0.1","smtp_port":1,"smtp_user":"u@example.org","smtp_password":"s3cret-pw"}' $R/api/v1/remote/notify)" = 204 ] || fail "save email"
code $R/api/v1/remote >/dev/null
grep -q '"password_set":true' "$W/out" || fail "password should be set"
grep -q "s3cret-pw" "$W/out" && fail "the SMTP password must never be returned"
[ "$(code -X POST $R/api/v1/remote/notify/test)" = 502 ] || fail "test mail to a dead server should report the error"
[ "$(code -X POST -d '{"provider":"gmail","client_id":"x","email":"a@b.org"}' $R/api/v1/remote/notify/oauth)" = 400 ] || fail "mail OAuth: Microsoft or Yandex only"
[ "$(code -X POST -d '{"provider":"yandex","client_id":"abc","email":"a@b.org"}' $R/api/v1/remote/notify/oauth)" = 400 ] || fail "mail OAuth: Yandex needs its secret"
[ "$(code $R/api/v1/remote/notify/oauth)" = 200 ] || fail "mail OAuth state"
pass "email saved, password hidden, send errors reported"

echo "== 3. desktop app gets a generated password"
[ "$(code -X POST $R/api/v1/apps/desktop/install)" = 204 ] || fail "install desktop"
grep -q '"PASSWORD"' "$W/manifests/app-desktop.json" || fail "password env in the deployment"
grep -q '"/dev/shm"' "$W/manifests/app-desktop.json" || fail "shm volume"
code $R/api/v1/apps >/dev/null
python3 - "$W/out" <<'PY' || fail "password shown for the installed desktop"
import json,sys
a=[x for x in json.load(open(sys.argv[1])) if x["name"]=="desktop"][0]
assert len(a["secrets"]["PASSWORD"])==16, a
PY
[ "$(code -X POST $R/api/v1/apps/rustdesk/install)" = 204 ] || fail "install rustdesk"
grep -q '"hostNetwork": *true' "$W/manifests/app-rustdesk.json" || fail "rustdesk on the host network"
pass "desktop password generated and shown; RustDesk on the node's network"
echo "ALL REMOTE CHECKS PASSED"
