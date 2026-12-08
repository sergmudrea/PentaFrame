#!/usr/bin/env bash
# Virtual machines for real (CI has KVM): a tiny CirrOS machine on this computer through the
# API — it boots, its screen (noVNC) and SSH ports answer, a snapshot is saved and rolled back,
# it stops, starts and is deleted with its disk. Runs as root (CI: sudo).
set -euo pipefail
B=${B:-target/debug}
[ "$(id -u)" = 0 ] || exec sudo -E env "PATH=$PATH" B="$B" bash "$0" "$@"
W=$(mktemp -d)
T=vm-admin-token-0123456789abcdef
R=http://127.0.0.1:7834
A="Authorization: Bearer $T"; J="Content-Type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; tail -n 30 "$W/reg.log"; journalctl -u pf-vm-cirros1 -n 20 --no-pager 2>/dev/null || true; exit 1; }
trap 'kill $(jobs -p) 2>/dev/null || true; systemctl stop pf-vnc-cirros1 pf-vm-cirros1 2>/dev/null || true; rm -rf /var/lib/pf-vm/cirros1' EXIT
echo k > "$W/nt"
cat > "$W/reg.toml" <<CFG
listen = "127.0.0.1:7834"
db_path = "$W/reg.db"
admin_token = "$T"
[k3s]
server_url = "https://127.0.0.1:6443"
token_file = "$W/nt"
[orchestrator]
kubectl = ["false"]
[tls]
enabled = false
[brain]
runner = ["bash", "-c"]
command_timeout_secs = 900
CFG
"$B/pf-registry" -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.5; done
[ -e /dev/kvm ] && echo "KVM: yes" || echo "KVM: no (software emulation)"
code() { curl -s -o "$W/out" -w "%{http_code}" -H "$A" -H "$J" "$@"; }
[ "$(code -X POST -d '{"spec":"windows"}' $R/api/v1/vms)" = 400 ] || fail "an unknown system is refused"
[ "$(code -X POST -d '{"spec":"cirros mem=256 cpus=1"}' $R/api/v1/vms)" = 200 ] || fail "cirros: $(cat $W/out)"
grep -q '"name":"cirros1"' "$W/out" || fail "named cirros1: $(cat $W/out)"
systemctl is-active --quiet pf-vm-cirros1 || fail "the machine runs"
for p in 6081 2201; do for i in $(seq 1 20); do (exec 3<>/dev/tcp/127.0.0.1/$p) 2>/dev/null && break; sleep 0.5; done; (exec 3<>/dev/tcp/127.0.0.1/$p) 2>/dev/null || fail "port $p answers"; done
curl -s http://127.0.0.1:6081/vnc.html | grep -qi novnc || fail "the screen page (noVNC)"
pass "a CirrOS machine boots; the screen (noVNC :6081) and SSH (:2201) answer"
code $R/api/v1/vms >/dev/null; grep -q '"running":true' "$W/out" && grep -q '"vnc_password":"[a-z0-9]\{8\}"' "$W/out" || fail "listed as running with its screen password: $(cat $W/out)"
sleep 5
[ "$(code -X POST -d '{"what":"save","label":"clean"}' $R/api/v1/vms/cirros1)" = 200 ] && grep -q clean "$W/out" || fail "snapshot saved: $(cat $W/out)"
[ "$(code -X POST -d '{"what":"restore","label":"clean"}' $R/api/v1/vms/cirros1)" = 200 ] || fail "rolled back: $(cat $W/out)"
[ "$(code -X POST -d '{"what":"stop"}' $R/api/v1/vms/cirros1)" = 200 ] && ! systemctl is-active --quiet pf-vm-cirros1 || fail "stopped"
[ "$(code -X POST -d '{"what":"start"}' $R/api/v1/vms/cirros1)" = 200 ] && systemctl is-active --quiet pf-vm-cirros1 || fail "started again: $(cat $W/out)"
pass "snapshot saved and rolled back; stopped and started"
[ "$(code -X POST -d '{"what":"delete"}' $R/api/v1/vms/cirros1)" = 200 ] && [ ! -d /var/lib/pf-vm/cirros1 ] || fail "deleted with its disk"
code $R/api/v1/vms >/dev/null; grep -q '"vms":\[\]' "$W/out" || fail "gone from the list"
pass "deleted with its disk"
