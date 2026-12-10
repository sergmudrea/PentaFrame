# The farm as more power for your own computer

[Русский](ru/your-computer.md) · [← README](../README.md)

The farm adds to the computer you work on, the way more memory or a second processor would. A program
does not have to know about the farm, but there are limits: one ordinary program does not get
faster by being cut into pieces over a network (its parts share memory, and a network is thousands
of times slower than memory). What does work, from the simplest:

| You want | Use | What happens |
|---|---|---|
| A heavy program off your laptop | `pentaframe run` | the whole program runs on the farm's freest computer, its files come back |
| Your own Python over many items | `pentaframe.map` | every item goes through your function on all the farm's computers and small devices |
| C/C++ builds | the **icecream** app | `make -j32` compiles on every farm computer |
| Python with workers, actors, ML | the **Ray** app | `ray.init("ray://FARM:30101")`, `@ray.remote` runs on the whole farm |
| Blender renders from inside Blender | the **Flamenco** app | "Render with Flamenco": frames are spread over every farm computer |
| AI models | the farm's AI address | any program that speaks the OpenAI API uses the farm's models |

## 1. A key for your computer

Panel → **Console** → block "Where else to talk to the assistant" → **Create a key for a program**, tick **computing**. The key is shown once.
A key without that tick only chats (Open WebUI and the like) and cannot run anything on the farm.

On your computer (Python 3.8+, Windows, macOS or Linux, nothing to install):

```sh
curl -fsSLk https://FARM:7700/pentaframe.py -o pentaframe.py
python3 pentaframe.py login https://FARM:7700 pfk_…
```

`login` fetches the farm's certificate, shows its fingerprint (compare it with Settings in the
panel) and keeps the address and key in `~/.config/pentaframe/`.

## 2. `pentaframe run`: a whole program on the farm

```sh
cd my-project
python3 pentaframe.py run -- python3 render.py --frames 1-500
python3 pentaframe.py run --node pc3 --minutes 240 -- ./simulate big.cfg
python3 pentaframe.py run --no-files -- nmap -sV 192.168.1.0/24
```

- This folder (without `.git`, `node_modules`, virtual environments) goes to the computer with
  the most free processor and memory.
- It runs there at a low priority, as an unprivileged user, so the computer's own work comes first.
- What it prints comes back to your screen, the files it made or changed come back into the
  folder, and its exit code is yours.
- Stopped after 60 minutes unless `--minutes` says otherwise (a day at most).

## 3. `pentaframe.map`: your function on every computer

```python
import pentaframe

def check(password):          # a plain function, standard library only
    import hashlib
    return hashlib.sha256(password.encode()).hexdigest() == TARGET

found = pentaframe.map(check, candidates)              # a list of answers, in order
total = pentaframe.map(score, range(1, 10_000_001), reduce="sum")

with pentaframe.Pool() as p:                           # instead of multiprocessing.Pool
    results = p.map(work, items)
```

The function's source goes to the farm; items are numbers or JSON values (`range(a, b)` travels as
its two ends). The farm splits the work, gives it to computers, phones, TV boxes and browser tabs
that joined the pool, retries a lost piece elsewhere and puts the answers back in order. `reduce`
can be `list` (default), `sum`, `min`, `max`, `count`. A farm working as a junior computer of this
one takes its share too.

## 4. Apps that spread work

**icecream** (Apps → Build farm): a scheduler and a compile daemon on every farm computer. On your
computer: install `icecc`, start `iceccd`, build with
`make -j32 CC="icecc gcc" CXX="icecc g++"`. In the farm's network the scheduler is found by
itself; over the VPN set `ICECC_SCHEDULER_HOST` to a farm computer's address.

**Ray** (Apps → Python on the whole farm): the head and a worker on every computer.
`pip install "ray[client]==2.61.0"`, then `ray.init("ray://FARM:30101")`.

**Flamenco** (Apps → Blender render farm): Blender's own render farm. The farm runs Flamenco
Manager on one computer and a Flamenco Worker with Blender on every x86_64 computer; each worker
downloads Flamenco and Blender (the newest Blender 4.5 LTS) once and keeps them.
1. Open `http://FARM:30808`, download the add-on there and install it in Blender (Edit →
   Preferences → Add-ons → Install from Disk).
2. In the add-on's settings: Manager URL `http://FARM:30808`, press the check button.
3. Output Properties → Flamenco → **Submit to Flamenco**. The .blend and what it uses go to the
   farm through Shaman (only files it does not have yet); frames are rendered by every worker.

The jobs and the renders live in the manager's shared folder (the app's `flamenco-2` data folder on
its computer). The workers see it over NFS: the computer that runs the manager exports it to the
farm's computers only, by their addresses, and the list follows the farm as computers come and go
(with the farm's NFS storage set in Options the workers use that). Removing the app stops the export;
the files stay. Render with Blender 4.5 on your computer too, as the workers do.

**Blender and video** without an app: `/split` with a container image renders frames or encodes
pieces on all computers at once (`/split range=1-500 image=… blender -b scene.blend -s $PF_FROM -e $PF_TO -a`).

## 5. The farm's AI as your own

Programs that speak the OpenAI API (editors, Continue, Open WebUI, scripts) use
`https://FARM:7700/v1` with a key from step 1 and the model `pentaframe` (the farm's AI, with its
tools) or `pentaframe-local` (the local model only, nothing leaves home). The **Local AI** app
(Ollama) on the strongest computer, with its graphics card, is also at `http://FARM:31434` for
programs that talk to Ollama directly.
