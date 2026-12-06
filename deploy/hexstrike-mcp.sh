#!/bin/sh
# The MCP side of HexStrike for the farm assistant ("hexstrike" in the ready MCP list).
# Sets itself up on first use (progress to stderr), then speaks MCP on stdin/stdout.
# The tools themselves run in the HexStrike app (panel: Apps), node port 30888.
# Only for your own lab or an authorised engagement.
D=/opt/hexstrike-ai
if [ ! -x "$D/venv/bin/python3" ] || [ ! -f "$D/hexstrike_mcp.py" ]; then
  {
    apt-get install -y -qq git python3-venv
    [ -d "$D/.git" ] || git clone --depth 1 https://github.com/0x4m4/hexstrike-ai.git "$D"
    python3 -m venv "$D/venv"
    "$D/venv/bin/pip" install -q fastmcp requests
  } >&2
fi
exec "$D/venv/bin/python3" "$D/hexstrike_mcp.py" --server "${HEXSTRIKE_URL:-http://127.0.0.1:30888}"
