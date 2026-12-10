#!/usr/bin/env bash
# After deploy/install-home.sh on a fresh machine: what a beginner's next steps need works.
#   - the panel answers, new computers wait for approval (strict);
#   - the file server gives install-node.sh pointed at this farm, the agent, k3s and the farm's CA;
#   - the panel shows the one-line join command;
#   - a second computer (here a second agent, dry-run) appears waiting, and is approved with its
#     pairing code: with a wrong code it is not.
set -euo pipefail
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; sudo journalctl -u pf-registry --no-pager | tail -n 40 || true; exit 1; }
IP=$(ip -4 route get 1.1.1.1 | awk '{for (i = 1; i <= NF; i++) if ($i == "src") { print $(i + 1); exit }}')
R=https://$IP:7700
J='Content-Type: application/json'
curl -sfk $R/healthz >/dev/null || fail "panel"
sudo grep -q '^approval = "strict"' /etc/pf/registry.toml || fail "strict approval"
pass "the panel answers at $R; new computers wait for approval"

curl -sf http://$IP:8080/install-node.sh > /tmp/in.sh || fail "install-node.sh"
grep -q "REGISTRY=\"\${REGISTRY:-$R}\"" /tmp/in.sh || fail "install-node.sh points elsewhere: $(grep REGISTRY= /tmp/in.sh)"
grep -q "pairing-code" /tmp/in.sh || fail "install-node.sh does not print the pairing code"
for f in bin/pf-agent bin/k3s ca.crt units/pf-agent.service; do curl -sfI http://$IP:8080/$f >/dev/null || fail "$f"; done
[ "$(curl -sf http://$IP:8080/ca.crt | sha256sum | cut -c1-16)" = "$(sudo sha256sum /etc/pf/ca.crt | cut -c1-16)" ] || fail "the CA served differs"
pass "install-node.sh, the agent, k3s and the farm's CA are served on :8080"

TOKEN=$(sudo sed -n 's/^admin_token = "\(.*\)"/\1/p' /etc/pf/registry.toml)
SEC=$(sudo sed -n 's/^totp_secret = "\(.*\)"/\1/p' /etc/pf/registry.toml)
S=$(curl -sfk -X POST -H "$J" -d "{\"token\":\"$TOKEN\",\"code\":\"$(python3 lab/e2e/totp.py "$SEC")\"}" $R/api/v1/login | python3 -c 'import sys,json;print(json.load(sys.stdin)["session"])') || fail "sign in"
A="Authorization: Bearer $S"
curl -sfk -H "$A" $R/api/v1/settings > /tmp/ov.json || fail "settings"  # as a browser asks (HTTP/2 when offered)
grep -q "install-node.sh" /tmp/ov.json || fail "the panel shows no join command: $(head -c 300 /tmp/ov.json)"
pass "the panel shows: $(python3 -c "import json;print(json.load(open('/tmp/ov.json')).get('join_command',''))")"

sudo mkdir -p /tmp/node2
# As install-node.sh does: the code first (it creates the identity), then the agent.
CODE=$(sudo /usr/local/bin/pf-agent --state-dir /tmp/node2 --dry-run --pairing-code 2>/dev/null)
echo "$CODE" | grep -Eq '^[0-9]{6}$' || fail "the pairing code: $CODE"
sudo /usr/local/bin/pf-agent --registry $R --machine-id second-computer --state-dir /tmp/node2 --dry-run --poll-secs 2 > /tmp/node2.log 2>&1 &
ID=""
for i in $(seq 1 30); do
  ID=$(curl -sfk -H "$A" $R/api/v1/nodes | python3 -c 'import sys,json;n=[x for x in json.load(sys.stdin) if x["passport"]["machine_id"]=="second-computer"];print(n[0]["node_id"] if n else "")')
  [ -n "$ID" ] && break; sleep 1
done
[ -n "$ID" ] || fail "the second computer does not appear: $(tail -5 /tmp/node2.log)"
ST=$(curl -sfk -H "$A" $R/api/v1/nodes | python3 -c "import sys,json;print([x for x in json.load(sys.stdin) if x['node_id']=='$ID'][0]['status'])")
[ "$ST" = pending ] || fail "it should wait for approval, it is $ST"
pass "the second computer waits for approval (code $CODE)"
[ "$(curl -sk -o /dev/null -w '%{http_code}' -X POST -H "$A" "$R/api/v1/nodes/$ID/approve?code=000000")" = 403 ] || fail "a wrong code approved it"
C=$(curl -sk -o /dev/null -w '%{http_code}' -X POST -H "$A" "$R/api/v1/nodes/$ID/approve?code=$CODE"); case "$C" in 200|204) ;; *) fail "its code did not approve it ($C)" ;; esac
pass "a wrong code is refused; its own code approves it"
echo "ALL HOME INSTALL CHECKS PASSED"
