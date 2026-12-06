#!/usr/bin/env python3
"""The farm brain's browser: runs a list of steps in headless Chromium and
prints what the page shows. Input (stdin, JSON): {"steps": [...], "session": "name"}.
Cookies and local storage are kept per session in $PF_BROWSER_DIR (default
/var/lib/pf-brain/browser), so a login lasts between calls."""
import json, os, sys
from playwright.sync_api import sync_playwright

req = json.load(sys.stdin)
steps = req.get("steps") or []
session = "".join(c for c in req.get("session", "default") if c.isalnum() or c in "-_") or "default"
home = os.environ.get("PF_BROWSER_DIR", "/var/lib/pf-brain/browser")
os.makedirs(home, exist_ok=True)
state = os.path.join(home, session + ".json")
out, failed = [], False
with sync_playwright() as p:
    b = p.chromium.launch(headless=True, args=["--no-sandbox"])
    ctx = b.new_context(storage_state=state if os.path.exists(state) else None)
    page = ctx.new_page()
    page.set_default_timeout(int(os.environ.get("PF_BROWSER_TIMEOUT_MS", "20000")))
    for i, s in enumerate(steps):
        try:
            (op, arg), = s.items()
            if op == "goto":
                page.goto(arg, wait_until="domcontentloaded"); out.append(f"{i+1}. opened {page.url}")
            elif op == "click":
                page.click(arg); out.append(f"{i+1}. clicked {arg}")
            elif op == "fill":
                page.fill(arg[0], arg[1]); out.append(f"{i+1}. filled {arg[0]}")
            elif op == "press":
                page.press(arg[0], arg[1]); out.append(f"{i+1}. pressed {arg[1]}")
            elif op == "wait":
                page.wait_for_timeout(int(arg)) if str(arg).isdigit() else page.wait_for_selector(arg)
                out.append(f"{i+1}. waited for {arg}")
            elif op == "text":
                out.append(f"{i+1}. text of {arg}: " + page.inner_text(arg)[:3000])
            elif op == "screenshot":
                page.screenshot(path=arg, full_page=True); out.append(f"{i+1}. screenshot saved to {arg}")
            else:
                out.append(f"{i+1}. unknown step {op}")
        except Exception as e:
            out.append(f"{i+1}. FAILED {s}: {str(e).splitlines()[0][:300]}"); failed = True
            break
    try:
        page.wait_for_load_state("domcontentloaded", timeout=5000)
    except Exception:
        pass
    body = page.inner_text("body") if page.query_selector("body") else ""
    print("URL: " + page.url)
    print("TITLE: " + page.title())
    print("STEPS:\n" + "\n".join(out))
    print("PAGE TEXT:\n" + body[:6000])
    ctx.storage_state(path=state)
    os.chmod(state, 0o600)
    b.close()
sys.exit(1 if failed else 0)
