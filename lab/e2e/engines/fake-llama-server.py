"""A stand-in for llama.cpp's llama-server in tests without a model: the same flags, the same
HTTP API (/health, /metrics, /v1/chat/completions, streamed or whole), the key checked."""
import json
import socket
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

args = sys.argv[1:]


def arg(name, default=""):
    return args[args.index(name) + 1] if name in args else default


PORT = int(arg("--port", "8080"))
KEY = open(arg("--api-key-file")).read().strip() if "--api-key-file" in args else ""
ALIAS = arg("--alias", "model")
open(arg("-m"), "rb").read(4)  # the model file must be there
# Shard mode (--rpc host:port,...): like llama.cpp, the head connects to every worker at start and
# fails if one is not there; it says hello on each so the worker can log who came.
WORKERS = [w for w in arg("--rpc").split(",") if w]
LINKS = []
for w in WORKERS:
    host, port = w.rsplit(":", 1)
    s = socket.create_connection((host, int(port)), timeout=5)
    s.sendall(b"hello from head\n")
    LINKS.append(s)
busy = 0
lock = threading.Lock()


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def ok(self):
        if KEY and self.headers.get("Authorization") != "Bearer " + KEY:
            self.send_response(401)
            self.end_headers()
            self.wfile.write(b'{"error":{"message":"Invalid API Key"}}')
            return False
        return True

    def do_GET(self):
        if self.path == "/health":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"status":"ok"}')
        elif self.path == "/v1/models" and self.ok():
            self.send_response(200)
            self.end_headers()
            self.wfile.write(json.dumps({"object": "list", "data": [{"id": ALIAS, "object": "model"}]}).encode())
        elif self.path == "/metrics" and self.ok():
            self.send_response(200)
            self.end_headers()
            self.wfile.write(f"llamacpp:predicted_tokens_seconds 25.0\nllamacpp:requests_processing {busy}\n".encode())

    def do_POST(self):
        global busy
        if not self.ok():
            return
        req = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        with lock:
            busy += 1
        time.sleep(0.4)
        msgs = req.get("messages", [])
        system = next((m.get("content", "") for m in msgs if m.get("role") == "system"), "")
        user = next((m.get("content", "") for m in reversed(msgs) if m.get("role") == "user"), "")
        text = "4" if not WORKERS else "4 (shard over %d workers)" % len(WORKERS)
        # Stage 2 (map-reduce): answers shaped like a model's, from the request itself.
        if "map step: summarize" in system:
            piece = user.split("\n", 2)[-1].strip()
            text = "Summary: " + piece[:60]
        elif "map step: extract JSON" in system:
            name = user.split('"')[1] if '"' in user else "doc"
            text = "{broken json" if "CORRUPT" in user else json.dumps({"items": [{"name": name, "value": user.split()[-1], "source": name}]})
        elif "reduce step" in system:
            text = "Joined %d parts. " % user.count("[part ") + " ".join(l for l in user.splitlines() if l.startswith("Summary:"))[:400]
        elif "verify step" in system:
            text = json.dumps({"ok": "INVENTED" not in user, "problems": [] if "INVENTED" not in user else ["a fact that is not in the pieces"]})
        try:
            if req.get("stream"):
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                for w in ["The ", "answer ", "is ", text]:
                    self.wfile.write(("data: " + json.dumps({"object": "chat.completion.chunk", "model": ALIAS, "choices": [{"index": 0, "delta": {"content": w}}]}) + "\n\n").encode())
                    self.wfile.flush()
                    time.sleep(0.05)
                self.wfile.write(b"data: [DONE]\n\n")
            else:
                body = json.dumps({"object": "chat.completion", "model": ALIAS, "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}]}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
        finally:
            with lock:
                busy -= 1


ThreadingHTTPServer(("0.0.0.0", PORT), H).serve_forever()
