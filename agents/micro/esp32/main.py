# PENTAFRAME micro-agent for an ESP32 (or ESP8266, Pico W) with MicroPython.
# Copy config.py and main.py to the board (Thonny, mpremote cp). Edit config.py first.
#
# Capabilities out of the box (enable them in config.py):
#   relay        a pin switched on/off:            /micro do relay kitchen {"on":true}
#   led          the board's LED:                  /micro do led {"on":false}
#   temperature  a DS18B20 on a pin, or the chip's own sensor (rough)
#   buzzer       a beep on a pin:                  /micro do buzzer {"ms":300}
# Add your own: a function in HANDLERS below.
import json
import time

import machine
import network
import urequests

import config

STATE = "pf-micro.json"


def wifi():
    w = network.WLAN(network.STA_IF)
    w.active(True)
    if not w.isconnected():
        w.connect(config.WIFI, config.WIFI_PASSWORD)
        for _ in range(60):
            if w.isconnected():
                break
            time.sleep(0.5)
    return w.isconnected()


def post(path, body, token=None):
    h = {"content-type": "application/json"}
    if token:
        h["authorization"] = "Bearer " + token
    # MicroPython does not check the farm's certificate: keep the device on the farm's own network.
    r = urequests.post(config.FARM + path, data=json.dumps(body), headers=h)
    try:
        if r.status_code >= 300:
            raise OSError("%d %s" % (r.status_code, r.text[:200]))
        return r.json()
    finally:
        r.close()


pins = {}


def pin(n):
    if n not in pins:
        pins[n] = machine.Pin(n, machine.Pin.OUT)
    return pins[n]


def do_relay(a):
    on = bool(a.get("on", True))
    pin(config.RELAY_PIN).value(1 if on != config.RELAY_INVERTED else 0)
    return "on" if on else "off"


def do_led(a):
    on = bool(a.get("on", True))
    pin(config.LED_PIN).value(1 if on else 0)
    return "on" if on else "off"


def do_buzzer(a):
    p = pin(config.BUZZER_PIN)
    p.value(1)
    time.sleep_ms(min(int(a.get("ms", 300)), 5000))
    p.value(0)
    return "beeped"


def do_compute_py(a):
    # A share of the farm's pool: the script defines PFPOOL_OUT (MicroPython has json and exec).
    g = {}
    exec(a["script"], g)
    return "PFPOOL" + json.dumps(g["PFPOOL_OUT"])


HANDLERS = {"compute.py": do_compute_py}
if config.RELAY_PIN is not None:
    HANDLERS["relay"] = do_relay
if config.LED_PIN is not None:
    HANDLERS["led"] = do_led
if config.BUZZER_PIN is not None:
    HANDLERS["buzzer"] = do_buzzer

ds = None
if config.DS18B20_PIN is not None:
    import ds18x20
    import onewire
    ds = ds18x20.DS18X20(onewire.OneWire(machine.Pin(config.DS18B20_PIN)))


def readings():
    out = {}
    if ds:
        roms = ds.scan()
        if roms:
            ds.convert_temp()
            time.sleep_ms(750)
            out["temperature"] = round(ds.read_temp(roms[0]), 1)
    elif config.CHIP_TEMPERATURE:
        try:
            import esp32
            out["temperature"] = round((esp32.raw_temperature() - 32) / 1.8, 1)
        except (ImportError, AttributeError):
            pass
    return out


def passport():
    caps = list(HANDLERS)
    if ds or config.CHIP_TEMPERATURE:
        caps.append("temperature")
    return {"caps": caps, "board": config.BOARD, "tags": config.TAGS, "every_secs": config.EVERY}


def load():
    try:
        with open(STATE) as f:
            return json.load(f)
    except OSError:
        return {}


def main():
    while not wifi():
        time.sleep(5)
    st = load()
    if not st.get("token"):
        r = post("/api/v1/micro/hello", {"code": config.CODE, "name": config.NAME, "passport": passport()})
        st = {"id": r["id"], "token": r["token"]}
        with open(STATE, "w") as f:
            json.dump(st, f)
    results, every = [], config.EVERY
    while True:
        try:
            if not wifi():
                raise OSError("no Wi-Fi")
            r = post("/api/v1/micro/poll", {"readings": readings(), "results": results, "passport": passport()}, st["token"])
            results = []
            every = r.get("every_secs", every)
            for t in r.get("tasks", []):
                h = HANDLERS.get(t["cap"])
                try:
                    out = h(t.get("args") or {}) if h else None
                    results.append({"id": t["id"], "ok": h is not None, "output": out or "this device cannot do " + t["cap"]})
                except Exception as e:  # a task must not stop the device
                    results.append({"id": t["id"], "ok": False, "output": str(e)})
        except Exception as e:
            print("farm:", e)
        time.sleep(1 if results else every)


main()
