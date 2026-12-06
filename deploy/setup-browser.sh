#!/bin/sh
# Gives the farm brain (or the personal agent) a real web browser: headless
# Chromium driven by Playwright, in its own Python environment.
#   sudo sh deploy/setup-browser.sh
# Then add the printed line to the [brain] section of registry.toml and restart.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
VENV=/opt/pf-browser
[ "$(id -u)" = 0 ] || { echo "run as root (sudo)"; exit 1; }
if command -v apt-get >/dev/null; then apt-get install -y -qq python3-venv >/dev/null; fi
python3 -m venv "$VENV"
"$VENV/bin/pip" install -q --upgrade pip playwright
"$VENV/bin/python" -m playwright install --with-deps chromium
install -D -m 0755 "$HERE/pf-browser.py" /usr/local/lib/pentaframe/pf-browser.py
mkdir -p /var/lib/pf-brain/browser && chmod 700 /var/lib/pf-brain/browser
cat <<DONE

Browser ready. Add to the [brain] section of /etc/pf/registry.toml and restart pf-registry (or pf-personal):

browser = ["$VENV/bin/python", "/usr/local/lib/pentaframe/pf-browser.py"]
DONE
