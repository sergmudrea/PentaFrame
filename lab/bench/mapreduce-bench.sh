#!/usr/bin/env bash
# PentaFrame Engines, stage 2 measurement: the same document summarized (split-summarize) by
# one computer and by three, each engine on one processor thread (three one-core computers
# against one). Prints the times; the docs keep only numbers measured like this.
# Needs LLAMA_TGZ (a llama.cpp build) and MODEL (a GGUF); B: where pf-registry and pf-agent are.
set -euo pipefail
W=$(mktemp -d /tmp/pf-bench.XXXXXX)
B=${B:-target/debug}
T=admintoken-0123456789abcdef
R=http://127.0.0.1:7793
A="Authorization: Bearer $T"
J="content-type: application/json"
PIECES=${PIECES:-18}
NAME=bench-model
cleanup() {
  for n in 1 2 3; do p=$(cat "$W/s$n/engine/engine.pid" 2>/dev/null || true); [ -n "$p" ] && kill -KILL -- "-$p" 2>/dev/null || true; done
  kill $(jobs -p) 2>/dev/null || true
}
trap cleanup EXIT
fail() { echo "FAIL $*"; tail -n 30 "$W/reg.log"; exit 1; }
echo "k3s-token" > "$W/node-token"
cat > "$W/reg.toml" <<CFG
listen = "0.0.0.0:7793"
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
for n in 1 2 3; do
  PF_ENGINE_DIR="$W/files$n" $B/pf-agent --registry $R --machine-id bench-node-$n --state-dir "$W/s$n" --dry-run > "$W/a$n.log" 2>&1 &
done
q() { curl -sf -H "$A" $R/api/v1/engines | python3 -c "import sys,json; e=json.load(sys.stdin); $1"; }
for i in $(seq 1 60); do q "sys.exit(0 if len([x for x in e['nodes'] if x['report']])==3 else 1)" 2>/dev/null && break; sleep 1; done
put() { curl -sf -X PUT -H "$A" --data-binary @"$1" "$R/api/v1/brain/files/$2" | python3 -c "import sys,json; print(json.load(sys.stdin)['path'])"; }
BP=$(put "$LLAMA_TGZ" b/build.tgz); MP=$(put "$MODEL" b/model.gguf)
curl -sf -o /dev/null -H "$A" -H "$J" -d "{\"kind\":\"build\",\"path\":\"$BP\"}" $R/api/v1/engines/local
curl -sf -o /dev/null -H "$A" -H "$J" -d "{\"kind\":\"model\",\"name\":\"$NAME\",\"path\":\"$MP\"}" $R/api/v1/engines/local
curl -sf -o /dev/null -X PUT -H "$A" -H "$J" -d '{"name":"gateway","on":true}' $R/api/v1/engines/switches
IDS=$(q "print(' '.join(sorted(x['id'] for x in e['nodes'])))")
engine() { # node on port
  curl -sf -o /dev/null -X PUT -H "$A" -H "$J" -d "{\"on\":$2,\"model\":\"$NAME\",\"port\":$3,\"threads\":1,\"parallel\":1}" $R/api/v1/engines/nodes/$1; }
ready() { for i in $(seq 1 240); do q "sys.exit(0 if sum(1 for x in e['nodes'] if x['report']['state']=='ready')==$1 else 1)" 2>/dev/null && return 0; sleep 1; done; fail "$1 engines ready"; }
# A new document for each run: llama-server keeps prompts in its cache, and the same document
# twice would make the second run look faster than it is.
make_doc() { # seed
  python3 -c "
import random
random.seed($1)
words = 'plant valve sensor network budget invoice schedule audit pump motor drive controller firmware'.split()
paras = ['Section %d. ' % (p + 1) + ' '.join(random.choice(words) for _ in range(380)) + ' Total for section %d: %d units.' % (p + 1, random.randint(1, 9999)) for p in range($PIECES)]
open('$W/doc.txt', 'w').write('\\n\\n'.join(paras))
"
  DOC=$(python3 -c "import json; print(json.dumps(open('$W/doc.txt').read()))")
}
run() { # label
  curl -sf -o "$W/job" -H "$A" -H "$J" -d "{\"recipe\":\"split-summarize\",\"model\":\"$NAME\",\"text\":$DOC}" $R/pf/v1/jobs
  JID=$(python3 -c "import json; print(json.load(open('$W/job'))['job_id'])")
  for i in $(seq 1 3600); do
    curl -sf -H "$A" $R/pf/v1/jobs/$JID > "$W/st"
    python3 -c "import json,sys; sys.exit(0 if json.load(open('$W/st'))['state'] in ('done','failed') else 1)" && break; sleep 1
  done
  python3 - "$W/st" "$1" <<'PY'
import json, sys
j = json.load(open(sys.argv[1]))
print("| %s | %d | %s | %.1f s | %.1f s | %s |" % (sys.argv[2], j["pieces"], ", ".join("%d" % v for v in j["nodes"].values()), j["map_secs"], j["total_secs"], j["verified"]))
PY
}
set -- $IDS
echo "PentaFrame Engines stage 2 bench: $(tar -xzOf "$LLAMA_TGZ" ./VERSION), $(basename "$MODEL"), $(nproc) threads on this machine, engines 1 thread each"
echo "| computers | pieces | pieces per computer | map | all (map + join + check) | verified |"
echo "| --- | --- | --- | --- | --- | --- |"
engine $1 true 7821; ready 1
make_doc 11
run "1"
engine $2 true 7822; engine $3 true 7823; ready 3
make_doc 23
run "3"
