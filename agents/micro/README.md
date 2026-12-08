# Micro-agents

Some devices are too small to be farm computers: an ESP32, a router, a Raspberry Pi Zero, an old
phone, a smart plug. They can still work for the farm. Each one sends a **passport**, a list of
what it can do, instead of a role:

```json
{"caps": ["relay", "temperature"], "board": "esp32", "tags": ["kitchen"], "every_secs": 10}
```

The farm then picks the device for each task by that passport. `/micro do relay kitchen {"on":true}`
goes to whichever device has a relay in the kitchen and is online, the least busy one first.

## Join a device

1. In the panel, open Devices → Micro devices and press **Join code**, or send `/micro code`. The
   code is valid for one hour and works once.
2. Run the agent on the device with that code (below). It gets its own key and keeps it. The code
   is not needed again.
3. To remove the device, use the panel or `/micro rm NAME`. Its key stops working at once.

### Linux: a router, a Pi Zero, a phone with Termux

`micro_agent.py` needs only Python 3. A capability is a command you choose:

```sh
python3 micro_agent.py --farm https://192.168.1.121:7700 --ca ca.crt --code ABCD234567 \
  --name pi-kitchen --board rpi-zero --tags kitchen \
  --run relay='gpioset gpiochip0 17=$( [ "$PF_ON" = true ] && echo 1 || echo 0 )' \
  --read temperature='awk "{print \$1/1000}" /sys/class/thermal/thermal_zone0/temp'
```

- `--run CAP=COMMAND` adds a capability. The task's arguments reach the command as `PF_ARGS`
  (the JSON) and as `PF_<KEY>` (each key on its own).
- `--read NAME=COMMAND` adds a reading, which is sent with every poll.
- `say` is added by itself when `espeak-ng`, `espeak` or `termux-tts-speak` is installed.
- `--ca` is the farm's `ca.crt`. `--insecure` skips the certificate check; use it only for a test.

### MQTT: Tasmota, ESPHome, Zigbee2MQTT

The same agent speaks for MQTT devices. Run it next to the broker. It needs `pip install paho-mqtt`.

```sh
python3 micro_agent.py --farm https://192.168.1.121:7700 --ca ca.crt --code ABCD234567 --name plug1 \
  --mqtt 192.168.1.5:1883 --mqtt-pub relay=cmnd/plug1/POWER --mqtt-sub power=tele/plug1/SENSOR
```

- `--mqtt-pub CAP=TOPIC` sends the task's `payload` argument to that topic. If the task has
  `{"on":true}` instead, it sends `ON` or `OFF`.
- `--mqtt-sub NAME=TOPIC` keeps the topic's last message as readings. Numbers inside its JSON
  become separate readings, for example `power_energy_power=42`.

### ESP32 / ESP8266 / Pico W with MicroPython

Copy `esp32/config.py` and `esp32/main.py` to the board, for example with
`mpremote cp esp32/*.py :`. First edit `config.py`: the Wi-Fi network, the farm's address, the
code and the pins. These capabilities are ready to use: `relay`, `led`, `buzzer`, and
`temperature` from a DS18B20 or from the chip itself. To add your own, write a function in
`HANDLERS`.

MicroPython does not check the farm's certificate. Keep these boards on the farm's own network.

## The protocol

It is HTTPS with JSON, so any device that can send an HTTP request can speak it.

| Call | Body | Answer |
|---|---|---|
| `POST /api/v1/micro/hello` | `{code, name, passport}` | `{id, token, every_secs}` |
| `POST /api/v1/micro/poll` with `Authorization: Bearer pfm_…` | `{readings:{k:v}, results:[{id, ok, output}], passport?}` | `{tasks:[{id, cap, args}], every_secs}` |

A task is handed to the device once. If the device does not answer within 10 minutes, the task
expires. The owner's side of the API is: `GET /api/v1/micro`, `POST /api/v1/micro/code`,
`POST /api/v1/micro/tasks {cap, args, place?, device?}`, `GET /api/v1/micro/tasks/{id}` and
`DELETE /api/v1/micro/device/{name}`.

## Capabilities

The panel shows readings such as `temperature`, `humidity`, `power`, `motion` and `door`, and so
does `/micro`. Tasks are things like `relay`, `led`, `buzzer`, `say` and `shell`, or any other name
a device reports. A task reaches the device whose passport names that capability.

These are not built yet: charts, alerts from readings (heat, motion, an open door) and the farm's
own spoken alerts. They are on the wish-list.
