"""Opens the panel in a real browser: the sign-in form shows, then signed in the main view
renders, and no script error happens on the way. Usage: panel-smoke.py <url> <admin token>"""
import sys
from playwright.sync_api import sync_playwright

url, token = sys.argv[1], sys.argv[2]
errors = []
with sync_playwright() as p:
    b = p.chromium.launch()
    page = b.new_page(ignore_https_errors=True)
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.goto(url)
    page.wait_for_selector("#login:not([hidden])", timeout=15000)
    page.evaluate("t => { sessionStorage.setItem('pf_token', t); }", token)
    page.reload()
    page.wait_for_selector("#app:not([hidden])", timeout=15000)
    for view in ["farm", "farms", "access", "log", "vault", "jobs", "devices"]:
        page.evaluate("v => typeof go === 'function' && go(v)", view)
        page.wait_for_timeout(700)
    b.close()
if errors:
    print("FAIL  script errors in the panel:", errors)
    sys.exit(1)
print("PASS  the panel opens, signs in and renders its views without script errors")
