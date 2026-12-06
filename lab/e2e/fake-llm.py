#!/usr/bin/env python3
"""Scripted OpenAI-compatible chat API for testing «Мозг фермы» without a real AI.
Planner turns: write a file, try a risky command (needs approval), finish; after the
verifier rejects once: fix and finish again. Checks the API key and that the model's
reasoning is sent back (DeepSeek thinking mode requires it)."""
import json, os, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
W = os.environ["W"]
PORT = int(sys.argv[1])
state = {"verifies": 0}

def call(i, name, args):
    return {"id": f"call_{i}_{name}", "type": "function", "function": {"name": name, "arguments": json.dumps(args)}}

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def reply(self, code, obj):
        b = json.dumps(obj).encode()
        self.send_response(code); self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        with open(f"{W}/llm-requests.log", "a") as f:
            f.write(json.dumps({"auth": self.headers.get("authorization"), "model": body["model"], "tools": "tools" in body}) + "\n")
        if self.headers.get("authorization") != "Bearer sk-test":
            return self.reply(401, {"error": {"message": "bad key"}})
        msgs = body["messages"]
        first_user = next(m["content"] for m in msgs if m["role"] == "user")
        mcp = "MCP" in first_user
        if "tools" not in body:  # verifier
            state["verifies"] += 1
            ok = state["verifies"] >= 2 or mcp
            text = json.dumps({"pass": ok, "reasons": "файл fixed.txt есть" if ok else "нет файла fixed.txt", "fix": "" if ok else "создай fixed.txt"})
            return self.reply(200, {"choices": [{"message": {"role": "assistant", "content": text}}], "usage": {"prompt_tokens": 50, "completion_tokens": 20}})
        for m in msgs:
            if m["role"] == "assistant" and "reasoning_content" not in m:
                return self.reply(400, {"error": {"message": "reasoning_content missing"}})
        n = sum(1 for m in msgs if m["role"] == "assistant")
        script = [
            [call(1, "run_shell", {"command": f"echo hello > {W}/work/hello.txt && cat {W}/work/hello.txt", "purpose": "файл"})],
            [call(2, "run_shell", {"command": f"rm -rf /tmp/pf-brain-e2e-nothing", "purpose": "уборка"}),
             call(3, "write_file", {"path": f"{W}/work/notes.md", "content": "# заметки\n"})],
            [call(4, "finish", {"summary": "Создал hello.txt"})],
            [call(5, "run_shell", {"command": f"echo fixed > {W}/work/fixed.txt", "purpose": "исправление"})],
            [call(6, "finish", {"summary": "Создал hello.txt и fixed.txt"})],
        ]
        if mcp:
            import re
            node = re.search(r"^- (\S+) \|", first_user, re.M).group(1)
            names = [t["function"]["name"] for t in body["tools"]]
            assert "mcp_call" in names, names
            script = [
                [call(11, "mcp_list", {"server": "hexfake", "filter": "nmap"})],
                [call(12, "mcp_call", {"server": "hexfake", "tool": "nmap_scan", "arguments": {"target": "127.0.0.1"}})],
                [call(13, "run_shell", {"node": node, "command": f"echo on-node > {W}/work/node.txt", "purpose": "на узле"})],
                [call(14, "finish", {"summary": "Скан и запись на узле"})],
            ]
        calls = script[min(n, len(script) - 1)]
        return self.reply(200, {"choices": [{"message": {"role": "assistant", "content": "", "reasoning_content": f"thinking {n}", "tool_calls": calls}}],
                                "usage": {"prompt_tokens": 100, "completion_tokens": 30}})

HTTPServer(("127.0.0.1", PORT), H).serve_forever()
