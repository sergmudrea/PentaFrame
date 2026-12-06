#!/bin/sh
# PENTAFRAME personal AI agent on ONE computer (no farm, no k3s, no PXE):
# the brain + chat (panel, Open WebUI & co, Telegram) + optional hand-off to a
# farm at home. Linux (Debian/Ubuntu/Fedora/Arch, also WSL2) and macOS.
#
#   sudo sh deploy/install-standalone.sh                 # panel on http://127.0.0.1:8443
#   sudo LISTEN=0.0.0.0:8443 sh deploy/install-standalone.sh   # reachable from the LAN/VPN (HTTPS, own CA)
#   sudo BIN=/path/to/pf-registry sh deploy/install-standalone.sh  # use this binary
#   sudo PF_BUILD=1 sh deploy/install-standalone.sh                # build from this repository
# By default the ready program comes from the "latest" release on GitHub (Linux x86_64/arm64).
#   sudo WITH_BROWSER=1 sh deploy/install-standalone.sh            # also a browser for the agent (Chromium)
#
# Then open the panel, sign in with the token printed at the end, set the
# DeepSeek key (or any OpenAI-compatible API) and write to it.
set -eu

LISTEN=${LISTEN:-127.0.0.1:8443}
OS=$(uname -s)
HERE=$(cd "$(dirname "$0")/.." && pwd)
[ "$(id -u)" = 0 ] || { echo "run as root (sudo)"; exit 1; }

if [ "$OS" = Darwin ]; then
  ETC=/usr/local/etc/pf; STATE=/usr/local/var/pf-registry; BINDIR=/usr/local/bin
else
  ETC=/etc/pf; STATE=/var/lib/pf-registry; BINDIR=/usr/local/bin
fi

# 1. The binary: given, downloaded from the latest release, or built from this repository.
RELEASE=${RELEASE:-https://github.com/sergmudrea/pentaframe-pre-model/releases/download/latest}
if [ -z "${BIN:-}" ] && [ "${PF_BUILD:-0}" != 1 ] && [ "$OS" = Linux ]; then
  case "$(uname -m)" in x86_64) A=x86_64 ;; aarch64|arm64) A=aarch64 ;; *) A= ;; esac
  if [ -n "$A" ] && curl -sfL -o /tmp/pf-registry.dl "$RELEASE/pf-registry-linux-$A"; then
    chmod +x /tmp/pf-registry.dl && /tmp/pf-registry.dl --help >/dev/null 2>&1 && BIN=/tmp/pf-registry.dl && echo "== downloaded pf-registry ($A) from the latest release"
  fi
fi
if [ -z "${BIN:-}" ]; then
  if ! command -v cargo >/dev/null 2>&1 && [ -x "${SUDO_USER:+/home/$SUDO_USER}/.cargo/bin/cargo" ]; then
    PATH="/home/$SUDO_USER/.cargo/bin:$PATH"
  fi
  if ! command -v cargo >/dev/null 2>&1; then
    echo "== installing Rust (rustup, minimal profile)"
    curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    PATH="$HOME/.cargo/bin:$PATH"
  fi
  if [ "$OS" = Linux ] && ! command -v cc >/dev/null 2>&1; then
    if command -v apt-get >/dev/null; then apt-get install -y -qq build-essential
    elif command -v dnf >/dev/null; then dnf install -y gcc
    elif command -v pacman >/dev/null; then pacman -S --noconfirm gcc; fi
  fi
  echo "== building pf-registry (a few minutes the first time)"
  (cd "$HERE" && cargo build --release -p pf-registry)
  BIN="$HERE/target/release/pf-registry"
fi
install -m 0755 "$BIN" "$BINDIR/pf-registry"
mkdir -p "$ETC" "$STATE" /var/lib/pf-brain 2>/dev/null || mkdir -p "$ETC" "$STATE"

# 2. Config: standalone, a fresh admin token; HTTPS with an own CA when reachable from outside.
CONF="$ETC/registry.toml"
if [ ! -f "$CONF" ]; then
  TOKEN=$(od -An -tx1 -N24 /dev/urandom | tr -d ' \n')
  case "$LISTEN" in 127.0.0.1:*|localhost:*) TLS=false ;; *) TLS=true ;; esac
  if [ "$OS" = Darwin ]; then RUNNER='runner = ["/bin/bash", "-c"]'; else RUNNER='# runner: systemd-run (default)'; fi
  umask 077
  cat > "$CONF" <<CFG
# PENTAFRAME personal AI agent (standalone: one computer, no farm).
standalone = true
listen = "$LISTEN"
db_path = "$STATE/registry.db"
admin_token = "$TOKEN"

[tls]
enabled = $TLS
ca_cert = "$ETC/ca.crt"
ca_key = "$ETC/ca.key"

[brain]
$RUNNER
command_timeout_secs = 900
# External tools over MCP, e.g. HexStrike (see deploy/setup-hexstrike-mcp.sh):
# [[brain.mcp]]
# name = "hexstrike"
# command = ["python3", "/opt/hexstrike/hexstrike_mcp.py", "--server", "http://127.0.0.1:8888"]
# approve = true
CFG
  [ "$TLS" = true ] && "$BINDIR/pf-registry" --config "$CONF" --init-ca >/dev/null
  umask 022
else
  echo "== keeping the existing $CONF"
  TOKEN=$(sed -n 's/^admin_token = "\(.*\)"/\1/p' "$CONF")
  TLS=$(sed -n '/^\[tls\]/,/^\[/s/^enabled = //p' "$CONF" | head -1)
fi

# 3. Start on boot.
if [ "$OS" = Darwin ]; then
  PLIST=/Library/LaunchDaemons/io.pentaframe.agent.plist
  cat > "$PLIST" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>io.pentaframe.agent</string>
  <key>ProgramArguments</key><array><string>$BINDIR/pf-registry</string><string>--config</string><string>$CONF</string></array>
  <key>RunAtLoad</key><true/><key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>/usr/local/var/log/pf-agent.log</string>
</dict></plist>
PL
  mkdir -p /usr/local/var/log
  launchctl bootout system "$PLIST" 2>/dev/null || true
  launchctl bootstrap system "$PLIST"
else
  # No sandbox here: the agent works on this computer for its owner.
  cat > /etc/systemd/system/pf-personal.service <<UNIT
[Unit]
Description=PENTAFRAME personal AI agent
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=$BINDIR/pf-registry --config $CONF
Restart=on-failure
StateDirectory=pf-registry

[Install]
WantedBy=multi-user.target
UNIT
  systemctl daemon-reload
  systemctl enable --now pf-personal.service
  systemctl restart pf-personal.service
fi

if [ "${WITH_BROWSER:-0}" = 1 ] && [ "$OS" = Linux ]; then
  echo "== browser for the agent"
  sh "$HERE/deploy/setup-browser.sh" >/dev/null
  grep -q '^browser = ' "$CONF" || sed -i '/^\[brain\]/a browser = ["/opt/pf-browser/bin/python", "/usr/local/lib/pentaframe/pf-browser.py"]' "$CONF"
  systemctl restart pf-personal.service
fi

SCHEME=http; [ "$TLS" = true ] && SCHEME=https
HOSTPART=${LISTEN%:*}; PORT=${LISTEN##*:}
[ "$HOSTPART" = 0.0.0.0 ] && HOSTPART=$(hostname -I 2>/dev/null | awk '{print $1}' || echo "<this-computer>")
# For installers that call this one (Windows): where the panel is and the token.
( umask 077; printf 'url=%s://%s:%s/\ntoken=%s\n' "$SCHEME" "$HOSTPART" "$PORT" "$TOKEN" > "$ETC/panel.txt" )
cat <<DONE

PENTAFRAME personal AI agent is running.
  Panel:        $SCHEME://$HOSTPART:$PORT/
  Admin token:  $TOKEN   (keep it secret; it is also in $CONF)
  Chat apps:    $SCHEME://$HOSTPART:$PORT/v1  (model "pentaframe"; create a key in the panel)
Next: open the panel -> AI agent -> settings: paste the DeepSeek key (or another API).
Two-factor login: pf-registry --config $CONF --init-totp
DONE
