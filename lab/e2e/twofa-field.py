#!/usr/bin/env python3
"""The 2FA code field keeps what was typed through the panel's refreshes (focused, and after switching to the authenticator app).
    Needs a farm at 127.0.0.1:7899 with admin token admintoken-0123456789abcdef (see the throwaway config in the commit)."""
import json, urllib.request, hmac, hashlib, struct, time, base64
from playwright.sync_api import sync_playwright
R="http://127.0.0.1:7899"; T="admintoken-0123456789abcdef"
def api(m,p,b=None,tok=T):
    q=urllib.request.Request(R+p,data=json.dumps(b).encode() if b is not None else None,method=m); q.add_header("authorization","Bearer "+tok); q.add_header("content-type","application/json")
    return json.loads(urllib.request.urlopen(q).read() or b"{}")
def totp(secret):
    k=base64.b32decode(secret.upper()+"="*(-len(secret)%8)); c=struct.pack(">Q",int(time.time())//30)
    h=hmac.new(k,c,hashlib.sha1).digest(); o=h[-1]&15; return "%06d"%((struct.unpack(">I",h[o:o+4])[0]&0x7fffffff)%1000000)
s=api("POST","/api/v1/auth/2fa/setup",{})
sess=api("POST","/api/v1/auth/2fa/enable",{"code":totp(s["secret"])})["session"]
with sync_playwright() as p:
    b=p.chromium.launch(); page=b.new_page()
    page.goto(R+"/"); page.wait_for_selector("#login:not([hidden])")
    page.evaluate("t => sessionStorage.setItem('pf_token', t)", sess); page.reload(); page.wait_for_selector("#app:not([hidden])")
    view=page.evaluate("document.getElementById('twofa').closest('.view').dataset.view"); page.evaluate(f"go('{view}')")
    page.wait_for_selector("#tfOff input[name=code]")
    page.fill("#tfOff input[name=code]","123")
    page.wait_for_timeout(16000)
    v1=page.input_value("#tfOff input[name=code]")
    page.focus("#mode") if page.query_selector("#mode") else None
    page.evaluate("document.activeElement && document.activeElement.blur()")
    page.wait_for_timeout(16000)
    v2=page.input_value("#tfOff input[name=code]")
    print("focused kept:", v1, "| after leaving the field kept:", v2)
    page.fill("#tfOff input[name=code]", totp(s["secret"])); page.click("#tfOff button[type=submit]"); page.wait_for_timeout(3000)
    print("disabled:", "Выключен" in page.inner_text("#twofa"))
    b.close()
