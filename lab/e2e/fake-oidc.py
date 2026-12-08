#!/usr/bin/env python3
"""Fake OpenID Connect provider: /authorize signs in whoever login_hint names (groups after
a '+': ann@corp.com+lab) and sends them straight back; /token checks PKCE and the client
secret and gives an ID token with the nonce. bad-nonce@… gets a wrong nonce."""
import base64, hashlib, json, sys, time, urllib.parse
from http.server import BaseHTTPRequestHandler, HTTPServer
PORT = int(sys.argv[1]); ISS = f"http://127.0.0.1:{PORT}"
codes = {}
b64 = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, code, body=b"", headers=()):
        self.send_response(code)
        for k, v in headers: self.send_header(k, v)
        self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_GET(self):
        u = urllib.parse.urlparse(self.path); q = dict(urllib.parse.parse_qsl(u.query))
        if u.path == "/.well-known/openid-configuration":
            return self.send(200, json.dumps({"issuer": ISS, "authorization_endpoint": ISS + "/authorize", "token_endpoint": ISS + "/token"}).encode(), [("content-type", "application/json")])
        if u.path == "/authorize":
            assert q["code_challenge_method"] == "S256" and q["client_id"] == "farm"
            who = q.get("login_hint", "nobody@x.io"); email, _, g = who.partition("+")
            code = b64(hashlib.sha256(str(time.time()).encode() + who.encode()).digest())[:20]
            codes[code] = (q["code_challenge"], q["nonce"], email, [g] if g else [], q["redirect_uri"])
            return self.send(302, b"", [("location", q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": code, "state": q["state"]}))])
        self.send(404)
    def do_POST(self):
        f = dict(urllib.parse.parse_qsl(self.rfile.read(int(self.headers["content-length"])).decode()))
        c = codes.pop(f.get("code"), None)
        if not c or f.get("client_secret") != "s3cret" or b64(hashlib.sha256(f["code_verifier"].encode()).digest()) != c[0] or f["redirect_uri"] != c[4]:
            return self.send(400, b'{"error":"invalid_grant"}', [("content-type", "application/json")])
        nonce = "wrong" if c[2].startswith("bad-nonce") else c[1]
        claims = {"iss": ISS, "aud": "farm", "exp": int(time.time()) + 300, "nonce": nonce, "email": c[2], "email_verified": True, "groups": c[3]}
        tok = b64(b'{"alg":"RS256"}') + "." + b64(json.dumps(claims).encode()) + ".sig"
        self.send(200, json.dumps({"id_token": tok, "access_token": "x", "token_type": "Bearer"}).encode(), [("content-type", "application/json")])
HTTPServer(("127.0.0.1", PORT), H).serve_forever()
