#!/usr/bin/env bash
# Two farms: senior, junior and equals, agreed by the other side's 2FA code typed on this side.
set -euo pipefail
export W=$(mktemp -d /tmp/pf-rank-e2e.XXXXXX)
B=${B:-target/debug}
T=admintoken-0123456789abcdef
H=http://127.0.0.1:7814   # home farm
L=http://127.0.0.1:7816   # laptop farm
A="Authorization: Bearer $T"
J="content-type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; tail -n 15 "$W/h.log"; tail -n 15 "$W/l.log"; exit 1; }
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
code() { curl -s -o "$W/out" -w "%{http_code}" -H "$A" -H "$J" "$@"; }
hs() { curl -s -o "$W/out" -w "%{http_code}" -H "$HA" -H "$J" "$@"; }
jget() { python3 -c "import json,sys;d=json.load(open('$W/out'));print(eval(sys.argv[1]))" "$1"; }
otp() { python3 -c "import hmac,hashlib,struct,time,base64,sys;k=base64.b32decode(sys.argv[1]+'='*(-len(sys.argv[1])%8));c=int(time.time()//30)+int(sys.argv[2]);h=hmac.new(k,struct.pack('>Q',c),hashlib.sha1).digest();o=h[19]&15;print('%06d'%((struct.unpack('>I',h[o:o+4])[0]&0x7fffffff)%1000000))" "$1" "${2:-0}"; }
for n in h l; do p=$([ $n = h ] && echo 7814 || echo 7816)
cat > "$W/$n.toml" <<CFG
listen = "127.0.0.1:$p"
db_path = "$W/$n.db"
admin_token = "$T"
standalone = true
[tls]
enabled = false
[brain]
runner = ["bash", "-c"]
CFG
$B/pf-registry -c "$W/$n.toml" > "$W/$n.log" 2>&1 &
done
for i in $(seq 1 30); do curl -sf $H/healthz >/dev/null && curl -sf $L/healthz >/dev/null && break; sleep 0.3; done
code -X PUT -d '{"name":"Home"}' $H/api/v1/farms-name >/dev/null; code -X PUT -d '{"name":"Laptop"}' $L/api/v1/farms-name >/dev/null
[ "$(code -X POST -d '{"label":"laptop","role":"operator","farm":true}' $H/api/v1/invites)" = 200 ] || fail "a farm token: $(cat $W/out)"
FT=$(jget 'd["token"]')
[ "$(code -X POST -d "{\"connect\":\"http://127.0.0.1:7814/?pfi=$FT\",\"back_role\":\"operator\",\"back_url\":\"http://127.0.0.1:7816\"}" $L/api/v1/farms)" = 200 ] || fail "connect both ways: $(cat $W/out)"
[ "$(code $L/api/v1/farms)" = 200 ] && grep -q '"relation":"equals"' "$W/out" || fail "equals at first: $(cat $W/out)"
[ "$(code -X PUT -d '{"want":"senior","code":"123456"}' $L/api/v1/farms/Home/relation)" = 403 ] && grep -q "no two-factor" "$W/out" || fail "without 2FA there the home farm agrees only in its own panel: $(cat $W/out)"
# The home farm's owner turns 2FA on.
[ "$(code -X POST -d '{}' $H/api/v1/auth/2fa/setup)" = 200 ] || fail "2FA setup"
SEC=$(jget "d['secret']")
[ "$(code -X POST -d "{\"code\":\"$(otp $SEC)\"}" $H/api/v1/auth/2fa/enable)" = 200 ] || fail "2FA on: $(cat $W/out)"
sleep 31  # a code is used once: the next one
[ "$(code -X PUT -d '{"want":"senior"}' $L/api/v1/farms/Home/relation)" = 400 ] || fail "the other farm's code is needed"
[ "$(code -X PUT -d '{"want":"senior","code":"000000"}' $L/api/v1/farms/Home/relation)" = 403 ] && grep -q "wrong 2FA" "$W/out" || fail "a wrong code: $(cat $W/out)"
[ "$(code -X PUT -d "{\"want\":\"senior\",\"code\":\"$(otp $SEC)\"}" $L/api/v1/farms/Home/relation)" = 204 ] || fail "the laptop becomes senior with the home farm's code: $(cat $W/out)"
code $L/api/v1/farms >/dev/null
python3 -c "
import json; d=json.load(open('$W/out')); f=d['farms'][0]
assert f['relation']=='senior' and f['role']=='admin' and f['computer'], f" || fail "the laptop is senior, the home farm is its computer: $(cat $W/out)"
grep -q "farm seniority changed by the other farm" "$W/h.log" || fail "the home farm logged it"
pass "senior: the laptop takes the home farm as its computer, the home farm agreed by its owner's code typed on the laptop"
# Back to equals from the senior side also needs the home farm's code; the junior goes back by itself.
sleep 31
[ "$(code -X PUT -d "{\"want\":\"junior\",\"code\":\"$(otp $SEC)\"}" $L/api/v1/farms/Home/relation)" = 204 ] || fail "now the laptop becomes junior: $(cat $W/out)"
code $L/api/v1/farms >/dev/null; grep -q '"relation":"junior"' "$W/out" && grep -q '"computer":false' "$W/out" || fail "junior: $(cat $W/out)"
[ "$(code -X PUT -d '{"want":"equals"}' $L/api/v1/farms/Home/relation)" = 204 ] || fail "a junior farm with no 2FA of its own steps back by itself: $(cat $W/out)"
code $L/api/v1/farms >/dev/null; grep -q '"relation":"equals"' "$W/out" || fail "equals again: $(cat $W/out)"
pass "junior and back: the junior farm takes itself back to equals without the other's consent"
echo "ALL RANK CHECKS PASSED"
