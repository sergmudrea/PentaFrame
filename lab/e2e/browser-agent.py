#!/usr/bin/env python3
"""The browser micro-agent in a real browser: joins with a code, shows a text, computes in a Worker.
    python3 browser-agent.py FARM_URL ADMIN_TOKEN"""
import json, sys, time, urllib.request
from playwright.sync_api import sync_playwright

farm, token = sys.argv[1], sys.argv[2]


def api(method, path, body=None):
    req = urllib.request.Request(farm + path, data=json.dumps(body).encode() if body is not None else None, method=method)
    req.add_header("authorization", "Bearer " + token)
    req.add_header("content-type", "application/json")
    with urllib.request.urlopen(req) as r:
        return json.loads(r.read() or b"{}")


code = api("POST", "/api/v1/micro/code")["code"]
with sync_playwright() as p:
    b = p.chromium.launch()
    page = b.new_page(locale="en-US")
    page.goto(farm + "/m")
    page.fill("#code", code)
    page.fill("#name", "old-tablet")
    page.fill("#place", "hall")
    page.click("#go")
    page.wait_for_selector("#run", state="visible", timeout=10000)
    devs = {d["name"]: d for d in api("GET", "/api/v1/micro")}
    d = devs["old-tablet"]
    assert d["passport"]["board"] == "browser" and "display" in d["passport"]["caps"] and "compute.js" in d["passport"]["caps"], d
    assert d["passport"]["tags"] == ["hall"], d
    t = api("POST", "/api/v1/micro/tasks", {"cap": "display", "place": "hall", "args": {"text": "Hello from the farm"}})
    page.wait_for_function("document.getElementById('board').textContent === 'Hello from the farm'", timeout=15000)
    t = api("POST", "/api/v1/micro/tasks", {"cap": "compute.js", "device": "old-tablet", "args": {"fn": "function (n) { var s = 0; for (var i = 1; i <= n; i++) s += i; return s; }", "input": 1000}})
    for _ in range(40):
        st = api("GET", "/api/v1/micro/tasks/" + t["id"])
        if st["state"] != "waiting":
            break
        time.sleep(0.5)
    assert st["state"] == "done" and st["output"] == "500500", st
    # The browser takes its share of a JavaScript pool job.
    job = api("POST", "/api/v1/pool", {"lang": "js", "code": "function (x) { return x * 3; }", "range": "1-3000", "chunk": 250, "reduce": "sum", "on": "devices"})["id"]
    for _ in range(120):
        s = api("GET", "/api/v1/pool/" + job)
        if s.get("finished"):
            break
        time.sleep(0.5)
    assert s.get("result") == 13504500 and s["failed"] == 0, s
    assert any("old-tablet" in w for w in s["workers"]), s["workers"]
    b.close()
print("browser agent ok: joined, shown, computed 500500, took pool chunks")
