#!/usr/bin/env bash
# The VLESS entrance for real, all on 127.0.0.1 with the latest Xray: the entry server (portal),
# the farm's bridge (it dials out to the entry), and a phone (socks). The phone reaches a web
# page on the "farm" through 10.77.77.77 — and nothing else of the farm's network. Runs in CI.
set -euo pipefail
B=${B:-target/debug}
W=$(mktemp -d)
PIDS=()
trap 'kill ${PIDS[@]} 2>/dev/null || true; rm -rf $W' EXIT
curl -fsSL -o "$W/x.zip" https://github.com/XTLS/Xray-core/releases/latest/download/Xray-linux-64.zip
(cd "$W" && unzip -q x.zip xray)
X=$W/xray
"$X" version | head -1
"$B/pf-registry" --entry-demo "$W/c" > "$W/link"
grep -q '^vless://' "$W/link" || { echo "FAIL no device link"; exit 1; }
for c in portal bridge phone; do
  "$X" run -test -c "$W/c/$c.json" >/dev/null || { cat "$W/c/$c.json"; echo "FAIL xray -test $c"; exit 1; }
done
# The "farm": a page on 8080 of the main computer.
mkdir -p "$W/www"; echo "farm-page-ok" > "$W/www/index.html"
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$W/www" >/dev/null 2>&1 & PIDS+=($!)
"$X" run -c "$W/c/portal.json" > "$W/portal.log" 2>&1 & PIDS+=($!)
sleep 1
"$X" run -c "$W/c/bridge.json" > "$W/bridge.log" 2>&1 & PIDS+=($!)
"$X" run -c "$W/c/phone.json" > "$W/phone.log" 2>&1 & PIDS+=($!)
ok=""
for _ in $(seq 1 20); do
  sleep 1
  if out=$(curl -s --max-time 5 --socks5-hostname 127.0.0.1:10808 http://10.77.77.77:8080/); then
    [ "$out" = "farm-page-ok" ] && { ok=1; break; }
  fi
done
if [ -z "$ok" ]; then
  echo "--- portal"; tail -20 "$W/portal.log"; echo "--- bridge"; tail -20 "$W/bridge.log"; echo "--- phone"; tail -20 "$W/phone.log"
  echo "FAIL the phone did not reach the farm through the entrance"; exit 1
fi
echo "PASS phone → entry → farm bridge → farm page"
# Only the farm's own address goes into the farm: 10.77.77.78 is not let in.
if curl -s --max-time 5 --socks5-hostname 127.0.0.1:10808 http://10.77.77.78:8080/ | grep -q farm-page-ok; then
  echo "FAIL another address got into the farm"; exit 1
fi
echo "PASS other addresses do not reach the farm"
