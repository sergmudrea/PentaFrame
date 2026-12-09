#!/usr/bin/env bash
# PentaFrame Engines, stage 1: two computers of the farm run llama.cpp, one /v1 address.
#   - the engine's build and the model are brought to the farm by hand (no internet) and
#     handed to the computers by the farm, checked by SHA-256;
#   - nothing runs until the owner turns it on; the /v1 address is off until switched on;
#   - 20 requests at once are spread over both computers;
#   - one computer paused in the middle of 20 requests (pf-agent pause): none is lost, and
#     its engine is gone within 10 seconds.
#   - stage 3: one model over two computers (a shard group, llama.cpp RPC): the worker listens
#     only for its head, the head starts when the worker is there, /v1 serves "<model>@shard".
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
  echo "--- engines"; curl -s -H "$A" $R/api/v1/engines | python3 -c "import sys,json; e=json.load(sys.stdin); [print(x['name'], json.dumps(x['report'])) for x in e['nodes']]; print('groups', e.get('groups'))" 2>/dev/null || true
  echo "--- registry"; tail -n 40 "$W/reg.log" | grep -v "engine request" || true
  for n in 1 2; do echo "--- agent $n"; grep -v "engine firewall: nft" "$W/a$n.log" | tail -n 25; echo "--- engine $n"; tail -n 15 "$W/s$n/engine/engine.log" 2>/dev/null || true; done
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
  cp "$HERE/engines/fake-rpc-server.py" "$W/b/"
  printf '#!/bin/sh\nexec python3 -I "$(dirname "$0")/fake-rpc-server.py" "$@"\n' > "$W/b/rpc-server"
  chmod +x "$W/b/llama-server" "$W/b/rpc-server"; echo "fake" > "$W/b/VERSION"
  tar -czf "$W/build.tgz" -C "$W/b" .
  printf 'GGUF\003\000\000\000pretend model' > "$W/model.gguf"; REAL=0
  echo "stand-in engine (fake-llama-server.py)"
fi
# pf-pipe, the farm's own engine for groups: the real build or a stand-in.
if [ -n "${PIPE_TGZ:-}" ] && [ "$REAL" = 1 ]; then
  cp "$PIPE_TGZ" "$W/pipe.tgz"
else
  mkdir -p "$W/p"
  cp "$HERE/engines/fake-pf-pipe.py" "$HERE/engines/fake-llama-server.py" "$HERE/engines/fake-rpc-server.py" "$W/p/"
  printf '#!/bin/sh\nexec python3 -I "$(dirname "$0")/fake-pf-pipe.py" "$@"\n' > "$W/p/pf-pipe"
  chmod +x "$W/p/pf-pipe"; echo "fake-pipe" > "$W/p/VERSION"
  tar -czf "$W/pipe.tgz" -C "$W/p" .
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
REG=$!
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
[ "$(code -X PUT -d '{"name":"public_swarm","on":true}' $R/api/v1/engines/switches)" = 400 ] || fail "a later stage's switch stays off"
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

echo "== 8. map-reduce: a job cut into pieces over both computers, joined and checked"
job() { curl -s -o "$W/job" -w '%{http_code}' -H "$A" -H "$J" -d "$1" $R/pf/v1/jobs; }
jq_() { python3 -c "import sys,json; j=json.load(open('$W/$1')); $2"; }
wait_job() { # id description [secs]
  for i in $(seq 1 ${3:-240}); do
    curl -sf -H "$A" $R/pf/v1/jobs/$1 > "$W/jobst" || true
    jq_ jobst "sys.exit(0 if j['state'] in ('done','failed','stopped') else 1)" 2>/dev/null && return 0; sleep 1
  done; fail "$2: $(cat "$W/jobst" | head -c 600)"; }
python3 -c "
import random
random.seed(7)
words = 'farm node engine model piece report audit plant valve sensor network budget invoice schedule'.split()
paras = []
for p in range($([ "$REAL" = 1 ] && echo 20 || echo 60)):
    paras.append('Section %d. ' % (p + 1) + ' '.join(random.choice(words) for _ in range(90)) + ' Total for section %d: %d units.' % (p + 1, p * 37 + 5))
open('$W/doc.txt', 'w').write('\\n\\n'.join(paras))
"
DOC=$(python3 -c "import json; print(json.dumps(open('$W/doc.txt').read()))")
[ "$(job "{\"recipe\":\"split-summarize\",\"model\":\"$NAME\",\"text\":$DOC}")" = 202 ] || fail "job started: $(cat "$W/job")"
JID=$(jq_ job "print(j['job_id'])")
jq_ job "assert j['job_id'].startswith('j-') and j['pieces'] >= 6, j"
pass "split-summarize: $(jq_ job "print(j['pieces'])") pieces of $(wc -c < "$W/doc.txt") characters in line"
wait_job $JID "split-summarize finished" 600
jq_ jobst "assert j['state']=='done', j['state']+' '+j.get('error',''); assert isinstance(j['result'], str) and j['result'].strip(), j['result']"
if [ $REAL = 0 ]; then jq_ jobst "assert j['verified'] is True, j['notes']; assert len(j['nodes'])==2, j['nodes']"; fi
jq_ jobst "assert j['verify_node'] and j['verify_node'] != j['reduce_node'] or len(j['nodes'])<2, (j['reduce_node'], j['verify_node'])"
pass "done: pieces on $(jq_ jobst "print(', '.join('%s×%d' % (k[:6], v) for k, v in j['nodes'].items()))"), joined on ${JID:0:0}$(jq_ jobst "print(j['reduce_node'][:6])"), checked on $(jq_ jobst "print(j['verify_node'][:6])") (another computer), verified=$(jq_ jobst "print(j['verified'])"), map $(jq_ jobst "print(round(j['map_secs'],1))") s, all $(jq_ jobst "print(round(j['total_secs'],1))") s"

for f in a b c; do printf 'Invoice for %s. Amount 120 EUR. Device PLC-%s.\n' "$f" "$f" > "$W/f$f.txt"; done
printf 'Invoice CORRUPT scan. Amount ???.\n' > "$W/fbad.txt"
P1=$(put "$W/fa.txt" engines/in/fa.txt); P2=$(put "$W/fb.txt" engines/in/fb.txt); P3=$(put "$W/fc.txt" engines/in/fc.txt); PB=$(put "$W/fbad.txt" engines/in/fbad.txt)
[ "$(job "{\"recipe\":\"extract-merge\",\"model\":\"$NAME\",\"paths\":[\"$P1\",\"$P2\",\"$P3\"]}")" = 202 ] || fail "extract-merge: $(cat "$W/job")"
JID=$(jq_ job "print(j['job_id'])"); wait_job $JID "extract-merge finished"
jq_ jobst "assert j['state']=='done', j; assert isinstance(j['result'], dict) and isinstance(j['result'].get('items'), list), j['result']"
[ $REAL = 1 ] || jq_ jobst "assert j['verified'] is True and len(j['result']['items'])==3, (j['notes'], j['result'])"
pass "extract-merge: 3 files to JSON on the farm's computers, merged by code: $(jq_ jobst "print(len(j['result']['items']))") items, verified=$(jq_ jobst "print(j['verified'])")"
if [ $REAL = 0 ]; then
  [ "$(job "{\"recipe\":\"extract-merge\",\"model\":\"$NAME\",\"paths\":[\"$PB\"]}")" = 202 ] || fail "a bad file: $(cat "$W/job")"
  P1=$(put "$W/fa.txt" engines/in/fa2.txt); PB=$(put "$W/fbad.txt" engines/in/fbad2.txt)
  [ "$(job "{\"recipe\":\"extract-merge\",\"model\":\"$NAME\",\"paths\":[\"$P1\",\"$PB\"]}")" = 202 ] || fail "a bad file: $(cat "$W/job")"
  JID=$(jq_ job "print(j['job_id'])"); wait_job $JID "a job with a spoiled piece finished"
  jq_ jobst "assert j['state']=='done' and j['verified'] is False and any('not JSON' in n for n in j['notes']), (j['verified'], j['notes'])"
  pass "a spoiled piece: the job ends with verified=false and says which piece"
fi

[ "$(curl -s -o "$W/pf" -w '%{http_code}' -H "$A" -H "$J" -d "{\"model\":\"pf/split-summarize@$NAME\",\"messages\":[{\"role\":\"user\",\"content\":$DOC}]}" $R/v1/chat/completions)" = 200 ] || fail "pf/split-summarize on /v1: $(cat "$W/pf")"
jq_ pf "assert j['choices'][0]['message']['content'].strip() and 'verified' in j['pentaframe'], j"
curl -sf -H "$A" $R/v1/models | grep -q '"pf/split-summarize"' || fail "/v1/models lists the recipes"
pass "the same through /v1: \"model\": \"pf/split-summarize\" (Open WebUI and scripts)"

echo "== 9. the queue survives a restart of the farm"
[ "$(job "{\"recipe\":\"split-summarize\",\"model\":\"$NAME\",\"text\":$DOC}")" = 202 ] || fail "job for the restart"
JID=$(jq_ job "print(j['job_id'])")
sleep 2
kill -9 $REG; sleep 1
$B/pf-registry -c "$W/reg.toml" >> "$W/reg.log" 2>&1 &
REG=$!
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.3; done
grep -q "back in line after a restart\|job started" "$W/reg.log" || true
wait_job $JID "the job finished after a restart" 600
jq_ jobst "assert j['state']=='done', j['state']+' '+j.get('error',''); assert all(t['state']=='done' for t in j['tasks'])"
pass "registry killed in the middle: the job came back from disk and finished ($(jq_ jobst "print(sum(t['attempt'] for t in j['tasks']))") deliveries for $(jq_ jobst "print(len(j['tasks']))") pieces)"

echo "== 7. switched off from the panel"
[ "$(code -X PUT -d '{"on":false}' $R/api/v1/engines/nodes/$N2)" = 204 ] || fail "off"
wait_for "[x for x in e['nodes'] if x['id']=='$N2'][0]['report']['state']=='off'" "switched off"
[ "$(code -X DELETE $R/api/v1/engines/models/$NAME)" = 409 ] || fail "a model in use cannot be deleted"
pass "engine off from the panel; a model in use stays in the store"
[ "$(code -X PUT -d '{"name":"gateway","on":false}' $R/api/v1/engines/switches)" = 204 ] || fail "gateway off"
[ "$(ask 3 '')" = 503 ] || fail "the address off again"
pass "the /v1 address for engines off again"
grep -q "engines switch" "$W/reg.log" || true

echo "== 10. one model over two computers (shard group)"
[ "$(code -X POST -d "{\"name\":\"g1\",\"model\":\"$NAME\",\"head\":\"$N1\",\"workers\":[\"$N1\"],\"on\":true}" $R/api/v1/engines/groups)" = 400 ] || fail "the head is not its own worker"
[ "$(code -X POST -d "{\"name\":\"g1\",\"model\":\"$NAME\",\"head\":\"$N1\",\"workers\":[\"nobody\"],\"on\":true}" $R/api/v1/engines/groups)" = 400 ] || fail "an unknown computer"
[ "$(code -X POST -d "{\"model\":\"$NAME\"}" $R/api/v1/engines/groups/plan)" = 200 ] || fail "plan: $(cat "$W/out")"
python3 -c "import json; p=json.load(open('$W/out')); assert p['need_mb']>0 and p['head'] and isinstance(p['workers'],list) and p['alone'], p" || fail "plan: $(cat "$W/out")"
pass "a plan: memory needed, head, workers, and the computers that hold the model alone"
[ "$(code -X POST -d "{\"name\":\"g1\",\"model\":\"$NAME\",\"head\":\"$N1\",\"workers\":[\"$N2\"],\"on\":true,\"rpc_port\":7820}" $R/api/v1/engines/groups)" = 204 ] || fail "group: $(cat "$W/out")"
sleep 3
q "assert not any(x['report']['role']=='worker' for x in e['nodes']), 'a group runs only with shard_mode on'"
pass "a group does nothing while the shard_mode switch is off"
[ "$(code -X PUT -d '{"name":"shard_mode","on":true}' $R/api/v1/engines/switches)" = 204 ] || fail "shard_mode on"
[ "$(code -X PUT -d '{"name":"gateway","on":true}' $R/api/v1/engines/switches)" = 204 ] || fail "gateway on"
wait_for "[x for x in e['nodes'] if x['id']=='$N2'][0]['report'].get('listen','').endswith(':7820') and [x for x in e['nodes'] if x['id']=='$N2'][0]['report']['state']=='ready'" "the worker listens" 90
pass "the worker runs rpc-server, listening only on its farm address ($(q "print([x for x in e['nodes'] if x['id']=='$N2'][0]['report']['listen'])"))"
wait_for "[x for x in e['nodes'] if x['id']=='$N1'][0]['report']['state']=='ready' and [x for x in e['nodes'] if x['id']=='$N1'][0]['report']['model_name']=='$NAME@shard'" "the head runs" 90
if [ "$REAL" = 0 ]; then
  RL=$(find "$W/files2" -name 'rpc-7820.log' | head -1)
  grep -q "hello from head" "$RL" || fail "the head did not reach its worker"
  pass "the head connected to its worker (--rpc $(q "print([x for x in e['nodes'] if x['id']=='$N2'][0]['report']['listen'])"))"
fi
curl -sf -H "$A" $R/v1/models | grep -q "\"$NAME@shard\"" || fail "/v1/models lists the shard model"
ASK='{"model":"'$NAME'@shard","messages":[{"role":"user","content":"2+2? Answer with one number. /no_think"}],"max_tokens":48}'
[ "$(curl -s -o "$W/rs" -w '%{http_code}' -H "$A" -H "$J" -d "$ASK" $R/v1/chat/completions)" = 200 ] || fail "shard answer: $(cat "$W/rs")"
[ "$REAL" = 1 ] || grep -q "shard over 1 workers" "$W/rs" || fail "the answer came from the head: $(cat "$W/rs")"
pass "/v1 answers as $NAME@shard: $(python3 -c "import json; m=json.load(open('$W/rs'))['choices'][0]['message']; print(((m.get('content') or '')+(m.get('reasoning_content') or '')).strip().replace(chr(10),' ')[:60])")"
[ "$(code -X PUT -d '{"name":"shard_mode","on":false}' $R/api/v1/engines/switches)" = 204 ] || fail "shard_mode off"
wait_for "[x for x in e['nodes'] if x['id']=='$N2'][0]['report']['state']=='off' and [x for x in e['nodes'] if x['id']=='$N1'][0]['report']['model_name']=='$NAME'" "back as before" 90
pass "shard_mode off: the worker stops, the head goes back to its own engine"
[ "$(code -X DELETE $R/api/v1/engines/groups/g1)" = 204 ] || fail "group removed"
q "assert not e['groups'], e['groups']"
pass "the group removed"

echo "== 11. one model over two computers with pf-pipe, the farm's own engine"
PP=$(put "$W/pipe.tgz" engines/pipe.tgz)
[ "$(code -X POST -d "{\"kind\":\"pipe\",\"path\":\"$PP\"}" $R/api/v1/engines/local)" = 200 ] || fail "pf-pipe to the store: $(cat "$W/out")"
q "assert e['pipe'] and len(e['pipe']['sha256'])==64, e.get('pipe')"
pass "the pf-pipe build in the store, with its SHA-256"
[ "$(code -X POST -d "{\"name\":\"g2\",\"model\":\"$NAME\",\"head\":\"$N1\",\"workers\":[\"$N2\"],\"on\":true,\"rpc_port\":7821,\"engine\":\"pf-pipe\"}" $R/api/v1/engines/groups)" = 204 ] || fail "pipe group: $(cat "$W/out")"
q "assert e['groups'][0]['engine']=='pf-pipe', e['groups']"
[ "$(code -X PUT -d '{"name":"shard_mode","on":true}' $R/api/v1/engines/switches)" = 204 ] || fail "shard_mode on"
[ "$(code -X PUT -d '{"name":"gateway","on":true}' $R/api/v1/engines/switches)" = 204 ] || fail "gateway on"
wait_for "[x for x in e['nodes'] if x['id']=='$N2'][0]['report'].get('listen','').endswith(':7821') and [x for x in e['nodes'] if x['id']=='$N2'][0]['report']['state']=='ready'" "the pf-pipe worker listens" 240
pass "the pf-pipe worker holds its layers, listening on $(q "print([x for x in e['nodes'] if x['id']=='$N2'][0]['report']['listen'])")"
wait_for "[x for x in e['nodes'] if x['id']=='$N1'][0]['report']['state']=='ready' and [x for x in e['nodes'] if x['id']=='$N1'][0]['report']['model_name']=='$NAME@shard'" "the pf-pipe head runs" 240
if [ "$REAL" = 0 ]; then
  AL=$(find "$W/files1" "$W/files2" -name args.log | head -2 | xargs cat)
  echo "$AL" | grep -q "^worker .*--layers part:1:" || fail "the worker's layers: $AL"
  echo "$AL" | grep -q "^head .*--layers part:0:.*--workers " || fail "the head's layers and workers: $AL"
  GK=$(cat "$W/s1/engine/group.key"); AK=$(cat "$W/s1/engine/engine.key")
  [ ${#GK} -ge 16 ] && [ -n "$AK" ] || fail "the keys' files"
  echo "$AL" | grep -qF -e "$GK" -e "$AK" && fail "a key on the command line: $AL"
  pass "head part:0, worker part:1 of the layers by memory; keys only in files"
fi
ASK2='{"model":"'$NAME'@shard","messages":[{"role":"user","content":"2+2? Answer with one number."}],"max_tokens":24,"temperature":0,"chat_template_kwargs":{"enable_thinking":false}}'
[ "$(curl -s -o "$W/rp" -w '%{http_code}' -H "$A" -H "$J" -d "$ASK2" $R/v1/chat/completions)" = 200 ] || fail "pf-pipe answer: $(cat "$W/rp")"
grep -q "4" "$W/rp" || fail "the answer has no 4: $(cat "$W/rp")"
pass "/v1 answers through pf-pipe as $NAME@shard: $(python3 -c "import json; print(json.load(open('$W/rp'))['choices'][0]['message']['content'].strip().replace(chr(10),' ')[:60])")"
[ "$(code -X PUT -d '{"name":"shard_mode","on":false}' $R/api/v1/engines/switches)" = 204 ] || fail "shard_mode off"
[ "$(code -X DELETE $R/api/v1/engines/groups/g2)" = 204 ] || fail "pipe group removed"
pass "the pf-pipe group stopped and removed"

echo "== 12. an outside server with OpenAI's API (vLLM, LocalAI, GPUStack, exo, distributed-llama)"
mkdir -p "$W/ext"; printf 'GGUF' > "$W/ext/m.gguf"; echo "extkey-0123456789" > "$W/ext/key"
python3 -I "$HERE/engines/fake-llama-server.py" -m "$W/ext/m.gguf" --port 7851 --api-key-file "$W/ext/key" --alias gpu-model-7b > "$W/ext.log" 2>&1 &
for i in $(seq 1 30); do curl -sf localhost:7851/health >/dev/null && break; sleep 0.3; done
[ "$(code -X POST -d '{"name":"gpu","flavor":"nope","base":"http://127.0.0.1:7851/v1"}' $R/api/v1/engines/servers)" = 400 ] || fail "an unknown engine kind"
[ "$(code -X POST -d '{"name":"gpu","flavor":"vllm","base":"http://127.0.0.1:7851/v1","key":"extkey-0123456789","on":true}' $R/api/v1/engines/servers)" = 204 ] || fail "server: $(cat "$W/out")"
eng | grep -q "extkey-0123456789" && fail "the server's key is shown"
pass "an outside vLLM server added; its key is never shown"
[ "$(code -X PUT -d '{"name":"gateway","on":true}' $R/api/v1/engines/switches)" = 204 ] || fail "gateway on"
wait_for "[x for x in e['servers'] if x['name']=='gpu'][0]['seen'] and [x for x in e['servers'] if x['name']=='gpu'][0]['seen']['ok']" "the farm checks the server" 40
curl -sf -H "$A" $R/v1/models | grep -q '"gpu-model-7b"' || fail "/v1/models lists the server's model"
ASK3='{"model":"gpu-model-7b","messages":[{"role":"user","content":"2+2?"}],"max_tokens":8}'
[ "$(curl -s -o "$W/rx" -D "$W/hx" -w '%{http_code}' -H "$A" -H "$J" -d "$ASK3" $R/v1/chat/completions)" = 200 ] || fail "through the server: $(cat "$W/rx")"
grep -qi "x-pentaframe-node: ext:gpu" "$W/hx" || fail "answered by the server: $(cat "$W/hx")"
pass "/v1 sends gpu-model-7b to the outside server (with its key)"
[ "$(code -X POST -d '{"text":"/engine server"}' $R/api/v1/console)" = 200 ] && grep -q "gpu" "$W/out" && grep -q "m:engine server gpu off" "$W/out" || fail "Telegram/console: $(cat "$W/out")"
pass "the console and Telegram show the server with its switch"
[ "$(code -X POST -d '{"text":"/engine server gpu off"}' $R/api/v1/console)" = 200 ] || fail "server off"
curl -sf -H "$A" $R/v1/models | grep -q '"gpu-model-7b"' && fail "a switched-off server's model is still listed"
[ "$(code -X DELETE $R/api/v1/engines/servers/gpu)" = 204 ] || fail "server removed"
pass "switched off from Telegram, removed from the panel"
echo "ALL ENGINE CHECKS PASSED"
