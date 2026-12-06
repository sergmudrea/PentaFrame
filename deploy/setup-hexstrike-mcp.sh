#!/bin/sh
# Connects HexStrike's 150+ security tools to the farm brain.
#   1. Install the HexStrike service (panel catalog; copy deploy/catalog/hexstrike.toml
#      to /etc/pf/catalog/ first). It listens on node port 30888.
#   2. On the control node: sudo sh deploy/setup-hexstrike-mcp.sh
#   3. Add the printed [[brain.mcp]] block to /etc/pf/registry.toml, restart pf-registry.
# Only for your own lab or an authorised engagement.
set -eu
D=/opt/hexstrike-ai
[ "$(id -u)" = 0 ] || { echo "run as root"; exit 1; }
apt-get install -y -qq git python3-venv >/dev/null
[ -d "$D/.git" ] || git clone --depth 1 https://github.com/0x4m4/hexstrike-ai.git "$D"
python3 -m venv "$D/venv"
# The MCP client side only needs these; the heavy tool set lives in the service.
"$D/venv/bin/pip" install -q fastmcp requests
cat <<CFG

Add to /etc/pf/registry.toml and restart pf-registry:

[[brain.mcp]]
name = "hexstrike"
command = ["$D/venv/bin/python3", "$D/hexstrike_mcp.py", "--server", "http://127.0.0.1:30888"]
approve = true    # every tool call waits for "Разрешить" in the panel
CFG
