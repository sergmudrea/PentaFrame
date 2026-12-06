#!/usr/bin/env python3
"""Tiny fake kubectl for testing pf-registry leader election: leases with
optimistic concurrency (resourceVersion) and secrets, stored as files."""
import sys, json, os, fcntl, base64
D = os.environ.get("FAKEKUBE_DIR", "/tmp/fakekube/store"); os.makedirs(D, exist_ok=True)
a = sys.argv[1:]
lock = open(os.path.join(D, ".lock"), "w"); fcntl.flock(lock, fcntl.LOCK_EX)
def path(kind, name): return os.path.join(D, f"{kind}-{name}.json")
def load(kind, name):
    p = path(kind, name)
    return json.load(open(p)) if os.path.exists(p) else None
def save(kind, name, o): json.dump(o, open(path(kind, name), "w"))
def bump(o):
    o["metadata"]["resourceVersion"] = str(int(o["metadata"].get("resourceVersion", "0")) + 1)
if a[:2] == ["create", "namespace"]: sys.exit(0)
if a[0] == "get":
    kind, name = a[1], a[2]; o = load(kind, name)
    if o is None: sys.exit(0)
    print(json.dumps(o)); sys.exit(0)
if a[0] in ("create", "replace", "apply"):
    o = json.load(sys.stdin); kind = o["kind"].lower(); name = o["metadata"]["name"]; cur = load(kind, name)
    if a[0] == "create":
        if cur: print("AlreadyExists", file=sys.stderr); sys.exit(1)
        o["metadata"]["resourceVersion"] = "1"; save(kind, name, o); sys.exit(0)
    if a[0] == "replace":
        if not cur or cur["metadata"]["resourceVersion"] != o["metadata"].get("resourceVersion"):
            print("Conflict: the object has been modified", file=sys.stderr); sys.exit(1)
        bump(o); save(kind, name, o); sys.exit(0)
    if a[0] == "apply":  # secrets
        data = {k: base64.b64encode(v.encode()).decode() for k, v in o.pop("stringData", {}).items()}
        o["data"] = data; o["metadata"]["resourceVersion"] = str(int((cur or {"metadata": {}})["metadata"].get("resourceVersion", "0")) + 1)
        save(kind, name, o); sys.exit(0)
if a[0] == "delete": sys.exit(0)
print("fake kubectl: unsupported", a, file=sys.stderr); sys.exit(1)
