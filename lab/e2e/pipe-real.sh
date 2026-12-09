#!/usr/bin/env bash
# pf-pipe (PentaFrame's own engine, one model over several computers) on a real model:
#   1. the same raw prompt, greedy, through llama.cpp and through pf-pipe: the answers agree;
#   2. the layers split into 3 parts in one process: the very same answer as 1 part;
#   3. a head and two workers over TCP with the group's key: /v1 answers, a wrong key is refused;
#   4. speed, measured here, for the record (not a promise for other computers).
# Needs PIPE_TGZ (pf-pipe-linux-x86_64.tar.gz), LLAMA_TGZ and MODEL (a GGUF, e.g. Qwen3 0.6B).
set -euo pipefail
W=$(mktemp -d /tmp/pf-pipe-real.XXXXXX)
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; for f in "$W"/*.log; do echo "--- $f"; tail -n 20 "$f"; done; exit 1; }
cleanup() { kill $(jobs -p) 2>/dev/null || true; }
trap cleanup EXIT
mkdir -p "$W/pipe" "$W/llama"
tar -xzf "$PIPE_TGZ" -C "$W/pipe"; tar -xzf "$LLAMA_TGZ" -C "$W/llama"
P="$W/pipe/pf-pipe"; grep -q avx2 /proc/cpuinfo && P="$W/pipe/pf-pipe-avx2"
L="$W/llama/llama-server"; grep -q avx2 /proc/cpuinfo && L="$W/llama/llama-server-avx2"
echo "pf-pipe $(cat "$W/pipe/VERSION"), llama.cpp $(cat "$W/llama/VERSION"), model $(basename "$MODEL")"
PROMPT="The capital of France is"
N=24

echo "== 1. the same prompt through llama.cpp and pf-pipe (greedy)"
"$L" -m "$MODEL" --port 7931 -c 2048 -np 1 > "$W/llama.log" 2>&1 &
for i in $(seq 1 120); do curl -sf localhost:7931/health >/dev/null && break; sleep 1; done
curl -sf localhost:7931/completion -d "{\"prompt\":\"$PROMPT\",\"n_predict\":$N,\"temperature\":0,\"top_k\":1,\"cache_prompt\":false}" \
  | python3 -c "import sys,json; print(json.load(sys.stdin)['content'])" > "$W/a-llama.txt" || fail "llama.cpp answer"
"$P" run --model "$MODEL" --raw --prompt "$PROMPT" -n $N > "$W/a-pipe.txt" 2> "$W/pipe1.log" || fail "pf-pipe run"
echo "llama.cpp: $(tr '\n' ' ' < "$W/a-llama.txt")"
echo "pf-pipe:   $(tr '\n' ' ' < "$W/a-pipe.txt")"
SAME=$(python3 - "$W/a-llama.txt" "$W/a-pipe.txt" <<'PY'
import sys
a, b = (open(p).read().strip() for p in sys.argv[1:3])
n = 0
while n < min(len(a), len(b)) and a[n] == b[n]:
    n += 1
print(n, len(a))
PY
)
read -r COMMON TOTAL <<< "$SAME"
echo "the same first $COMMON of $TOTAL characters"
[ "$COMMON" -ge 20 ] || [ "$COMMON" -eq "$TOTAL" ] || fail "pf-pipe disagrees with llama.cpp from the start"
pass "pf-pipe and llama.cpp agree on the first $COMMON characters"
kill %1 2>/dev/null || true

echo "== 2. 3 parts in one process = 1 part"
"$P" run --model "$MODEL" --raw --prompt "$PROMPT" -n $N --split 3 > "$W/a-split.txt" 2> "$W/pipe3.log" || fail "split run"
cmp -s "$W/a-pipe.txt" "$W/a-split.txt" || fail "split differs: $(cat "$W/a-split.txt")"
pass "layers in 3 parts give the very same answer ($(grep -o 'loaded.*' "$W/pipe3.log"))"

echo "== 3. a head and two workers over TCP"
head -c 32 /dev/urandom | base64 > "$W/group.key"; echo "pfk_$(head -c 12 /dev/urandom | xxd -p)" > "$W/api.key"
LAYERS=$("$P" run --model "$MODEL" --raw --prompt x -n 1 --split 3 2>&1 >/dev/null | grep -o '\[.*\]')
echo "parts: $LAYERS"
R=$(python3 -c "import re,sys; r=re.findall(r'(\d+)\.\.(\d+)', sys.argv[1]); print(' '.join(a+'..'+b for a,b in r))" "$LAYERS")
read -r R0 R1 R2 <<< "$R"
"$P" worker --model "$MODEL" --layers "$R1" --host 127.0.0.1 --port 7941 --key-file "$W/group.key" > "$W/w1.log" 2>&1 &
"$P" worker --model "$MODEL" --layers "$R2" --host 127.0.0.1 --port 7942 --key-file "$W/group.key" > "$W/w2.log" 2>&1 &
for p in 7941 7942; do for i in $(seq 1 60); do (echo > /dev/tcp/127.0.0.1/$p) 2>/dev/null && break; sleep 1; done; done
head -c 32 /dev/urandom | base64 > "$W/wrong.key"
"$P" head --model "$MODEL" --layers "$R0" --workers 127.0.0.1:7941,127.0.0.1:7942 --key-file "$W/wrong.key" --port 7943 > "$W/wrong.log" 2>&1 && fail "a head with a wrong key started"
grep -q "refused the group's key" "$W/wrong.log" || fail "wrong key: $(cat "$W/wrong.log")"
pass "a head with a wrong key is refused by the workers"
"$P" head --model "$MODEL" --layers "$R0" --workers 127.0.0.1:7941,127.0.0.1:7942 --key-file "$W/group.key" --port 7943 --api-key-file "$W/api.key" --alias qwen3-0.6b > "$W/head.log" 2>&1 &
for i in $(seq 1 60); do curl -sf localhost:7943/health >/dev/null && break; sleep 1; done
K=$(cat "$W/api.key")
[ "$(curl -s -o /dev/null -w '%{http_code}' localhost:7943/v1/models)" = 401 ] || fail "/v1 without the key"
ASK='{"model":"qwen3-0.6b","messages":[{"role":"user","content":"2+2? Answer with one number."}],"max_tokens":16,"temperature":0,"chat_template_kwargs":{"enable_thinking":false}}'
curl -sf -H "Authorization: Bearer $K" -H 'content-type: application/json' -d "$ASK" localhost:7943/v1/chat/completions > "$W/chat.json" || fail "chat: $(cat "$W/head.log")"
A=$(python3 -c "import json; print(json.load(open('$W/chat.json'))['choices'][0]['message']['content'].strip().replace(chr(10),' '))")
echo "answer: $A"
echo "$A" | grep -q 4 || fail "the answer has no 4"
pass "/v1 through a head and two workers: $A"
curl -sf -N -H "Authorization: Bearer $K" -H 'content-type: application/json' -d "${ASK%\}},\"stream\":true}" localhost:7943/v1/chat/completions > "$W/stream.txt"
grep -q '^data: \[DONE\]' "$W/stream.txt" || fail "stream: $(head -c 300 "$W/stream.txt")"
pass "streamed answer (server-sent events)"

echo "== 4. speed here (one runner; for the record)"
for s in 1 3; do
  "$P" run --model "$MODEL" --raw --prompt "Write a long story about a farm." -n 64 --split $s > /dev/null 2> "$W/speed$s.log"
  echo "| pf-pipe, $s part(s) in one process | $(grep -o '[0-9.]* tok/s overall' "$W/speed$s.log") |"
done
BIG='{"model":"qwen3-0.6b","messages":[{"role":"user","content":"Write a long story about a farm."}],"max_tokens":64,"temperature":0,"chat_template_kwargs":{"enable_thinking":false}}'
T0=$(date +%s.%N); curl -sf -H "Authorization: Bearer $K" -H 'content-type: application/json' -d "$BIG" localhost:7943/v1/chat/completions > "$W/big.json"; T1=$(date +%s.%N)
python3 -c "import json; n=json.load(open('$W/big.json'))['usage']['completion_tokens']; print('| pf-pipe, head + 2 workers over TCP on one machine | %.1f tok/s overall |' % (n/($T1-$T0)))"
echo "ALL PF-PIPE CHECKS PASSED"
