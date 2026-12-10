#!/usr/bin/env bash
# Outside VPN for real: a fake VPN provider (WireGuard in its own network namespace),
# the pentest point (a tunnel in the namespace pfpt, the only way out) and the farm point
# (here routed only to the provider's network, so the test machine keeps its internet).
# Runs as root (CI: sudo).
set -euo pipefail
B=${B:-target/debug}
[ "$(id -u)" = 0 ] || exec sudo -E env "PATH=$PATH" B="$B" bash "$0" "$@"
W=$(mktemp -d)
T=vpn-admin-token-0123456789abcdef
R=http://127.0.0.1:7824
A="Authorization: Bearer $T"; J="Content-Type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; tail -n 30 "$W/reg.log"; exit 1; }
cleanup() {
  kill $(jobs -p) 2>/dev/null || true
  ip netns del prov 2>/dev/null || true; ip netns del pfpt 2>/dev/null || true; ip netns del pfptw 2>/dev/null || true
  ip link del vprov 2>/dev/null || true
  ip link show pfvpn >/dev/null 2>&1 && wg-quick down pfvpn 2>/dev/null || true
}
trap cleanup EXIT
command -v wg >/dev/null || apt-get install -y -qq wireguard-tools >/dev/null

# The provider: 10.200.0.2 on a veth, WireGuard 10.99.0.1/24 on port 51999.
ip netns add prov
ip link add vprov type veth peer name vprov-in
ip link set vprov-in netns prov
ip addr add 10.200.0.1/30 dev vprov; ip link set vprov up
ip -n prov addr add 10.200.0.2/30 dev vprov-in; ip -n prov link set vprov-in up; ip -n prov link set lo up
PK=$(wg genkey); PUB=$(echo "$PK" | wg pubkey)
CK=$(wg genkey); CPUB=$(echo "$CK" | wg pubkey)
CK2=$(wg genkey); CPUB2=$(echo "$CK2" | wg pubkey)
ip -n prov link add wgp type wireguard
ip netns exec prov wg set wgp private-key <(echo "$PK") listen-port 51999 peer "$CPUB" allowed-ips 10.99.0.2/32 peer "$CPUB2" allowed-ips 10.99.0.3/32
ip -n prov addr add 10.99.0.1/24 dev wgp; ip -n prov link set wgp up

cat > "$W/reg.toml" <<CFG
listen = "127.0.0.1:7824"
db_path = "$W/reg.db"
admin_token = "$T"
[k3s]
server_url = "https://127.0.0.1:6443"
token_file = "$W/node-token"
[orchestrator]
dry_run_dir = "$W/dry"
[tls]
enabled = false
[brain]
runner = ["bash", "-c"]
command_timeout_secs = 120
CFG
mkdir -p "$W/dry"
$B/pf-registry -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.3; done
curl -sf $R/healthz >/dev/null || fail "the registry did not start"

conf() { # private key, address, allowed
  printf '[Interface]\nPrivateKey = %s\nAddress = %s\nDNS = 10.99.0.1\nPostUp = touch %s/pwned\n\n[Peer]\nPublicKey = %s\nEndpoint = 10.200.0.2:51999\nAllowedIPs = %s\nPersistentKeepalive = 5\n' "$1" "$2" "$W" "$PUB" "$3"
}
body() { python3 -c 'import json,sys; print(json.dumps({"config": sys.stdin.read(), "name": sys.argv[1]}))' "$1"; }

echo "== pentest point: Kali/Parrot go out only through it"
conf "$CK" 10.99.0.2/32 0.0.0.0/0 | body test-provider > "$W/pt.json"
curl -s -X PUT -H "$A" -H "$J" --data @"$W/pt.json" $R/api/v1/vpn/pentest > "$W/out"; grep -q 'up: pentest point' "$W/out" || fail "pentest point up: $(cat $W/out)"
[ -e "$W/pwned" ] && fail "PostUp from an uploaded config must never run"
ip netns exec pfpt ping -c1 -W3 10.99.0.1 >/dev/null || fail "through the tunnel to the provider"
[ "$(ip -n pfpt -o link show | awk -F': ' '{print $2}' | cut -d@ -f1 | sort | tr '\n' ' ')" = "lo pfpt " ] || fail "the namespace has only the tunnel: $(ip -n pfpt -o link show)"
ip netns exec pfpt ping -c1 -W2 10.200.0.1 >/dev/null 2>&1 && fail "no direct way out of the pentest namespace"
grep -q 'nameserver 10.99.0.1' /etc/netns/pfpt/resolv.conf || fail "the VPN's DNS inside the namespace"
pass "pentest point: tunnel in its own namespace, VPN DNS, no direct way out, PostUp ignored"

echo "== /split with Kali on every computer: a bridge to the pentest point"
curl -s -X POST -H "$A" -H "$J" -d '{"name":"pt-scan","image":"kali","shell":"nmap -sV $(cat $PF_ITEMS)","items":["10.99.0.1","10.99.0.5"]}' $R/api/v1/jobs > "$W/out"
grep -q '"name":"pt-scan"' "$W/out" || fail "pentest split: $(cat $W/out)"
M="$W/dry/job-pt-scan.json"
python3 - "$M" <<'PY' || fail "the pentest split's manifest: $(cat $M)"
import json, sys
job = [i for i in json.load(open(sys.argv[1]))["items"] if i["kind"] == "Job"][0]
spec = job["spec"]["template"]["spec"]; c = spec["containers"][0]
assert c["image"] == "docker.io/kalilinux/kali-rolling:latest", c["image"]
assert "nsenter --net=/run/netns/pfpt" in c["command"][2] and c["securityContext"]["privileged"], c
assert spec["dnsConfig"]["nameservers"] == ["10.99.0.1"] and spec["dnsPolicy"] == "None", spec
assert "kubernetes.io/hostname" in json.dumps(spec["affinity"]), spec["affinity"]
assert job["metadata"]["labels"]["pf/vpn"] == "pentest"
PY
ip -n pfpt link show pfptb >/dev/null || fail "the bridge lives in the pentest namespace"
SPUB=$(ip netns exec pfpt wg show pfptb public-key)
# Another computer (here a second namespace next to the main one): its only way out is the bridge.
NS=pfptw ADDR=10.76.0.9 EP=127.0.0.1:51840 SPUB="$SPUB" DNS=10.99.0.1 sh deploy/pentest-bridge.sh client > "$W/cl" || fail "bridge client: $(cat $W/cl)"
CPUBW=$(sed -n 's/^PUB //p' "$W/cl")
echo "$CPUBW 10.76.0.9" | sh deploy/pentest-bridge.sh peer > /dev/null
bridge_debug() {
  echo "--- client"; ip netns exec pfptw wg show; ip -n pfptw addr; ip -n pfptw route
  echo "--- server"; ip netns exec pfpt wg show; ip -n pfpt addr; ip -n pfpt route; ip netns exec pfpt nft list ruleset; ip netns exec pfpt sysctl net.ipv4.ip_forward
  echo "--- host"; ss -lunp | grep -E '518|519' || true
}
ok=; for i in 1 2 3 4 5; do ip netns exec pfptw ping -c1 -W2 10.99.0.1 >/dev/null 2>&1 && { ok=1; break; }; done
[ -n "$ok" ] || { bridge_debug; fail "another computer reaches the VPN through the bridge and the pentest tunnel"; }
[ "$(ip -n pfptw -o link show | awk -F': ' '{print $2}' | cut -d@ -f1 | sort | tr '\n' ' ')" = "lo pfpt " ] || fail "the other computer's namespace has only the bridge"
ip netns exec pfptw ping -c1 -W2 10.200.0.1 >/dev/null 2>&1 && fail "no direct way out for the other computer"
grep -q 'nameserver 10.99.0.1' /etc/netns/pfptw/resolv.conf || fail "the VPN's DNS on the other computer"
pass "pentest split: Kali parts on every computer, through the bridge, VPN DNS, no direct way out"

ip -n prov link set wgp down
ip netns exec pfpt ping -c1 -W2 10.99.0.1 >/dev/null 2>&1 && fail "provider down: nothing gets through"
ip netns exec pfptw ping -c1 -W2 10.99.0.1 >/dev/null 2>&1 && fail "provider down: nothing gets through the bridge either"
ip -n prov link set wgp up
pass "provider down: the pentest systems are cut off, not leaking"
NS=pfptw sh deploy/pentest-bridge.sh unclient >/dev/null

curl -sf -X DELETE -H "$A" $R/api/v1/vpn/pentest >/dev/null
[ -e /var/run/netns/pfpt ] && fail "pentest point off removes the namespace"
pass "pentest point off"

echo "== farm point (routed here only to the provider's network)"
conf "$CK2" 10.99.0.3/32 10.99.0.0/24 | body test-farm > "$W/farm.json"
curl -s -X PUT -H "$A" -H "$J" --data @"$W/farm.json" $R/api/v1/vpn/farm > "$W/out"; grep -q 'up: wireguard' "$W/out" || fail "farm point up: $(cat $W/out)"
ping -c1 -W3 10.99.0.1 >/dev/null || fail "the main computer reaches the provider's network through the farm point"
curl -sf -H "$A" $R/api/v1/vpn | grep -q '"name":"test-farm"' || fail "the farm point is recorded"
curl -sf -H "$A" $R/api/v1/vpn | grep -q 'PrivateKey' && fail "the saved config (it moves with the main computer) is never shown"
curl -sf -X DELETE -H "$A" $R/api/v1/vpn/farm >/dev/null
ip link show pfvpn >/dev/null 2>&1 && fail "farm point off removes the tunnel"
pass "farm point: up, used, off"
echo "ALL VPN TESTS PASSED"
