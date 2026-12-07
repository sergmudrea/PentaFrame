#!/usr/bin/env bash
# Devices plugged into the farm network are found, identified, announced and
# connected with one command: a "camera" (RTSP + an NVR web page), a "printer"
# (JetDirect) and a "NAS" (SMB + DSM), faked by listeners on 127.0.0.x.
set -euo pipefail
B=${B:-target/debug}
W=$(mktemp -d)
T=discovery-admin-token-0123456789
R=http://127.0.0.1:7814
A="Authorization: Bearer $T"; J="Content-Type: application/json"
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; tail -n 30 "$W/reg.log"; exit 1; }
# The fake devices listen on ports under 1024 (RTSP 554, web 80, SMB 445): root or sudo.
SUDO=""; [ "$(id -u)" = 0 ] || SUDO="sudo -n"
trap 'kill $(jobs -p) 2>/dev/null || true; $SUDO pkill -f "$W/fake.py" 2>/dev/null || true' EXIT

cat > "$W/fake.py" <<'PY'
import socket, threading, sys
def serve(ip, port, page=None):
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind((ip, port)); s.listen(16)
    def loop():
        while True:
            c, _ = s.accept()
            if page:
                try:
                    c.recv(4096)
                    body = page.encode()
                    c.sendall(b"HTTP/1.1 200 OK\r\nServer: DNVRS-Webs\r\nContent-Type: text/html\r\nContent-Length: %d\r\nConnection: close\r\n\r\n" % len(body) + body)
                except Exception: pass
            c.close()
    threading.Thread(target=loop, daemon=True).start()
serve("127.0.0.23", 554); serve("127.0.0.23", 80, "<html><head><title>NVR Login</title></head></html>")
serve("127.0.0.24", 9100); serve("127.0.0.24", 631)
serve("127.0.0.25", 445); serve("127.0.0.25", 5000)
threading.Event().wait()
PY
$SUDO python3 "$W/fake.py" & sleep 1

echo "1765000000 aa:bb:cc:00:00:23 127.0.0.23 IPC-Garage *" > "$W/leases"
printf 'IP address HW type Flags HW address Mask Device\n127.0.0.24 0x1 0x2 aa:bb:cc:00:00:24 * eth1\n' > "$W/arp"
mkdir -p "$W/dry"
cat > "$W/reg.toml" <<CFG
listen = "127.0.0.1:7814"
db_path = "$W/reg.db"
admin_token = "$T"
[k3s]
server_url = "https://127.0.0.1:6443"
token_file = "$W/node-token"
[orchestrator]
dry_run_dir = "$W/dry"
[tls]
enabled = false
[discovery]
leases = "$W/leases"
arp = "$W/arp"
onvif = false
interval_secs = 2
CFG
$B/pf-registry -c "$W/reg.toml" > "$W/reg.log" 2>&1 &
for i in $(seq 1 30); do curl -sf $R/healthz >/dev/null && break; sleep 0.3; done

found() { curl -sf -H "$A" $R/api/v1/found; }
# Off until the owner says the network is theirs.
sleep 3; [ "$(found | python3 -c 'import json,sys;d=json.load(sys.stdin);print(d["enabled"],len(d["found"]))')" = "False 0" ] || fail "finding is off by default and finds nothing"
code=$(curl -s -o "$W/out" -w '%{http_code}' -X PUT -H "$A" -H "$J" -d '{"discover_devices":true}' $R/api/v1/options)
[ "$code" = 400 ] && grep -q 'my_network' "$W/out" || fail "turning it on without 'my network' is refused ($code $(cat $W/out))"
curl -sf -X POST -H "$A" -H "$J" -d '{"text":"/discover on"}' $R/api/v1/console | grep -q 'discover on mine' || fail "/discover on alone explains and asks"
curl -sf -X POST -H "$A" -H "$J" -d '{"text":"/discover on mine"}' $R/api/v1/console | grep -qi 'is on\|включ' || fail "/discover on mine turns it on"
curl -sf -X POST -H "$A" -H "$J" -d '{"text":"/discover off"}' $R/api/v1/console >/dev/null
curl -sf -X PUT -H "$A" -H "$J" -d '{"discover_devices":true,"my_network":true}' $R/api/v1/options -o /dev/null || fail "the panel turns it on with 'my network'"
curl -sf -H "$A" $R/api/v1/options | grep -q '"discover_allowed_via":"panel"' || fail "who turned it on is recorded"
pass "finding devices: off by default, on only with 'this is my network'"

for i in $(seq 1 20); do found | grep -q '127.0.0.24' && break; sleep 1; done
f=$(found); echo "$f" | python3 -c '
import json,sys
d={x["ip"]:x for x in json.load(sys.stdin)["found"]}
assert d["127.0.0.23"]["kind"]=="camera" and "NVR Login" in d["127.0.0.23"]["hint"] and 554 in d["127.0.0.23"]["ports"], d
assert d["127.0.0.23"]["hostname"]=="IPC-Garage" and d["127.0.0.23"]["mac"]=="aa:bb:cc:00:00:23", d
assert d["127.0.0.24"]["kind"]=="printer", d
print("  ", {k:(v["kind"],v["reason"]) for k,v in d.items()})' || fail "camera from DHCP and printer from ARP identified: $f"
pass "a camera (DHCP lease, RTSP, NVR page) and a printer (ARP, JetDirect) found and identified"

# Plugged in later: announced as new.
echo "1765000000 aa:bb:cc:00:00:25 127.0.0.25 DiskStation *" >> "$W/leases"
for i in $(seq 1 20); do grep -q 'new device on the farm network.*127.0.0.25' "$W/reg.log" && break; sleep 1; done
grep -q 'new device on the farm network.*127.0.0.25' "$W/reg.log" || fail "a device plugged in later is announced"
grep -q 'new device on the farm network.*127.0.0.23' "$W/reg.log" && fail "devices there at start are not announced as new"
found | grep -q '"kind":"nas"' || fail "the NAS is identified"
pass "a NAS plugged in later is announced; the ones there at start are not"

curl -sf -X POST -H "$A" -H "$J" -d '{"text":"/found"}' $R/api/v1/console | grep -q 'adopt 127.0.0.23' || fail "/found lists them"
r=$(curl -sf -X POST -H "$A" -H "$J" -d '{"text":"/adopt 127.0.0.23"}' $R/api/v1/console)
echo "$r" | grep -q 'ipc-garage' || fail "/adopt connects with a name from the hostname: $r"
echo "$r" | grep -q 'rtsp://' || fail "/adopt says what to do next for a camera: $r"
ls "$W/dry" | grep -q 'ipc-garage' || fail "the device's service manifest is written"
curl -sf -H "$A" $R/api/v1/settings | grep -q '"address":"127.0.0.23"' || fail "it is in the external devices"
found | grep -q '127.0.0.23' && fail "a connected device leaves the found list"
pass "/adopt: connected as ipc-garage, reachable by name, next step for a camera"

curl -sf -X POST -H "$A" $R/api/v1/found/127.0.0.24/hide
sleep 3; found | grep -q '127.0.0.24' && fail "a hidden device stays hidden"
code=$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$A" -H "$J" -d '{"name":"pr1"}' $R/api/v1/found/127.0.0.99/adopt)
[ "$code" = 404 ] || fail "an unknown device cannot be adopted ($code)"
curl -sf -X PUT -H "$A" -H "$J" -d '{"discover_devices":false}' $R/api/v1/options -o /dev/null
sleep 3; [ "$(found | python3 -c 'import json,sys;d=json.load(sys.stdin);print(d["enabled"],len(d["found"]))')" = "False 0" ] || fail "the option turns finding off"
pass "hide, unknown address refused, the option turns it off"
echo "ALL DISCOVERY TESTS PASSED"
