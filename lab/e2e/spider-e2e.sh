#!/usr/bin/env bash
# "Spider" mode: several AI providers with fallback, several chat windows at
# once (panel chat, OpenAI-compatible API for Open WebUI & co, Telegram) and a
# personal-computer brain (standalone) that hands work to a farm's brain.
set -euo pipefail
export W=$(mktemp -d /tmp/pf-spider-e2e.XXXXXX)
B=${B:-target/debug}
T=admintoken-0123456789abcdef
R=http://127.0.0.1:7804   # the farm
P=http://127.0.0.1:7806   # a personal computer (standalone)
A="Authorization: Bearer $T"
J="content-type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; tail -n 20 "$W/reg.log"; tail -n 10 "$W/pc.log" 2>/dev/null; tail -n 5 "$W/tg.log" 2>/dev/null; exit 1; }
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
code() { curl -s -o "$W/out" -w "%{http_code}" -H "$A" -H "$J" "$@"; }
task() { curl -sf -H "$A" $1/api/v1/brain/tasks/$2; }
wait_status() { # base id status
  for i in $(seq 1 60); do task $1 $2 | grep -q "\"status\":\"$3\"" && return 0; sleep 0.5; done
  task $1 $2 | head -c 1500; echo; fail "task should reach $3"; }
jget() { python3 -c "import json,sys;d=json.load(open('$W/out'));print(eval(sys.argv[1]))" "$1"; }
ntasks() { curl -sf -H "$A" $1/api/v1/brain | python3 -c "import json,sys;print(len(json.load(sys.stdin)['tasks']))"; }

mkdir -p "$W/work"; echo "k3s-token" > "$W/node-token"
# The browser step needs Playwright with Chromium (CI installs it; skipped otherwise).
if python3 -c "import playwright" 2>/dev/null; then BROWSER_CMD="[\"python3\", \"$PWD/deploy/pf-browser.py\"]"; export PF_BROWSER_DIR="$W/browser"; fi
cat > "$W/form.html" <<'HTML'
<html><head><title>Shop</title></head><body><h1>Shop</h1><input id="q"><button onclick="document.getElementById('out').textContent='Thanks '+document.getElementById('q').value">Go</button><p id="out"></p></body></html>
HTML
(cd "$W" && python3 -m http.server 7808 --bind 127.0.0.1 >/dev/null 2>&1) &
python3 lab/e2e/fake-llm.py 7805 & python3 lab/e2e/fake-telegram.py 7807 & python3 lab/e2e/fake-mcp-http.py 7809 & sleep 0.5
cat > "$W/reg.toml" <<CFG
listen = "127.0.0.1:7804"
db_path = "$W/reg.db"
admin_token = "$T"
[k3s]
server_url = "https://127.0.0.1:6443"
token_file = "$W/node-token"
[orchestrator]
kubectl = ["false"]
data_root = "$W/data"
[tls]
enabled = false
[brain]
runner = ["bash", "-c"]
command_timeout_secs = 30
browser = ${BROWSER_CMD:-[]}
CFG
# A personal computer: no farm, no k3s section at all.
cat > "$W/pc.toml" <<CFG
listen = "127.0.0.1:7806"
db_path = "$W/pc.db"
admin_token = "$T"
standalone = true
[tls]
enabled = false
[brain]
runner = ["bash", "-c"]
command_timeout_secs = 30
CFG
$B/pf-registry -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
$B/pf-registry -c "$W/pc.toml" > "$W/pc.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && curl -sf $P/healthz >/dev/null && break; sleep 0.3; done

echo "== 1. several AI providers: a dead one first, the next takes over"
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7805","api_key":"sk-test","providers":[{"name":"dead","base_url":"http://127.0.0.1:9","api_key":"k"}],"planner_chain":["nope/x"]}' $R/api/v1/brain/settings)" = 400 ] || fail "unknown provider in a chain is refused"
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7805","api_key":"sk-test","providers":[{"name":"dead","base_url":"http://127.0.0.1:9","api_key":"dead-secret"}],"planner_chain":["dead/x","main/deepseek-flash"]}' $R/api/v1/brain/settings)" = 204 ] || fail "save providers"
code $R/api/v1/brain >/dev/null
grep -q dead-secret "$W/out" && fail "provider keys are never returned"
# Saving again with the masked key keeps it.
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7805","providers":[{"name":"dead","base_url":"http://127.0.0.1:9","api_key":"•"}],"planner_chain":["dead/x","main/deepseek-flash"]}' $R/api/v1/brain/settings)" = 204 ] || fail "save again"
[ "$(code -X POST -d '{"goal":"CHAT: how much is 2+2?"}' $R/api/v1/brain/tasks)" = 200 ] || fail "start chat"
ID=$(jget "d['id']")
wait_status $R $ID done
task $R $ID | grep -q '"detail":"Answer: 4"' || fail "plain answer is the reply"
task $R $ID | grep -q '"kind":"verdict"' && fail "a plain answer is not sent to the verifier"
grep -q "AI provider failed, trying the next" "$W/reg.log" || fail "fallback logged"
pass "dead provider skipped, next one answered; plain question answered without tools or verifier"
# /ai test: each AI asked once; errors in plain words; a key without a workspace gets one.
[ "$(code -X POST -d '{"text":"/ai test"}' $R/api/v1/console)" = 200 ] && grep -q "dead/x" "$W/out" && grep -q "✅ main/deepseek-flash" "$W/out" || fail "/ai test goes down the chain: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/ai claude http://127.0.0.1:7805 sk-noworkspace Claude sonnet"}' $R/api/v1/console)" = 200 ] && grep -q "не имя модели\|not a model name" "$W/out" || fail "a model name with spaces is refused: $(cat $W/out)"
code -X POST -d '{"text":"/ai claude http://127.0.0.1:7805 sk-noworkspace claude-x"}' $R/api/v1/console >/dev/null
[ "$(code -X POST -d '{"text":"/ai test claude"}' $R/api/v1/console)" = 200 ] && grep -q "❌ claude/claude-x" "$W/out" && grep -q "wrkspc_" "$W/out" || fail "the workspace error explained: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/ai workspace claude wrkspc_01Test"}' $R/api/v1/console)" = 200 ] && [ "$(code -X POST -d '{"text":"/ai test claude"}' $R/api/v1/console)" = 200 ] && grep -q "✅ claude/claude-x" "$W/out" || fail "with the workspace it answers: $(cat $W/out)"
code $R/api/v1/brain >/dev/null; S=$(python3 -c "import json;d=json.load(open('$W/out'))['settings'];d['providers']=[p for p in d['providers']];print(json.dumps(d))")
[ "$(code -X PUT -d "$S" $R/api/v1/brain/settings)" = 204 ] && [ "$(code -X POST -d '{"text":"/ai test claude"}' $R/api/v1/console)" = 200 ] && grep -q "✅ claude/claude-x" "$W/out" || fail "a save from the panel keeps the workspace: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/ai anthropic http://127.0.0.1:7805 sk-test Opus"}' $R/api/v1/console)" = 200 ] && [ "$(code -X POST -d '{"text":"/ai anthropic http://127.0.0.1:7805 sk-test Claude sonnet"}' $R/api/v1/console)" = 200 ] || fail "anthropic twice: $(cat $W/out)"
code $R/api/v1/brain >/dev/null; python3 -c "
import json; c=json.load(open('$W/out'))['settings']['planner_chain']; a=[x for x in c if x.startswith('anthropic/')]
assert a==['anthropic/claude-sonnet-5-5'], c" || fail "Opus then Claude sonnet: one real model, the old one replaced: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/ai status"}' $R/api/v1/console)" = 200 ] && grep -q "anthropic/claude-sonnet-5-5" "$W/out" && grep -q "• claude" "$W/out" || fail "/ai status: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/ai remove anthropic/sonnet"}' $R/api/v1/console)" = 200 ] && grep -q "🗑 anthropic/claude-sonnet-5-5" "$W/out" || fail "/ai remove one model: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/ai remove claude"}' $R/api/v1/console)" = 200 ] && [ "$(code -X POST -d '{"text":"/ai status"}' $R/api/v1/console)" = 200 ] && ! grep -q "• claude" "$W/out" || fail "/ai remove a whole AI: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/ai help"}' $R/api/v1/console)" = 200 ] && grep -q "/ai remove" "$W/out" || fail "/ai help"
[ "$(code -X POST -d '{"text":"/voice"}' $R/api/v1/console)" = 200 ] && grep -q "/voice groq" "$W/out" || fail "/voice explains: $(cat $W/out)"
pass "/ai test: down the chain, errors explained, a key without a workspace works once the workspace is given"

if python3 -c "import playwright" 2>/dev/null; then python3 lab/e2e/panel-smoke.py "$R/" "$T" || fail "the panel in a real browser"; else echo "SKIP  panel in a browser (no Playwright)"; fi
echo "== 2. the panel chat: a follow-up in the same conversation"
[ "$(code -X POST -d '{"text":"FOLLOW: now make a file"}' $R/api/v1/brain/tasks/$ID/message)" = 204 ] || fail "follow-up"
wait_status $R $ID done
grep -q follow "$W/work/follow.txt" || fail "follow-up action ran"
task $R $ID | python3 -c "
import json,sys; t=json.load(sys.stdin); k=[s['kind'] for s in t['steps']]
assert k.count('user')==2 and k.count('answer')==2 and 'verdict' in k, k" || fail "conversation steps"
[ "$(code -X POST -d '{"text":"again"}' $R/api/v1/brain/tasks/nope/message)" = 404 ] || fail "unknown task"
pass "follow-up continued the same task; action verified"

echo "== 3. OpenAI-compatible API for chat apps (Open WebUI, LibreChat, Chatbox)"
[ "$(code -X POST -d '{"name":"webui"}' $R/api/v1/chat/keys)" = 200 ] || fail "create key"
K=$(jget "d['key']")
[ "$(code -X POST -d '{"name":"webui"}' $R/api/v1/chat/keys)" = 409 ] || fail "duplicate key name"
code $R/api/v1/chat/keys >/dev/null; grep -q "$K" "$W/out" && fail "keys are shown once only"
KA="Authorization: Bearer $K"
curl -sf -H "$KA" $R/v1/models | grep -q '"pentaframe"' || fail "models list"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H 'Authorization: Bearer pfk_wrong' $R/v1/models)" = 401 ] || fail "wrong key refused"
N0=$(ntasks $R)
curl -sf -H "$KA" -H "$J" -d '{"model":"pentaframe","messages":[{"role":"user","content":"### Task:\nGenerate a concise title for the chat"}]}' $R/v1/chat/completions | grep -q "Spider title" || fail "side request answered directly"
[ "$(ntasks $R)" = "$N0" ] || fail "side requests make no tasks"
H1='{"role":"user","content":"CHAT: what is 2+2?"}'
curl -sf -H "$KA" -H "$J" -d "{\"model\":\"pentaframe\",\"messages\":[$H1]}" $R/v1/chat/completions > "$W/c1"
grep -q '"content":"Answer: 4"' "$W/c1" || fail "chat completion answer"
H2="$H1,{\"role\":\"assistant\",\"content\":\"Answer: 4\"},{\"role\":\"user\",\"content\":[{\"type\":\"text\",\"text\":\"RISKY: clean up\"}]}"
curl -sf -H "$KA" -H "$J" -d "{\"model\":\"pentaframe\",\"messages\":[$H2]}" $R/v1/chat/completions > "$W/c2"
grep -q "approval" "$W/c2" || fail "risky step asks for approval in the chat"
[ "$(ntasks $R)" = "$((N0+1))" ] || fail "the same conversation keeps one task"
H3="$H2,{\"role\":\"assistant\",\"content\":\"...\"},{\"role\":\"user\",\"content\":\"yes\"}"
curl -sfN -H "$KA" -H "$J" -d "{\"model\":\"pentaframe\",\"stream\":true,\"messages\":[$H3]}" $R/v1/chat/completions > "$W/c3"
grep -q "chat.completion.chunk" "$W/c3" && grep -q "risky done" "$W/c3" && grep -q "data: \[DONE\]" "$W/c3" || { cat "$W/c3"; fail "streamed answer"; }
grep -q "rm -rf /tmp/pf-spider-nothing" "$W/c3" || fail "progress lines streamed"
curl -sf -H "$A" $R/api/v1/brain | grep -q '"origin":"api:webui"' || fail "origin shown in the panel"
pass "chat key, models, side requests, conversation mapping, approval by 'yes', streaming"

echo "== 4. Telegram: pairing code, chat, approval buttons"
[ "$(code -X PUT -d '{"token":"bad:token","api_base":"http://127.0.0.1:7807"}' $R/api/v1/telegram)" = 502 ] || fail "token checked with getMe"
[ "$(code -X PUT -d '{"token":"123:abc","api_base":"http://127.0.0.1:7807"}' $R/api/v1/telegram)" = 200 ] || fail "set token"
grep -q pf_test_bot "$W/out" || fail "bot name returned"
code $R/api/v1/telegram >/dev/null; CODE=$(jget "d['pair_code']")
inject() { curl -sf -H "$J" -d "$1" http://127.0.0.1:7807/inject >/dev/null; }
tg_wait() { for i in $(seq 1 60); do grep -q "$1" "$W/tg.log" 2>/dev/null && return 0; sleep 0.5; done; fail "telegram: $1"; }
inject '{"message":{"chat":{"id":555},"text":"CHAT: hi"}}'
tg_wait "pairing code"
inject "{\"message\":{\"chat\":{\"id\":555},\"text\":\"/start $CODE\"}}"
tg_wait "Paired"
tg_wait "PENTAFRAME farm assistant"   # the first screen, with the button menu
inject '{"message":{"chat":{"id":555},"text":"CHAT: how much is 2+2?"}}'
tg_wait "Answer: 4"
inject '{"message":{"chat":{"id":555},"text":"RISKY: clean up"}}'
tg_wait 'callback_data": "y:'
TID=$(grep 'callback_data": "y:' "$W/tg.log" | tail -1 | python3 -c "import json,sys;print(json.loads(sys.stdin.read())['reply_markup']['inline_keyboard'][0][0]['callback_data'][2:])")
inject '{"message":{"chat":{"id":777},"text":"RISKY: from a stranger"}}'
# Allowing a risky step from Telegram needs two-factor sign-in (off here): refused; Deny works.
inject "{\"callback_query\":{\"id\":\"q1\",\"data\":\"y:$TID\",\"message\":{\"chat\":{\"id\":555}}}}"
tg_wait "need two-factor sign-in"
task $R $TID | grep -q '"status":"waiting_approval"' || fail "not allowed without 2FA"
inject "{\"callback_query\":{\"id\":\"q1b\",\"data\":\"n:$TID\",\"message\":{\"chat\":{\"id\":555}}}}"
tg_wait '"text": "⛔"'

# The menu and the panel's settings from the chat; a message with a key is deleted.
tg_wait '"method": "setMyCommands"'
inject '{"message":{"chat":{"id":555},"message_id":41,"text":"/ai openrouter sk-or-secret123"}}'
tg_wait 'AI \\"openrouter\\" connected'
tg_wait '"message_id": 41'
inject '{"message":{"chat":{"id":555},"text":"/ais"}}'
tg_wait 'openrouter: https://openrouter.ai/api/v1'
grep -q "sk-or-secret123" "$W/tg.log" && fail "the key is never echoed back"
inject '{"message":{"chat":{"id":555},"message_id":42,"text":"/mcp gh https://example.org/mcp bearer=tok123 noask"}}'
tg_wait 'Tool \\"gh\\" connected'
code $R/api/v1/brain >/dev/null; grep -q '"name":"gh"' "$W/out" || fail "MCP tool added from Telegram"
inject '{"message":{"chat":{"id":555},"text":"/menu"}}'
tg_wait '"callback_data": "m:status"'
inject '{"callback_query":{"id":"q2","data":"m:status","message":{"chat":{"id":555}}}}'
tg_wait 'Nodes up'
# Step by step: /mcp asks name, address, token, ask-or-not; the token message is deleted.
inject '{"message":{"chat":{"id":555},"text":"/mcp"}}'
tg_wait "Pick a ready one"
inject '{"callback_query":{"id":"q5","data":"w:muapi","message":{"chat":{"id":555}}}}'
tg_wait "Send the key for MuAPI"
inject '{"message":{"chat":{"id":555},"message_id":43,"text":"tok-muapi-777"}}'
tg_wait '"message_id": 43'
tg_wait '"callback_data": "w:noask"'
inject '{"callback_query":{"id":"q4","data":"w:noask","message":{"chat":{"id":555}}}}'
tg_wait 'Tool \\"muapi\\" connected'
code $R/api/v1/brain >/dev/null; grep -q '"name":"muapi"' "$W/out" || fail "MCP tool added step by step"
grep -q "tok-muapi-777" "$W/tg.log" && fail "the token is never echoed back"
grep -q '"url":"https://api.muapi.ai/mcp"' "$W/out" || fail "the ready MuAPI address was used"
inject '{"message":{"chat":{"id":555},"text":"/lang ru"}}'
tg_wait "Язык: русский"
inject '{"message":{"chat":{"id":555},"text":"/delmcp muapi"}}'
tg_wait "Убрано"
inject '{"message":{"chat":{"id":555},"text":"/lang en"}}'
tg_wait "Language: English"
inject '{"message":{"chat":{"id":555},"text":"/delai openrouter"}}'
inject '{"message":{"chat":{"id":555},"text":"/delmcp gh"}}'
tg_wait 'Removed'
code $R/api/v1/telegram >/dev/null; grep -q '"chats":\[555\]' "$W/out" || fail "only the paired chat"
[ "$(code -X DELETE $R/api/v1/telegram/chats/555)" = 204 ] || fail "unpair"
pass "paired with the code; answers, approval buttons (allow needs 2FA); strangers ignored; command menu, AI and MCP set up from the chat"

echo "== 5. a personal computer (standalone) hands work to the farm"
curl -sf $P/api/v1/auth | grep -q '"standalone":true' || fail "standalone mode reported"
[ "$(code -X PUT -d "{\"base_url\":\"http://127.0.0.1:7805\",\"api_key\":\"sk-test\",\"farms\":[{\"name\":\"home\",\"url\":\"$R\",\"token\":\"$T\"}]}" $P/api/v1/brain/settings)" = 204 ] || fail "PC brain settings"
code $P/api/v1/brain >/dev/null; grep -q "$T" "$W/out" && fail "farm token hidden"
[ "$(code -X POST -d '{"goal":"DELEGATE: ask the farm"}' $P/api/v1/brain/tasks)" = 200 ] || fail "PC task"
PID=$(jget "d['id']")
wait_status $P $PID done
task $P $PID | grep -q "delegated: home task" || fail "the farm's report came back"
task $P $PID | grep -q "Answer: 4" || fail "the farm's answer is in the report"
curl -sf -H "$A" $R/api/v1/brain | grep -q "CHAT: from the spider" || fail "the farm ran the sub-task"
pass "standalone brain started without k3s; farm_task delegated to the farm's brain"

echo "== 6. a chat key instead of the admin token (works with 2FA on the farm)"
[ "$(code -X POST -d '{"name":"pc-agent"}' $R/api/v1/chat/keys)" = 200 ] || fail "key for the PC"
FK=$(jget "d['key']")
[ "$(code -X PUT -d "{\"base_url\":\"http://127.0.0.1:7805\",\"farms\":[{\"name\":\"home\",\"url\":\"$R\",\"token\":\"$FK\"}]}" $P/api/v1/brain/settings)" = 204 ] || fail "PC farm with a key"
[ "$(code -X POST -d '{"goal":"DELEGATE: again"}' $P/api/v1/brain/tasks)" = 200 ] || fail "PC task 2"
PID2=$(jget "d['id']")
wait_status $P $PID2 done
task $P $PID2 | grep -q "delegated: home task" || fail "delegated with a chat key"
curl -sf -H "$A" $R/api/v1/brain | grep -q '"origin":"api:pc-agent"' || fail "farm task made by the key"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $K" $R/api/v1/brain/tasks/$(curl -sf -H "$A" $R/api/v1/brain | python3 -c "import json,sys;print([t['id'] for t in json.load(sys.stdin)['tasks'] if t['origin']=='api:pc-agent'][0])"))" = 404 ] || fail "another key cannot read it"
pass "a chat key starts and reads only its own tasks"

echo "== 6b. files go to the farm with the task and the results come back"
mkdir -p "$W/pcfiles"; echo "hello farm" > "$W/pcfiles/input.txt"; head -c 5000000 /dev/urandom > "$W/pcfiles/big.bin"
[ "$(code -X POST -d "{\"goal\":\"FILES: $W/pcfiles\"}" $P/api/v1/brain/tasks)" = 200 ] || fail "files task"
FID=$(jget "d['id']"); wait_status $P $FID done
OUTF=$(task $P $FID | python3 -c "import json,sys,re;t=json.load(sys.stdin);print(re.search(r'now on this computer: (\S+result.txt)', t['summary']).group(1))") || { task $P $FID | head -c 2000; fail "result path in the report"; }
grep -qx "HELLO FARM" "$OUTF" || fail "converted file came back"
grep -qx 5000000 "$(dirname "$OUTF")/size.txt" || fail "a 5 MB file arrived whole"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "$A" -X PUT --data-binary x "$R/api/v1/brain/files/../../etc/x")" != 200 ] || fail "path escape refused"
pass "inputs uploaded with the task, results downloaded back"

echo "== 7. memory between conversations"
[ "$(code -X POST -d '{"goal":"REMEMBER: my editor"}' $R/api/v1/brain/tasks)" = 200 ] || fail "remember task"
wait_status $R $(jget "d['id']") done
code $R/api/v1/brain >/dev/null; grep -q "favourite editor is Helix" "$W/out" || fail "fact stored"
[ "$(code -X POST -d '{"goal":"RECALL: what editor?"}' $R/api/v1/brain/tasks)" = 200 ] || fail "recall task"
RID=$(jget "d['id']"); wait_status $R $RID done
task $R $RID | grep -q "You like Helix" || fail "the next conversation knows it"
pass "remembered in one conversation, known in the next"

echo "== 8. scheduled task -> answer in Telegram"
HM=$(date -u +%H:%M)
[ "$(code -X PUT -d "{\"base_url\":\"http://127.0.0.1:7805\",\"tz_offset_min\":0,\"schedules\":[{\"at\":\"$HM\",\"goal\":\"SCHEDULED: nightly check\",\"lang\":\"en\"},{\"at\":\"\",\"every_hours\":6,\"goal\":\"SCHEDULED: every 6 h\"}]}" $R/api/v1/brain/settings)" = 204 ] || fail "save schedule"
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7805","schedules":[{"at":"25:61","goal":"x"}]}' $R/api/v1/brain/settings)" = 400 ] || fail "bad time refused"
inject "{\"message\":{\"chat\":{\"id\":556},\"text\":\"/start $(curl -sf -H "$A" $R/api/v1/telegram | python3 -c 'import json,sys;print(json.load(sys.stdin)["pair_code"])')\"}}"
tg_wait '"chat_id": 556, "text": "✅ Paired'
for i in $(seq 1 90); do grep -q "scheduled run ok" "$W/tg.log" && break; sleep 1; done
grep -q "Scheduled task: SCHEDULED: nightly check" "$W/tg.log" || fail "scheduled answer sent to Telegram"
curl -sf -H "$A" $R/api/v1/brain | grep -q '"origin":"schedule:1"' || fail "scheduled task in the panel"
[ "$(curl -sf -H "$A" $R/api/v1/brain | grep -o '"origin":"schedule:2"' | wc -l)" = 0 ] || fail "every-6-h task waits 6 h"
pass "daily schedule fired once and reported to Telegram"

echo "== 9. Telegram voice message -> speech to text -> task"
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7805","stt_url":"http://127.0.0.1:7805/v1","stt_key":"stt-secret"}' $R/api/v1/brain/settings)" = 204 ] || fail "set STT"
code $R/api/v1/brain >/dev/null; grep -q stt-secret "$W/out" && fail "STT key hidden"
inject '{"message":{"chat":{"id":556},"voice":{"file_id":"v1","duration":2}}}'
tg_wait "🎙 «CHAT: what did I say?»"
for i in $(seq 1 40); do [ "$(grep -c 'Answer: 4' "$W/tg.log")" -ge 2 ] && break; sleep 0.5; done
[ "$(grep -c 'Answer: 4' "$W/tg.log")" -ge 2 ] || fail "voice became a task and was answered"
pass "voice transcribed and answered"

echo "== 11. a remote MCP server added in the panel (Streamable HTTP, token)"
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7805","mcp":[{"name":"bad name","url":"x"}]}' $R/api/v1/brain/settings)" = 400 ] || fail "bad MCP refused"
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7805","mcp":[{"name":"cloudtools","url":"http://127.0.0.1:7809/mcp","headers":{"Authorization":"Bearer mcp-secret"},"approve":false}]}' $R/api/v1/brain/settings)" = 204 ] || fail "add MCP"
code $R/api/v1/brain >/dev/null; grep -q "mcp-secret" "$W/out" && fail "MCP token hidden"
# Saved again with the masked value: the token stays.
[ "$(code -X PUT -d '{"base_url":"http://127.0.0.1:7805","mcp":[{"name":"cloudtools","url":"http://127.0.0.1:7809/mcp","headers":{"Authorization":"•"},"approve":false}]}' $R/api/v1/brain/settings)" = 204 ] || fail "re-save MCP"
[ "$(code -X POST -d '{"goal":"MCPHTTP: draw a fox"}' $R/api/v1/brain/tasks)" = 200 ] || fail "MCP task"
MID=$(jget "d['id']"); wait_status $R $MID done
task $R $MID | grep -q "remote tool said: exit 0.nimage ok: a red fox" || { task $R $MID | head -c 1500; fail "remote MCP tool called"; }
task $R $MID | grep -q "make_image(prompt)" || fail "remote tool list"
pass "remote MCP over HTTP: token kept and hidden, tools listed and called"
code -X POST -d '{"text":"/mcps check"}' $R/api/v1/console/text >/dev/null
grep -q "cloudtools: .*make_image" "$W/out" || fail "/mcps check lists the tools: $(cat $W/out)"
pass "/mcps check: each tool server answers with its tools"
# "-v" at the end: the answer names the log to follow, and the log answers.
[ "$(code -X POST -d '{"text":"/install files -v"}' $R/api/v1/console)" = 200 ] && grep -q '"live":"app+:files"' "$W/out" || fail "-v names the log: $(cat $W/out)"
[ "$(code "$R/api/v1/console/live?what=app%2B%3Afiles&since=0")" = 200 ] && grep -q '"title":"install files"' "$W/out" || fail "the live log answers: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/status"}' $R/api/v1/console)" = 200 ] && ! grep -q '"live"' "$W/out" || fail "no log without -v"
pass "-v: a command's live log"
curl -sk -D "$W/hdr" -o /dev/null $R/ && grep -qi "^cache-control: no-cache" "$W/hdr" && grep -qi "^x-pf-version:" "$W/hdr" || fail "the panel is never cached and names its version: $(cat $W/hdr)"
pass "panel: no stale copy after an update"
[ "$(code -X POST -d '{"text":"/serial"}' $R/api/v1/console)" = 200 ] && grep -q "USB-serial" "$W/out" || fail "/serial answers: $(cat $W/out)"
[ "$(code $R/api/v1/serial)" = 200 ] || fail "the serial list for the panel: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/serial ttyUSB0; reboot"}' $R/api/v1/console)" = 200 ] && ! grep -q "picocom" "$W/out" || fail "a bad port is refused: $(cat $W/out)"
pass "/serial: lists adapters, refuses odd ports"
[ "$(code -X POST -d '{"name":"r640","host":"127.0.0.1","user":"ADMIN","password":"Secret-pw-1"}' $R/api/v1/ipmi)" = 204 ] || fail "an IPMI server is added: $(cat $W/out)"
[ "$(code $R/api/v1/ipmi)" = 200 ] && grep -q '"name":"r640"' "$W/out" && ! grep -q "Secret-pw-1" "$W/out" || fail "the IPMI list hides the password: $(cat $W/out)"
[ "$(code -X POST -d '{"name":"bad name","host":"1.2.3.4; reboot","user":"x","password":"y"}' $R/api/v1/ipmi)" = 400 ] || fail "odd IPMI input is refused"
code -X POST -d '{"text":"/ipmi add r641 127.0.0.1 ADMIN Other-pw-2"}' $R/api/v1/console >/dev/null
[ "$(code "$R/api/v1/history?limit=20")" = 200 ] && ! grep -q "Other-pw-2" "$W/out" || fail "the IPMI password stays out of the log"
[ "$(code -X DELETE $R/api/v1/ipmi/r641)" = 204 ] && [ "$(code -X DELETE $R/api/v1/ipmi/r640)" = 204 ] || fail "IPMI servers are removed"
pass "IPMI: servers added and removed, passwords never shown or logged"
# Micro-agents: a small device joins with a code, says what it can do, the farm picks it for a task.
MA="python3 $PWD/agents/micro/micro_agent.py --farm $R --state $W/micro.json"
[ "$(code -X POST $R/api/v1/micro/code)" = 200 ] || fail "a join code: $(cat $W/out)"
MC=$(python3 -c "import json; print(json.load(open('$W/out'))['code'])")
$MA --code "$MC" --name pi-kitchen --board rpi-zero --tags kitchen --every 5 --once \
  --run relay='echo switched $PF_ON' --read temperature='echo 21.5' > "$W/micro.log" 2>&1 || fail "the micro-agent joins: $(cat $W/micro.log)"
[ "$(stat -c %a $W/micro.json)" = 600 ] || fail "the device key is readable only by its owner"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "$J" -d '{"code":"'$MC'","name":"again","passport":{"caps":["x"]}}' $R/api/v1/micro/hello)" = 403 ] || fail "a join code works once"
[ "$(code $R/api/v1/micro)" = 200 ] || fail "the device list"
python3 -c "
import json; d=json.load(open('$W/out'))[0]
assert d['name']=='pi-kitchen' and d['online'] and {'relay','temperature','compute.py'} <= set(d['passport']['caps']) and d['passport']['tags']==['kitchen'], d
assert d['readings']['temperature']==21.5, d
assert any(u.startswith('relay:') for u in d['uses']), d" || fail "passport, readings and uses: $(cat $W/out)"
[ "$(code -X POST -d '{"cap":"camera"}' $R/api/v1/micro/tasks)" = 409 ] && grep -q 'no device can do' "$W/out" || fail "no device for a camera"
[ "$(code -X POST -d '{"cap":"relay","place":"garage"}' $R/api/v1/micro/tasks)" = 409 ] || fail "no relay in the garage"
[ "$(code -X POST -d '{"cap":"relay","place":"kitchen","args":{"on":true}}' $R/api/v1/micro/tasks)" = 200 ] && grep -q '"device":"pi-kitchen"' "$W/out" || fail "the farm picks the kitchen device: $(cat $W/out)"
TID=$(python3 -c "import json; print(json.load(open('$W/out'))['id'])")
$MA --once --run relay='echo switched $PF_ON' --read temperature='echo 21.5' >> "$W/micro.log" 2>&1 || fail "the device takes its task: $(cat $W/micro.log)"
[ "$(code $R/api/v1/micro/tasks/$TID)" = 200 ] && grep -q '"state":"done"' "$W/out" && grep -q 'switched true' "$W/out" || fail "the task is done with its output: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/micro"}' $R/api/v1/console)" = 200 ] && grep -q "pi-kitchen" "$W/out" && grep -q "temperature=21.5" "$W/out" || fail "/micro lists it: $(cat $W/out)"
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer pfm_wrong" -H "$J" -d '{}' $R/api/v1/micro/poll)" = 401 ] || fail "a wrong device key is refused"
[ "$(code -X DELETE $R/api/v1/micro/device/pi-kitchen)" = 204 ] || fail "the device is removed"
$MA --once >> "$W/micro.log" 2>&1 && fail "a removed device's key must stop working"
grep -q "401" "$W/micro.log" || fail "the removed device hears 401: $(tail -2 $W/micro.log)"
pass "micro-agent: joins once with a code, passport and readings shown, the farm picks it by place and capability, its key ends on removal"
# The "farm is online" email can be paused from the console too.
[ "$(code -X PUT -d '{"email":"me@example.com","smtp_host":"127.0.0.1","smtp_port":1,"smtp_user":"me@example.com","smtp_password":"x"}' $R/api/v1/remote/notify)" = 204 ] || fail "set up the email: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/options"}' $R/api/v1/console)" = 200 ] && grep -q "notify" "$W/out" || fail "/options lists the email: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/option notify off"}' $R/api/v1/console)" = 200 ] && grep -q "notify" "$W/out" || fail "/option notify off: $(cat $W/out)"
[ "$(code $R/api/v1/options)" = 200 ] && grep -q '"notify":false' "$W/out" || fail "the email is paused: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/option notify on"}' $R/api/v1/console)" = 200 ] && [ "$(code $R/api/v1/options)" = 200 ] && grep -q '"notify":true' "$W/out" || fail "and back on: $(cat $W/out)"
code -X PUT -d '{"email":"","smtp_host":"","smtp_user":""}' $R/api/v1/remote/notify >/dev/null
pass "the \"farm is online\" email: a switch in Options and /option notify on|off"
# Modules: the core always on, the rest switched in Options → Modules.
[ "$(code $R/api/v1/modules)" = 200 ] && grep -q '"key":"vault"' "$W/out" && grep -q '"on":true' "$W/out" || fail "modules listed, all on for this farm: $(cat $W/out)"
[ "$(code -X PUT -d '{"module":"vault","on":false}' $R/api/v1/modules)" = 204 ] || fail "vault module off: $(cat $W/out)"
[ "$(code $R/api/v1/vault)" = 404 ] && grep -q "module is off" "$W/out" || fail "a module that is off answers 404: $(cat $W/out)"
[ "$(code $R/api/v1/nodes)" = 200 ] || fail "the core stays"
[ "$(code -X PUT -d '{"module":"devices","on":false}' $R/api/v1/modules)" = 204 ] && [ "$(code -X POST -d '{"text":"/micro"}' $R/api/v1/console)" = 200 ] && grep -q "выключен\|is off" "$W/out" || fail "its commands say so: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/module all on"}' $R/api/v1/console)" = 200 ] && [ "$(code $R/api/v1/vault)" = 200 ] || fail "/module all on brings everything back: $(cat $W/out)"
[ "$(code -X PUT -d '{"module":"nope","on":true}' $R/api/v1/modules)" = 400 ] || fail "an unknown module"
pass "modules: one switched off leaves its API and commands, the core stays, /module all on brings them back"
# Telegram and the console carry every switch of the panel, with buttons.
[ "$(code -X POST -d '{"text":"/modules"}' $R/api/v1/console)" = 200 ] && grep -q 'm:module engines off' "$W/out" && grep -q 'm:module team off' "$W/out" || fail "/modules has a button per module: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/engines"}' $R/api/v1/console)" = 200 ] && grep -q 'm:engine switch gateway on' "$W/out" || fail "/engines has the switches: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/engine switch gateway on"}' $R/api/v1/console)" = 200 ] && [ "$(code $R/api/v1/engines)" = 200 ] && grep -q '"gateway":true' "$W/out" || fail "/engine switch gateway on: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/engine switch public_swarm on"}' $R/api/v1/console)" = 200 ] && [ "$(code $R/api/v1/engines)" = 200 ] && grep -q '"public_swarm":false' "$W/out" || fail "a later stage stays off from Telegram too"
code -X POST -d '{"text":"/engine switch gateway off"}' $R/api/v1/console >/dev/null
[ "$(code -X POST -d '{"text":"/options"}' $R/api/v1/console)" = 200 ] && grep -q 'm:option alerts off' "$W/out" && grep -q 'm:option auto_failover off' "$W/out" && grep -q 'm:option laptop_power off' "$W/out" && grep -q 'm:option auto_packages off' "$W/out" || fail "/options has every automatic action: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/option alerts off"}' $R/api/v1/console)" = 200 ] && [ "$(code $R/api/v1/options)" = 200 ] && grep -q '"alerts":false' "$W/out" || fail "/option alerts off: $(cat $W/out)"
code -X POST -d '{"text":"/option alerts on"}' $R/api/v1/console >/dev/null
[ "$(code -X POST -d '{"text":"/invites"}' $R/api/v1/console)" = 200 ] && grep -q 'm:invite new viewer 24' "$W/out" || fail "/invites: $(cat $W/out)"
[ "$(code -X PUT -d '{"module":"team","on":false}' $R/api/v1/modules)" = 204 ] && [ "$(code $R/api/v1/invites)" = 404 ] && [ "$(code -X POST -d '{"text":"/invites"}' $R/api/v1/console)" = 200 ] && grep -q "выключен\|is off" "$W/out" || fail "invitations belong to the Team module: $(cat $W/out)"
code -X PUT -d '{"module":"team","on":true}' $R/api/v1/modules >/dev/null
pass "Telegram and the console: /modules, /engines, /options, /invites with a button for every switch; a module off takes its commands away"
# The common pool: a small Linux device computes its share of a job.
[ "$(code -X POST $R/api/v1/micro/code)" = 200 ] || fail "a code for the pool device"
MC=$(python3 -c "import json; print(json.load(open('$W/out'))['code'])")
python3 agents/micro/micro_agent.py --farm $R --state $W/py1.json --code "$MC" --name py-1 --every 2 > "$W/py1.log" 2>&1 &
PY1=$!
[ "$(code -X POST -d '{"lang":"py","code":"def f(x): return x * x","range":"1-2000","chunk":100,"reduce":"sum","on":"devices"}' $R/api/v1/pool)" = 200 ] || fail "a pool job: $(cat $W/out)"
PJ=$(python3 -c "import json; print(json.load(open('$W/out'))['id'])")
for i in $(seq 1 120); do code $R/api/v1/pool/$PJ >/dev/null; grep -q '"finished":[0-9]' "$W/out" && break; sleep 0.5; done
python3 -c "
import json; s=json.load(open('$W/out'))
assert s['result']==2668667000 and s['done']==20 and s['failed']==0, s
assert '📟 py-1' in s['workers'], s['workers']" || fail "the pool job sums squares 1..2000 on the device: $(head -c 600 $W/out) $(tail -3 $W/py1.log)"
[ "$(code -X POST -d '{"lang":"py","code":"print(1)","range":"1-5"}' $R/api/v1/pool)" = 400 ] || fail "Python without f is refused"
# A part that does not fit its time limit comes back in pieces: the result is still right.
[ "$(code -X POST -d '{"lang":"py","code":"import time\ndef f(x):\n    time.sleep(0.4)\n    return x","range":"1-15","chunk":15,"reduce":"sum","on":"devices","part_secs":2}' $R/api/v1/pool)" = 200 ] || fail "a slow pool job: $(cat $W/out)"
PJ2=$(python3 -c "import json; print(json.load(open('$W/out'))['id'])")
for i in $(seq 1 120); do code $R/api/v1/pool/$PJ2 >/dev/null; grep -q '"finished":[0-9]' "$W/out" && break; sleep 0.5; done
python3 -c "
import json; s=json.load(open('$W/out'))
assert s['result']==120 and s['failed']==0 and not s['partial'] and s['done']>=3 and s['computed']==15, s" || fail "a slow function: parts return what they managed, the sum is right: $(head -c 800 $W/out)"
# A list bigger than a part may send back: whole and in order, the full list apart.
[ "$(code -X POST -d '{"lang":"py","code":"def f(x): return \"v%09d\" % x","range":"1-20000","on":"devices"}' $R/api/v1/pool)" = 200 ] || fail "a long list job: $(cat $W/out)"
PJ3=$(python3 -c "import json; print(json.load(open('$W/out'))['id'])")
for i in $(seq 1 240); do code $R/api/v1/pool/$PJ3 >/dev/null; grep -q '"finished":[0-9]' "$W/out" && break; sleep 0.5; done
python3 -c "
import json; s=json.load(open('$W/out'))
assert s['failed']==0 and s['result']['total']==20000 and len(s['result']['first_10000'])==10000, {k: s[k] for k in ('done','failed','computed')}" || fail "a 240 KB list comes back whole: $(head -c 600 $W/out)"
[ "$(code $R/api/v1/pool/$PJ3/result)" = 200 ] && python3 -c "
import json; r=json.load(open('$W/out'))['result']
assert len(r)==20000 and all(v=='v%09d' % (i+1) for i, v in enumerate(r))" || fail "the full list, in order: $(head -c 300 $W/out)"
[ "$(code -X POST -d '{"text":"/pool"}' $R/api/v1/console)" = 200 ] && grep -q "py-1\|$PJ" "$W/out" || fail "/pool lists it: $(cat $W/out)"
kill $PY1 2>/dev/null; code -X DELETE $R/api/v1/micro/device/py-1 >/dev/null
# Readings over time, an alarm by threshold, and the farm's voice.
echo 22 > "$W/temp"
[ "$(code -X POST $R/api/v1/micro/code)" = 200 ] || fail "a code for the sensor"
MC=$(python3 -c "import json; print(json.load(open('$W/out'))['code'])")
python3 agents/micro/micro_agent.py --farm $R --state $W/t1.json --code "$MC" --name t-1 --every 1 --no-compute --read "temperature=cat $W/temp" --run "say=echo \"\$PF_TEXT\" >> $W/said" > "$W/t1.log" 2>&1 &
T1=$!
[ "$(code -X POST -d '{"text":"/micro alarm temperature >30 t-1 say"}' $R/api/v1/console)" = 200 ] && grep -q "🚨" "$W/out" || fail "an alarm added: $(cat $W/out)"
for i in $(seq 1 30); do code "$R/api/v1/micro/history?device=t-1&key=temperature" >/dev/null; grep -q '22' "$W/out" && break; sleep 0.5; done
grep -q '\[[0-9]*,22' "$W/out" || fail "the reading is kept for the chart: $(cat $W/out)"
echo 35 > "$W/temp"
for i in $(seq 1 30); do grep -q "temperature = 35" "$W/said" 2>/dev/null && break; sleep 0.5; done
grep -q "🚨 t-1: temperature = 35" "$W/reg.log" && grep -q "temperature = 35" "$W/said" || fail "over the threshold: an alert, and the device says it: $(tail -3 $W/reg.log) $(cat $W/said 2>/dev/null) $(tail -3 $W/t1.log)"
[ "$(code $R/api/v1/micro/alarms)" = 200 ] && grep -q '"firing":\[\[0,"t-1"\]\]' "$W/out" || fail "the alarm is shown as firing: $(cat $W/out)"
echo 21 > "$W/temp"
for i in $(seq 1 30); do grep -q "back to normal" "$W/reg.log" && break; sleep 0.5; done
grep -q "t-1: temperature = 21, back to normal" "$W/reg.log" || fail "back to normal is announced"
[ "$(code -X POST -d '{"text":"/micro chart t-1 temperature"}' $R/api/v1/console)" = 200 ] && grep -q "📈 t-1 temperature" "$W/out" || fail "/micro chart: $(cat $W/out)"
[ "$(code -X POST -d '{"text":"/micro alarm rm 0"}' $R/api/v1/console)" = 200 ] && [ "$(code $R/api/v1/micro/alarms)" = 200 ] && grep -q '"alarms":\[\]' "$W/out" || fail "alarm removed: $(cat $W/out)"
kill $T1 2>/dev/null; code -X DELETE $R/api/v1/micro/device/t-1 >/dev/null
pass "readings over time: a chart, an alarm over 30 (Telegram, email and the device's voice), back to normal"
pass "common pool: a small device takes chunks, the farm sums them (2668667000), who did what is shown; slow parts return in pieces, a 240 KB list comes back whole and in order"
# Any device with a browser: the browser agent page.
curl -s $R/m > "$W/m.html"; grep -q "XMLHttpRequest" "$W/m.html" && grep -q "/api/v1/micro/hello" "$W/m.html" || fail "the browser agent page is served"
if python3 -c "import playwright" 2>/dev/null; then
  python3 lab/e2e/browser-agent.py $R "$T" > "$W/ba.log" 2>&1 || fail "the browser agent in Chromium: $(tail -5 $W/ba.log)"
  pass "browser agent in a real browser: joins, shows a text, computes in a Worker"
fi
# OT only with the owner's consent.
[ "$(code -X POST -d '{"cap":"modbus"}' $R/api/v1/micro/tasks)" = 409 ] && grep -q "consent" "$W/out" || fail "no OT task without consent: $(cat $W/out)"
[ "$(code -X POST -d '{"allow":true,"confirm":"please"}' $R/api/v1/ot)" = 412 ] || fail "OT consent needs the exact phrase"
[ "$(code -X POST -d '{"text":"/ot"}' $R/api/v1/console)" = 200 ] && grep -q "OT" "$W/out" || fail "/ot explains: $(cat $W/out)"
[ "$(code -X POST -d '{"allow":true,"confirm":"РАЗРЕШАЮ OT"}' $R/api/v1/ot)" = 204 ] || fail "OT consent: $(cat $W/out)"
[ "$(code $R/api/v1/ot)" = 200 ] && grep -q '"allowed":true' "$W/out" && grep -q '"by":"owner"' "$W/out" || fail "consent recorded with who: $(cat $W/out)"
[ "$(code -X POST -d '{"cap":"modbus"}' $R/api/v1/micro/tasks)" = 409 ] && grep -q "no device can do" "$W/out" || fail "with consent only the device is missing: $(cat $W/out)"
[ "$(code -X POST -d '{"allow":false}' $R/api/v1/ot)" = 204 ] && [ "$(code $R/api/v1/ot)" = 200 ] && grep -q '"allowed":false' "$W/out" || fail "consent taken back"
# The small devices' own network: never the farm computers' network; from it only the micro-agent calls.
NIP=$(curl -s -H "$A" $R/api/v1/nodes | python3 -c "import sys,json; print(next((n.get('last_ip') or '' for n in json.load(sys.stdin) if (n.get('last_ip') or '').count('.')==3), ''))")
if [ -n "$NIP" ]; then
  [ "$(code -X PUT -d "{\"networks\":[\"${NIP%.*}.0/24\"]}" $R/api/v1/micro/networks)" = 409 ] || fail "the farm computers' own network ($NIP) cannot become the small devices' one: $(cat $W/out)"
fi
[ "$(code -X PUT -d '{"networks":["10.0.0.0/8"]}' $R/api/v1/micro/networks)" = 400 ] || fail "too wide a network is refused"
[ "$(code -X PUT -d '{"networks":["192.168.50.0/24"]}' $R/api/v1/micro/networks)" = 204 ] || fail "an IoT network: $(cat $W/out)"
if sudo -n ip addr add 10.79.250.1/32 dev lo 2>/dev/null; then
  IOT="--interface 10.79.250.1"
  [ "$(curl -s -o /dev/null -w '%{http_code}' $IOT -H "$A" $R/api/v1/nodes)" = 403 ] || fail "from the small devices' network the API is closed, even with the admin key"
  [ "$(curl -s -o /dev/null -w '%{http_code}' $IOT $R/)" = 403 ] || fail "and the panel"
  [ "$(curl -s -o /dev/null -w '%{http_code}' $IOT -H "$J" -d '{}' $R/api/v1/micro/poll)" = 401 ] || fail "but the micro-agent poll answers"
  [ "$(curl -s -o /dev/null -w '%{http_code}' $IOT $R/m)" = 200 ] || fail "and the browser agent page"
  sudo -n ip addr del 10.79.250.1/32 dev lo
  pass "isolated network: from 10.79.x only the micro-agent calls"
else
  echo "SKIP  isolated network from 10.79.x (no sudo here)"
fi
pass "OT only after a typed consent (who and when kept, taken back); the small devices' network is checked; the browser agent page"
if command -v mosquitto >/dev/null && command -v mosquitto_pub >/dev/null && python3 -c "import paho.mqtt" 2>/dev/null; then
  mosquitto -p 18830 > "$W/mqtt.log" 2>&1 &
  sleep 1
  mosquitto_sub -p 18830 -t cmnd/plug1/POWER -C 1 > "$W/mqtt-got" 2>&1 &
  [ "$(code -X POST $R/api/v1/micro/code)" = 200 ] || fail "a code for the MQTT plug"
  MC=$(python3 -c "import json; print(json.load(open('$W/out'))['code'])")
  python3 agents/micro/micro_agent.py --farm $R --state $W/plug.json --code "$MC" --name plug1 --mqtt 127.0.0.1:18830 \
    --mqtt-pub relay=cmnd/plug1/POWER --mqtt-sub power=tele/plug1/SENSOR --every 2 > "$W/plug.log" 2>&1 &
  PLUG=$!
  sleep 2; mosquitto_pub -p 18830 -t tele/plug1/SENSOR -m '{"ENERGY":{"Power":42}}'
  for i in $(seq 1 20); do code $R/api/v1/micro >/dev/null; grep -q '"power_energy_power":42' "$W/out" && break; sleep 0.5; done
  grep -q '"power_energy_power":42' "$W/out" || fail "an MQTT reading reaches the farm: $(cat $W/out) $(cat $W/plug.log)"
  [ "$(code -X POST -d '{"text":"/micro do relay {\"on\":true}"}' $R/api/v1/console)" = 200 ] && grep -q "plug1" "$W/out" || fail "/micro do relay: $(cat $W/out)"
  for i in $(seq 1 20); do grep -q ON "$W/mqtt-got" && break; sleep 0.5; done
  grep -qx ON "$W/mqtt-got" || fail "the plug gets ON over MQTT: $(cat $W/mqtt-got)"
  kill $PLUG 2>/dev/null; code -X DELETE $R/api/v1/micro/device/plug1 >/dev/null
  pass "micro-agent over MQTT: a Tasmota-style plug reports power and is switched by /micro do relay"
else
  echo "SKIP  micro-agent over MQTT (no mosquitto or paho-mqtt here)"
fi
[ "$(code $R/api/v1/tunnel?cached=true)" = 200 ] && grep -q '"kind":""' "$W/out" || fail "tunnel off by default: $(cat $W/out)"
[ "$(code -X POST -d '{"kind":"ngrok"}' $R/api/v1/tunnel)" = 400 ] || fail "unknown tunnel kinds are refused"
[ "$(code -X POST -d '{"kind":"headscale","login_server":"x"}' $R/api/v1/tunnel)" = 400 ] || fail "headscale needs its address"
[ "$(code -X POST -d '{"kind":"cloudflare","key":"short"}' $R/api/v1/tunnel)" = 400 ] || fail "cloudflare needs its token"
[ "$(code -X PUT -d '{"config":"vless://b831381d-6324-4d53-ad4f-8cda48b30811@x.org:443?type=xhttp"}' $R/api/v1/vpn/farm)" = 400 ] && grep -q xhttp "$W/out" || fail "an xhttp link is refused with the reason"
[ "$(code -X POST -d '{"host":"x.org;rm","password":"p"}' $R/api/v1/vpn/xray-server)" = 400 ] || fail "the VPS address is checked"
pass "tunnel and VLESS: off by default, wrong input refused with a reason"
[ "$(code $R/api/v1/entry)" = 200 ] && grep -q '"on":false' "$W/out" && grep -q 'ya.ru' "$W/out" || fail "VLESS entrance off by default, SNI presets: $(cat $W/out)"
[ "$(code -X POST -d '{"host":"bad host;rm","password":"x"}' $R/api/v1/entry)" = 400 ] || fail "a bad entry address is refused"
[ "$(code -X POST -d '{"name":"phone"}' $R/api/v1/entry/devices)" = 409 ] || fail "devices need the entrance first"
pass "VLESS entrance: off by default, presets, wrong input refused"
[ "$(code $R/api/v1/acme)" = 200 ] && grep -q '"dns_cf"' "$W/out" && grep -q '"domain":""' "$W/out" || fail "Let's Encrypt: off, providers listed"
[ "$(code -X POST -d '{"domain":"farm.local","dns":"dns_cf","env":"CF_Token=x"}' $R/api/v1/acme)" = 400 ] && [ "$(code -X POST -d '{"domain":"farm.example.org","dns":"dns_cf","env":"PATH=/tmp"}' $R/api/v1/acme)" = 400 ] || fail "Let's Encrypt: bad input refused"
[ "$(code -X POST -d '{"spec":"windows"}' $R/api/v1/vms)" = 400 ] && [ "$(code $R/api/v1/vms)" = 200 ] && grep -q '"kali"' "$W/out" || fail "VMs: images listed, an unknown system refused"

echo "== family profiles (/me): PIN, chat-only AI, apps"
[ "$(code -X POST -d '{"name":"Anna","role":"member","pin":"12"}' $R/api/v1/family/members)" = 400 ] || fail "a short PIN is refused"
[ "$(code -X POST -d '{"name":"Anna","role":"member"}' $R/api/v1/family/members)" = 400 ] || fail "a new profile needs a PIN"
[ "$(code -X POST -d '{"name":"Anna","emoji":"🌷","role":"member","pin":"2468","apps":["files","nope"]}' $R/api/v1/family/members)" = 200 ] || fail "add Anna: $(cat $W/out)"
grep -q '"apps":\["files"\]' "$W/out" && ! grep -q pin_hash "$W/out" || fail "unknown apps dropped, no PIN hash shown: $(cat $W/out)"
[ "$(code -X POST -d '{"name":"Tim","role":"child","pin":"1357","apps":[]}' $R/api/v1/family/members)" = 200 ] || fail "add Tim"
curl -s $R/api/v1/me/profiles > "$W/out"; grep -q '"anna"' "$W/out" && grep -q '"child"' "$W/out" && ! grep -q 2468 "$W/out" || fail "profiles: names only: $(cat $W/out)"
curl -s $R/me > "$W/me.html"; grep -q "Кто вы?" "$W/me.html" || fail "the /me page is served: $(head -c 200 $W/me.html)"
m() { curl -s -o "$W/out" -w "%{http_code}" -H "$J" "$@"; }
[ "$(m -X POST -d '{"id":"anna","pin":"1111"}' $R/api/v1/me/login)" = 401 ] || fail "a wrong PIN is refused"
[ "$(m -X POST -d '{"id":"anna","pin":"2468"}' $R/api/v1/me/login)" = 200 ] || fail "Anna signs in: $(cat $W/out)"
MA="Authorization: Bearer $(jget 'd["session"]')"
[ "$(m -X POST -d '{"id":"tim","pin":"1357"}' $R/api/v1/me/login)" = 200 ] || fail "Tim signs in"
MT="Authorization: Bearer $(jget 'd["session"]')"
[ "$(m -H "$MA" $R/api/v1/me)" = 200 ] && grep -q '"name":"Anna"' "$W/out" && grep -q '"files"' "$W/out" || fail "Anna's page: $(cat $W/out)"
[ "$(m -H "$MA" $R/api/v1/settings)" = 401 ] && [ "$(m -H "$MA" $R/api/v1/family)" = 401 ] && [ "$(m -H "$MA" -X POST -d '{"goal":"ls"}' $R/api/v1/brain/tasks)" = 401 ] || fail "a profile gets nothing of the panel"
[ "$(m -H "$A" $R/api/v1/me)" = 401 ] || fail "the admin token is not a profile"
[ "$(m -H "$MA" -X POST -d '{"text":"hello"}' $R/api/v1/me/say)" = 200 ] && grep -q 'FAMILY adult turn 2: hello' "$W/out" || fail "Anna's chat: $(cat $W/out)"
CH=$(jget 'd["chat"]')
[ "$(m -H "$MA" -X POST -d "{\"chat\":\"$CH\",\"text\":\"again\"}" $R/api/v1/me/say)" = 200 ] && grep -q 'turn 4: again' "$W/out" || fail "the chat keeps its history: $(cat $W/out)"
[ "$(m -H "$MT" -X POST -d '{"text":"hi"}' $R/api/v1/me/say)" = 200 ] && grep -q 'FAMILY child' "$W/out" || fail "Tim's chat is a child's: $(cat $W/out)"
[ "$(m -H "$MT" $R/api/v1/me/chats/$CH)" = 404 ] || fail "Tim cannot read Anna's chat"
[ "$(m -H "$MA" $R/api/v1/me/chats/$CH)" = 200 ] && grep -q '"again"' "$W/out" || fail "Anna reads her chat"
[ "$(m -H "$MA" -X DELETE $R/api/v1/me/chats/$CH)" = 204 ] || fail "Anna deletes her chat"
[ "$(m -H "$MA" -X POST $R/api/v1/me/telegram)" = 200 ] && grep -q '"code":"[0-9]\{8\}"' "$W/out" || fail "a Telegram code: $(cat $W/out)"
TGC=$(jget 'd["code"]')
inject "{\"message\":{\"chat\":{\"id\":777},\"text\":\"/start $TGC\"}}"
tg_wait '"chat_id": 777, "text": "✅ Anna: Telegram linked'
inject '{"message":{"chat":{"id":777},"text":"what is a fern"}}'
tg_wait '"chat_id": 777, "text": "FAMILY adult turn 2: what is a fern'
inject '{"message":{"chat":{"id":777},"text":"/status"}}'
tg_wait '"chat_id": 777, "text": "Here it is only a chat with the AI'
inject '{"message":{"chat":{"id":777},"text":"@pc rm -rf /tmp/x"}}'
tg_wait '"chat_id": 777, "text": "FAMILY adult turn 4: @pc rm -rf /tmp/x'
for p in 1 2 3 4 5; do m -X POST -d '{"id":"tim","pin":"0000"}' $R/api/v1/me/login >/dev/null; done
[ "$(m -X POST -d '{"id":"tim","pin":"1357"}' $R/api/v1/me/login)" = 429 ] || fail "five wrong PINs: the profile waits"
[ "$(code -X DELETE $R/api/v1/family/members/anna)" = 200 ] || fail "remove Anna"
[ "$(m -H "$MA" $R/api/v1/me)" = 401 ] || fail "a removed profile's session ends"
pass "family: PIN profiles, names only before sign-in, chat-only AI (child rules), own chats, lockout, nothing of the panel"

echo "== accounts: admin, operator (some computers), viewer; own password and 2FA; the log says who"
otp() { python3 -c "import hmac,hashlib,struct,time,base64,sys;k=base64.b32decode(sys.argv[1]+'='*(-len(sys.argv[1])%8));c=int(time.time()//30)+int(sys.argv[2]);h=hmac.new(k,struct.pack('>Q',c),hashlib.sha1).digest();o=h[19]&15;print('%06d'%((struct.unpack('>I',h[o:o+4])[0]&0x7fffffff)%1000000))" "$1" "${2:-0}"; }
[ "$(code -X POST -d '{"name":"owner","role":"admin"}' $R/api/v1/accounts)" = 400 ] || fail "\"owner\" is not an account name"
[ "$(code -X POST -d '{"name":"vera","role":"viewer"}' $R/api/v1/accounts)" = 200 ] || fail "add a viewer: $(cat $W/out)"
VP=$(jget 'd["secret"]["password"]'); VS=$(jget 'd["secret"]["totp"]')
[ "$(code -X POST -d '{"name":"olga","role":"operator","nodes":["lab1"]}' $R/api/v1/accounts)" = 200 ] || fail "add an operator"
OP=$(jget 'd["secret"]["password"]'); OS=$(jget 'd["secret"]["totp"]')
code $R/api/v1/accounts >/dev/null; ! grep -q "$VP" "$W/out" && ! grep -q pass_hash "$W/out" && ! grep -q "$VS" "$W/out" || fail "passwords and 2FA secrets are shown once only"
[ "$(m -X POST -d "{\"user\":\"vera\",\"token\":\"$VP\",\"code\":\"000000\"}" $R/api/v1/login)" = 401 ] || fail "an account needs its 2FA code"
[ "$(m -X POST -d "{\"user\":\"vera\",\"token\":\"wrong\",\"code\":\"$(otp $VS)\"}" $R/api/v1/login)" = 401 ] || fail "a wrong password is refused"
[ "$(m -X POST -d "{\"user\":\"vera\",\"token\":\"$VP\",\"code\":\"$(otp $VS)\"}" $R/api/v1/login)" = 200 ] || fail "the viewer signs in: $(cat $W/out)"
VA="Authorization: Bearer $(jget 'd["session"]')"
[ "$(m -X POST -d "{\"user\":\"olga\",\"token\":\"$OP\",\"code\":\"$(otp $OS)\"}" $R/api/v1/login)" = 200 ] || fail "the operator signs in"
OA="Authorization: Bearer $(jget 'd["session"]')"
[ "$(m -H "$VA" $R/api/v1/whoami)" = 200 ] && grep -q '"role":"viewer"' "$W/out" || fail "whoami"
[ "$(m -H "$VA" $R/api/v1/nodes)" = 200 ] && [ "$(m -H "$VA" $R/api/v1/history)" = 200 ] || fail "the viewer reads"
[ "$(m -H "$VA" -X POST -d '{"text":"/status"}' $R/api/v1/console)" = 403 ] || fail "the viewer changes nothing"
[ "$(m -H "$VA" $R/api/v1/telegram)" = 403 ] && [ "$(m -H "$VA" $R/api/v1/accounts)" = 403 ] || fail "the viewer sees no access settings"
[ "$(m -H "$OA" -X POST -d '{"text":"/status"}' $R/api/v1/console)" = 200 ] || fail "the operator reads the status: $(cat $W/out)"
[ "$(m -H "$OA" -X POST -d '{"text":"/tunnel on"}' $R/api/v1/console)" = 403 ] || fail "the operator cannot open a tunnel"
[ "$(m -H "$OA" -X POST -d '{"text":"uname -a"}' $R/api/v1/console)" = 403 ] || fail "an operator of some computers names the computer"
[ "$(m -H "$OA" -X POST -d '{"text":"@lab9 uname -a"}' $R/api/v1/console)" = 403 ] || fail "not one of the operator's computers"
[ "$(m -H "$OA" -X POST -d '{"goal":"x"}' $R/api/v1/brain/tasks)" = 403 ] || fail "the AI is for operators of the whole farm"
[ "$(m -H "$OA" -X PUT -d '{}' $R/api/v1/vpn/farm)" = 403 ] && [ "$(m -H "$OA" -X POST -d '{}' $R/api/v1/auth/2fa/setup)" = 403 ] || fail "no VPN, no owner 2FA"
curl -s -H "$A" "$R/api/v1/history?limit=80" > "$W/h"; grep -q 'panel:olga' "$W/h" && grep -q 'panel:olga.*/status\|/status.*panel:olga' "$W/h" || fail "the log says who did it: $(head -c 600 $W/h)"
[ "$(code -X POST -d '{"name":"olga","role":"viewer"}' $R/api/v1/accounts)" = 200 ] || fail "change olga's role"
[ "$(m -H "$OA" $R/api/v1/nodes)" = 401 ] || fail "a new role ends the old sessions"
[ "$(code -X DELETE $R/api/v1/accounts/vera)" = 200 ] && [ "$(m -H "$VA" $R/api/v1/nodes)" = 401 ] || fail "a removed account is out at once"
pass "accounts: own password and 2FA, roles enforced in one place, some computers only, the log says who"

echo "== chats: each person's own conversations"
[ "$(code -X POST -d '{"name":"chato","role":"operator"}' $R/api/v1/accounts)" = 200 ] || fail "add chato"
CP=$(jget 'd["secret"]["password"]'); CS=$(jget 'd["secret"]["totp"]')
[ "$(m -X POST -d "{\"user\":\"chato\",\"token\":\"$CP\",\"code\":\"$(otp $CS)\"}" $R/api/v1/login)" = 200 ] || fail "chato signs in"
CA="Authorization: Bearer $(jget 'd["session"]')"
[ "$(m -H "$CA" -X POST -d '{"goal":"CHAT: chato asks about ferns","lang":"en"}' $R/api/v1/brain/tasks)" = 200 ] || fail "chato starts a chat: $(cat $W/out)"
CT=$(jget 'd["id"]')
for i in $(seq 1 40); do m -H "$CA" $R/api/v1/chats/$CT >/dev/null; grep -q '"status":"done"' "$W/out" && break; sleep 0.5; done
grep -q 'Answer: 4' "$W/out" && grep -q '"role":"user","text":"CHAT: chato asks about ferns"' "$W/out" || fail "the transcript: $(head -c 800 $W/out)"
[ "$(m -H "$CA" $R/api/v1/chats)" = 200 ] && grep -q "$CT" "$W/out" && [ "$(grep -o '"id"' "$W/out" | wc -l)" = 1 ] || fail "chato sees only own chats: $(head -c 600 $W/out)"
code $R/api/v1/chats >/dev/null; ! grep -q "$CT" "$W/out" && grep -q '"chats":\[{' "$W/out" || fail "the owner's list has the owner's chats, not chato's"
OWN=$(jget 'd["chats"][0]["id"]')
[ "$(m -H "$CA" $R/api/v1/chats/$OWN)" = 404 ] && [ "$(m -H "$CA" -X POST -d '{"text":"hi"}' $R/api/v1/brain/tasks/$OWN/message)" = 404 ] || fail "chato cannot read or write the owner's chats"
[ "$(m -H "$CA" -X PUT -d '{"title":"Ferns"}' $R/api/v1/chats/$CT)" = 204 ] && [ "$(m -H "$CA" "$R/api/v1/chats?q=ferns")" = 200 ] && grep -q '"title":"Ferns"' "$W/out" || fail "rename and search"
curl -s -H "$CA" $R/api/v1/chats/$CT/export | grep -q '^# Ferns' || fail "export as Markdown"
[ "$(m -H "$CA" -X DELETE $R/api/v1/chats/$CT)" = 204 ] && [ "$(m -H "$CA" $R/api/v1/chats/$CT)" = 404 ] || fail "delete"
pass "chats: own list, transcript, rename, search, export, delete; others' chats closed"

echo "== invitations: the only way in; registration with e-mail and password, company accounts, Telegram"
inv() { code -X POST -d "$1" $R/api/v1/invites >/dev/null; jget 'd["token"]'; }
[ "$(code -X POST -d '{"role":"operator"}' $R/api/v1/invites)" = 400 ] || fail "a token works somewhere: the panel or Telegram"
[ "$(code -X POST -d '{"role":"god","panel":true}' $R/api/v1/invites)" = 400 ] || fail "known roles only"
I1=$(inv '{"label":"Ivan","role":"operator","nodes":["lab1"],"panel":true,"uses":1,"hours":24}')
case "$I1" in pfi_*) ;; *) fail "a token: $I1";; esac
code $R/api/v1/invites >/dev/null; ! grep -q "$I1" "$W/out" && grep -q '"label":"Ivan"' "$W/out" || fail "the token is shown once, only its hash is kept"
[ "$(m -X POST -d "{\"invite\":\"pfi_wrongwrongwrongwrongwrong\",\"email\":\"ivan@corp.com\",\"password\":\"long-enough-1\"}" $R/api/v1/register)" = 403 ] || fail "no token, no registration"
[ "$(m -X POST -d "{\"invite\":\"$I1\",\"email\":\"ivan@corp.com\",\"password\":\"short\"}" $R/api/v1/register)" = 400 ] || fail "a short password is refused"
[ "$(m -X POST -d "{\"invite\":\"$I1\",\"email\":\"ivan@corp.com\",\"password\":\"long-enough-1\"}" $R/api/v1/register)" = 200 ] || fail "registration step 1: $(cat $W/out)"
REG=$(jget 'd["reg"]'); RS=$(jget 'd["totp"]')
[ "$(m -X POST -d "{\"reg\":\"$REG\",\"code\":\"000000\"}" $R/api/v1/register/confirm)" = 400 ] || fail "the first 2FA code is checked"
[ "$(m -X POST -d "{\"reg\":\"$REG\",\"code\":\"$(otp $RS)\"}" $R/api/v1/register/confirm)" = 200 ] || fail "registration step 2: $(cat $W/out)"
IA="Authorization: Bearer $(jget 'd["session"]')"
[ "$(m -H "$IA" $R/api/v1/whoami)" = 200 ] && grep -q '"name":"ivan@corp.com"' "$W/out" && grep -q '"role":"operator"' "$W/out" && grep -q lab1 "$W/out" || fail "the token's rights: $(cat $W/out)"
[ "$(m -X POST -d "{\"invite\":\"$I1\",\"email\":\"eve@corp.com\",\"password\":\"long-enough-1\"}" $R/api/v1/register)" = 403 ] || fail "a used-up token is refused"
sleep 31  # a new 30-second step: a 2FA code works once
[ "$(m -X POST -d "{\"user\":\"ivan@corp.com\",\"token\":\"long-enough-1\",\"code\":\"$(otp $RS)\"}" $R/api/v1/login)" = 200 ] || fail "ivan signs in with e-mail, password and code: $(cat $W/out)"
[ "$(m -X POST -d "{\"user\":\"ivan@corp.com\",\"token\":\"wrong-password\",\"code\":\"$(otp $RS)\"}" $R/api/v1/login)" = 401 ] || fail "a wrong password"
[ "$(m -H "$IA" -X POST -d '{"role":"viewer","panel":true}' $R/api/v1/invites)" = 403 ] || fail "an operator cannot make tokens"

echo "== company sign-in (OpenID Connect, fake provider) — only with an invitation"
python3 -c "import cryptography" 2>/dev/null || pip install -q cryptography 2>/dev/null || pip install -q --break-system-packages cryptography
python3 lab/e2e/fake-oidc.py 7813 & for i in $(seq 1 40); do curl -sf http://127.0.0.1:7813/.well-known/openid-configuration >/dev/null && break; sleep 0.25; done
[ "$(code -X POST -d '{"issuer":"http://127.0.0.1:7813","client_id":"farm","client_secret":"s3cret","label":"Corp"}' $R/api/v1/sso-config)" = 200 ] || fail "SSO saved: $(cat $W/out)"
! grep -q s3cret "$W/out" && grep -q '"has_secret":true' "$W/out" || fail "the client secret is not shown back"
[ "$(code -X POST -d '{"issuer":"http://127.0.0.1:9","client_id":"farm"}' $R/api/v1/sso-config)" = 502 ] || fail "an unreachable provider is refused at once"
curl -s $R/api/v1/auth | grep -q '"sso":"Corp"' || fail "the login page shows the button"
sso() { # login_hint, invite -> the farm's page after the provider
  loc=$(curl -s -o /dev/null -w '%{redirect_url}' -H "Host: 127.0.0.1:7804" -H "X-Forwarded-Proto: http" "$R/api/v1/sso/start?login_hint=$1&invite=${2:-}")
  back=$(curl -s -o /dev/null -w '%{redirect_url}' "$loc")
  echo "$back" > "$W/sso-back"; curl -s "$back"; }
sso 'ann%40corp.com' > "$W/out"; grep -q 'invitation token' "$W/out" && ! grep -q 'pfu_' "$W/out" || fail "no account, no token: asks for an invitation: $(cat $W/out)"
CLAIM=$(grep -o "claim:'[^']*'" "$W/out" | cut -d"'" -f2)
[ "$(m -X POST -d "{\"claim\":\"$CLAIM\",\"invite\":\"pfi_nonononononononononono\"}" $R/api/v1/sso/claim)" = 403 ] || fail "a wrong invitation is refused"
I2=$(inv '{"label":"Ann","role":"viewer","panel":true}')
[ "$(m -X POST -d "{\"claim\":\"$CLAIM\",\"invite\":\"$I2\"}" $R/api/v1/sso/claim)" = 200 ] || fail "ann registers with the invitation: $(cat $W/out)"
AN="Authorization: Bearer $(jget 'd["session"]')"
[ "$(m -H "$AN" $R/api/v1/whoami)" = 200 ] && grep -q '"role":"viewer"' "$W/out" || fail "ann is a viewer"
sso 'ann%40corp.com' | grep -q 'pfu_' || fail "next time ann signs in at once"
curl -s "$(cat $W/sso-back)" | grep -q 'used already' || fail "a sign-in link works once"
I3=$(inv '{"label":"Boss","role":"admin","panel":true}')
sso 'boss%40corp.com' "$I3" | grep -q 'pfu_' || fail "with the invitation typed first, straight in"
sso 'bad-nonce%40corp.com' "$I3" | grep -q 'does not belong' || fail "a wrong nonce is refused"
I5=$(inv '{"role":"viewer","panel":true}')
sso 'bad-sig%40corp.com' "$I5" | grep -q 'signature does not match' || fail "a token signed with another key is refused"
[ "$(m -X POST -d "{\"user\":\"ann@corp.com\",\"token\":\"\",\"code\":\"000000\"}" $R/api/v1/login)" = 401 ] || fail "a company account has no password here"
[ "$(code -X DELETE $R/api/v1/accounts/ann@corp.com)" = 200 ] && [ "$(m -H "$AN" $R/api/v1/nodes)" = 401 ] || fail "a removed account is out at once"
sso 'ann%40corp.com' | grep -q 'invitation token' || fail "removed: needs an invitation again"
G=http://127.0.0.1:7813/gh
[ "$(code -X POST -d "{\"issuer\":\"http://127.0.0.1:7813\",\"client_id\":\"farm\",\"label\":\"Corp\",\"providers\":[{\"kind\":\"github\",\"client_id\":\"gh-app\",\"client_secret\":\"gh-secret\",\"auth_url\":\"$G/authorize\",\"token_url\":\"$G/token\",\"info_url\":\"$G/emails\"}]}" $R/api/v1/sso-config)" = 200 ] || fail "GitHub added: $(cat $W/out)"
curl -s $R/api/v1/auth | grep -q '"id":"github","label":"GitHub"' || fail "the login page shows a GitHub button"
gh() { curl -s -H "$J" -d "{\"email\":\"$1\"}" $G/next >/dev/null
  loc=$(curl -s -o /dev/null -w '%{redirect_url}' -H "Host: 127.0.0.1:7804" -H "X-Forwarded-Proto: http" "$R/api/v1/sso/start?p=github&invite=${2:-}")
  curl -s "$(curl -s -o /dev/null -w '%{redirect_url}' "$loc")"; }
gh dev@corp.com | grep -q 'invitation token' || fail "GitHub without an account asks for an invitation"
I6=$(inv '{"role":"operator","panel":true}')
gh dev@corp.com "$I6" | grep -q 'pfu_' || fail "GitHub with an invitation registers"
gh dev@corp.com | grep -q 'pfu_' || fail "next time GitHub signs in at once"
I7=$(inv '{"role":"viewer","panel":true}')
gh unverified@corp.com "$I7" | grep -q 'no verified primary' || fail "an unverified GitHub e-mail is refused"

echo "== other farms: islands, a level per direction, everything through this panel"
[ "$(code -X PUT -d '{"name":"Дача"}' $R/api/v1/farms-name)" = 204 ] && [ "$(code -X PUT -d '{"name":"Ноут"}' $P/api/v1/farms-name)" = 204 ] || fail "farm names"
[ "$(code -X POST -d '{"label":"laptop","role":"operator","farm":true}' $R/api/v1/invites)" = 200 ] || fail "a token for another farm: $(cat $W/out)"
FT=$(jget 'd["token"]')
I8=$(inv '{"role":"viewer","panel":true}')
[ "$(code -X POST -d "{\"connect\":\"http://127.0.0.1:7804/?pfi=$I8\"}" $P/api/v1/farms)" = 502 ] || fail "a panel token is not a farm token"
[ "$(code -X POST -d "{\"connect\":\"http://127.0.0.1:7804/?pfi=$FT\",\"back_role\":\"viewer\",\"back_url\":\"http://127.0.0.1:7806\"}" $P/api/v1/farms)" = 200 ] || fail "the laptop connects to the farm, both ways: $(cat $W/out)"
grep -q '"name":"Дача"' "$W/out" && grep -q '"role":"operator"' "$W/out" || fail "connected as operator: $(cat $W/out)"
[ "$(code $P/api/v1/farms)" = 200 ] && grep -q '"name":"Дача"' "$W/out" && grep -q '"online"' "$W/out" && ! grep -q pff_ "$W/out" || fail "the island with its summary, no key shown: $(cat $W/out)"
[ "$(code $R/api/v1/farms)" = 200 ] && grep -q '"name":"Ноут"' "$W/out" && grep -q '"farm:ноут"' "$W/out" || fail "both ways: the farm sees the laptop, and has it as a guest: $(cat $W/out)"
D=$(python3 -c "import urllib.parse;print(urllib.parse.quote('Дача'))"); N=$(python3 -c "import urllib.parse;print(urllib.parse.quote('Ноут'))")
[ "$(code $P/api/v1/peer/$D/nodes)" = 200 ] || fail "the farm's computers through the laptop's panel"
[ "$(code -X POST -d '{"text":"/status"}' $P/api/v1/peer/$D/console)" = 200 ] || fail "an operator runs the farm's console: $(cat $W/out)"
[ "$(code -X PUT -d '{}' $P/api/v1/peer/$D/vpn/farm)" = 403 ] || fail "an operator cannot touch the farm's access"
[ "$(code $R/api/v1/peer/$N/farm-summary)" = 200 ] && [ "$(code -X POST -d '{"text":"/status"}' $R/api/v1/peer/$N/console)" = 403 ] || fail "the other way is view only"
[ "$(code $P/api/v1/peer/$D/peer/x/nodes)" = 403 ] || fail "no chains through another farm unless its owner allows: $(cat $W/out)"
[ "$(code -H "x-pf-hops: 3" $P/api/v1/peer/$D/nodes)" = 508 ] || fail "never more than 3 farms in a row"
FK=$(python3 -c "import sqlite3,json;v=sqlite3.connect('$W/pc.db').execute(\"select value from settings where key='settings'\").fetchone()[0];print(json.loads(v)['links'][0]['key'])")
[ "$(m -H "Authorization: Bearer $FK" $R/api/v1/peer/$N/farm-summary)" = 403 ] && grep -q 'cannot go on' "$W/out" || fail "another farm cannot hop on through this one: $(cat $W/out)"
[ "$(m -H "Authorization: Bearer $FK" $R/api/v1/farms)" = 403 ] || fail "another farm does not see or add this one's links"
[ "$(m -H "Authorization: Bearer $FK" -X POST -d '{"text":"@Ноут /status"}' $R/api/v1/console)" = 200 ] && grep -q 'only the owner or an admin' "$W/out" || fail "nor through the chat: $(cat $W/out)"
G=$(python3 -c "import urllib.parse;print(urllib.parse.quote('farm:ноут'))")
[ "$(code -X PUT -d '{"onward":"full"}' $R/api/v1/farm-guests/$G/onward)" = 409 ] || fail "only an admin-level farm can be let further: $(cat $W/out)"
[ "$(code -X POST -d '{"name":"farm:ноут","role":"admin"}' $R/api/v1/accounts)" = 200 ] || fail "the laptop's level here raised to admin: $(cat $W/out)"
[ "$(m -H "Authorization: Bearer $FK" $R/api/v1/farms)" = 403 ] || fail "an admin farm still has no onward access by default"
[ "$(code -X PUT -d '{"onward":"limited"}' $R/api/v1/farm-guests/$G/onward)" = 204 ] || fail "the owner sets limited: $(cat $W/out)"
code $R/api/v1/farms >/dev/null; grep -q '"onward":"limited"' "$W/out" || fail "the setting is shown"
[ "$(m -H "Authorization: Bearer $FK" $R/api/v1/farms)" = 200 ] || fail "limited: it sees this farm's islands"
[ "$(m -H "Authorization: Bearer $FK" $R/api/v1/peer/$N/farm-summary)" = 200 ] || fail "limited: it looks at the next farm"
[ "$(m -H "Authorization: Bearer $FK" -X DELETE $R/api/v1/farms/$N)" = 403 ] || fail "limited: it changes nothing there"
m -H "Authorization: Bearer $FK" -X POST -d '{"text":"@Ноут echo x"}' $R/api/v1/console >/dev/null; grep -q 'look only' "$W/out" || fail "limited: no commands through the chat: $(cat $W/out)"
m -H "Authorization: Bearer $FK" -X POST -d '{"text":"@Ноут /status"}' $R/api/v1/console >/dev/null; grep -q '🏝 Ноут' "$W/out" || fail "limited: /status through the chat: $(cat $W/out)"
[ "$(code -X PUT -d '{"onward":"full"}' $R/api/v1/farm-guests/$G/onward)" = 204 ] || fail "full"
m -H "Authorization: Bearer $FK" -X POST -d '{"text":"@Ноут echo x"}' $R/api/v1/console >/dev/null; grep -q '🏝 Ноут' "$W/out" && ! grep -q 'look only' "$W/out" || fail "full: through the chat, that farm decides: $(cat $W/out)"
[ "$(code -X PUT -d '{"onward":"none"}' $R/api/v1/farm-guests/$G/onward)" = 204 ] && [ "$(m -H "Authorization: Bearer $FK" $R/api/v1/farms)" = 403 ] || fail "back to none"
# The farm as one computer of the laptop: only with the admin level there.
[ "$(code -X PUT -d '{"on":true}' $P/api/v1/farms/$D/computer)" = 409 ] || fail "an operator link cannot make the farm its computer: $(cat $W/out)"
[ "$(code $P/api/v1/farms)" = 200 ] && grep -q '"role":"admin"' "$W/out" && grep -q '"access":"junior"' "$W/out" || fail "the raised level is seen, the farm is junior: $(cat $W/out)"
[ "$(code -X PUT -d '{"on":true}' $P/api/v1/farms/$D/computer)" = 204 ] || fail "the farm as a computer: $(cat $W/out)"
[ "$(code -X POST $R/api/v1/micro/code)" = 200 ] || fail "a code for the farm's device"
MC=$(python3 -c "import json; print(json.load(open('$W/out'))['code'])")
python3 agents/micro/micro_agent.py --farm $R --state $W/py2.json --code "$MC" --name py-2 --every 1 > "$W/py2.log" 2>&1 &
PY2=$!
[ "$(code -X POST -d '{"lang":"py","code":"def f(x): return x * x","range":"1-2000","chunk":500,"reduce":"sum"}' $P/api/v1/pool)" = 200 ] || fail "a pool job on the laptop: $(cat $W/out)"
PJ=$(python3 -c "import json; print(json.load(open('$W/out'))['id'])")
for i in $(seq 1 180); do code $P/api/v1/pool/$PJ >/dev/null; grep -q '"finished":[0-9]' "$W/out" && break; sleep 0.5; done
python3 -c "
import json; s=json.load(open('$W/out'))
assert s['result']==2668667000 and s['failed']==0, s
assert any('Дача' in w for w in s['workers']), s['workers']" || fail "the laptop's job computed by the farm as one computer: $(head -c 600 $W/out) $(tail -3 $W/py2.log)"
# /split over numbers: the farm, as the laptop's computer, gets its share (by its power) as a
# /split of its own.
code -X POST -d '{"text":"/split name=sq range=1-1000 echo $PF_FROM-$PF_TO"}' $P/api/v1/console >/dev/null
H=""; for i in $(seq 1 20); do H=$(curl -s -H "$A" "$R/api/v1/history?limit=500&q=sq-f-"); echo "$H" | grep -q 'name=sq-f-' && break; sleep 0.5; done
echo "$H" | grep -oE 'name=sq-f-[0-9a-f]{6} [^"]* range=[0-9]+-1000' | head -1 | grep -q range || fail "the farm got its share of the laptop's split: $(echo "$H" | head -c 600)"
kill $PY2 2>/dev/null; code -X DELETE $R/api/v1/micro/device/py-2 >/dev/null
[ "$(code -X PUT -d '{"on":false}' $P/api/v1/farms/$D/computer)" = 204 ] || fail "the farm back from a computer"
pass "a junior farm as one computer: the laptop's pool job spread over the farm's own devices (2668667000)"
[ "$(code -X POST -d '{"name":"farm:ноут","role":"operator"}' $R/api/v1/accounts)" = 200 ] || fail "the laptop back to operator"
code $P/api/v1/farms >/dev/null; grep -q '"role":"operator"' "$W/out" || fail "the laptop sees its level lowered: $(cat $W/out)"
code -X POST -d '{"text":"@Дача echo hop $((6*7))"}' $P/api/v1/console >/dev/null; grep -q 'hop 42' "$W/out" && grep -q '🏝 Дача' "$W/out" || fail "@farm command: that farm runs it: $(cat $W/out)"
code -X POST -d '{"text":"@дача@this echo hop2"}' $P/api/v1/console >/dev/null; grep -q 'hop2' "$W/out" || fail "@farm@computer command: $(cat $W/out)"
code -X POST -d '{"text":"@Дача"}' $P/api/v1/console >/dev/null; grep -q '🏝 Дача' "$W/out" && grep -q '"farm":{"name":"Дача","role":"operator"}' "$W/out" || fail "@farm alone: its status: $(cat $W/out)"
code -X POST -d '{"text":"@Дача /tunnel on"}' $P/api/v1/console >/dev/null; grep -q 'refused' "$W/out" || fail "that farm decides what its operator may do: $(cat $W/out)"
code -X POST -d '{"text":"@Ноут echo no"}' $R/api/v1/console >/dev/null; grep -q 'refused' "$W/out" || fail "a view-only link runs nothing: $(cat $W/out)"
curl -s -H "$A" "$R/api/v1/history?limit=200" | grep -q 'panel:farm:ноут' || fail "the farm's log says the laptop did it"
[ "$(code -X DELETE $P/api/v1/farms/$D)" = 200 ] && [ "$(code $R/api/v1/farms)" = 200 ] && ! grep -q '"farm:ноут"' "$W/out" || fail "disconnecting removes the guest there too: $(cat $W/out)"
pass "other farms: one-way or both ways with a level each; islands; the whole panel through the proxy; @farm@computer in the chat; access checked there; disconnect cleans up"

echo "== password vault: ciphertext only, the secret part only with a 2FA code"
[ "$(code $R/api/v1/vault)" = 200 ] && grep -q '"exists":false' "$W/out" || fail "no vault yet"
[ "$(code -X POST -d '{"salt":"c2FsdHNhbHRzYWx0c2FsdA==","iter":600000,"check":"Y2hlY2s="}' $R/api/v1/vault)" = 200 ] || fail "vault created: $(cat $W/out)"
VT=$(jget 'd.get("totp","")'); [ -n "$VT" ] || fail "no 2FA of the owner yet: the vault gets its own"
[ "$(code -X POST -d '{"meta":"not base64!"}' $R/api/v1/vault/items)" = 400 ] || fail "plain text is refused: only sealed entries"
[ "$(code -X POST -d '{"meta":"bWV0YQ==","secret":"c2VjcmV0"}' $R/api/v1/vault/items)" = 200 ] || fail "an entry saved"
VI=$(jget 'd["id"]')
code $R/api/v1/vault >/dev/null; grep -q '"has_secret":true' "$W/out" && ! grep -q 'c2VjcmV0' "$W/out" || fail "the list has no secrets: $(cat $W/out)"
[ "$(code -X POST -d "{\"id\":\"$VI\"}" $R/api/v1/vault/reveal)" = 403 ] && [ "$(code -X POST -d "{\"id\":\"$VI\",\"code\":\"000000\"}" $R/api/v1/vault/reveal)" = 403 ] || fail "no code, wrong code: nothing"
[ "$(code -X POST -d "{\"id\":\"$VI\",\"code\":\"$(otp $VT)\"}" $R/api/v1/vault/reveal)" = 200 ] && grep -q '"secret":"c2VjcmV0"' "$W/out" || fail "the right code shows it: $(cat $W/out)"
[ "$(code -X POST -d "{\"id\":\"$VI\",\"code\":\"$(otp $VT)\"}" $R/api/v1/vault/reveal)" = 403 ] || fail "a code works once"
[ "$(code -X POST -d "{\"id\":\"$VI\"}" $R/api/v1/vault/reveal)" = 200 ] || fail "a minute without a new code after a good one"
[ "$(code -X POST -d '{"salt":"c2FsdHNhbHRzYWx0c2FsdA==","iter":600000,"check":"Y2hlY2s="}' $R/api/v1/vault)" = 200 ] || fail "within the minute a reset works"
[ "$(m -H "$IA" $R/api/v1/vault)" = 200 ] && grep -q '"exists":false' "$W/out" || fail "each person has their own vault"
pass "password vault: sealed entries only, list without secrets, reveal needs a fresh 2FA code (once), own vault per person"

echo "== Telegram with an invitation"
I4=$(inv '{"label":"Petr","role":"viewer","telegram":true}')
inject '{"message":{"chat":{"id":888},"text":"/start pfi_nonononononononononono"}}'
tg_wait '"chat_id": 888, "text": "⛔ unknown invitation token'
inject "{\"message\":{\"chat\":{\"id\":888},\"text\":\"/start $I1\"}}"
tg_wait '"chat_id": 888, "text": "⛔ the invitation'
inject "{\"message\":{\"chat\":{\"id\":888},\"text\":\"/start $I4\"}}"
tg_wait '"chat_id": 888, "text": "✅ Подключено как viewer'
inject '{"message":{"chat":{"id":888},"text":"/status"}}'
for i in $(seq 1 40); do grep -q '"chat_id": 888, "text": "[^⛔✅]' "$W/tg.log" && break; sleep 0.5; done
grep '"chat_id": 888, "text": "[^⛔✅]' "$W/tg.log" >/dev/null || fail "the viewer reads /status"
inject '{"message":{"chat":{"id":888},"text":"@pc rm -rf /tmp/x"}}'
tg_wait '"chat_id": 888, "text": "⛔ view only'
code $R/api/v1/telegram >/dev/null; grep -q '"888":{"name":"Petr","role":"viewer"' "$W/out" || fail "the panel shows the chat's role: $(cat $W/out)"
pass "invitations: one-time tokens with rights; e-mail+password registration with 2FA; company accounts only with an invitation; Telegram with an invitation and its rights"

if [ -n "${BROWSER_CMD:-}" ]; then
echo "== 10. the brain's browser"
[ "$(code -X POST -d '{"goal":"BROWSE: http://127.0.0.1:7808/form.html"}' $R/api/v1/brain/tasks)" = 200 ] || fail "browse task"
BID=$(jget "d['id']"); wait_status $R $BID done
task $R $BID | grep -q "Thanks Serghei" || { task $R $BID | head -c 2000; fail "browser filled the form and read the result"; }
[ -s "$W/browser/shop.json" ] || fail "cookies kept per session"
pass "headless Chromium: opened, filled, clicked, read; session saved"
else echo "SKIP  browser (no Playwright here)"; fi
echo "== 13. programs in windows (tmux), started, typed into, read, closed"
if command -v tmux >/dev/null; then
  [ "$(code -X POST -d '{"command":"python3 -i","title":"py"}' $P/api/v1/sessions)" = 200 ] || fail "start a program window"
  SID=$(jget "d['id']")
  code $P/api/v1/sessions >/dev/null; grep -q "\"$SID\"" "$W/out" || fail "window listed"
  [ "$(code -X POST -d '{"text":"print(6*7)"}' $P/api/v1/sessions/-/$SID/input)" = 204 ] || fail "type into the window"
  for i in $(seq 1 20); do curl -sf -H "$A" "$P/api/v1/sessions/-/$SID?lines=50" | grep -qx 42 && break; sleep 0.3; done
  curl -sf -H "$A" "$P/api/v1/sessions/-/$SID?lines=50" | grep -qx 42 || fail "the program's answer is on its screen"
  [ "$(code -X DELETE $P/api/v1/sessions/-/$SID)" = 204 ] || fail "close the window"
  pass "a program in its own window: started, typed into, read, closed"
else echo "SKIP  programs (no tmux here)"; fi

echo "== 11b. one input: farm command, computer command or the AI"
code $R/api/v1/console >/dev/null; grep -q '"apt"' "$W/out" || fail "the router's words for the panel"
code -X POST -d '{"text":"echo routed $((6*7))"}' $R/api/v1/console >/dev/null; grep -q 'routed 42' "$W/out" || fail "a Linux command goes to the computer: $(cat $W/out)"
code -X POST -d '{"text":"@nosuchpc /help"}' $R/api/v1/console >/dev/null; grep -q 'nosuchpc' "$W/out" || fail "@computer /help answers about that computer"
code -X POST -d '{"text":"/help"}' $R/api/v1/console >/dev/null; grep -q '@' "$W/out" || fail "/help explains where lines go"
pass "the console sends /commands to the farm, Linux commands to a computer"
con() { code -X POST -d "$1" $R/api/v1/console >/dev/null; }
talk() { con "{\"text\":\"TALK: $1\",\"lang\":\"en\"}"; TK=$(jget "d['task']"); wait_status $R $TK done; }
con '{"text":"/new","lang":"en"}'; grep -q 'New chat' "$W/out" || fail "/new in the console: $(cat $W/out)"
talk "first topic"; C1=$TK
talk "more on the first"; [ "$TK" = "$C1" ] || fail "the next line continues the same chat"
task $R $C1 | grep -q 'TALK reply 2: more on the first' || fail "the second turn of the first chat: $(task $R $C1 | head -c 600)"
con '{"text":"/new","lang":"en"}'; talk "second topic"; C2=$TK; [ "$C2" != "$C1" ] || fail "/new starts another chat"
con '{"text":"/chats","lang":"en"}'; grep -q "c:$C1" "$W/out" && grep -q "c:$C2" "$W/out" && grep -q '▶' "$W/out" || fail "/chats lists both with buttons: $(cat $W/out)"
con "{\"button\":\"c:$C1\",\"lang\":\"en\"}"; grep -q 'Write and I continue it' "$W/out" && grep -q 'TALK reply 2' "$W/out" || fail "a chat's button goes back to it, with where it stopped: $(cat $W/out)"
talk "back to the first"; [ "$TK" = "$C1" ] || fail "after switching, lines go to the first chat"
task $R $C1 | grep -q 'TALK reply 3: back to the first' || fail "the first chat's third turn"
con '{"text":"/chats","lang":"en"}'; N2=$(python3 -c "import json;k=json.load(open('$W/out'))['keyboard']['inline_keyboard'];print([r[0]['callback_data'] for r in k].index('c:$C2')+1)")
con "{\"text\":\"/chat $N2\",\"lang\":\"en\"}"; grep -q 'TALK reply 1: second topic' "$W/out" || fail "/chat number: $(cat $W/out)"
talk "and the second again"; [ "$TK" = "$C2" ] || fail "/chat number switched to the second chat"
con '{"text":"/chat 99","lang":"en"}'; grep -q 'No such chat' "$W/out" || fail "an unknown number"
inject '{"message":{"chat":{"id":556},"text":"/chats"}}'
tg_wait "c:$C1"
inject "{\"callback_query\":{\"id\":\"qc\",\"data\":\"c:$C1\",\"message\":{\"chat\":{\"id\":556}}}}"
tg_wait 'TALK reply 3: back to the first'
inject '{"message":{"chat":{"id":556},"text":"TALK: from telegram"}}'
for i in $(seq 1 60); do task $R $C1 | grep -q 'TALK reply 4: from telegram' && break; sleep 0.5; done
task $R $C1 | grep -q 'TALK reply 4: from telegram' || fail "Telegram continues the chat picked with /chats"
pass "chats: /chats lists them, a button or /chat number goes back, /new starts one; the console and Telegram"

echo "== backups: encrypted copies every night, an app restored with one button"
if command -v restic >/dev/null; then
  mkdir -p "$W/data/files"; echo "hello v1" > "$W/data/files/note.txt"
  [ "$(code -X PUT -d '{"enabled":true,"repo":"nas/backup"}' $R/api/v1/backup)" = 400 ] || fail "a repository address is checked"
  [ "$(code -X PUT -d '{"enabled":true,"repo":"/x","at":"25:00"}' $R/api/v1/backup)" = 400 ] || fail "the time is checked"
  [ "$(code -X PUT -d "{\"enabled\":true,\"repo\":\"$W/repo\",\"at\":\"03:30\"}" $R/api/v1/backup)" = 200 ] || fail "backups on: $(cat $W/out)"
  RK=$(jget 'd["recovery_key"]'); [ ${#RK} -ge 30 ] || fail "the recovery key is shown once"
  [ "$(code -X PUT -d "{\"enabled\":true,\"repo\":\"$W/repo\"}" $R/api/v1/backup)" = 200 ] && grep -q '"recovery_key":null' "$W/out" || fail "only once"
  code $R/api/v1/backup >/dev/null; grep -q "$RK" "$W/out" && fail "the key is not in the settings view"
  case "$(m -H "$OA" $R/api/v1/backup)" in 401|403) ;; *) fail "an operator does not see backups";; esac
  [ "$(code -X POST $R/api/v1/backup/run)" = 200 ] || fail "back up now: $(cat $W/out)"
  bk_state() { curl -sf -H "$A" $R/api/v1/backup | python3 -c "import json,sys;r=json.load(sys.stdin)['results'];print(r.get(sys.argv[1],{}).get('state',''))" "$1"; }
  H=$(cat /etc/hostname 2>/dev/null || echo main)
  for i in $(seq 1 120); do [ "$(bk_state "$H")" = ok ] && break; [ "$(bk_state "$H")" = failed ] && break; sleep 1; done
  [ "$(bk_state "$H")" = ok ] || fail "the backup ran: $(curl -sf -H "$A" $R/api/v1/backup)"
  grep -rq "hello v1" "$W/repo" && fail "the copies are encrypted"
  [ "$(code $R/api/v1/backup/snapshots)" = 200 ] && grep -q '"id"' "$W/out" || fail "the copies are listed: $(cat $W/out)"
  echo "broken" > "$W/data/files/note.txt"
  [ "$(code -X POST -d '{"app":"files"}' $R/api/v1/backup/restore)" = 200 ] || fail "restore: $(cat $W/out)"
  for i in $(seq 1 60); do [ "$(bk_state restore:files)" = ok ] && break; [ "$(bk_state restore:files)" = failed ] && break; sleep 1; done
  [ "$(bk_state restore:files)" = ok ] && grep -qx "hello v1" "$W/data/files/note.txt" || fail "the app's data is back: $(cat $W/data/files/note.txt; curl -sf -H "$A" $R/api/v1/backup)"
  grep -qx broken "$W"/data/files.before-restore-*/note.txt || fail "the data it had is kept beside"
  [ "$(code -X POST -d '{"app":"../etc"}' $R/api/v1/backup/restore)" = 400 ] || fail "an app name only"
  [ "$(code "$R/api/v1/backup/key")" = 200 ] && grep -q "$RK" "$W/out" || fail "the owner gets the key again"
  RESTIC_PASSWORD=$RK restic -r "$W/repo" snapshots --json >/dev/null 2>&1 || fail "the recovery key opens the copies with plain restic"
  code -X POST -d '{"text":"/backup","lang":"en"}' $R/api/v1/console >/dev/null; grep -q 'every night at 03:30' "$W/out" && grep -q "✅ $H" "$W/out" || fail "/backup: $(cat $W/out)"
  pass "backups: encrypted (restic), the farm's state and the apps' data, an app restored with its old data kept beside; the recovery key opens them with plain restic"
else echo "SKIP  backups (no restic here)"; fi

echo "== one-time download links"
mkdir -p "$W/data/files/album"; echo "for a friend" > "$W/data/files/doc.txt"; echo "photo" > "$W/data/files/album/1.jpg"
[ "$(code -X POST -d '{"path":"../reg.toml","public":false}' $R/api/v1/shares)" = 400 ] || fail "nothing outside the farm's data folders"
[ "$(code -X POST -d "{\"path\":\"$W/reg.toml\",\"public\":false}" $R/api/v1/shares)" = 400 ] || fail "nor by a full path"
[ "$(code -X POST -d '{"path":"files/doc.txt","public":false,"minutes":10}' $R/api/v1/shares)" = 200 ] || fail "a link: $(cat $W/out)"
SU=$(jget 'd["url"]'); TOK=${SU##*/}
[ "$(curl -s -o "$W/dl" -w '%{http_code}' $R/s/$TOK)" = 200 ] && grep -qx "for a friend" "$W/dl" || fail "the link gives the file"
[ "$(curl -s -o /dev/null -w '%{http_code}' $R/s/$TOK)" = 410 ] || fail "once only"
[ "$(curl -s -o /dev/null -w '%{http_code}' $R/s/nonsense)" = 410 ] || fail "a made-up link"
[ "$(code -X POST -d '{"path":"files/album","public":false,"uses":2}' $R/api/v1/shares)" = 200 ] || fail "a folder link"
TOK=$(jget 'd["url"]'); TOK=${TOK##*/}; SID=$(jget 'd["id"]')
curl -s $R/s/$TOK | tar -tzf - | grep -q 'album/1.jpg' || fail "a folder comes as .tar.gz"
[ "$(code $R/api/v1/shares)" = 200 ] && grep -q '"uses_left":1' "$W/out" && ! grep -q "$TOK" "$W/out" || fail "the list, without the token: $(cat $W/out)"
[ "$(code -X DELETE $R/api/v1/shares/$SID)" = 204 ] && [ "$(curl -s -o /dev/null -w '%{http_code}' $R/s/$TOK)" = 410 ] || fail "a revoked link stops"
case "$(m -H "$OA" -X POST -d '{"path":"files/doc.txt","public":false}' $R/api/v1/shares)" in 401|403) ;; *) fail "operators make no links";; esac
[ "$(code "$R/api/v1/shares/browse")" = 200 ] && grep -q '"path":"files"' "$W/out" || fail "the picker starts with the apps' folders: $(cat $W/out)"
[ "$(code "$R/api/v1/shares/browse?path=files")" = 200 ] && grep -q '"name":"doc.txt"' "$W/out" || fail "the picker lists a folder: $(cat $W/out)"
python3 -c "import json; d=json.load(open('$W/out')); e=d['entries']; assert e[0]['dir'], e; assert d['parent']=='', d; assert any(x['path']=='files/doc.txt' and x['size']>0 for x in e), e" || fail "folders first, sizes, the way up: $(cat $W/out)"
case "$(code "$R/api/v1/shares/browse?path=files/../..")" in 400|404) ;; *) false;; esac || fail "the picker stays inside the farm's data"
[ "$(code "$R/api/v1/shares/browse?path=/etc")" = 400 ] || fail "nor a full path elsewhere"
case "$(m -H "$OA" "$R/api/v1/shares/browse")" in 401|403) ;; *) fail "operators do not browse";; esac
case "$(m -H "$OA" $R/api/v1/ot)" in 401|403) ;; *) fail "operators do not see or change OT consent";; esac
pass "share file picker: starting places, a folder with sizes, never outside the farm's data"
code -X POST -d '{"text":"/share","lang":"en"}' $R/api/v1/console >/dev/null; grep -q 'one-time download link' "$W/out" || fail "/share explains itself"
code -X POST -d '{"text":"/share files/doc.txt 5","lang":"en"}' $R/api/v1/console >/dev/null; grep -q '/s/' "$W/out" || fail "/share in the console: $(cat $W/out)"
pass "one-time links: a file or a folder, N times, then gone; only the farm's data; revoke; /share"
code -X POST -d '{"text":"/ai e2emask https://example.invalid/v1 sk-e2esecret0123456789abcdef m1"}' $R/api/v1/console >/dev/null
code -X POST -d '{"text":"/delai e2emask"}' $R/api/v1/console >/dev/null
code "$R/api/v1/history?limit=400" >/dev/null
grep -q 'routed 42' "$W/out" || fail "the log keeps the answer"
grep -q '"to":"pc:"' "$W/out" || fail "the log says where a line went"
grep -q 'e2esecret' "$W/out" && fail "a key reached the log"
code "$R/api/v1/history?q=nosuchpc" >/dev/null; grep -q '"ok":false' "$W/out" || fail "a failed line is marked"
pass "the log: every line, where it went, the answer and whether it worked; keys masked"

echo "== 11c. language packs: any language from a JSON file"
curl -sk "$R/api/v1/lang/template" > "$W/tpl.json"; grep -q '"Sign in"' "$W/tpl.json" || fail "the template has the panel's texts"
cat > "$W/es.json" <<'JSON'
{"format":"pentaframe-lang/1","code":"es","name":"Español","fallback":"en","strings":[
 {"key":"Cancelled.","ru":"Отменено.","en":"Cancelled.","where":"console.rs","text":"Cancelado."},
 {"key":"No such command: {1}. All commands: /help","ru":"","en":"","where":"tgcmd.rs","text":"No existe {1}. Todos: /help"},
 {"key":"Войти","ru":"Войти","en":"Sign in","where":"panel","text":"Entrar"}]}
JSON
code -X PUT --data-binary @"$W/es.json" $R/api/v1/lang/es >/dev/null; grep -q '"done"' "$W/out" || fail "a pack uploads: $(cat $W/out)"
curl -sk "$R/api/v1/lang" | grep -q '"es"' || fail "the pack is listed"
curl -sk "$R/api/v1/lang/es" | grep -q 'Entrar' || fail "the panel gets the pack"
code -X POST -d '{"text":"/cancel","lang":"es"}' $R/api/v1/console >/dev/null; grep -q 'Cancelado' "$W/out" || fail "the console answers in the pack's language: $(cat $W/out)"
code -X POST -d '{"text":"/nosuchthing","lang":"es"}' $R/api/v1/console >/dev/null; grep -q 'No existe /nosuchthing' "$W/out" || fail "placeholders carry over: $(cat $W/out)"
code -X POST -d '{"text":"echo terminal","lang":"es"}' $R/api/v1/console/text >/dev/null; grep -q '^terminal' "$W/out" || fail "plain-text console for the pf command: $(cat $W/out)"
code -X DELETE $R/api/v1/lang/es >/dev/null
pass "language packs: template, upload, panel, console, pf; placeholders kept"
code -X POST -d '{"text":"/translate es","lang":"ru"}' $R/api/v1/console >/dev/null; grep -q 'переводит' "$W/out" || fail "/translate starts: $(cat $W/out)"
for i in $(seq 1 120); do curl -sk "$R/api/v1/lang" | grep -q '"code":"es"[^}]*"translating":false' && break; sleep 1; done
curl -sk "$R/api/v1/lang" | grep -q '"code":"es","name":"Español"[^}]*"done":100' || fail "the AI translated everything: $(curl -sk $R/api/v1/lang)"
code -X POST -d '{"text":"/cancel","lang":"es"}' $R/api/v1/console >/dev/null; grep -q 'ES:Cancelled' "$W/out" || fail "the AI's translation is used: $(cat $W/out)"
curl -sk "$R/api/v1/lang/es" | grep -q '"ES:Sign in"' || fail "the panel gets the AI's translation"
code -X DELETE $R/api/v1/lang/es >/dev/null
pass "/translate: the connected AI translates the whole farm and saves the language"

echo "== 11d. farm options and divide-and-rule commands"
code $R/api/v1/options >/dev/null; [ "$(jget "d['options']['autosleep']")" = False ] || fail "autosleep must be off by default: $(cat $W/out)"
[ "$(jget "d['options']['split_by_default']")" = True ] || fail "splitting is on by default"
code -X PUT -d '{"autosleep":true,"sleep_after_min":0}' $R/api/v1/options >/dev/null
code $R/api/v1/options >/dev/null; [ "$(jget "(d['options']['autosleep'], d['options']['sleep_after_min'])")" = "(True, 1)" ] || fail "options saved and clamped: $(cat $W/out)"
code -X PUT -d '{"autosleep":false}' $R/api/v1/options >/dev/null
code -X POST -d '{"text":"/split"}' $R/api/v1/console >/dev/null; grep -q 'PF_ITEMS' "$W/out" || fail "/split explains itself: $(cat $W/out)"
code -X POST -d '{"text":"/split range=9-x echo"}' $R/api/v1/console >/dev/null; grep -q 'range' "$W/out" || fail "/split checks its range: $(cat $W/out)"
code -X POST -d '{"text":"/jobs"}' $R/api/v1/console >/dev/null; [ "$(cat $W/out | head -c 1)" = "{" ] || fail "/jobs answers"
pass "Options: autosleep off by default, saved and clamped; /split help and checks, /jobs"
code -X PUT -d '{"auto_place":false}' $R/api/v1/options >/dev/null
[ "$(code -X POST $R/api/v1/apps/files/install)" = 409 ] && grep -q '@pc1' "$W/out" || fail "with auto_place off an install must name its computer: $(cat $W/out)"
code -X PUT -d '{"ai_tasks":false}' $R/api/v1/options >/dev/null
code -X POST -d '{"text":"what is the weather"}' $R/api/v1/console >/dev/null; grep -qi 'switched off\|выключен' "$W/out" || fail "with ai_tasks off plain text is not sent to the AI: $(cat $W/out)"
code -X POST -d '{"text":"/options"}' $R/api/v1/console >/dev/null; grep -q 'auto_place' "$W/out" && grep -q '⛔' "$W/out" || fail "/options lists the switches: $(cat $W/out)"
code -X POST -d '{"text":"/option ai_tasks on"}' $R/api/v1/console >/dev/null
code -X PUT -d '{"bogus":true}' $R/api/v1/options >/dev/null; [ "$(cat $W/out | head -c 2)" != "" ] || true
[ "$(code -X PUT -d '{"bogus":true}' $R/api/v1/options)" = 400 ] || fail "an unknown option is refused"
code -X PUT -d '{"all_manual":true}' $R/api/v1/options >/dev/null
code $R/api/v1/options >/dev/null
[ "$(jget "(d['options']['auto_place'], d['options']['ai_tasks'], d['options']['split_by_default'], d['approval'], d['options']['discover_allowed'])")" = "(False, False, False, 'strict', False)" ] || fail "everything by hand: $(cat $W/out)"
code -X PUT -d '{"ai_tasks":true,"auto_place":true,"auto_move":true,"auto_lite":true,"split_by_default":true,"auto_install":true,"auto_yes":true,"lang_topup":true,"auto_update":true}' $R/api/v1/options >/dev/null
code -X PUT -d '{"approval":"trusted"}' $R/api/v1/settings/approval >/dev/null
pass "every automatic action has a switch: auto_place, ai_tasks, /options, /option, everything by hand"
[ "$(code -X PUT -d '{"on":true}' $R/api/v1/ssh2fa)" = 409 ] && grep -q 'two-factor sign-in for the panel first' "$W/out" || fail "two-factor SSH needs the panel's 2FA first: $(cat $W/out)"
code -X POST $R/api/v1/vpn/detect >/dev/null; jget "d['found']" >/dev/null || fail "VPN detection answers: $(cat $W/out)"
[ "$(code -X PUT -d '{"config":"client\ndev tun\nremote nl.example.com 1194\n"}' $R/api/v1/vpn/pentest)" = 400 ] && grep -q 'WireGuard or AmneziaWG' "$W/out" || fail "the pentest point refuses OpenVPN: $(cat $W/out)"
[ "$(code -X PUT -d '{"config":"[Interface]\nPrivateKey = a\nAddress = 10.5.0.2/32; reboot\n[Peer]\nEndpoint = 1.2.3.4:1\n"}' $R/api/v1/vpn/farm)" = 400 ] || fail "a bad Address is refused"
[ "$(code -X PUT -d '{"path":"/etc/shadow"}' $R/api/v1/vpn/farm)" = 400 ] || fail "only found config files can be used"
[ "$(code -X PUT -d '{"client":"evilvpn"}' $R/api/v1/vpn/farm)" = 400 ] || fail "only known VPN clients"
[ "$(code -X PUT -d '{"client":"nordvpn"}' $R/api/v1/vpn/pentest)" = 400 ] || fail "a VPN client cannot be the pentest point"
code -X POST -d '{"text":"/vpn"}' $R/api/v1/console >/dev/null; grep -q '/vpn detect' "$W/out" || fail "/vpn explains itself"
code $R/api/v1/vpn >/dev/null; [ "$(jget "(d['vpn']['farm'], d['vpn']['pentest'], d['ssh_2fa'])")" = "(None, None, False)" ] || fail "nothing switched on by the refused calls: $(cat $W/out)"
pass "outside VPN: checks before anything runs (pentest point WireGuard only, safe addresses, known files and clients); two-factor SSH needs the panel's 2FA"

echo "== 12. dangerous actions from Telegram: a fresh 2FA code every time"
totp() { python3 -c "import hmac,hashlib,struct,time,base64,sys;k=base64.b32decode(sys.argv[1]+'='*(-len(sys.argv[1])%8));c=int(time.time()//30)+int(sys.argv[2]);h=hmac.new(k,struct.pack('>Q',c),hashlib.sha1).digest();o=h[19]&15;print('%06d'%((struct.unpack('>I',h[o:o+4])[0]&0x7fffffff)%1000000))" "$1" "$2"; }
code $R/api/v1/telegram >/dev/null; CODE=$(jget "d['pair_code']")
inject "{\"message\":{\"chat\":{\"id\":556},\"text\":\"/start $CODE\"}}"
for i in $(seq 1 40); do grep -q '"chat_id": 556, "text": "✅ Paired' "$W/tg.log" && break; sleep 0.5; done
[ "$(code -X POST -d '{}' $R/api/v1/auth/2fa/setup)" = 200 ] || fail "2FA setup"
SEC=$(jget "d['secret']"); grep -q "<svg" "$W/out" || fail "QR code for the app"
[ "$(code -X POST -d '{"code":"000000"}' $R/api/v1/auth/2fa/enable)" = 400 ] || fail "wrong first code refused"
[ "$(code -X POST -d "{\"code\":\"$(totp $SEC 0)\"}" $R/api/v1/auth/2fa/enable)" = 200 ] || fail "2FA on"
[ "$(code $R/api/v1/brain)" = 401 ] || fail "the admin token alone no longer opens the API"
inject '{"message":{"chat":{"id":556},"text":"RISKY: wipe the cache"}}'
for i in $(seq 1 60); do grep -q '"chat_id": 556, "reply_markup".*callback_data": "y:' "$W/tg.log" && break; sleep 0.5; done
TID2=$(grep '"chat_id": 556, "reply_markup".*callback_data": "y:' "$W/tg.log" | tail -1 | python3 -c "import json,sys;print(json.loads(sys.stdin.read())['reply_markup']['inline_keyboard'][0][0]['callback_data'][2:])") || fail "approval buttons"
inject "{\"callback_query\":{\"id\":\"q3\",\"data\":\"y:$TID2\",\"message\":{\"chat\":{\"id\":556}}}}"
tg_wait "send the 6-digit code"
inject '{"message":{"chat":{"id":556},"text":"111111"}}'
tg_wait "Wrong code"
inject "{\"message\":{\"chat\":{\"id\":556},\"text\":\"$(totp $SEC 1)\"}}"
tg_wait "risky done"
pass "2FA turned on in the panel; a risky step allowed from Telegram only with a fresh code"
inject '{"message":{"chat":{"id":556},"text":"/log 5"}}'
tg_wait "Журнал"

asks() { grep -c "send the 6-digit code" "$W/tg.log"; }
inject '{"message":{"chat":{"id":556},"text":"/sh echo pf-safe-line"}}'
tg_wait "pf-safe-line"
n=$(asks); inject '{"message":{"chat":{"id":556},"text":"/sh apt install pf-nothing-here"}}'
for i in $(seq 1 40); do [ "$(asks)" -gt "$n" ] && break; sleep 0.5; done; [ "$(asks)" -gt "$n" ] || fail "a package install from Telegram asks for the code"
inject '{"message":{"chat":{"id":556},"text":"/2fa off"}}'
tg_wait "loosened only in the panel"
inject '{"message":{"chat":{"id":556},"text":"/2fa all"}}'
tg_wait "2FA code in Telegram: all"
n=$(asks); inject '{"message":{"chat":{"id":556},"text":"/sh echo pf-all-line"}}'
for i in $(seq 1 40); do [ "$(asks)" -gt "$n" ] && break; sleep 0.5; done; [ "$(asks)" -gt "$n" ] || fail "with 'all' every command asks for the code"
pass "2FA in Telegram: by default only for changes (a read runs, an install asks); the chat can tighten it, not loosen it"

echo "== the owner's hidden log: everything, chained, only with a fresh 2FA code"
[ "$(m -X POST -d '{"token":"wrong-token","code":"123456"}' $R/api/v1/login)" = 401 ] || fail "a wrong sign-in"
sleep $((31 - $(date +%s) % 30))
[ "$(m -X POST -d "{\"token\":\"$T\",\"code\":\"$(totp $SEC 1)\"}" $R/api/v1/login)" = 200 ] || fail "the owner signs in: $(cat $W/out)"
OW="Authorization: Bearer $(jget 'd["session"]')"
[ "$(m -H "$OW" $R/api/v1/forensic)" = 403 ] || fail "no code, no hidden log"
[ "$(m -H "$OW" "$R/api/v1/forensic?code=000000")" = 403 ] || fail "a wrong code"
[ "$(m -H "$OA" "$R/api/v1/forensic?code=$(totp $SEC 1)")" = 403 ] || [ "$(m -H "$OA" "$R/api/v1/forensic?code=$(totp $SEC 1)")" = 401 ] || fail "an account never reads it"
[ "$(m -H "$OW" "$R/api/v1/forensic?code=$(totp $SEC 1)")" = 403 ] || fail "the code just used to sign in does not open it again"
sleep $((31 - $(date +%s) % 30))
[ "$(m -H "$OW" "$R/api/v1/forensic?code=$(totp $SEC 1)")" = 200 ] || fail "the owner with a fresh code: $(cat $W/out)"
python3 - "$W/out" <<'PY' || fail "what the hidden log holds: $(head -c 1500 $W/out)"
import json, sys
d = json.load(open(sys.argv[1]))
rs = d["records"]
what = lambda w, st=None: any(r["what"] == w and (st is None or r.get("status") == st) for r in rs)
assert d["intact"], d
assert what("POST /api/v1/login", 401), "the failed sign-in, with its address"
assert any(r["what"] == "POST /api/v1/login" and r["ip"] == "127.0.0.1" for r in rs)
assert what("GET /api/v1/forensic", 403), "the refused read of the hidden log"
assert what("POST /api/v1/auth/2fa/enable", 200), "turning 2FA on"
assert any(r["what"].startswith("telegram message") and r["who"] == "telegram:556" for r in rs), "Telegram messages"
assert any(r["what"] == "POST /api/v1/vault" for r in rs), "the vault"
assert not any(x in r.get("detail", "") for r in rs for x in ("wrong-token", "admintoken-0123", "code=0")), "no secrets in it"
PY
[ "$(m -H "$OW" "$R/api/v1/forensic?q=telegram")" = 200 ] || fail "after a code, the owner searches without a new one for a while"
[ "$(m -H "$OW" "$R/api/v1/forensic/export")" = 200 ] && grep -q '"hash"' "$W/out" || fail "export"
[ "$(m -H "$OW" "$R/api/v1/history?limit=500")" = 200 ] && ! grep -q 'forensic' "$W/out" || fail "the hidden log does not show in the ordinary one"
F=$(ls "$W"/forensic-reg/*.jsonl | head -1); [ -n "$F" ] && [ "$(stat -c %a "$F")" = 600 ] || fail "root-only file"
python3 - "$F" <<'PY'
import sys
p = sys.argv[1]; lines = open(p).read().splitlines()
lines[2] = lines[2].replace('"who":"', '"who":"x', 1)
open(p, "w").write("\n".join(lines) + "\n")
PY
[ "$(m -H "$OW" "$R/api/v1/forensic")" = 200 ] && grep -q '"intact":false' "$W/out" && grep -q 'changed after it was written' "$W/out" || fail "a changed line shows: $(head -c 400 $W/out)"
pass "hidden log: failed sign-ins with the address, changes, Telegram, reads; only the owner with a code; chained, a changed line shows"

echo "ALL SPIDER CHECKS PASSED"
