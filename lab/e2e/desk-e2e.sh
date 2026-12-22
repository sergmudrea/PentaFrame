#!/bin/sh
# The desk lane end to end on a real kernel: pf-agent desk serve makes the virtual keyboard
# and pointer (uinput), pf-agent desk send types and clicks through the sealed lane, and the
# key and button events are read back from the virtual devices. A packet sealed with another
# key must press nothing. Needs root (uinput).
set -eu
AGENT=${1:-target/debug/pf-agent}
D=$(mktemp -d)
cleanup() { kill "$SRV" 2>/dev/null || true; rm -rf "$D"; }
trap cleanup EXIT
modprobe uinput 2>/dev/null || true
[ -e /dev/uinput ] || { echo "FAIL no /dev/uinput"; exit 1; }
python3 -c 'import secrets; print(secrets.token_hex(32))' > "$D/key"
python3 -c 'import secrets; print(secrets.token_hex(32))' > "$D/other"
chmod 600 "$D/key" "$D/other"
"$AGENT" desk serve --bind 127.0.0.1:51850 --key-file "$D/key" 2> "$D/serve.log" &
SRV=$!
sleep 1
ev() { awk -v n="$1" '/^N:/{name=$0} /^H:/{ if (index(name, n)) { for (i=2;i<=NF;i++) if ($i ~ /^event/) print "/dev/input/" $i } }' /proc/bus/input/devices | head -1; }
KBD=$(ev "PentaFrame desk keyboard"); PTR=$(ev "PentaFrame desk pointer")
[ -n "$KBD" ] && [ -n "$PTR" ] || { cat "$D/serve.log"; cat /proc/bus/input/devices; echo "FAIL the virtual devices did not appear"; exit 1; }
echo "devices: $KBD $PTR"
# Read EV_KEY events (type 1) from a device for a while: "code value" per line.
read_keys() {
  python3 - "$1" "$2" <<'PY' &
import os, struct, sys, time, select
fd = os.open(sys.argv[1], os.O_RDONLY | os.O_NONBLOCK)
end = time.time() + float(sys.argv[2]); out = []
while time.time() < end:
    r, _, _ = select.select([fd], [], [], 0.1)
    if not r: continue
    data = os.read(fd, 24 * 64)
    for i in range(0, len(data) - 23, 24):
        _, _, t, c, v = struct.unpack("qqHHi", data[i:i+24])
        if t == 1: out.append(f"{c} {v}")
print("\n".join(out))
PY
}
read_keys "$KBD" 3 > "$D/keys"; KR=$!
read_keys "$PTR" 3 > "$D/buttons"; BR=$!
sleep 0.5
"$AGENT" desk send --to 127.0.0.1:51850 --key-file "$D/other" --text "evil"
"$AGENT" desk send --to 127.0.0.1:51850 --key-file "$D/key" --text "Hi" --combo enter --click 100,200
wait $KR $BR 2>/dev/null || true
echo "keys:"; cat "$D/keys"; echo "buttons:"; cat "$D/buttons"
# H with Shift, i, Enter: 42 1, 35 1, 35 0, 42 0, 23 1, 23 0, 28 1, 28 0 — and nothing from "evil" (18 = e).
want="42 1
35 1
35 0
42 0
23 1
23 0
28 1
28 0"
[ "$(cat "$D/keys")" = "$want" ] || { cat "$D/serve.log"; echo "FAIL keys differ"; exit 1; }
[ "$(cat "$D/buttons")" = "272 1
272 0" ] || { echo "FAIL the click did not arrive once"; exit 1; }
echo "OK desk lane: typed, clicked, forged packets pressed nothing"
