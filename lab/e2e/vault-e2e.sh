#!/usr/bin/env bash
# The password vault in a real browser (Playwright with Chromium).
set -euo pipefail
export W=$(mktemp -d /tmp/pf-vault-e2e.XXXXXX)
B=${B:-target/debug}
T=admintoken-0123456789abcdef
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
python3 -c "import playwright" 2>/dev/null || { echo "SKIP  no Playwright"; exit 0; }
cat > "$W/r.toml" <<CFG
listen = "127.0.0.1:7824"
db_path = "$W/r.db"
admin_token = "$T"
standalone = true
[tls]
enabled = false
CFG
$B/pf-registry -c "$W/r.toml" > "$W/r.log" 2>&1 &
for i in $(seq 1 30); do curl -sf http://127.0.0.1:7824/healthz >/dev/null && break; sleep 0.3; done
touch "$W/vault-totp"
python3 lab/e2e/vault-browser.py http://127.0.0.1:7824/ "$T" "$W/vault-totp" || { tail -20 "$W/r.log"; exit 1; }
# The farm keeps only ciphertext: the team entry's password is nowhere in its database.
! grep -a -q "office-pass" "$W/r.db" || { echo "FAIL  the team password is readable in the farm's database"; exit 1; }
echo "ALL VAULT CHECKS PASSED"
