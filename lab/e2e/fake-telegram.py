#!/usr/bin/env python3
"""Fake Telegram Bot API: queued updates come from POST /inject, every
method call is appended to $W/tg.log as one JSON line."""
import json, os, sys, time, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
W = os.environ["W"]
PORT = int(sys.argv[1])
TOKEN = "123:abc"
queue, lock, uid = [], threading.Lock(), [1]

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def reply(self, obj):
        b = json.dumps(obj).encode()
        self.send_response(200); self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_POST(self):
        n = int(self.headers.get("content-length") or 0)
        body = json.loads(self.rfile.read(n) or b"{}")
        if self.path == "/inject":
            with lock:
                body["update_id"] = uid[0]; uid[0] += 1; queue.append(body)
            return self.reply({"ok": True})
        if not self.path.startswith(f"/bot{TOKEN}/"):
            return self.reply({"ok": False, "description": "Unauthorized"})
        method = self.path.rsplit("/", 1)[1]
        if method == "getFile":
            return self.reply({"ok": True, "result": {"file_id": body.get("file_id"), "file_path": "voice/file_1.oga"}})
        if method == "getMe":
            return self.reply({"ok": True, "result": {"username": "pf_test_bot"}})
        if method == "getUpdates":
            for _ in range(20):
                with lock:
                    out = [u for u in queue if u["update_id"] >= body.get("offset", 0)]
                    queue[:] = out
                if out:
                    return self.reply({"ok": True, "result": out})
                time.sleep(0.1)
            return self.reply({"ok": True, "result": []})
        with open(f"{W}/tg.log", "a") as f:
            f.write(json.dumps({"method": method, **body}, ensure_ascii=False) + "\n")
        return self.reply({"ok": True, "result": True})

def do_GET(self):
    if self.path == f"/file/bot{TOKEN}/voice/file_1.oga":
        b = b"OggS-fake-voice"
        self.send_response(200); self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    else:
        self.send_response(404); self.end_headers()
H.do_GET = do_GET

ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
