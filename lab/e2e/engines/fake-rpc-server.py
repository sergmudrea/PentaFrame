"""A stand-in for llama.cpp's rpc-server in tests: the same flags (-H host -p port [-t n]), a TCP
listener that logs every connection (who came, and the first line they said) to rpc.log next to it."""
import os
import socket
import sys
import threading

args = sys.argv[1:]


def arg(name, default=""):
    return args[args.index(name) + 1] if name in args else default


LOG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "rpc-%s.log" % arg("-p", "50052"))
srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind((arg("-H", "127.0.0.1"), int(arg("-p", "50052"))))
srv.listen(8)


def serve(c, addr):
    first = c.recv(64).decode(errors="replace").strip()
    with open(LOG, "a") as f:
        f.write("%s %s\n" % (addr[0], first))
    while c.recv(4096):
        pass


while True:
    c, addr = srv.accept()
    threading.Thread(target=serve, args=(c, addr), daemon=True).start()
