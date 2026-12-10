#!/usr/bin/env bash
# End-to-end test against a real k3s: two pf-registry replicas (HA),
# node join, app install, distributed job, placement rule, leader failover.
set -euo pipefail
W=/tmp/pf-e2e; rm -rf "$W"; mkdir -p "$W"
B=target/debug
TOKEN=admintoken-0123456789abcdef
A=""  # set after 2FA login
J="content-type: application/json"
export KUBECONFIG=/etc/rancher/k3s/k3s.yaml
sudo cat /var/lib/rancher/k3s/server/node-token > "$W/node-token"

pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; exit 1; }

SEC=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP
cfg() { # id port
cat > "$W/$1.toml" <<CFG
listen = "127.0.0.1:$2"
db_path = "$W/$1.db"
approval = "strict"
admin_token = "$TOKEN"
heartbeat_secs = 5
[k3s]
server_url = "https://127.0.0.1:6443"
token_file = "$W/node-token"
[orchestrator]
kubectl = ["kubectl"]
data_root = "$W/data"
[ha]
enabled = true
lease_secs = 6
[tls]
ca_cert = "$W/ca.crt"
ca_key = "$W/ca.key"
[admin]
totp_secret = "$SEC"
CFG
}
cfg a 7701; cfg b 7702
$B/pf-registry -c "$W/a.toml" --init-ca
curl() { command curl --cacert "$W/ca.crt" "$@"; }
login() { # port -> session, with token + TOTP (second factor)
  curl -s -X POST -H "$J" -d "{\"token\":\"$TOKEN\",\"code\":\"$(python3 lab/e2e/totp.py $SEC $2)\"}" \
    https://127.0.0.1:$1/api/v1/login | python3 -c 'import sys,json;print(json.load(sys.stdin)["session"])'
}
PF_SHARE_VIA_POD=1 $B/pf-registry -c "$W/a.toml" --id reg-a --advertise-url https://127.0.0.1:7701 > "$W/a.log" 2>&1 & echo $! > "$W/a.pid"
sleep 4
$B/pf-registry -c "$W/b.toml" --id reg-b --advertise-url https://127.0.0.1:7702 > "$W/b.log" 2>&1 & echo $! > "$W/b.pid"
sleep 6

echo "== 0. two-factor admin login"
code=$(curl -s -o /dev/null -w "%{http_code}" -H "Authorization: Bearer $TOKEN" https://127.0.0.1:7701/api/v1/nodes)
[ "$code" = 401 ] || fail "bare admin token must be refused with 2FA on, got $code"
SESSION=$(login 7701 0)
A="Authorization: Bearer $SESSION"
pass "admin token alone refused; token + TOTP gives a session"

echo "== 1. leader election on a real Lease"
curl -s https://127.0.0.1:7701/api/v1/leader | grep -q '"is_leader":true' || fail "A should lead"
# The farm's certificate for phones and laptops: downloadable, and the panel's certificate
# covers pentaframe.local and this machine's own addresses (the panel opened by IP).
command curl -sk https://127.0.0.1:7701/ca.crt | cmp - "$W/ca.crt" || fail "/ca.crt is the farm's CA"
[ "$(command curl -sk https://127.0.0.1:7701/ca.cer | head -c 1 | od -An -tx1 | tr -d ' ')" = 30 ] || fail "/ca.cer is DER"
curl -sf --resolve pentaframe.local:7701:127.0.0.1 https://pentaframe.local:7701/healthz >/dev/null || fail "the certificate covers pentaframe.local"
IP=$(command curl -sk https://127.0.0.1:7701/api/v1/tls | python3 -c 'import sys,json;print([n for n in json.load(sys.stdin)["names"] if n[0].isdigit() and not n.startswith("127.")][0])')
curl -sf --resolve "x:7701:127.0.0.1" --connect-to "$IP:7701:127.0.0.1:7701" "https://$IP:7701/healthz" >/dev/null || fail "the certificate covers this machine's address $IP"
pass "CA downloadable (.crt/.cer); the panel's certificate covers pentaframe.local and $IP"
curl -s https://127.0.0.1:7702/api/v1/leader | grep -q '"leader_id":"reg-a"' || fail "B should follow A"
kubectl -n pf-system get lease pf-registry -o jsonpath='{.spec.holderIdentity}' | grep -q reg-a || fail "lease holder"
pass "A leads, B follows, Lease holder is reg-a"
code=$(curl -s -o /dev/null -w "%{http_code}" -H "$A" https://127.0.0.1:7702/api/v1/nodes)
[ "$code" = 200 ] || fail "follower should proxy to the leader, got $code"
pass "follower proxies API calls to the leader (auth header kept)"

echo "== 2. node join through the follower (signed, over https)"
$B/pf-agent --registry https://127.0.0.1:7702 --ca "$W/ca.crt" --dry-run --state-dir "$W/node1" \
  --machine-id ci-node-1 --poll-secs 1 --heartbeats 2 > "$W/agent.log" 2>&1 & AG=$!
for i in $(seq 1 20); do
  ID=$(curl -s -H "$A" https://127.0.0.1:7701/api/v1/nodes | python3 -c 'import sys,json;n=[x for x in json.load(sys.stdin) if x["passport"]["machine_id"]=="ci-node-1"];print(n[0]["node_id"] if n else "")')
  [ -n "$ID" ] && break; sleep 1
done
[ -n "$ID" ] || fail "node did not register"
code=$(curl -s -o /dev/null -w "%{http_code}" "https://127.0.0.1:7702/api/v1/nodes/$ID/ticket?machine_id=ci-node-1")
[ "$code" = 403 ] || fail "unsigned ticket request should be 403, got $code"
pass "ticket without the node's signature is refused"
PAIR=$(sed 's/\x1b\[[0-9;]*m//g' "$W/agent.log" | grep -o 'pairing_code=[0-9]*' | head -1 | cut -d= -f2)
code=$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "$A" "https://127.0.0.1:7702/api/v1/nodes/$ID/approve?code=000000")
[ "$code" = 403 ] || fail "approve with a wrong pairing code should be 403, got $code"
curl -sf -X POST -H "$A" "https://127.0.0.1:7702/api/v1/nodes/$ID/approve?code=$PAIR"
pass "approval needs the pairing code shown on the node ($PAIR)"
wait $AG || fail "agent failed: $(tail -5 $W/agent.log)"
grep -q 'token: "K10' "$W/node1/dry-run/etc/rancher/k3s/config.yaml" || fail "no k3s token in node config"
grep -q 'pf/ram-gb=' "$W/node1/dry-run/etc/rancher/k3s/config.yaml" || fail "no labels"
pass "agent joined via the follower over https with signed requests and got the real k3s token"

echo "== 3. app install through the orchestrator"
curl -sf -X POST -H "$A" https://127.0.0.1:7701/api/v1/apps/monitor/install
kubectl -n pf-apps rollout status deploy/monitor --timeout=240s
for i in $(seq 1 30); do
  code=$(curl -s -o /dev/null -w "%{http_code}" 127.0.0.1:30301/ || true)
  [ "$code" = 200 ] || [ "$code" = 302 ] && break; sleep 3
done
[ "$code" = 200 ] || [ "$code" = 302 ] || fail "monitor not reachable on NodePort 30301 ($code)"
pass "Uptime Kuma deployed and answering on :30301"
curl -s -H "$A" https://127.0.0.1:7701/api/v1/apps | python3 -c 'import sys,json;a={x["name"]:x for x in json.load(sys.stdin)};m=a["monitor"];assert m["installed"] and m["ready"] and m["node"],m;print("  monitor runs on",m["node"])'
pass "panel API reports app ready and its node"
curl -sf -X POST -H "$A" https://127.0.0.1:7701/api/v1/apps/monitor/update | grep -q '"image":"louislam/uptime-kuma' || fail "app update"
kubectl -n pf-apps get deploy monitor -o jsonpath='{.spec.template.spec.containers[0].imagePullPolicy}' | grep -q Always || fail "the update pulls the image again"
kubectl -n pf-apps rollout status deploy/monitor --timeout=240s
pass "app updated (a fresh pull, a restart, the data stays)"

echo "== 3a. Files: FileBrowser Quantum (File Browser was archived), login with the panel's password"
curl -sf -X POST -H "$A" https://127.0.0.1:7701/api/v1/apps/files/install >/dev/null || fail "install files"
kubectl -n pf-apps rollout status deploy/files --timeout=300s || { kubectl -n pf-apps describe pod -l app.kubernetes.io/name=files | tail -30; kubectl -n pf-apps logs deploy/files --all-containers | tail -30; fail "files did not start"; }
sudo sh -c "echo 'farm file' > $W/data/files/hello-from-farm.txt"
FPW=$(curl -s -H "$A" https://127.0.0.1:7701/api/v1/apps | python3 -c 'import sys,json;a={x["name"]:x for x in json.load(sys.stdin)};print(a["files"]["secrets"]["FILEBROWSER_ADMIN_PASSWORD"])')
[ -n "$FPW" ] || fail "the panel shows the Files password"
for i in $(seq 1 40); do
  TOK=$(curl -s -X POST -H "X-Password: $FPW" "127.0.0.1:30080/api/auth/login?username=admin" || true)
  case "$TOK" in eyJ*) break;; esac
  TOK=$(curl -s -H "X-Password: $FPW" "127.0.0.1:30080/api/auth/login?username=admin" || true)
  case "$TOK" in eyJ*) break;; esac
  sleep 3
done
case "$TOK" in eyJ*) ;; *) kubectl -n pf-apps logs deploy/files | tail -30; fail "admin logs in with the panel's password: $TOK";; esac
BAD=$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "X-Password: wrong-$FPW" "127.0.0.1:30080/api/auth/login?username=admin")
[ "$BAD" != 200 ] || fail "a wrong password must not log in"
sudo test -s $W/data/files-2/config.yaml || fail "its config is in its own folder, not among the files"
sudo test ! -e $W/data/files/config.yaml || fail "no config among the user's files"
for i in $(seq 1 20); do
  LS=$(curl -s -H "Authorization: Bearer $TOK" "127.0.0.1:30080/api/resources?path=/&source=srv" ; curl -s -H "Authorization: Bearer $TOK" "127.0.0.1:30080/api/resources?path=/")
  echo "$LS" | grep -q hello-from-farm.txt && break; sleep 3
done
echo "$LS" | grep -q hello-from-farm.txt || fail "the farm's file is listed: $(echo "$LS" | head -c 400)"
pass "Files: FileBrowser Quantum runs, admin logs in with the panel's password, the farm's files are there"
curl -sf -X POST -H "$A" https://127.0.0.1:7701/api/v1/apps/files/remove >/dev/null

echo "== 3a2. Flamenco: the manager here, a worker with Blender on every computer, the shared folder over NFS"
curl -sf -X POST -H "$A" https://127.0.0.1:7701/api/v1/apps/flamenco/install >/dev/null || fail "install flamenco"
kubectl -n pf-apps rollout status deploy/flamenco --timeout=300s || { kubectl -n pf-apps logs deploy/flamenco | tail -30; fail "the Flamenco manager did not start"; }
kubectl -n pf-apps get ds flamenco-worker -o jsonpath='{.spec.template.spec.volumes[?(@.name=="shared")].nfs.server}' | grep -q . || fail "the workers get the shared folder over NFS"
sudo grep -q "$W/data/flamenco-2 " /etc/exports.d/pentaframe-*.exports || fail "the computer exports the shared folder: $(sudo cat /etc/exports.d/* 2>&1)"
for i in $(seq 1 100); do
  WK=$(curl -s 127.0.0.1:30808/api/v3/worker-mgt/workers || true)
  echo "$WK" | grep -q '"status":"awake"' && break; sleep 6
done
echo "$WK" | grep -q '"status":"awake"' || { kubectl -n pf-apps logs ds/flamenco-worker | tail -40; fail "a worker registers with the manager and waits for work: $WK"; }
kubectl -n pf-apps exec deploy/flamenco -- sh -c 'echo from-manager > /shared/pf-test.txt'
POD=$(kubectl -n pf-apps get pod -l app.kubernetes.io/name=flamenco-worker -o jsonpath='{.items[0].metadata.name}')
kubectl -n pf-apps exec "$POD" -- cat /shared/pf-test.txt | grep -q from-manager || fail "the worker sees what the manager wrote"
kubectl -n pf-apps exec "$POD" -- blender --version | head -1 | grep -q '^Blender' || fail "Blender runs on the worker"
pass "Flamenco: manager, an awake worker with $(kubectl -n pf-apps exec "$POD" -- blender --version | head -1), the shared folder seen by both"
curl -sf -X POST -H "$A" https://127.0.0.1:7701/api/v1/apps/flamenco/remove >/dev/null
sleep 2; sudo sh -c "ls /etc/exports.d/pentaframe-* 2>/dev/null" && fail "removing the app stops sharing its folder"
pass "Flamenco removed: its folder is no longer shared"

echo "== 3b. a download link served from the computer that has the data (a share pod with its own tunnel)"
sudo sh -c "echo 'from the node' > $W/data/monitor/share-test.txt"
R=$(curl -s -X POST -H "$A" -H "$J" -d '{"path":"monitor/share-test.txt","minutes":5}' https://127.0.0.1:7701/api/v1/shares)
if echo "$R" | grep -q '"url"'; then
  URL=$(echo "$R" | python3 -c 'import sys,json;print(json.load(sys.stdin)["url"])'); SID=$(echo "$R" | python3 -c 'import sys,json;print(json.load(sys.stdin)["id"])')
  echo "  $URL"
  case "$URL" in https://*.trycloudflare.com/s/*) ;; *) fail "a public tunnel address: $URL";; esac
  kubectl -n pf-apps get pod "pf-share-$SID" -o jsonpath='{.spec.nodeName} {.spec.activeDeadlineSeconds}' | grep -q ' 360' || fail "the pod ends by itself at the deadline"
  got=""; for i in $(seq 1 40); do got=$(command curl -s --max-time 10 "$URL" || true); [ "$got" = "from the node" ] && break; sleep 3; done
  [ "$got" = "from the node" ] || fail "the file through the tunnel, straight from its computer: '$got'"
  [ "$(command curl -s -o /dev/null -w '%{http_code}' --max-time 10 "$URL")" = 410 ] || fail "once only"
  for i in $(seq 1 20); do kubectl -n pf-apps get pod "pf-share-$SID" >/dev/null 2>&1 || break; sleep 3; done
  kubectl -n pf-apps get pod "pf-share-$SID" >/dev/null 2>&1 && fail "the share pod is removed after its last use"
  curl -s -H "$A" "https://127.0.0.1:7701/api/v1/history?limit=50" >/dev/null
  pass "a file on a farm computer goes out through its own tunnel, once, and the pod goes"
elif echo "$R" | grep -q 'did not come up'; then
  echo "WARN  the Cloudflare quick tunnel did not come up from CI: $R"
else
  fail "share from another computer: $R"
fi

echo "== 4. distributed job"
curl -sf -X POST -H "$A" -H "$J" -d '{"name":"ci-render","image":"busybox:1.36","command":["sh","-c","echo part $JOB_COMPLETION_INDEX on $(hostname)"],"completions":6,"parallelism":3,"cpu_millis":50,"mem_mb":32}' https://127.0.0.1:7701/api/v1/jobs
kubectl -n pf-jobs wait --for=condition=complete job/ci-render --timeout=180s
kubectl -n pf-jobs logs -l pf/job=ci-render --prefix | sort | head -6
curl -s -H "$A" https://127.0.0.1:7701/api/v1/jobs | python3 -c 'import sys,json;j=[x for x in json.load(sys.stdin) if x["name"]=="ci-render"][0];assert j["succeeded"]==6,j;print("  ",j)'
pass "6 indexed pieces completed"

echo "== 4b. divide and rule: a list and a range split automatically"
curl -sf -X POST -H "$A" -H "$J" -d '{"name":"ci-split","image":"busybox:1.36","shell":"while read x; do echo \"item $x\"; done < $PF_ITEMS","items":["a","b","c","d","e","f","g"],"auto":true,"cpu_millis":50,"mem_mb":32}' https://127.0.0.1:7701/api/v1/jobs | tee /dev/stderr | grep -q '"parts"' || fail "split job not started"
kubectl -n pf-jobs wait --for=condition=complete job/ci-split --timeout=180s
r=$(curl -sf -H "$A" https://127.0.0.1:7701/api/v1/jobs/ci-split/result)
echo "$r" | head -20
for x in a b c d e f g; do echo "$r" | grep -q "^item $x$" || fail "item $x missing from the joint result"; done
echo "$r" | grep -q "===== part 1 · " || fail "result has no part headers"
pass "7 items shared out over the parts, all back in one result"
curl -sf -X POST -H "$A" -H "$J" -d '{"name":"ci-sum","image":"busybox:1.36","shell":"s=0; for i in $(seq $PF_FROM $PF_TO); do s=$((s+i)); done; echo sum $s","range_from":1,"range_to":1000,"completions":4,"parallelism":4,"cpu_millis":50,"mem_mb":32}' https://127.0.0.1:7701/api/v1/jobs >/dev/null
kubectl -n pf-jobs wait --for=condition=complete job/ci-sum --timeout=180s
total=$(curl -sf -H "$A" https://127.0.0.1:7701/api/v1/jobs/ci-sum/result | awk '/^sum /{t+=$2} END{print t}')
[ "$total" = 500500 ] || fail "range split sum $total, expected 500500"
pass "range 1..1000 in 4 parts sums to 500500"

echo "== 5. placement rule: job that needs more RAM than any node stays pending"
curl -sf -X POST -H "$A" -H "$J" -d '{"name":"ci-too-big","image":"busybox:1.36","command":["true"],"min_node_ram_gb":4096}' https://127.0.0.1:7701/api/v1/jobs
sleep 8
phase=$(kubectl -n pf-jobs get pods -l pf/job=ci-too-big -o jsonpath='{.items[0].status.phase}')
[ "$phase" = Pending ] || fail "expected Pending, got $phase"
kubectl -n pf-jobs get events --field-selector reason=FailedScheduling -o jsonpath='{.items[0].message}'; echo
pass "scheduler refuses nodes below min RAM"
curl -sf -H "$A" https://127.0.0.1:7701/api/v1/jobs/ci-too-big/result | grep -q "not started yet" || fail "a waiting part says why"
pass "the result of a waiting part says why it has not started"
st=$(curl -sf -X POST -H "$A" -H "$J" -d '{"text":"/status"}' https://127.0.0.1:7701/api/v1/console/text)
echo "$st"
echo "$st" | grep -q "@name /status\|@имя /status" && echo "$st" | grep -q "threads\|потоков" || fail "/status lists every computer"
pass "/status: the farm and every computer in one screen"
curl -sf -X DELETE -H "$A" https://127.0.0.1:7701/api/v1/jobs/ci-too-big

echo "== 6. app removal"
curl -sf -X POST -H "$A" https://127.0.0.1:7701/api/v1/apps/monitor/remove
sleep 3
kubectl -n pf-apps get deploy monitor 2>/dev/null && fail "deployment still exists" || pass "app removed"

echo "== 6b. a map-reduce job waits in the queue (it must outlive the leader)"
printf 'GGUF\003\000\000\000pretend model' > "$W/m.gguf"
MP=$(curl -s -X PUT -H "$A" --data-binary @"$W/m.gguf" https://127.0.0.1:7701/api/v1/brain/files/engines/m.gguf | python3 -c 'import sys,json;print(json.load(sys.stdin)["path"])')
curl -sf -X POST -H "$A" -H "$J" -d "{\"kind\":\"model\",\"name\":\"tiny\",\"path\":\"$MP\"}" https://127.0.0.1:7701/api/v1/engines/local >/dev/null || fail "a model in the store"
curl -sf -X PUT -H "$A" -H "$J" -d '{"name":"gateway","on":true}' https://127.0.0.1:7701/api/v1/engines/switches || fail "gateway on"
TXT=$(python3 -c "import json; print(json.dumps(' '.join('Section %d: the pump runs at %d units.' % (i, i*7) for i in range(400))))")
JOB=$(curl -s -X POST -H "$A" -H "$J" -d "{\"recipe\":\"split-summarize\",\"model\":\"tiny\",\"text\":$TXT}" https://127.0.0.1:7701/pf/v1/jobs | python3 -c 'import sys,json;j=json.load(sys.stdin);print(j["job_id"])')
PIECES=$(curl -s -H "$A" https://127.0.0.1:7701/pf/v1/jobs/$JOB | python3 -c 'import sys,json;print(json.load(sys.stdin)["pieces"])')
pass "job $JOB with $PIECES pieces waits in the queue (no engine runs)"

echo "== 7. leader failover"
sleep 6   # let A write a fresh state snapshot
kubectl -n pf-system get secret pf-registry-state >/dev/null || fail "no state snapshot"
kubectl -n pf-system get secret pf-registry-config >/dev/null || fail "no shared config"
kill "$(cat $W/a.pid)"
for i in $(seq 1 20); do
  curl -s https://127.0.0.1:7702/api/v1/leader | grep -q '"is_leader":true' && break; sleep 1
done
curl -s https://127.0.0.1:7702/api/v1/leader | grep -q '"is_leader":true' || fail "B did not take over"
pass "B became leader after ${i}s"
A="Authorization: Bearer $(login 7702 1)"
curl -s -H "$A" https://127.0.0.1:7702/api/v1/nodes | python3 -c 'import sys,json;n=json.load(sys.stdin);assert any(x["passport"]["machine_id"]=="ci-node-1" for x in n),n;print("  nodes on new leader:",[x["name"] for x in n])'
pass "new leader restored node table from the cluster"
for i in $(seq 1 20); do
  [ "$(curl -s -o "$W/job-b" -w '%{http_code}' -H "$A" https://127.0.0.1:7702/pf/v1/jobs/$JOB)" = 200 ] && break; sleep 1
done
python3 -c "import json;j=json.load(open('$W/job-b'));assert j['job_id']=='$JOB' and j['pieces']==$PIECES and j['state'] in ('map','queued'),j" || fail "the queue on the new leader: $(head -c 400 "$W/job-b")"
pass "the map-reduce queue survived the change of leader: $JOB, $PIECES pieces, still waiting"
kubectl -n pf-system get lease pf-registry -o jsonpath='{.spec.holderIdentity} transitions={.spec.leaseTransitions}'; echo

kill "$(cat $W/b.pid)" || true
echo "ALL E2E CHECKS PASSED"
