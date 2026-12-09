"""The password vault in a real browser: create it, import Bitwarden JSON and KeePass XML and
CSV (sealed in the page), and a site's 2FA code shown from the vault matches the right one.
Usage: vault-browser.py <url> <admin token> <the vault's own 2FA secret file>"""
import base64, hashlib, hmac, json, struct, sys, time, tempfile, os
from playwright.sync_api import sync_playwright

url, token, secfile = sys.argv[1], sys.argv[2], sys.argv[3]

def totp(secret, t=None):
    k = base64.b32decode(secret + "=" * (-len(secret) % 8))
    c = int((t or time.time()) // 30)
    h = hmac.new(k, struct.pack(">Q", c), hashlib.sha1).digest()
    o = h[19] & 15
    return "%06d" % ((struct.unpack(">I", h[o:o + 4])[0] & 0x7FFFFFFF) % 1000000)

SITE = "JBSWY3DPEHPK3PXP"
d = tempfile.mkdtemp()
bw = os.path.join(d, "bitwarden.json")
json.dump({"encrypted": False, "items": [
    {"name": "GitHub", "notes": "", "login": {"username": "serg", "password": "gh-pass-1", "uris": [{"uri": "https://github.com"}], "totp": f"otpauth://totp/GitHub:serg?secret={SITE}&issuer=GitHub"}},
    {"name": "Mail", "login": {"username": "me@x.org", "password": "mail-pass", "uris": []}},
]}, open(bw, "w"))
kx = os.path.join(d, "keepass.xml")
open(kx, "w").write("""<?xml version="1.0"?><KeePassFile><Root><Group><Entry>
<String><Key>Title</Key><Value>Router</Value></String><String><Key>UserName</Key><Value>admin</Value></String>
<String><Key>Password</Key><Value>r0uter</Value></String><String><Key>URL</Key><Value>http://192.168.1.1</Value></String>
<History><Entry><String><Key>Title</Key><Value>Router old</Value></String><String><Key>Password</Key><Value>old</Value></String></Entry></History>
</Entry></Group></Root></KeePassFile>""")
kc = os.path.join(d, "keepassxc.csv")
open(kc, "w").write('"Group","Title","Username","Password","URL","Notes","TOTP"\n"Root","NAS","nas","n""a,s","http://nas","",""\n')

errors = []
with sync_playwright() as p:
    b = p.chromium.launch()
    page = b.new_page(ignore_https_errors=True)
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.on("dialog", lambda dlg: dlg.accept(totp(open(secfile).read().strip()) if dlg.type == "prompt" else None))
    page.goto(url)
    page.evaluate("t => sessionStorage.setItem('pf_token', t)", token)
    page.reload()
    page.wait_for_selector("#app:not([hidden])", timeout=15000)
    page.evaluate("go('vault')")
    page.wait_for_selector("#vaultCreate", timeout=10000)
    page.fill("#vaultCreate input[name=p1]", "correct horse battery")
    page.fill("#vaultCreate input[name=p2]", "correct horse battery")
    page.click("#vaultCreate button[type=submit]")
    page.wait_for_selector("#vaultQrDone, #vaultAdd", timeout=30000)
    secret = page.evaluate("() => { const m = document.querySelector('#vaultBox .mono'); return m ? m.textContent.trim() : ''; }")
    if secret:
        open(secfile, "w").write(secret)
        page.click("#vaultQrDone")
    page.wait_for_selector("#vaultAdd", timeout=10000)
    for f in (bw, kx, kc):
        page.set_input_files("#vaultImportFile", f)
        page.wait_for_timeout(1500)
    page.wait_for_selector(".vault-item", timeout=10000)
    titles = page.eval_on_selector_all(".vault-item b", "els => els.map(e => e.textContent)")
    assert sorted(titles) == ["GitHub", "Mail", "NAS", "Router"], titles
    # The site's 2FA code from the vault (after the vault's own code) is the right one.
    page.click(".vault-item:has(b:text('GitHub')) [data-v-otp]")
    page.wait_for_selector("[data-v-otp-copy]", timeout=10000)
    shown = page.get_attribute("[data-v-otp-copy]", "data-v-otp-copy")
    assert shown in (totp(SITE), totp(SITE, time.time() - 30)), (shown, totp(SITE))
    # A KeePassXC CSV password with a quote and a comma came through whole.
    page.click(".vault-item:has(b:text('NAS')) [data-v-show]")
    nas = page.locator(".vault-item:has(b:text('NAS')) .vault-secret")
    nas.wait_for(timeout=10000)
    assert nas.text_content() == 'n"a,s', nas.text_content()
    # The team vault: the owner makes it, puts an entry in, adds Anna; Anna opens it with her
    # own master password and her own 2FA code.
    page.click("[data-v-scope=team]")
    page.wait_for_selector("#teamCreate", timeout=10000)
    page.click("#teamCreate")
    page.wait_for_selector("#vaultAdd", timeout=10000)
    page.click("#vaultAdd")
    page.fill("#vaultItemForm input[name=title]", "Office Wi-Fi")
    page.fill("#vaultItemForm input[name=pass]", "office-pass")
    page.click("#vaultItemForm button[type=submit]")
    page.wait_for_selector(".vault-item:has(b:text('Office Wi-Fi'))", timeout=10000)
    import urllib.request
    def call(method, path, body=None, tok=token):
        r = urllib.request.Request(url.rstrip("/") + path, method=method, data=json.dumps(body).encode() if body is not None else None,
                                   headers={"Authorization": "Bearer " + tok, "content-type": "application/json"})
        return json.load(urllib.request.urlopen(r))
    acc = call("POST", "/api/v1/accounts", {"name": "anna", "role": "admin"})
    apw, asec = acc["secret"]["password"], acc["secret"]["totp"]
    ses = json.load(urllib.request.urlopen(urllib.request.Request(url.rstrip("/") + "/api/v1/login", data=json.dumps({"user": "anna", "token": apw, "code": totp(asec)}).encode(), headers={"content-type": "application/json"})))["session"]
    anna = b.new_page(ignore_https_errors=True)
    anna.on("pageerror", lambda e: errors.append("anna: " + str(e)))
    anna.on("dialog", lambda dlg: dlg.accept(totp(asec, time.time() + 30) if dlg.type == "prompt" else None))
    anna.goto(url)
    anna.evaluate("t => sessionStorage.setItem('pf_token', t)", ses)
    anna.reload()
    anna.wait_for_selector("#app:not([hidden])", timeout=15000)
    anna.evaluate("go('vault')")
    anna.wait_for_selector("#vaultCreate", timeout=10000)
    anna.fill("#vaultCreate input[name=p1]", "anna long master pw")
    anna.fill("#vaultCreate input[name=p2]", "anna long master pw")
    anna.click("#vaultCreate button[type=submit]")
    anna.wait_for_selector("#vaultAdd", timeout=30000)
    anna.click("[data-v-scope=team]")
    anna.wait_for_selector("text=" + "owner", timeout=10000)
    page.click("[data-v-scope=me]")
    page.click("[data-v-scope=team]")
    page.wait_for_selector("#teamWho", timeout=10000)
    page.select_option("#teamWho", "anna")
    page.click("#teamAdd")
    page.wait_for_selector("[data-team-out=anna]", timeout=10000)
    anna.click("[data-v-scope=me]")
    anna.click("[data-v-scope=team]")
    anna.wait_for_selector(".vault-item:has(b:text('Office Wi-Fi'))", timeout=10000)
    time.sleep(31)  # a fresh 2FA step for Anna's code
    anna.click(".vault-item:has(b:text('Office Wi-Fi')) [data-v-show]")
    sec = anna.locator(".vault-item:has(b:text('Office Wi-Fi')) .vault-secret")
    sec.wait_for(timeout=10000)
    assert sec.text_content() == "office-pass", sec.text_content()
    b.close()
if errors:
    print("FAIL  script errors:", errors); sys.exit(1)
print("PASS  vault in a browser: Bitwarden JSON, KeePass XML and KeePassXC CSV imported; a site's 2FA code from the vault is right")
print("PASS  team vault: the owner makes it and adds Anna; Anna reads the entry with her own master password and 2FA")
