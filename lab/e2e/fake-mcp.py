#!/usr/bin/env python3
"""Tiny MCP server over stdio (newline-delimited JSON-RPC) standing in for HexStrike."""
import json, os, sys
log = open(os.path.join(os.environ.get("W", "/tmp"), "mcp.log"), "a")
print("fake-mcp starting (a log line the client must skip)", flush=True)
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    meth = m["method"]
    if meth == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-hexstrike", "version": "0"}}
    elif meth == "tools/list":
        r = {"tools": [
            {"name": "nmap_scan", "description": "Scan ports of a target", "inputSchema": {"type": "object", "properties": {"target": {"type": "string"}}}},
            {"name": "nuclei_scan", "description": "Template-based vulnerability scan", "inputSchema": {"type": "object", "properties": {"target": {"type": "string"}}}}]}
    elif meth == "tools/call":
        log.write(json.dumps(m["params"]) + "\n"); log.flush()
        r = {"content": [{"type": "text", "text": f"22/tcp open ssh on {m['params']['arguments'].get('target')}"}], "isError": False}
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no such method"}}), flush=True)
        continue
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
