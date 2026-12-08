#!/usr/bin/env python3
"""PENTAFRAME micro-agent for small Linux devices: a router (OpenWrt with python3), a Raspberry Pi
Zero, an old Android phone (Termux), any box too small for the farm itself.

It tells the farm what it can do (its passport) and does the tasks the farm gives it.
Capabilities are commands you choose:

  python3 micro_agent.py --farm https://192.168.1.121:7700 --ca ca.crt --code ABCD234567 \\
      --name pi-kitchen --tags kitchen \\
      --run relay='gpioset gpiochip0 17=$( [ "$PF_ON" = true ] && echo 1 || echo 0 )' \\
      --read temperature='cat /sys/class/thermal/thermal_zone0/temp | awk "{print \\$1/1000}"'

Each --run CAP=COMMAND is a capability: the task's arguments come as environment variables
(PF_ARGS: the JSON, and PF_<KEY> for each top-level key). Each --read NAME=COMMAND is a reading,
sent with every poll. Built in: "say" (espeak-ng / espeak / termux-tts-speak, if present).

MQTT devices (Tasmota, ESPHome, Zigbee2MQTT) join the same way through this agent, with paho-mqtt:
  --mqtt 192.168.1.5:1883 --mqtt-pub relay=cmnd/plug1/POWER --mqtt-sub power=tele/plug1/SENSOR
--mqtt-pub CAP=TOPIC publishes the task's "payload" argument (or ON/OFF from "on") to TOPIC;
--mqtt-sub NAME=TOPIC keeps the last message (a number, or numbers found in its JSON) as a reading.

Only the standard library is needed (paho-mqtt only for --mqtt). The device's key is kept in
--state (default ~/.pf-micro.json, readable only by you); the join code is used once.
"""
import argparse
import json
import os
import shutil
import ssl
import subprocess
import sys
import time
import urllib.error
import urllib.request


def parse_pairs(items, what):
    out = {}
    for it in items or []:
        if "=" not in it:
            sys.exit(f"--{what} needs NAME=VALUE, got: {it}")
        k, v = it.split("=", 1)
        out[k.strip().lower()] = v
    return out


class Farm:
    def __init__(self, url, ca=None, insecure=False):
        self.url = url.rstrip("/")
        if self.url.startswith("https://"):
            if insecure:
                self.ctx = ssl._create_unverified_context()
            else:
                # The farm's certificate names its addresses too, so the address is checked as well.
                self.ctx = ssl.create_default_context(cafile=ca) if ca else ssl.create_default_context()
        else:
            self.ctx = None

    def post(self, path, body, token=None):
        req = urllib.request.Request(self.url + path, data=json.dumps(body).encode(), method="POST")
        req.add_header("content-type", "application/json")
        if token:
            req.add_header("authorization", "Bearer " + token)
        try:
            with urllib.request.urlopen(req, timeout=30, context=self.ctx) as r:
                return json.loads(r.read() or b"{}")
        except urllib.error.HTTPError as e:
            raise RuntimeError(f"{e.code}: {e.read().decode(errors='replace')[:300]}") from None


def run_cmd(cmd, args, timeout=60):
    env = dict(os.environ)
    env["PF_ARGS"] = json.dumps(args)
    if isinstance(args, dict):
        for k, v in args.items():
            env["PF_" + "".join(c if c.isalnum() else "_" for c in k).upper()] = v if isinstance(v, str) else json.dumps(v)
    try:
        p = subprocess.run(cmd, shell=True, env=env, capture_output=True, text=True, timeout=timeout)
        out = (p.stdout + p.stderr).strip()
        return p.returncode == 0, out[-3000:] or ("ok" if p.returncode == 0 else f"exit {p.returncode}")
    except subprocess.TimeoutExpired:
        return False, f"took longer than {timeout} s"


def run_script(argv, source, timeout=150):
    """A pool share: the script on stdin, at the lowest priority."""
    try:
        if hasattr(os, "nice"):
            argv = ["nice", "-n", "19"] + argv if shutil.which("nice") else argv
        p = subprocess.run(argv, input=source, capture_output=True, text=True, timeout=timeout)
        out = p.stdout.strip().splitlines()
        line = next((x for x in reversed(out) if x.startswith("PFPOOL")), None)
        if p.returncode == 0 and line:
            return True, line
        return False, (p.stdout + p.stderr)[-2000:] or f"exit {p.returncode}"
    except subprocess.TimeoutExpired:
        return False, f"took longer than {timeout} s"


def say_cmd():
    for c in ("espeak-ng", "espeak", "termux-tts-speak"):
        if shutil.which(c):
            return c
    return None


def numbers_of(payload):
    """'21.5' → {'': 21.5}; '{"ENERGY":{"Power":12}}' → {'energy_power': 12}."""
    try:
        v = json.loads(payload)
    except ValueError:
        return {"": payload.strip()[:64]}
    out = {}

    def walk(prefix, x):
        if isinstance(x, dict):
            for k, y in x.items():
                walk(f"{prefix}_{k}".strip("_").lower(), y)
        elif isinstance(x, (int, float, bool)):
            out[prefix] = x
    walk("", v)
    return out


def main():
    ap = argparse.ArgumentParser(description="PENTAFRAME micro-agent")
    ap.add_argument("--farm", required=True, help="the farm's address, e.g. https://192.168.1.121:7700")
    ap.add_argument("--ca", help="the farm's ca.crt (from the panel: Access)")
    ap.add_argument("--insecure", action="store_true", help="do not check the farm's certificate (a test only)")
    ap.add_argument("--code", help="the one-time join code (/micro code)")
    ap.add_argument("--name", help="this device's name")
    ap.add_argument("--board", default="", help="esp32, rpi-zero, openwrt, android…")
    ap.add_argument("--tags", default="", help="places or groups, comma-separated: kitchen,garage")
    ap.add_argument("--caps", default="", help="extra capabilities this device reports without a command")
    ap.add_argument("--run", action="append", help="CAP=COMMAND: a capability and its command")
    ap.add_argument("--read", action="append", help="NAME=COMMAND: a reading sent with every poll")
    ap.add_argument("--mqtt", help="an MQTT broker host:port for MQTT devices")
    ap.add_argument("--mqtt-pub", action="append", help="CAP=TOPIC")
    ap.add_argument("--mqtt-sub", action="append", help="NAME=TOPIC")
    ap.add_argument("--every", type=int, default=10, help="seconds between polls")
    ap.add_argument("--state", default=os.path.expanduser("~/.pf-micro.json"))
    ap.add_argument("--once", action="store_true", help="one poll and exit")
    ap.add_argument("--no-compute", action="store_true", help="do not take shares of the farm's pool computations")
    a = ap.parse_args()

    runs, reads = parse_pairs(a.run, "run"), parse_pairs(a.read, "read")
    pubs, subs = parse_pairs(a.mqtt_pub, "mqtt-pub"), parse_pairs(a.mqtt_sub, "mqtt-sub")
    speaker = say_cmd()
    caps = set(runs) | set(pubs) | {c.strip().lower() for c in a.caps.split(",") if c.strip()} | set(reads)
    if speaker:
        caps.add("say")
    if not a.no_compute:
        # A share of the farm's pool computations (Python always; JavaScript where node is installed).
        caps.add("compute.py")
        if shutil.which("node"):
            caps.add("compute.js")
    passport = {"caps": sorted(caps), "board": a.board, "tags": [t for t in a.tags.split(",") if t], "every_secs": a.every}
    farm = Farm(a.farm, a.ca, a.insecure)

    state = {}
    if os.path.exists(a.state):
        with open(a.state) as f:
            state = json.load(f)
    if not state.get("token"):
        if not (a.code and a.name):
            sys.exit("first run: --code (from /micro code) and --name are needed")
        r = farm.post("/api/v1/micro/hello", {"code": a.code, "name": a.name, "passport": passport})
        state = {"id": r["id"], "token": r["token"], "farm": a.farm}
        fd = os.open(a.state, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w") as f:
            json.dump(state, f)
        print(f"joined the farm as {a.name}; the key is in {a.state}", flush=True)

    mq, last = None, {}
    if a.mqtt:
        try:
            import paho.mqtt.client as mqtt
        except ImportError:
            sys.exit("--mqtt needs paho-mqtt: pip install paho-mqtt")
        host, _, port = a.mqtt.partition(":")
        try:
            mq = mqtt.Client(mqtt.CallbackAPIVersion.VERSION2)
        except AttributeError:
            mq = mqtt.Client()
        by_topic = {t: n for n, t in subs.items()}

        def on_message(_c, _u, m):
            name = by_topic.get(m.topic)
            if name:
                for k, v in numbers_of(m.payload.decode(errors="replace")).items():
                    last[f"{name}_{k}".strip("_")] = v
        mq.on_message = on_message
        mq.connect(host, int(port or 1883))
        for t in subs.values():
            mq.subscribe(t)
        mq.loop_start()

    results, every = [], a.every
    while True:
        readings = dict(last)
        readings["cpu_threads"] = os.cpu_count() or 1
        try:
            readings["load"] = round(os.getloadavg()[0], 2)
        except (OSError, AttributeError):
            pass
        for name, cmd in reads.items():
            ok, out = run_cmd(cmd, {}, timeout=20)
            if ok:
                try:
                    readings[name] = float(out.split()[0])
                except (ValueError, IndexError):
                    readings[name] = out[:64]
        try:
            r = farm.post("/api/v1/micro/poll", {"readings": readings, "results": results, "passport": passport}, state["token"])
            results = []
            every = r.get("every_secs", every)
        except (RuntimeError, OSError) as e:
            print(f"the farm did not answer: {e}", file=sys.stderr, flush=True)
            if a.once:
                sys.exit(1)
            time.sleep(every)
            continue
        for t in r.get("tasks", []):
            cap, args = t.get("cap"), t.get("args") or {}
            if cap in runs:
                ok, out = run_cmd(runs[cap], args)
            elif cap in pubs and mq:
                payload = args.get("payload") if isinstance(args, dict) else None
                if payload is None and isinstance(args, dict) and "on" in args:
                    payload = "ON" if args["on"] else "OFF"
                mq.publish(pubs[cap], payload if isinstance(payload, str) else json.dumps(payload))
                ok, out = True, f"sent to {pubs[cap]}"
            elif cap == "compute.py" and isinstance(args, dict) and "script" in args:
                ok, out = run_script([sys.executable, "-"], args["script"])
            elif cap == "compute.js" and isinstance(args, dict) and "fn" in args and shutil.which("node"):
                js = "const f = (" + args["fn"] + "); process.stdout.write('PFPOOL' + JSON.stringify(f(" + json.dumps(args.get("input")) + ")));"
                ok, out = run_script(["node", "-"], js)
            elif cap == "say" and speaker:
                text = args.get("text", "") if isinstance(args, dict) else str(args)
                ok, out = run_cmd(f'{speaker} "$PF_TEXT"', {"text": text})
            else:
                ok, out = False, f"this device cannot do {cap}"
            print(f"task {t.get('id')} {cap}: {'ok' if ok else 'failed'}", flush=True)
            results.append({"id": t.get("id"), "ok": ok, "output": out})
        if a.once:
            if results:
                farm.post("/api/v1/micro/poll", {"results": results}, state["token"])
            return
        time.sleep(1 if results else every)


if __name__ == "__main__":
    main()
