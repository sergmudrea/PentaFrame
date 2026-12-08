#!/usr/bin/env python3
"""Fake OpenID Connect provider: /authorize signs in whoever login_hint names (groups after
a '+': ann@corp.com+lab) and sends them straight back; /token checks PKCE and the client
secret and gives an ID token with the nonce. bad-nonce@… gets a wrong nonce, bad-sig@… a token signed with another key."""
import base64, hashlib, json, sys, time, urllib.parse
from cryptography.hazmat.primitives.asymmetric import rsa, padding
from cryptography.hazmat.primitives import hashes
from http.server import BaseHTTPRequestHandler, HTTPServer
PORT = int(sys.argv[1]); ISS = f"http://127.0.0.1:{PORT}"
codes = {}
GH = {"next": "dev@corp.com"}
TOKENS = {}
b64 = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
KEY = rsa.generate_private_key(public_exponent=65537, key_size=2048)
PUB = KEY.public_key().public_numbers()
i2b = lambda n: n.to_bytes((n.bit_length() + 7) // 8, "big")
JWKS = {"keys": [{"kty": "RSA", "kid": "k1", "use": "sig", "n": b64(i2b(PUB.n)), "e": b64(i2b(PUB.e))}]}
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, code, body=b"", headers=()):
        self.send_response(code)
        for k, v in headers: self.send_header(k, v)
        self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_GET(self):
        u = urllib.parse.urlparse(self.path); q = dict(urllib.parse.parse_qsl(u.query))
        if u.path == "/.well-known/openid-configuration":
            return self.send(200, json.dumps({"issuer": ISS, "authorization_endpoint": ISS + "/authorize", "token_endpoint": ISS + "/token", "jwks_uri": ISS + "/jwks"}).encode(), [("content-type", "application/json")])
        if u.path == "/gh/authorize":  # GitHub-like OAuth 2: whoever /gh/next named
            assert q["code_challenge_method"] == "S256" and q["client_id"] == "gh-app"
            code = "gh" + b64(hashlib.sha256(str(time.time()).encode()).digest())[:16]
            codes[code] = (q["code_challenge"], "", GH["next"], [], q["redirect_uri"])
            return self.send(302, b"", [("location", q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": code, "state": q["state"]}))])
        if u.path == "/gh/emails":
            tok = self.headers.get("authorization", "")[7:]
            email = TOKENS.get(tok)
            if not email: return self.send(401)
            body = [{"email": "old@corp.com", "primary": False, "verified": True}, {"email": email, "primary": True, "verified": not email.startswith("unverified")}]
            return self.send(200, json.dumps(body).encode(), [("content-type", "application/json")])
        if u.path == "/jwks":
            return self.send(200, json.dumps(JWKS).encode(), [("content-type", "application/json")])
        if u.path == "/authorize":
            assert q["code_challenge_method"] == "S256" and q["client_id"] == "farm"
            who = q.get("login_hint", "nobody@x.io"); email, _, g = who.partition("+")
            code = b64(hashlib.sha256(str(time.time()).encode() + who.encode()).digest())[:20]
            codes[code] = (q["code_challenge"], q["nonce"], email, [g] if g else [], q["redirect_uri"])
            return self.send(302, b"", [("location", q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": code, "state": q["state"]}))])
        self.send(404)
    def do_POST(self):
        raw = self.rfile.read(int(self.headers["content-length"])).decode()
        if self.path == "/gh/next":
            GH["next"] = json.loads(raw)["email"]; return self.send(200, b"{}")
        f = dict(urllib.parse.parse_qsl(raw))
        if self.path == "/gh/token":
            c = codes.pop(f.get("code"), None)
            if not c or f.get("client_secret") != "gh-secret" or b64(hashlib.sha256(f["code_verifier"].encode()).digest()) != c[0]:
                return self.send(200, b'{"error":"bad_verification_code"}', [("content-type", "application/json")])
            tok = "gho_" + b64(hashlib.sha256(raw.encode()).digest())[:20]; TOKENS[tok] = c[2]
            return self.send(200, json.dumps({"access_token": tok, "token_type": "bearer"}).encode(), [("content-type", "application/json")])
        c = codes.pop(f.get("code"), None)
        if not c or f.get("client_secret") != "s3cret" or b64(hashlib.sha256(f["code_verifier"].encode()).digest()) != c[0] or f["redirect_uri"] != c[4]:
            return self.send(400, b'{"error":"invalid_grant"}', [("content-type", "application/json")])
        nonce = "wrong" if c[2].startswith("bad-nonce") else c[1]
        claims = {"iss": ISS, "aud": "farm", "exp": int(time.time()) + 300, "nonce": nonce, "email": c[2], "email_verified": True, "groups": c[3]}
        signing = b64(b'{"alg":"RS256","kid":"k1"}') + "." + b64(json.dumps(claims).encode())
        sig = KEY.sign(signing.encode(), padding.PKCS1v15(), hashes.SHA256())
        if c[2].startswith("bad-sig"):  # someone else's signature
            sig = rsa.generate_private_key(public_exponent=65537, key_size=2048).sign(signing.encode(), padding.PKCS1v15(), hashes.SHA256())
        tok = signing + "." + b64(sig)
        self.send(200, json.dumps({"id_token": tok, "access_token": "x", "token_type": "Bearer"}).encode(), [("content-type", "application/json")])
HTTPServer(("127.0.0.1", PORT), H).serve_forever()
