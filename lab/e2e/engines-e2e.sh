#!/usr/bin/env bash
# PentaFrame Engines, stage 1: two computers of the farm run llama.cpp, one /v1 address.
#   - the engine's build and the model are brought to the farm by hand (no internet) and
#     handed to the computers by the farm, checked by SHA-256;
#   - nothing runs until the owner turns it on; the /v1 address is off until switched on;
#   - 20 requests at once are spread over both computers;
#   - one computer paused in the middle of 20 requests (pf-agent pause): none is lost, and
#     its engine is gone within 10 seconds.
# With LLAMA_TGZ (a real llama.cpp build) and MODEL (a GGUF, e.g. Qwen3 0.6B) it runs the real
# engine; without them a stand-in with the same flags and API (fake-llama-server.py).
set -euo pipefail
W=$(mktemp -d /tmp/pf-engines-e2e.XXXXXX)
B=${B:-target/debug}
HERE=$(cd "$(dirname "$0")" && pwd)
T=admintoken-0123456789abcdef
R=http://127.0.0.1:7792
A="Authorization: Bearer $T"
J="content-type: application/json"
pass() { echo "PASS  $*"; }
fail() {
  echo "FAIL  $*"
  echo "--- registry"; tail -n 40 "$W/reg.log"
  for n in 1 2; do echo "--- agent $n"; tail -n 25 "$W/a$n.log"; echo "--- engine $n"; tail -n 15 "$W/s$n/engine/engine.log" 2>/dev/null || true; done
  exit 1
}
cleanup() {
  for n in 1 2; do
    p=$(cat "$W/s$n/engine/engine.pid" 2>/dev/null || true)
    [ -n "$p" ] && kill -KILL -- "-$p" 2>/dev/null || true
  done
  kill $(jobs -p) 2>/dev/null || true
}
trap cleanup EXIT

# The engine's build and the model.
if [ -n "${LLAMA_TGZ:-}" ] && [ -n "${MODEL:-}" ]; then
  cp "$LLAMA_TGZ" "$W/build.tgz"; cp "$MODEL" "$W/model.gguf"; REAL=1
  echo "real llama.cpp: $(tar -xzOf "$W/build.tgz" ./VERSION 2>/dev/null || echo ?), model $(basename "$MODEL")"
else
  mkdir -p "$W/b"
  cp "$HERE/engines/fake-llama-server.py" "$W/b/"
  printf '#!/bin/sh\nexec python3 -I "$(dirname "$0")/fake-llama-server.py" "$@"\n' > "$W/b/llama-server"
  chmod +x "$W/b/llama-server"; echo "fake" > "$W/b/VERSION"
  tar -czf "$W/build.tgz" -C "$W/b" .
  printf 'GGUF\003\000\000\000pretend model' > "$W/model.gguf"; REAL=0
  echo "stand-in engine (fake-llama-server.py)"
fi
NAME=qwen3-0.6b

echo "k3s-token" > "$W/node-token"
cat > "$W/reg.toml" <<CFG
listen = "0.0.0.0:7792"
db_path = "$W/reg.db"
approval = "trusted"
admin_token = "$T"
heartbeat_secs = 1
[k3s]
server_url = "https://127.0.0.1:6443"
token_file = "$W/node-token"
[orchestrator]
kubectl = ["false"]
dry_run_dir = "$W/manifests"
[tls]
enabled = false
CFG
$B/pf-registry -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.3; done

eng() { curl -sf -H "$A" $R/api/v1/engines; }
q() { eng | python3 -c "import sys,json; e=json.load(sys.stdin); $1"; }
wait_for() { for i in $(seq 1 ${3:-60}); do q "sys.exit(0 if ($1) else 1)" 2>/dev/null && return 0; sleep 1; done; fail "$2"; }

echo "== 1. two computers join; nothing runs by itself"
for n in 1 2; do
  PF_ENGINE_DIR="$W/files$n" $B/pf-agent --registry $R --machine-id engine-node-$n --state-dir "$W/s$n" --dry-run --poll-secs 1 > "$W/a$n.log" 2>&1 &
done
wait_for "len([x for x in e['nodes'] if x['status']=='active' and x['report']])==2" "both computers report their engine"
q "assert all(x['report']['state']=='off' for x in e['nodes']), e['nodes']; assert not any(e['switches'].values()), e['switches']"
pass "two computers, engines off, every switch off"
q "r=e['nodes'][0]['recommendation']; assert r['engine']=='llama.cpp' and r['note'], r"
pass "a recommendation for each computer from its hardware"
nid() { curl -sf -H "$A" $R/api/v1/nodes | python3 -c "import sys,json; print([x['node_id'] for x in json.load(sys.stdin) if x['passport']['machine_id']=='$1'][0])"; }
N1=$(nid engine-node-1); N2=$(nid engine-node-2); S1="$W/s1"

echo "== 2. the build and the model brought by hand into the farm's store"
code() { curl -s -o "$W/out" -w '%{http_code}' -H "$A" -H "$J" "$@"; }
[ "$(code -X POST -d '{"name":"x","url":"https://example.com/x.gguf"}' $R/api/v1/engines/models)" = 403 ] || fail "downloads are off by default"
pass "no download from the internet while allow_downloads is off"
[ "$(code -X PUT -d '{"name":"shard_mode","on":true}' $R/api/v1/engines/switches)" = 400 ] || fail "a later stage's switch stays off"
pass "switches of later stages cannot be turned on"
put() { curl -sf -X PUT -H "$A" --data-binary @"$1" "$R/api/v1/brain/files/$2" | python3 -c "import sys,json; print(json.load(sys.stdin)['path'])"; }
BP=$(put "$W/build.tgz" engines/build.tgz); MP=$(put "$W/model.gguf" engines/model.gguf)
printf 'not a model' > "$W/bad.bin"; XP=$(put "$W/bad.bin" engines/bad.bin)
[ "$(code -X POST -d "{\"kind\":\"model\",\"name\":\"bad\",\"path\":\"$XP\"}" $R/api/v1/engines/local)" = 400 ] || fail "a file that is not GGUF is refused"
[ "$(code -X POST -d '{"kind":"model","name":"x","path":"/etc/passwd"}' $R/api/v1/engines/local)" = 400 ] || fail "only the farm's own files go to the store"
[ "$(code -X POST -d "{\"kind\":\"build\",\"path\":\"$BP\"}" $R/api/v1/engines/local)" = 200 ] || fail "build to the store: $(cat "$W/out")"
[ "$(code -X POST -d "{\"kind\":\"model\",\"name\":\"$NAME\",\"path\":\"$MP\"}" $R/api/v1/engines/local)" = 200 ] || fail "model to the store: $(cat "$W/out")"
q "assert e['build'] and e['models'][0]['name']=='$NAME' and len(e['models'][0]['sha256'])==64, e"
pass "build and model in the store, with their SHA-256"
F=$(q "print(e['models'][0]['file'])")
[ "$(curl -s -o /dev/null -w '%{http_code}' $R/api/v1/engines/files/$F)" = 401 ] || fail "the store is not open to strangers"
pass "the store's files go only to the farm's computers"

echo "== 3. the owner turns the engines on"
[ "$(code -X PUT -d "{\"on\":true,\"model\":\"$NAME\",\"port\":7811}" $R/api/v1/engines/nodes/$N1)" = 204 ] || fail "engine on 1"
[ "$(code -X PUT -d "{\"on\":true,\"model\":\"$NAME\",\"port\":7812}" $R/api/v1/engines/nodes/$N2)" = 204 ] || fail "engine on 2"
wait_for "sum(1 for x in e['nodes'] if x['report']['state']=='ready')==2" "both engines ready" 180
q "assert all(x['report']['model_name']=='$NAME' and len(x['report']['model_sha256'])==64 for x in e['nodes'])"
pass "both computers fetched the build and the model from the farm and run the engine"
eng | grep -q 'pfe_' && fail "the engines' keys never leave the farm"
pass "the engines' own keys are not shown, even to the admin"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H 'Authorization: Bearer wrong' http://127.0.0.1:7811/v1/chat/completions -d '{}')" = 401 ] || fail "the engine itself needs its key"
pass "the engine turns away anyone without its key"

echo "== 4. the /v1 address"
ask() { curl -s -o "$W/r$1" -D "$W/h$1" -w '%{http_code}' -H "$A" -H "$J" -d "{\"model\":\"$NAME\",\"messages\":[{\"role\":\"user\",\"content\":\"2+2? Answer with one number. /no_think\"}],\"max_tokens\":48$2}" $R/v1/chat/completions; }
[ "$(ask 0 '')" = 503 ] && grep -q gateway "$W/r0" || fail "the /v1 address for engines is off until switched on"
pass "off until the owner switches it on"
[ "$(code -X PUT -d '{"name":"gateway","on":true}' $R/api/v1/engines/switches)" = 204 ] || fail "gateway on"
curl -sf -H "$A" $R/v1/models | grep -q "\"$NAME\"" || fail "/v1/models lists the engine model"
curl -sf -H "$A" $R/v1/models | grep -q '"pentaframe"' || fail "/v1/models still lists the farm's AI chat"
pass "/v1/models: the farm's AI chat and the engine model"
[ "$(ask 1 '')" = 200 ] || fail "one request: $(cat "$W/r1")"
ANSWER=$(python3 -c "import json; m=json.load(open('$W/r1'))['choices'][0]['message']; print(((m.get('content') or '')+(m.get('reasoning_content') or '')).strip().replace(chr(10),' ')[:80])")
[ -n "$ANSWER" ] || fail "an empty answer: $(cat "$W/r1")"
pass "an answer: $ANSWER"
[ "$(ask 2 ',"stream":true')" = 200 ] && grep -q '^data: ' "$W/r2" || fail "streamed answer"
pass "a streamed answer (server-sent events)"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H 'Authorization: Bearer pfk_wrong' -H "$J" -d "{\"model\":\"$NAME\",\"messages\":[]}" $R/v1/chat/completions)" = 401 ] || fail "a wrong key"
pass "a wrong key is turned away"

echo "== 5. 20 requests at once are spread over both computers"
PIDS=(); for i in $(seq 10 29); do ask $i '' > "$W/c$i" & PIDS+=($!); done; wait "${PIDS[@]}"
for i in $(seq 10 29); do [ "$(cat "$W/c$i")" = 200 ] || fail "request $i: $(cat "$W/r$i")"; done
U=$(cat "$W"/h1? "$W"/h2? | grep -i '^x-pentaframe-node' | sort -u | wc -l)
[ "$U" = 2 ] || fail "both computers answered ($U)"
pass "20 of 20 answered, by both computers"

echo "== 6. one computer paused in the middle: no request lost, memory freed within 10 s"
PIDS=(); for i in $(seq 30 49); do ask $i '' > "$W/c$i" & PIDS+=($!); done
sleep 0.3
OUT=$($B/pf-agent --state-dir "$S1" pause)
echo "  $OUT"
python3 - "$OUT" <<'PY' || fail "the engine stopped within 10 seconds"
import re, sys
s = float(re.search(r"stopped in ([0-9.]+) s", sys.argv[1]).group(1))
assert s < 10, s
PY
wait "${PIDS[@]}"
for i in $(seq 30 49); do [ "$(cat "$W/c$i")" = 200 ] || fail "request $i lost after the pause: $(cat "$W/r$i")"; done
P=$(cat "$S1/engine/engine.pid" 2>/dev/null || true)
[ -z "$P" ] || ! kill -0 "$P" 2>/dev/null || fail "the paused engine's process is still there"
pass "20 of 20 answered while one computer left; its engine is gone"
wait_for "any(x['id']=='$N1' and x['report']['state']=='paused' and x['report']['paused_here'] for x in e['nodes'])" "the panel shows it paused on the computer"
sleep 3
q "assert [x for x in e['nodes'] if x['id']=='$N1'][0]['report']['state']=='paused'"
pass "the farm does not start it again while it is paused there"
$B/pf-agent --state-dir "$S1" resume >/dev/null
wait_for "sum(1 for x in e['nodes'] if x['report']['state']=='ready')==2" "resumed: back to work" 120
pass "pf-agent resume: back to work"

echo "== 7. switched off from the panel"
[ "$(code -X PUT -d '{"on":false}' $R/api/v1/engines/nodes/$N2)" = 204 ] || fail "off"
wait_for "[x for x in e['nodes'] if x['id']=='$N2'][0]['report']['state']=='off'" "switched off"
[ "$(code -X DELETE $R/api/v1/engines/models/$NAME)" = 409 ] || fail "a model in use cannot be deleted"
pass "engine off from the panel; a model in use stays in the store"
[ "$(code -X PUT -d '{"name":"gateway","on":false}' $R/api/v1/engines/switches)" = 204 ] || fail "gateway off"
[ "$(ask 3 '')" = 503 ] || fail "the address off again"
pass "the /v1 address for engines off again"
grep -q "engines switch" "$W/reg.log" || true
echo "ALL ENGINE CHECKS PASSED"
