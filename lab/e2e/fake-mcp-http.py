#!/usr/bin/env python3
"""Fake remote MCP server (Streamable HTTP, answers as SSE), like Canva or
ElevenLabs in the cloud: needs a bearer token and a session id."""
import json, sys, uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
PORT = int(sys.argv[1])
sessions = set()

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, code, body=b"", ctype="application/json", sid=None):
        self.send_response(code)
        if sid: self.send_header("mcp-session-id", sid)
        self.send_header("content-type", ctype); self.send_header("content-length", str(len(body))); self.end_headers()
        self.wfile.write(body)
    def do_DELETE(self):
        sessions.discard(self.headers.get("mcp-session-id")); self.send(200)
    def do_POST(self):
        if self.headers.get("authorization") != "Bearer mcp-secret":
            return self.send(401, b'{"error":"unauthorized"}')
        msg = json.loads(self.rfile.read(int(self.headers["content-length"])))
        if "id" not in msg:
            return self.send(202)
        if msg["method"] == "initialize":
            sid = uuid.uuid4().hex; sessions.add(sid)
            res = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-remote", "version": "1"}}
            return self.send(200, json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": res}).encode(), sid=sid)
        if self.headers.get("mcp-session-id") not in sessions:
            return self.send(404, b'{"error":"no session"}')
        if msg["method"] == "tools/list":
            res = {"tools": [{"name": "make_image", "description": "Create a picture from a prompt", "inputSchema": {"type": "object", "properties": {"prompt": {"type": "string"}}}}]}
        elif msg["method"] == "tools/call":
            res = {"content": [{"type": "text", "text": "image ok: " + msg["params"]["arguments"].get("prompt", "")}]}
        else:
            res = {}
        sse = "event: message\ndata: " + json.dumps({"jsonrpc": "2.0", "method": "notifications/progress", "params": {}}) + "\n\n"
        sse += "event: message\ndata: " + json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": res}) + "\n\n"
        self.send(200, sse.encode(), "text/event-stream")

ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
