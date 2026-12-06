#!/usr/bin/env bash
# «Мозг фермы» against a scripted fake AI: tool calls run on this machine,
# a risky step waits for approval, the verifier rejects once and the task is
# fixed, the API key is sent to the AI but never shown.
set -euo pipefail
export W=$(mktemp -d /tmp/pf-brain-e2e.XXXXXX)
B=${B:-target/debug}
T=admintoken-0123456789abcdef
R=http://127.0.0.1:7794
A="Authorization: Bearer $T"
J="content-type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; tail -n 30 "$W/reg.log"; cat "$W/llm-requests.log" 2>/dev/null | tail -5; exit 1; }
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
code() { curl -s -o "$W/out" -w "%{http_code}" -H "$A" -H "$J" "$@"; }
task() { curl -sf -H "$A" $R/api/v1/brain/tasks/$1; }
wait_status() { # id status
  for i in $(seq 1 60); do task $1 | grep -q "\"status\":\"$2\"" && return 0; sleep 0.5; done
  task $1 | head -c 1500; echo; fail "task should reach $2"; }

mkdir -p "$W/work"; echo "k3s-token" > "$W/node-token"
python3 lab/e2e/fake-llm.py 7795 & sleep 0.5
cat > "$W/reg.toml" <<CFG
listen = "127.0.0.1:7794"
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
[brain]
runner = ["bash", "-c"]
command_timeout_secs = 30
[[brain.mcp]]
name = "hexfake"
command = ["python3", "lab/e2e/fake-mcp.py"]
approve = true
CFG
$B/pf-registry -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.3; done

echo "== 1. settings: the key is kept, never shown"
[ "$(code -X POST -d '{"goal":"x"}' $R/api/v1/brain/tasks)" = 409 ] || fail "no task without a key"
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7795","api_key":"sk-test","policy":"bogus"}' $R/api/v1/brain/settings)" = 400 ] || fail "bad policy"
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7795","api_key":"sk-test"}' $R/api/v1/brain/settings)" = 204 ] || fail "save settings"
code $R/api/v1/brain >/dev/null
grep -q '"key_set":true' "$W/out" || fail "key should be set"
grep -q "sk-test" "$W/out" && fail "the API key must never be returned"
grep -q '"planner_model":"deepseek-flash"' "$W/out" || fail "DeepSeek flash is the default planner"
pass "API key stored and hidden; DeepSeek defaults"

echo "== 2. task: commands run here, risky step waits for the owner"
[ "$(code -X POST -d '{"goal":"Создай файл hello.txt"}' $R/api/v1/brain/tasks)" = 200 ] || fail "start task"
ID=$(python3 -c "import json;print(json.load(open('$W/out'))['id'])")
wait_status $ID waiting_approval
grep -q hello "$W/work/hello.txt" || fail "first command should have run"
task $ID | grep -q "mass file deletion" || fail "approval reason shown"
[ -e "$W/work/notes.md" ] && fail "calls after a risky one wait too"
pass "safe command ran; 'rm -rf' waits for approval"

echo "== 3. approve -> verifier rejects once -> fixed -> done"
[ "$(code -X POST -d '{"allow":true}' $R/api/v1/brain/tasks/$ID/approve)" = 204 ] || fail "approve"
wait_status $ID done
[ -e "$W/work/notes.md" ] || fail "write_file should have run after approval"
grep -q fixed "$W/work/fixed.txt" || fail "the fix after the verifier's rejection should have run"
task $ID | python3 -c "
import json,sys; t=json.load(sys.stdin)
v=[s for s in t['steps'] if s['kind']=='verdict']
assert len(v)==2 and v[0]['detail']=='verification failed' and v[1]['detail']=='verification passed', v
assert t['summary']=='Создал hello.txt и fixed.txt', t['summary']
assert t['tokens_in']>0 and t['messages']==[], 'tokens counted, conversation not exposed'
" || fail "verdicts and summary"
grep -q '"model": "deepseek-v4-pro"' "$W/llm-requests.log" || fail "external verifier uses deepseek-v4-pro"
pass "approved, verifier rejected once, worker fixed it, verifier passed"

echo "== 4. deny and cancel"
[ "$(code -X POST -d '{"goal":"ещё раз"}' $R/api/v1/brain/tasks)" = 200 ] || fail "second task"
ID2=$(python3 -c "import json;print(json.load(open('$W/out'))['id'])")
# The fake AI continues the script from where the conversation is: wait for any stop.
for i in $(seq 1 60); do task $ID2 | grep -q '"status":"\(waiting_approval\|done\)"' && break; sleep 0.5; done
if task $ID2 | grep -q waiting_approval; then
  [ "$(code -X POST -d '{"allow":false}' $R/api/v1/brain/tasks/$ID2/approve)" = 204 ] || fail "deny"
  for i in $(seq 1 60); do task $ID2 | grep -q "denied by the owner" && break; sleep 0.5; done
  task $ID2 | grep -q "denied by the owner" || fail "denied step recorded"
fi
[ "$(code -X POST $R/api/v1/brain/tasks/$ID2/cancel)" = 204 ] || fail "cancel"
pass "denied step recorded; task can be cancelled"
echo "== 5. tools of an MCP server (HexStrike stand-in) and work on another node"
$B/pf-agent --registry $R --machine-id brain-node-1 --state-dir "$W/agent" --dry-run > "$W/agent.log" 2>&1 &
for i in $(seq 1 40); do curl -sf -H "$A" $R/api/v1/nodes | grep -q '"status":"active"' && break; sleep 0.5; done
[ "$(code -X POST -d '{"goal":"MCP: просканируй 127.0.0.1 и отметь на узле"}' $R/api/v1/brain/tasks)" = 200 ] || fail "MCP task"
ID3=$(python3 -c "import json;print(json.load(open('$W/out'))['id'])")
wait_status $ID3 waiting_approval
task $ID3 | grep -q "external tool hexfake: nmap_scan" || fail "MCP call needs approval"
task $ID3 | grep -q "nuclei_scan" && fail "the tool list was filtered to nmap"
task $ID3 | grep -q "nmap_scan(target)" || fail "tool list shown"
[ "$(code -X POST -d '{"allow":true}' $R/api/v1/brain/tasks/$ID3/approve)" = 204 ] || fail "approve MCP call"
wait_status $ID3 done
grep -q '"target": "127.0.0.1"' "$W/mcp.log" || fail "the MCP tool should have been called"
task $ID3 | grep -q "22/tcp open ssh" || fail "MCP output recorded"
grep -q on-node "$W/work/node.txt" || fail "command for the node should have run (dry-run: locally)"
task $ID3 | grep -q '\[pf-' || fail "step shows the node it ran on"
pass "MCP tools listed and called after approval; command ran on a named node"
echo "ALL BRAIN CHECKS PASSED"
