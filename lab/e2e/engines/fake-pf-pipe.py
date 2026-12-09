"""A stand-in for pf-pipe in tests without a model: the same command line, run as the stand-ins
of llama.cpp (a worker listens like fake-rpc-server.py, a head answers /v1 like
fake-llama-server.py and connects to its workers). Its command line goes to args.log beside it."""
import os
import sys

here = os.path.dirname(os.path.abspath(__file__))
args = sys.argv[1:]
with open(os.path.join(here, "args.log"), "a") as f:
    f.write(" ".join(args) + "\n")


def arg(name, default=""):
    return args[args.index(name) + 1] if name in args else default


key = open(arg("--key-file")).read().strip()
assert len(key) >= 16, "no group key"
open(arg("--model"), "rb").read(4)
assert arg("--layers").startswith("part:") or ".." in arg("--layers"), "no layers"
if args[0] == "worker":
    os.execv(sys.executable, [sys.executable, "-I", os.path.join(here, "fake-rpc-server.py"), "-H", arg("--host"), "-p", arg("--port")])
else:
    a = [sys.executable, "-I", os.path.join(here, "fake-llama-server.py"), "-m", arg("--model"), "--port", arg("--port"), "--api-key-file", arg("--api-key-file"), "--alias", arg("--alias")]
    if arg("--workers"):
        a += ["--rpc", arg("--workers")]
    os.execv(sys.executable, a)
