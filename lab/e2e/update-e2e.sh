#!/usr/bin/env bash
# pf-update on an installed farm (CI: after install-vps.sh): a signed release is installed, a
# badly signed or (after a signed one) unsigned one is refused, a version that does not come
# up is rolled back to the previous one by itself.
set -euo pipefail
R=$(mktemp -d /tmp/pf-rel.XXXXXX); K=$(mktemp -d /tmp/pf-key.XXXXXX)
BIN=/usr/local/bin
fail() { echo "FAIL  $*"; sudo tail -n 40 /var/lib/pf-update/last.log || true; exit 1; }
pass() { echo "PASS  $*"; }
upd() { sudo PF_RELEASE="file://$R" /usr/local/sbin/pf-update now > /tmp/upd.out 2>&1 || true; cat /tmp/upd.out; }
openssl genpkey -algorithm ed25519 -out "$K/k.pem" 2>/dev/null
sudo mkdir -p /etc/pf/release-keys; openssl pkey -in "$K/k.pem" -pubout | sudo tee /etc/pf/release-keys/test.pem >/dev/null
release() { (cd "$R" && rm -f SHA256SUMS SHA256SUMS.sig && sha256sum pf-* > SHA256SUMS); }
sign() { openssl pkeyutl -sign -inkey "$K/k.pem" -rawin -in "$R/SHA256SUMS" -out "$R/SHA256SUMS.sig"; }
cp "$BIN/pf-registry" "$R/pf-registry-linux-x86_64"
cp "$BIN/pf-agent" "$R/pf-agent-linux-x86_64"; printf '\0' >> "$R/pf-agent-linux-x86_64"   # a "new" agent
AGENT0=$(sha256sum "$BIN/pf-agent" | cut -d' ' -f1)

release; sign; echo x >> "$R/SHA256SUMS"
upd | grep -q 'signature: BAD' || fail "a changed SHA256SUMS fails the signature"
[ "$(sha256sum "$BIN/pf-agent" | cut -d' ' -f1)" = "$AGENT0" ] || fail "nothing installed after a bad signature"

release; sign
upd | grep -q 'signature: good (test.pem)' || fail "a signed release is accepted"
grep -q 'pf-agent: updated' /tmp/upd.out || fail "the new agent is installed"
for _ in $(seq 1 40); do sudo grep -q 'pf-agent: the new version runs' /var/lib/pf-update/last.log && break; sleep 5; done
sudo grep -q 'pf-agent: the new version runs' /var/lib/pf-update/last.log || fail "the new agent is checked after its restart"
pass "a signed release installs; a changed list of checksums is refused"

release
upd | grep -q 'NOT signed, but this farm has seen signed ones' || fail "once signed, an unsigned release is refused"
pass "after a signed release, unsigned ones are refused"

REG0=$(sha256sum "$BIN/pf-registry" | cut -d' ' -f1)
printf '#!/bin/sh\necho broken; exit 1\n' > "$R/pf-registry-linux-x86_64"
release; sign
upd | grep -q 'pf-registry: updated' || fail "the broken registry is installed (it is signed)"
for _ in $(seq 1 60); do [ -f /var/lib/pf-update/rolled-back-pf-registry ] && break; sleep 5; done
[ -f /var/lib/pf-update/rolled-back-pf-registry ] || fail "a registry that does not come up is rolled back"
[ "$(sha256sum "$BIN/pf-registry" | cut -d' ' -f1)" = "$REG0" ] || fail "the previous registry is back"
for _ in $(seq 1 30); do curl -sfk https://127.0.0.1:7700/healthz >/dev/null && break; sleep 2; done
curl -sfk https://127.0.0.1:7700/healthz >/dev/null || fail "the panel answers again"
pass "a version that does not come up is rolled back to the previous one by itself"
echo "ALL UPDATE CHECKS PASSED"
