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
        raw = self.rfile.read(int(self.headers["content-length"]))
        if self.path.endswith("/audio/transcriptions"):  # speech to text
            assert b"voice.ogg" in raw and b"OggS-fake" in raw, raw[:200]
            return self.reply(200, {"text": "CHAT: what did I say?"})
        body = json.loads(raw)
        with open(f"{W}/llm-requests.log", "a") as f:
            f.write(json.dumps({"auth": self.headers.get("authorization"), "model": body["model"], "tools": "tools" in body}) + "\n")
        # A key not bound to a workspace: Anthropic wants the workspace header.
        if self.headers.get("authorization") == "Bearer sk-noworkspace":
            if self.headers.get("anthropic-workspace-id") != "wrkspc_01Test":
                return self.reply(400, {"error": {"message": "This API key is not scoped to a workspace, so this request must include the anthropic-workspace-id header"}})
            return self.reply(200, {"choices": [{"message": {"role": "assistant", "content": "OK"}}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}})
        if self.headers.get("authorization") != "Bearer sk-test":
            return self.reply(401, {"error": {"message": "bad key"}})
        msgs = body["messages"]
        first_user = next(m["content"] for m in msgs if m["role"] == "user")
        li = max(i for i, m in enumerate(msgs) if m["role"] == "user")
        last_user = msgs[li]["content"]
        k = sum(1 for m in msgs[li:] if m["role"] == "assistant")
        def answer(text):
            return self.reply(200, {"choices": [{"message": {"role": "assistant", "content": text, "reasoning_content": "hm"}}], "usage": {"prompt_tokens": 7, "completion_tokens": 3}})
        def act(calls):
            return self.reply(200, {"choices": [{"message": {"role": "assistant", "content": "", "reasoning_content": "hm", "tool_calls": calls}}], "usage": {"prompt_tokens": 9, "completion_tokens": 4}})
        # The farm translating itself (/translate): every item gets "ES:" + its English text.
        if msgs[0]["role"] == "system" and "You translate the interface of PENTAFRAME" in msgs[0]["content"]:
            items = json.loads(last_user)
            return answer(json.dumps({str(x["i"]): "ES:" + x["en"] for x in items}))
        # The task planner: words become a structure (the code chooses the way, not the AI).
        if msgs[0]["role"] == "system" and "planner of PENTAFRAME" in msgs[0]["content"]:
            assert "tools" not in body
            if "cubes" in last_user:
                return answer("```json\n" + json.dumps({"code": "def f(x): return x ** 3", "lang": "python", "range": "1-50", "reduce": "sum"}) + "\n```")
            return answer(json.dumps({"command": "make", "divisible": False}))
        # The family chat: chat only, never tools; a child gets the child's rules.
        if msgs[0]["role"] == "system" and "home assistant of the" in msgs[0]["content"]:
            assert "tools" not in body, "the family chat must not get tools"
            kid = "is a child" in msgs[0]["content"]
            return answer(f"FAMILY {'child' if kid else 'adult'} turn {len(msgs)}: {last_user}")
        if "language with ISO code" in last_user:
            return answer("Español")
        if last_user.startswith("### Task:"):
            return answer("Spider title")
        spider = any(x in json.dumps(msgs) for x in ("CHAT:", "FOLLOW:", "RISKY:", "DELEGATE:", "REMEMBER:", "RECALL:", "BROWSE:", "SCHEDULED:", "MCPHTTP:", "FILES:", "TALK:", "POOL:", "POOLRISKY:"))
        if spider and "tools" not in body:
            return answer(json.dumps({"pass": True, "reasons": "ok", "fix": ""}))
        if "tools" in body and "REMEMBER:" in last_user:
            return act([call(51, "remember", {"fact": "favourite editor is Helix"})] if k == 0 else [call(52, "finish", {"summary": "noted"})])
        if "tools" in body and "RECALL:" in last_user:
            return answer("You like Helix" if "favourite editor is Helix" in msgs[0]["content"] else "I do not know")
        if "tools" in body and "SCHEDULED:" in last_user:
            return answer("scheduled run ok")
        if "tools" in body and "Input files (on the control node):" in last_user:  # the farm's side
            import re
            d = re.search(r"Input files \(on the control node\): (\S+)/in/", last_user).group(1)
            if k == 0:
                return act([call(81, "run_shell", {"command": f"mkdir -p {d}/out && tr a-z A-Z < {d}/in/input.txt > {d}/out/result.txt && wc -c < {d}/in/big.bin > {d}/out/size.txt", "purpose": "convert"})])
            return act([call(82, "finish", {"summary": "converted"})])
        if "tools" in body and "FILES:" in last_user:  # the personal computer's side
            if k == 0:
                src = last_user.split("FILES:", 1)[1].split()[0]
                return act([call(83, "farm_task", {"farm": "home", "task": "Make input.txt upper case", "send": [src + "/input.txt", src + "/big.bin"]})])
            got = [m["content"] for m in msgs if m["role"] == "tool"][-1]
            return act([call(84, "finish", {"summary": "farm says: " + got.replace(chr(10), " | ")})])
        if "tools" in body and "MCPHTTP:" in last_user:
            if k == 0:
                return act([call(71, "mcp_list", {"server": "cloudtools"})])
            if k == 1:
                return act([call(72, "mcp_call", {"server": "cloudtools", "tool": "make_image", "arguments": {"prompt": "a red fox"}})])
            got = [m["content"] for m in msgs if m["role"] == "tool"][-1]
            return act([call(73, "finish", {"summary": "remote tool said: " + got.strip()})])
        if "tools" in body and "BROWSE:" in last_user:
            url = last_user.split("BROWSE:", 1)[1].split()[0]
            if k == 0:
                assert "browser" in [t["function"]["name"] for t in body["tools"]]
                return act([call(61, "browser", {"session": "shop", "steps": [{"goto": url}, {"fill": ["#q", "Serghei"]}, {"click": "text=Go"}, {"text": "#out"}]})])
            got = [m["content"] for m in msgs if m["role"] == "tool"][-1]
            return act([call(62, "finish", {"summary": "browser said: " + got.replace(chr(10), " | ")})])
        # Chats switched with /chats: which turn of which conversation this is.
        if "tools" in body and last_user.startswith("TALK:"):
            n = sum(1 for m in msgs if m["role"] == "user" and str(m["content"]).startswith("TALK:"))
            return answer(f"TALK reply {n}: {last_user[5:].strip()}")
        if "tools" in body and "POOLRISKY:" in last_user:
            return act([call(61, "pool_run", {"code": "import os\ndef f(x): return os.getpid()", "range": "1-3", "purpose": "pids"})] if k == 0 else [call(62, "finish", {"summary": "risky pool done"})])
        if "tools" in body and "POOL:" in last_user:
            names = [t["function"]["name"] for t in body["tools"]]
            assert "pool_run" in names and "plan_task" in names, names
            if k == 0:
                return act([call(51, "pool_run", {"code": "def f(x): return x * 2", "range": "1-10", "reduce": "sum", "purpose": "double and add"})])
            tools_out = [m["content"] for m in msgs if m["role"] == "tool"]
            first = next(t for t in tools_out if "pool job" in t)
            pid = first.split("pool job ", 1)[1].split(";")[0].strip()
            last = tools_out[-1]
            if '"result":' in last and '"finished":null' not in last:
                return act([call(53, "finish", {"summary": "pool result: " + last})])
            import time; time.sleep(1)
            return act([call(52 + k * 10, "pool_result", {"id": pid})])
        if "tools" in body and "CHAT:" in last_user:
            return answer("Answer: 4")
        if "tools" in body and "FOLLOW:" in last_user:
            return act([call(21, "write_file", {"path": f"{W}/work/follow.txt", "content": "follow\n"})] if k == 0 else [call(22, "finish", {"summary": "follow done"})])
        if "tools" in body and "RISKY:" in last_user:
            return act([call(31, "run_shell", {"command": "rm -rf /tmp/pf-spider-nothing", "purpose": "cleanup"})] if k == 0 else [call(32, "finish", {"summary": "risky done"})])
        if "tools" in body and "DELEGATE:" in last_user:
            if k == 0:
                names = [t["function"]["name"] for t in body["tools"]]
                assert "farm_task" in names, names
                return act([call(41, "farm_task", {"farm": "home", "task": "CHAT: from the spider"})])
            got = [m["content"] for m in msgs if m["role"] == "tool"][-1]
            return act([call(42, "finish", {"summary": "delegated: " + got.replace(chr(10), " ")})])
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
