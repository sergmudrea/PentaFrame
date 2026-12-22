#!/usr/bin/env python3
"""PENTAFRAME from your own computer: the farm as more power for your programs.

One file, standard library only (Python 3.8+), Windows, macOS and Linux.

  python3 pentaframe.py login https://FARM:7700 pfk_…    once: the address and a key that may compute
  python3 pentaframe.py run -- python3 render.py         this folder goes to the farm's freest
                                                         computer, runs there, the files it made
                                                         or changed come back here
  python3 pentaframe.py status                           the farm's power

In your own Python, instead of multiprocessing.Pool().map:

  import pentaframe
  squares = pentaframe.map(lambda_free_function, range(1, 1_000_001))
  total   = pentaframe.map(f, range(1, 1_000_001), reduce="sum")

f is a plain function (def f(x): …) that needs only the standard library; every item goes
through f on the farm's computers and small devices, the answers come back in order.
"""
import base64, getpass, hashlib, inspect, io, json, os, random, ssl, sys, tarfile, textwrap, time
import urllib.error, urllib.request

__version__ = "1.0"
CONF = os.path.join(os.path.expanduser("~"), ".config", "pentaframe", "config.json")
SKIP = {".git", "__pycache__", "node_modules", ".venv", "venv", ".mypy_cache", ".pytest_cache"}


# ---------- the farm's address and key ----------

def _conf():
    c = {}
    if os.path.exists(CONF):
        with open(CONF) as f:
            c = json.load(f)
    c["url"] = os.environ.get("PF_URL", c.get("url", "")).rstrip("/")
    c["key"] = os.environ.get("PF_KEY", c.get("key", ""))
    if not c["url"] or not c["key"]:
        raise SystemExit("pentaframe: not set up: python3 pentaframe.py login https://FARM:7700 pfk_… (a key from the panel: Console → Create a key for a program, with computing on)")
    return c


def _ctx(c):
    ca = c.get("ca") or ""
    if c["url"].startswith("http://"):
        return None
    if ca and os.path.exists(ca):
        return ssl.create_default_context(cafile=ca)
    return ssl.create_default_context()


def _call(c, method, path, body=None, raw=None, timeout=120):
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    req = urllib.request.Request(c["url"] + path, data=data, method=method)
    req.add_header("Authorization", "Bearer " + c["key"])
    if body is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, context=_ctx(c), timeout=timeout) as r:
            b = r.read()
            if r.headers.get("Content-Type", "").startswith("application/json"):
                return json.loads(b or b"null")
            return b
    except urllib.error.HTTPError as e:
        msg = e.read().decode(errors="replace")
        try:
            msg = json.loads(msg).get("error", msg)
        except Exception:
            pass
        raise RuntimeError(f"the farm answered {e.code}: {msg}") from None
    except urllib.error.URLError as e:
        raise RuntimeError(f"the farm does not answer at {c['url']}: {e.reason}") from None


def login(url, key, yes=False):
    url = url.rstrip("/")
    os.makedirs(os.path.dirname(CONF), exist_ok=True)
    ca_path = os.path.join(os.path.dirname(CONF), "ca.crt")
    c = {"url": url, "key": key, "ca": ""}
    if url.startswith("https://"):
        # The farm's own certificate authority: fetched once and pinned, like the panel shows it.
        pem = urllib.request.urlopen(url + "/ca.crt", context=ssl._create_unverified_context(), timeout=20).read()
        fp = hashlib.sha256(pem).hexdigest()[:16]
        print(f"farm certificate: {fp} (compare with the panel: Settings → farm CA fingerprint)")
        if not yes and input("is it the same? [y/N] ").strip().lower() not in ("y", "yes", "д", "да"):
            raise SystemExit("not saved")
        with open(ca_path, "wb") as f:
            f.write(pem)
        c["ca"] = ca_path
    old = os.umask(0o077)
    try:
        with open(CONF, "w") as f:
            json.dump(c, f)
    finally:
        os.umask(old)
    os.environ.pop("PF_URL", None)
    os.environ.pop("PF_KEY", None)
    cap = _call(_conf(), "GET", "/api/v1/pool")["capacity"]
    print(f"connected: {cap.get('computers', 0)} computers ({cap.get('computer_threads', 0)} threads), {cap.get('devices', 0)} small devices")


# ---------- a whole program on the farm ----------

def _pack(folder):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as t:
        for root, dirs, files in os.walk(folder):
            dirs[:] = [d for d in dirs if d not in SKIP]
            for n in files:
                p = os.path.join(root, n)
                t.add(p, arcname=os.path.relpath(p, folder))
    return buf.getvalue()


def run(command, folder=".", node="", minutes=0, files=True, quiet=False):
    """Runs a command line on the farm's freest computer with this folder; brings back the
    files it made or changed into the folder. Returns (exit code, output)."""
    c = _conf()
    rid = "run-%08x" % random.getrandbits(32)
    inp = ""
    if files:
        data = _pack(folder)
        if not quiet:
            print(f"→ the folder: {len(data) // 1024} KB", file=sys.stderr)
        _call(c, "PUT", f"/api/v1/brain/files/{rid}/in.tar.gz", raw=data, timeout=3600)
        inp = f"{rid}/in.tar.gz"
    r = _call(c, "POST", "/api/v1/run", {"command": command, "input": inp, "node": node, "minutes": minutes})
    if not quiet:
        print(f"→ runs on {r['node']} ({r['id']})", file=sys.stderr)
    until = time.time() + (minutes or 60) * 60 + 300
    while True:
        time.sleep(2)
        s = _call(c, "GET", f"/api/v1/run/{r['id']}")
        if s["state"] != "running":
            break
        if time.time() > until:
            _call(c, "DELETE", f"/api/v1/run/{r['id']}")
            raise TimeoutError(f"{r['node']} sent nothing back in time")
    if s.get("error") and s.get("code") is None:
        raise RuntimeError(f"it did not start on {r['node']}: {s['error']}")
    out = ""
    data = _call(c, "GET", f"/api/v1/run/{r['id']}/result", timeout=3600)
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as t:
        for m in t.getmembers():
            name = os.path.normpath(m.name)
            if not m.isfile() or name.startswith("..") or os.path.isabs(name):
                continue
            body = t.extractfile(m).read()
            if name == ".pf-log":
                out = body.decode(errors="replace")
                continue
            dest = os.path.join(folder, name)
            os.makedirs(os.path.dirname(dest) or ".", exist_ok=True)
            with open(dest, "wb") as f:
                f.write(body)
            if not quiet:
                print(f"← {name}", file=sys.stderr)
    return s.get("code", 1), out


# ---------- many small pieces over the farm ----------

def _source(f):
    src = textwrap.dedent(inspect.getsource(f))
    if src.lstrip().startswith("lambda") or f.__name__ == "<lambda>":
        raise ValueError("pentaframe.map needs a def function, not a lambda")
    return src + ("" if f.__name__ == "f" else f"\nf = {f.__name__}\n")


class IncompleteResult(RuntimeError):
    """Some items could not be computed on the farm: .missing says which, .result has the rest."""

    def __init__(self, message, missing, result):
        super().__init__(message)
        self.missing = missing
        self.result = result


def map(f, items, reduce="list", chunk=0, on="all", timeout=3600, allow_partial=False):
    """f over every item on the farm's computers and small devices, the answers in order
    (reduce: "list", "sum", "min", "max", "count"). Items are numbers or JSON values; a
    range(a, b) travels as just its two ends. If some items could not be computed, it raises
    IncompleteResult (allow_partial=True returns what there is)."""
    c = _conf()
    job = {"lang": "python", "code": _source(f), "reduce": reduce, "chunk": chunk, "on": on, "name": f"{f.__name__} from {os.path.basename(sys.argv[0] or 'python')}"}
    if isinstance(items, range) and items.step == 1 and len(items) > 0:
        job["range"] = f"{items.start}-{items.stop - 1}"
    else:
        job["items"] = list(items)
    r = _call(c, "POST", "/api/v1/pool", job)
    until = time.time() + timeout
    while time.time() < until:
        time.sleep(1)
        s = _call(c, "GET", f"/api/v1/pool/{r['id']}")
        if s.get("finished"):
            result = s.get("result")
            if isinstance(result, dict) and result.get("full"):
                # A long list: the summary shows the first 10 000, the whole list is apart.
                result = _call(c, "GET", f"/api/v1/pool/{r['id']}/result").get("result")
            if s.get("partial") or (s.get("failed") and "partial" not in s):
                missing = s.get("missing", [])
                msg = "the result is incomplete, missing: " + ", ".join(missing) + ("; " + "; ".join(s.get("errors", [])) if s.get("errors") else "")
                if not allow_partial:
                    raise IncompleteResult(msg, missing, result)
                print("pentaframe: " + msg, file=sys.stderr)
            return result
    _call(c, "DELETE", f"/api/v1/pool/{r['id']}")
    raise TimeoutError("the farm did not finish in time")


class Pool:
    """A drop-in for multiprocessing.Pool where only map is needed."""

    def __init__(self, *a, **k):
        pass

    def map(self, f, items, chunksize=0):
        return map(f, items, chunk=chunksize or 0)

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


def status():
    return _call(_conf(), "GET", "/api/v1/pool")["capacity"]


# ---------- the command line ----------

def main(argv):
    if not argv or argv[0] in ("-h", "--help", "help"):
        print(__doc__)
        return 0
    cmd, rest = argv[0], argv[1:]
    try:
        if cmd == "login":
            yes = "--yes" in rest
            rest = [a for a in rest if a != "--yes"]
            if len(rest) < 1:
                raise SystemExit("usage: pentaframe.py login https://FARM:7700 [pfk_…]")
            key = rest[1] if len(rest) > 1 else getpass.getpass("key (pfk_…): ")
            login(rest[0], key.strip(), yes)
            return 0
        if cmd == "status":
            print(json.dumps(status(), indent=2))
            return 0
        if cmd == "run":
            opts = {"folder": ".", "node": "", "minutes": 0, "files": True}
            while rest and rest[0] != "--":
                a = rest.pop(0)
                if a in ("--dir", "-C"):
                    opts["folder"] = rest.pop(0)
                elif a == "--node":
                    opts["node"] = rest.pop(0)
                elif a == "--minutes":
                    opts["minutes"] = int(rest.pop(0))
                elif a == "--no-files":
                    opts["files"] = False
                else:
                    rest.insert(0, a)
                    break
            if rest and rest[0] == "--":
                rest = rest[1:]
            if not rest:
                raise SystemExit("usage: pentaframe.py run [--dir D] [--node N] [--minutes M] [--no-files] -- command …")
            import shlex
            line = rest[0] if len(rest) == 1 else " ".join(shlex.quote(a) for a in rest)
            code, out = run(line, **opts)
            sys.stdout.write(out)
            return code
        raise SystemExit(f"unknown command {cmd}: login, run, status")
    except RuntimeError as e:
        print(f"pentaframe: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
