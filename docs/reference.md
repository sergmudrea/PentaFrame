# PENTAFRAME — full reference

Everything in the program, part by part: what each part, each button and each option does. To get started see [quickstart.md](quickstart.md); this is the reference to come back to. Русская версия: [docs/ru/reference.md](ru/reference.md).

Contents:
1. [What the farm is made of](#1-what-the-farm-is-made-of)
2. [Installers and their options](#2-installers-and-their-options)
3. [The panel: every section and button](#3-the-panel-every-section-and-button)
4. [The console: where a line goes](#4-the-console-where-a-line-goes)
5. [Telegram bot: all commands](#5-telegram-bot-all-commands)
6. [The assistant (AI) and MCP tools](#6-the-assistant-ai-and-mcp-tools)
7. [Programs in windows](#7-programs-in-windows)
8. [Catalog apps](#8-catalog-apps)
9. [Farm computers: Linux, Windows, macOS](#9-farm-computers-linux-windows-macos)
10. [Access from outside, email, security](#10-access-from-outside-email-security)
11. [Updates, disk, log](#11-updates-disk-log)
12. [registry.toml](#12-registrytoml)
13. [pf-agent flags](#13-pf-agent-flags)
14. [HTTP API](#14-http-api)
15. [Files and folders](#15-files-and-folders)
16. [Repository layout](#16-repository-layout)
17. [Languages and the pf command](#17-languages-and-the-pf-command)
18. [Options and divide and rule](#18-options-and-divide-and-rule)
19. [Devices found on the farm network](#19-devices-found-on-the-farm-network)
20. [Outside VPN and two-factor SSH](#20-outside-vpn-and-two-factor-ssh)
21. [The farm's certificate: no red padlock](#21-the-farms-certificate-no-red-padlock)

---

## 1. What the farm is made of

| Part | Runs on | What it does |
|---|---|---|
| **pf-registry** | the main computer (orchestrator) | The heart: the list of computers, the panel (web UI, built in), the API, the Telegram bot, the AI assistant, app installs, the log, updates. One file. |
| **pf-agent** | every farm computer | Describes the computer (CPU, memory, disks, battery, RustDesk ID), sends a heartbeat, carries out the farm's orders: role, sleep, USB over the network; on Windows/macOS the farm VM and (when allowed) commands. |
| **k3s** | Linux computers | Light Kubernetes: runs the catalog apps and decides which computer hosts them. |
| **pf-brain-exec** | every Linux computer | A helper container through which the farm runs commands on that computer (console, program windows, the assistant). |
| **pf-update** | the main computer | Takes new versions from the latest release: at start, once a day and on the button. |
| **Ready VM** (`pentaframe.vmdk`) | VirtualBox / VMware on any PC | Debian with the farm inside: a main computer in about 5 minutes. |
| **Network boot (PXE)** | the main computer | New computers boot over the network and install the farm system themselves. |
| **Catalog** (`catalog/builtin.toml`) | inside pf-registry | The one-click apps (section 8). |

Agents talk to `https://<main>:7700` (the farm's own CA); so do the panel and the bot. Apps are on ports 30000–32767 of any farm computer.

---

## 2. Installers and their options

### 2.1 Ready VM on Windows — `install-vm.ps1`
PowerShell **as your normal user** (not "as administrator"):
```powershell
irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.ps1 | iex
```
Steps 1/6–6/6, each shown and written to `%USERPROFILE%\PENTAFRAME-VM\logs\install-*.log`: hypervisor check, VM size, disk download, create/update the VM, start, wait for the panel address.

| Option (before the command) | What it does |
|---|---|
| `$env:PF_HYPERVISOR='virtualbox'` or `'vmware'` | Pick the hypervisor when both are installed. |
| `$env:PF_VM_RAM_MB='4096'` | VM memory. Default: a third of the computer's, from 2 GB to half (16 GB at most). |
| `$env:PF_VM_CPUS='2'` | VM threads. Default: a third (half when there are more than 8). |
| `$env:PF_DISK_GB='96'` | Grow the VM disk (only grows). VirtualBox copies `.vmdk` to `.vdi` once; VMware uses `vmware-vdiskmanager`. |
| `$env:PF_ALLOW_ADMIN='1'` | Allow running as administrator (otherwise the VM would be hidden from your normal user in VirtualBox). |

Also: HDD → host cache, SSD → SSD flag and TRIM (no needless disk wear); a visible "PENTAFRAME VM" shortcut in Startup and the Start menu; **running it again = update** (ACPI shutdown up to 2 minutes, settings applied, the VM starts and updates itself; data stays); the VM console goes to `logs\vm-console.log`, the panel address is read from it or from ARP.

### 2.2 Ready VM on Linux/macOS — `install-vm.sh`
```bash
curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.sh | sh
```
Options `PF_VM_RAM_MB`, `PF_VM_CPUS`, `PF_DISK_GB` as above. Log: `~/PENTAFRAME-VM/logs/`.

### 2.3 Windows with WSL — `install-windows.ps1`
| Option | What it does |
|---|---|
| `$env:PF_MODE='agent'` (default) | Only the agent: the computer appears in a farm. |
| `$env:PF_MODE='farm'` | The farm inside WSL (no VirtualBox). |
| `$env:PF_LISTEN='0.0.0.0:8443'` | Where the panel listens in farm mode (default: this computer only). |

### 2.4 Plugin for Windows/macOS/FreeBSD — `install-host.ps1` / `install-host.sh`
From the farm's file server (`http://<main>:8080/…`); the ready line is in the panel, Settings → Farm.

| Option | What it does |
|---|---|
| — | The computer is listed; its role is picked in the panel: None (listed only), Worker or Control — the farm runs a small VM on it (Windows: Hyper-V, needs Pro). |
| `$env:PF_FULL='1'` | **Windows full mode** (9.3): farm commands and programs on Windows itself, as SYSTEM. Asks you to type `FULL`. |
| `$env:PF_ACCEPT_FULL='1'` | Agree to full mode without the question (unattended installs). |
| `$env:PF_NO_VM='1'` | No Hyper-V, no VM (Windows Home, or full mode only). |
| `$env:PF_ALLOW_COMMANDS='1'` | Commands only (no programs on the screen). macOS: `PF_ALLOW_COMMANDS=1`. |

### 2.5 An ordinary Linux computer — `install-node.sh`
```bash
curl -sfL http://<main>:8080/install-node.sh | sudo sh
```
| Option | What it does |
|---|---|
| `PF_IFACE=eth1` | The NIC on the farm network (when there are several). |
| `PF_BATTERY_LIMIT=80` | Laptops: hold the charge at 80% (0 = leave as is). |
| `PF_REBOOT=0` | Raspberry Pi: no automatic reboot after enabling cgroups. |

### 2.6 Others
| Script | Purpose |
|---|---|
| `deploy/install-standalone.sh` | One computer, no farm (assistant only). `PF_BUILD=1` builds from source. |
| `deploy/bootstrap-control.sh` | The first main computer on plain Debian. `PF_DATASTORE=sqlite` spares the disk (the VM default). |
| `pxe/setup-pxe.sh` | Network boot. `MODE=http`: only the file server for `install-node.sh`; `SERVER=<address>`. |
| `pxe/make-usb.sh` | A USB stick any computer installs the farm system from. |
| `deploy/setup-remote.sh` | VPN (the panel's Switch VPN on does the same). `FARM_NET`, `VPN_NET`, `PORT`. |
| `deploy/setup-nfs-storage.sh` | Shared NFS storage: apps move with their data. |
| `pxe/setup-gpu-node.sh` | A computer with an NVIDIA GPU for AI. |

---

## 3. The panel: every section and button

At `https://<farm address>:7700` (the VM installer prints it). Sign in with the admin token (+ a 2FA code when on). At the bottom of the menu: **EN / RU** (language changes only here), **◑** (light/dark), **Log out**.

### 3.1 Console (main page)
- **The input**: one line for everything (section 4). A colour badge under it shows where the line goes (farm / computer / AI). Enter runs, Shift+Enter is a new line.
- **Three hint cards** Farm / Computer / AI: click an example to insert it.
- **Computers:** `@name` buttons (★ main, ⭐ `@this` the orchestrator's computer) put the addressee at the start of the line.
- **📎 Attach files** (or drag): files go to the farm's `chat-DATE` folder, the assistant sees them.
- **📜 Log**; **the feed** of what you wrote and the answers (AI tasks update themselves).
- **Disk warning** at ≥80% full (11.2).
- **Programs in windows:** tabs, the selected window's screen, key buttons, input; "Start from the list": what, on which computer, where (directly / Kali / Ubuntu / …; on Windows: background / on screen), title, command.
- **Assistant tasks** (status, steps, tokens, open) and **where else to talk to the assistant** (keys for chat apps, Telegram bot).

### 3.2 Apps
A card per catalog app (section 8): **Install** (the farm picks the computer; when none has enough memory it installs a light "demo" where it can), **Where** (the farm picks / a given computer), **Run as demo**, **Logs**, **Remove**, the app's link (active once it runs). State: saturated green running, light yellow starting, grey not installed, with the reason when it does not start (disk full, download failed, no fitting computer, crashing).

### 3.3 Compute
Divide and rule: one big job cut into parts over every computer (section 18). The form: what to split (a list / a range of numbers / N equal parts), how many parts (the farm decides: 2 per computer, or a number), the program (container image), the command, four ready examples; **Result** shows every part's output in order with the computer it ran on. **Delete** stops it.

### 3.4 Devices
**Found on the farm network** (section 19): cameras, recorders, NAS, printers and controllers plugged into the farm switch, with what the farm thinks each is and why; **Connect** (optional name) or **Hide**. **External devices** (printer, NAS, camera…) by name and address; **USB over the network** from one computer to another.

### 3.5 Log
Everything sent from the panel and Telegram with the answers (11.3): search, channel, farm / computers / AI / errors only, **TXT / CSV / PDF**.

### 3.6 Access
**VPN (WireGuard)**: Switch VPN on, the farm's internet address, Add device (key + QR for the WireGuard app), remove a device. **"Farm is online" email**: 24 mail services (Gmail, Yandex, Mail.ru, Outlook…) or your own SMTP; Send a test. **Desktop, RustDesk, RDP**: how to reach screens.

### 3.7 Settings
**Who works** (worker, verifier, fallback: service and model; step approval: dangerous only / all / never; step limit), **Connected AIs** (+ Add AI, ↻ all models, ⬇ download into the farm), **MCP tools** (about 30 ready or "other"), **Voice messages** (speech-to-text address, key, model), **Updates** (last check, version, Update now, update log), **Panel sign-in** (2FA with a QR for Google Authenticator, Aegis…), **Farm** (joining: trusted / checked; app data storage; how to connect a Linux computer and Windows/macOS, with the commands).

### 3.7b Options
What the farm does by itself and what is on, in one place (section 18): switches for autosleep (with minutes), splitting by default, light install, automatic updates; joining (trusted / checked); the state of 2FA, VPN, email, Telegram, the AI, step approval, languages and storage, each with **Change**.

### 3.8 Farm (bottom of the menu)
- **Tiles**, one per computer: `@name`, state, threads, memory, disk, load, its apps (✅/⏳), its program windows (🪟 to open), RustDesk ID, "full mode" on Windows.
- **Click a tile** for a command line for that computer with its output; a computer that takes no commands shows how to reach its screen (RustDesk, RDP).
- **Node table:** ✎ short name, status, role, threads, memory, disks, temperature, battery, IP, RustDesk, and buttons:

| Button | What it does |
|---|---|
| Approve | Let a new computer in (checked mode; needs the code on its screen). |
| Make control / Step down | Add it to the controlling computers (up to 3; the farm survives one going off) / back to a worker. |
| Retire | Remove from the farm: apps move away, k3s is removed from it. |
| Sleep / Wake | Power off an idle computer / power it on over the network (Wake-on-LAN). |
| Reinstall | Erases the disk and installs over the network: the farm system again, or another system (Debian 13, Kali Linux, or a netboot.xyz menu of dozens). Another system needs the computer's name typed to confirm; the computer then leaves the farm, boots that installer once (someone finishes it at its screen) and from then on boots its own disk. Needs network boot (`pxe/setup-pxe.sh`). |
| Role | Windows/macOS: None / Worker / Control (a VM on it). |

---

## 4. The console: where a line goes

The same rules for the panel console, the Farm tiles and the Telegram bot.

Four kinds of line; the computer always goes first:

| You type | Goes to | Example |
|---|---|---|
| `@name command` | a Linux/Windows command on that computer (`@this` — the main one, also `@main`) | `@pc1 df -h`, `@pc1 apt install htop`, `@laptop dir C:\`, `@this df -h` |
| `@name /command` | a farm command for that computer; `@name` or `@name /help` — what it is and what works there | `@pc1 /help`, `@pc1 /install files`, `@pc1 /run htop`, `@pc1 /shell kali` |
| `/command` | the farm; a command that needs a computer goes to the main one, or to the freest working computer (memory and load) when the main one is busy | `/status`, `/apps`, `/install files`, `/sh df -h`, `/run htop` |
| plain words | the connected AI: it works out what you want and sends it to a fitting computer, minding resources and how busy they are | `install Nextcloud on /srv/cloud` |

`/install files @pc1` (the computer after the command) is not accepted: the farm answers with the right form, `@pc1 /install files`, so an `@` inside a Linux command is never taken for a computer. Also understood, for convenience: a bare Linux/Windows command (`df -h`, known by its first word) or `$ anything` goes to the main computer, like `@this`.

- Text with Cyrillic letters always goes to the AI.
- `@name` is the farm name (`pf-virtualbox-15704f`) or a **short name** (✎ in Farm, or `/name long short`).
- `cd` works between lines: the console keeps the folder per computer.
- `apt/apt-get/dnf/yum/zypper install …` get `-y`, `pacman -S` gets `--noconfirm` (nobody can answer the question).
- Exit codes: `127` no such program, `100` apt could not find/install, `200–243` a farm-side start error.
- One command: up to 15 minutes on Linux (2 on Windows/macOS); long ones go in windows (section 7).
- In Telegram every computer command asks for a fresh 2FA code; without 2FA they are refused there.

---

## 5. Telegram bot: all commands

Connect: Console → Where else to talk → Connect a bot (token from @BotFather), then `/start` to the bot and the code from the panel. The bot sets its command menu and buttons itself; with no AI connected it shows the menu straight away.

| Command | What it does |
|---|---|
| `/start`, `/menu` | Welcome and menu buttons. |
| `/help` | All commands with examples and the "where a line goes" rules. |
| `/status` | Farm status: computers, apps, tasks. |
| `/nodes` | Computers: state, resources, short names. |
| `/name long short` | A short name (`/name laptop -` removes it). |
| `/tasks` | Recent AI tasks. |
| `/log [N] [word]` | The log (`/log 50 nmap`). |
| `/apps` | Apps: ✅ running, ⏳ starting, ▫️ not installed; install buttons. |
| `/install name [lite]`, `@computer /install name` | Install an app (`lite`: light mode). |
| `/remove name` | Remove an app 🔐. |
| `/logs name` | Logs of an app or a program window. |
| `/programs [id]` | Program windows / a window's screen. |
| `/run [kali:\|screen:] command`, `@computer /run …` | A program in a window 🔐. |
| `/shell kali`, `@computer /shell kali` | A Kali/Ubuntu/Debian/Fedora/Arch/Alpine console in a window 🔐. |
| `/sh command`, `@computer /sh command` | Run a command once 🔐. |
| `/kill id` | Close a window. |
| `/recorder …` | Camera recorder: `add name rtsp://…`, `del`, `limit GB`, `mode overwrite\|ask`, `ok`. |
| `/ai` | Connect an AI step by step (20 cloud + 6 home). `/ai name key [model]` at once. |
| `/ais`, `/delai name` | Connected AIs / remove one. |
| `/key key` | The DeepSeek key (main AI); the bot deletes the message. |
| `/mcp`, `/mcps`, `/delmcp name` | MCP tools: connect step by step / list / remove. |
| `/devices`, `/access`, `/settings` | Devices, access (VPN, email), settings. |
| `/split [N] [items=a,b] [range=1-1000] [image=…] [vpn=pentest] command` | One big job in parts over every computer 🔐 (section 18). `/split` alone explains. |
| `/jobs`, `/result name` | Computations: parts done / running / failed; every part's output together. |
| `/found`, `/adopt address [name] [kind]`, `/hide address` | Devices found on the farm network (section 19): list, connect, hide. |
| `/discover on mine`, `/discover off` | Finding devices: on only for your own network (off by default). |
| `/options`, `/option key on\|off` | Every automatic action and its switch. |
| `/vpn`, `/vpn detect`, `/vpn use <file or client> farm\|pentest [kill]`, `/vpn off farm\|pentest` | Outside VPN (section 20). |
| `/ssh2fa on\|off` | SSH with the 2FA code on every Linux computer (off needs a fresh code in Telegram). |
| `/update` | Update the farm. |
| `/lang ru` / `/lang en` (any two-letter code) | Bot language. |
| `/new`, `/stop` | New AI conversation / stop the task. |
| `/cancel` | Cancel a step-by-step setup. |
| plain text / voice | A task for the AI (voice when speech-to-text is connected). |

🔐 The 2FA code in Telegram (Options → "2FA code in Telegram", `/2fa`; per computer in the node list or `@pc /2fa all`): **for changes** (default) — only actions that change disks, packages, the system, access or the farm (`apt install`, `rm -r`, `mount`, `systemctl stop`, writing to `/etc`…), allowing an AI step, removing an app; **always** — every action on computers; **never**. The chat can only tighten it (`/2fa all`); loosening is in the panel. Actions that need the code are refused while 2FA is off.

---

## 6. The assistant (AI) and MCP tools

- The **worker** does the task in steps (commands on computers, app installs, program windows, files); the **verifier** checks the result; the **fallback** steps in when the worker does not answer. "The farm's own AI" is Ollama in the Local AI app.
- **Step approval:** dangerous only (default: deleting, formatting, rebooting, network…), all, or never. The step limit stops runaway tasks.
- **Ready services:** DeepSeek, OpenAI, Anthropic, Gemini, OpenRouter, Groq, Mistral, xAI, Together, Perplexity, Qwen, Kimi, Z.ai, Fireworks, Cerebras, SambaNova, DeepInfra, NVIDIA NIM, Cohere, Novita; at home: Ollama, LM Studio, llama.cpp, vLLM, LocalAI, Jan. Each has 3–5 models marked fast, smart, for code, reasons, searches the web; ↻ all models loads the service's list with your key.
- **Models for the farm's own AI:** 20 Ollama models and Hugging Face GGUFs (`hf.co/…`) with the memory each needs; ⬇ download into the farm.
- **Assistant tools:** run a command on a computer, read/write files, install/remove apps, program windows (`program_start/list/output/input/stop`), splitting a big job over the farm (`split_job`, `job_result`), MCP tools.
- **MCP (about 30 ready):** MuAPI, GitHub, Hugging Face, Stripe, Apify, Context7, DeepWiki, Microsoft Learn, Exa, Home Assistant, Zapier, n8n, filesystem, fetch, git, time, memory, sequential thinking, Playwright, ElevenLabs, Firecrawl, Tavily, Brave, Notion, Supabase, Airtable, Replicate, Perplexity, HexStrike, Kubernetes; "other" takes any address and a key in any form (`Bearer x`, `token=x`, the bare key).
- **Chat apps:** the farm speaks the OpenAI protocol (`/v1/chat/completions`): Open WebUI, LibreChat, Chatbox connect with a key from the panel.

---

## 7. Programs in windows

Long programs (nmap, tshark, builds, consoles) live in windows on the chosen computer and keep running when you leave.

| Where | How |
|---|---|
| Directly on a Linux computer | A tmux session `pf-xxxxxx`; the window stays after the program ends, with its output. |
| In Kali/Ubuntu/Debian/Fedora/Arch/Alpine | A container on the computer's network; its home is kept in `/var/lib/pf-distro/<name>`. |
| Windows (full mode), background | A PowerShell process with its output in the window; an empty command gives an interactive PowerShell console. |
| Windows, on screen | Opens on the screen of whoever is logged on (`screen:`). |

In a window: output (up to 5000 lines), a line of input, keys Enter/Ctrl-C/Ctrl-D/Tab/arrows…, ✕ to close. The farm finds windows again, even after the panel restarts, and shows which computer each runs on.

---

## 8. Catalog apps

| App | What it is | Port | Memory from |
|---|---|---|---|
| File storage | FileBrowser Quantum: the farm's files in a browser (login: admin and the password from the panel; File Browser was archived in September 2026) | 30080 | any |
| Media server | Jellyfin: films and music | 30096 | 2 GB |
| Monitoring | Uptime Kuma: are sites and services alive | 30301 | any |
| Local AI | Ollama: your own AI without the internet | 31434 | 8 GB |
| Ad blocker | AdGuard Home: DNS without ads | 30053 | any |
| Desktop | Linux (XFCE) in a browser | 30300 | 2 GB |
| Own RustDesk | RustDesk server (like AnyDesk) | 31116 | any |
| Speech to text | Whisper: voice messages to text | 30800 | 4 GB |
| CCTV | Frigate: recording, detection, archive | 30971 | 2 GB |
| Camera viewer | go2rtc: live video, no recording | 31984 | any |
| Camera recorder | Ring recording in a fixed space: overwrite the oldest or pause and ask (`/recorder`) | 30880 | any |
| HexStrike | 150+ pentest tools for the AI (MCP) | 30888 | 4 GB |

An app's address: `http(s)://<any farm computer>:<port>`. When no computer has enough memory the app installs light (demo). Your own apps: Settings → Your own apps in the catalog.

---

## 9. Farm computers: Linux, Windows, macOS

**9.1 Linux.** Network boot, a USB stick or `install-node.sh`. The computer joins by itself (trusted) or waits for approval with a code (checked). Roles by rules: big disks → storage, strong machines → heavy work, the rest → compute.

**9.2 Windows/macOS with a farm VM.** The `install-host` plugin → role Worker or Control in the panel → the farm runs a small Debian VM there that joins as an ordinary Linux computer.

**9.3 Windows full mode.** `$env:PF_FULL='1'` (and `$env:PF_NO_VM='1'` for no VM): Windows itself is a farm member — PowerShell commands as SYSTEM (`@laptop Get-Process`, `winget install …`), UTF-8 output, `cd` kept; program windows in the background, an interactive PowerShell console, programs on the user's screen; marked "full mode" in Farm, everything in the log. ⚠️ The farm admin can do anything on that computer: test machines and your own computers only. Switch off: run the installer again without `PF_FULL`.

---

## 10. Access from outside, email, security

- **VPN:** Access → Switch VPN on (or `setup-remote.sh`), forward UDP 51830 on the router, add a device → QR code. VPN devices reach only the farm's home network. Where WireGuard is blocked: AmneziaWG (UDP 51831) and Hysteria2 (UDP 51832, `hysteria2://` link for Hiddify/v2rayNG/Streisand), each one button ([remote-access.md](remote-access.md)).
- **"Farm is online" email:** at start and daily — the farm ID, RustDesk IDs, the computers, how to get in; the public IP only if turned on (off by default).
- **Panel sign-in:** token + a TOTP code; a code cannot be reused; failures lock out for a while.
- **Own CA:** everything over HTTPS; the fingerprint is in Settings → Farm.
- **Joining:** trusted (own switch) or checked (code from the new computer's screen).
- **Secrets:** API keys never leave the farm; the bot deletes messages with keys; the log hides keys, tokens and codes.

---

## 11. Updates, disk, log

**11.1 Updates.** The farm compares its programs with the latest release (SHA-256) at every start, nightly and on **Update now** (or `/update`): pf-registry, pf-agent, the scripts in `/opt/pentaframe` and pf-update itself. Data, settings and the cluster stay. From the console you installed the VM with: run the same installer command again; the VM restarts and updates at start.

- **Signed.** Every release's list of checksums is signed with the project's Ed25519 key (public half: [deploy/release-key.pub](../deploy/release-key.pub), also inside pf-update). A farm installs nothing whose list does not verify; once it has seen a signed release it refuses unsigned ones. The scripts come from the release too (`pentaframe-scripts.tar.gz`), checked the same way. A new key during a change of keys: `/etc/pf/release-keys/*.pem`.
- **Rolled back.** The previous version is kept beside the new one; after the restart pf-update watches it for up to two minutes (running, not restarting, the panel answering). If it does not come up, the previous one comes back by itself and the log says `ROLLED BACK`.
- Maintainer: the private key is the repository secret `PF_SIGN_KEY`; without it CI publishes unsigned releases with a warning.

**11.2 Disk.** The ready VM has a 64 GB disk (the file grows only as the farm fills it). The farm writes little (capped logs, SQLite, noatime, TRIM). At ≥80% full the console and Apps show a warning with a size slider, the ready command (`PF_DISK_GB`) and **Free space now** (deletes unused program images). The farm takes new space at start.

**Alerts** (Telegram and mail, like the others): a computer's disk past 90% and again past 97%; an app in a crash loop or restarted 5+ times (again after 6 hours if it still crashes); a certificate (Let's Encrypt, the farm's CA) within 14 days of its end; a failed backup or restore; besides the earlier ones (a computer offline, power lost or a low battery, apps waiting for room).

**11.3 Log.** Every line from the console and Telegram, where it went, the answer with ✅/❌, AI tasks with how they ended, panel actions in words ("Install the app «files»" with the request's details and the reason on failure). Keys, tokens, passwords and 2FA codes are hidden before writing. Export TXT, CSV, PDF; Telegram `/log`. `history.jsonl` next to the farm database; the oldest half goes past 8 MB.

---

## 12. registry.toml

`/etc/pf/registry.toml` on the main computer (example: [deploy/registry.example.toml](../deploy/registry.example.toml)); the ready VM makes it itself.

| Key | Sets |
|---|---|
| `listen` | Panel and API address (`0.0.0.0:7700`). |
| `db_path` | Farm database (SQLite); `history.jsonl` and settings next to it. |
| `approval` | `trusted`: new computers join; `strict`: they wait for approval. |
| `admin_token` | Sign-in token for the panel and API. |
| `ticket_ttl_secs`, `heartbeat_secs` | Join ticket lifetime; heartbeat period (3 missed = offline). |
| `hostname_prefix` | Start of computer names (`pf-…`). |
| `[k3s]` `server_url`, `token_file` | The cluster computers join. |
| `[address_pool]` | Fixed addresses for computers (else DHCP). |
| `[[rules]]` | Role by hardware: `min_disk_gb`, `min_ram_gb`, `min_cpu_threads` → `storage`/`heavy`/`compute`. |
| `[orchestrator]` `kubectl`, `data_root`, `dry_run_dir`, `[orchestrator.storage]` | How apps run and where their data lives (local or NFS). |
| `[tls]` | HTTPS with the farm's CA (`pf-registry --init-ca`). |
| `[admin]` `totp_secret`, `require_pairing_code`, `metrics_token` | 2FA from the file, code on approval, token for `/metrics`. |
| `[brain]` `runner`, `command_timeout_secs` | How the assistant runs commands on the main computer (`systemd-run`, 900 s). |
| `[discovery]` `leases`, `arp`, `onvif`, `interval_secs` | Finding devices on the farm network: the DHCP leases file (`/var/lib/misc/dnsmasq.leases`), the ARP table, ONVIF on/off, how often (60 s). |
| `[pxe]` `image_url` | The farm file server's address (for join commands). |
| `[remote]` | WireGuard by hand (usually not needed: the panel button). |
| `standalone` | One computer, no farm. |

Settings changed in the panel (AIs, Telegram, email, short names, 2FA…) live in the database and are copied to every controlling computer.

---

## 13. pf-agent flags

| Flag / variable | What it does |
|---|---|
| `--registry URL` / `PF_REGISTRY` | The farm's address (else it finds it). |
| `--state-dir` / `PF_STATE_DIR` | Folder with the computer's key. |
| `--ca` / `PF_CA` | The farm's certificate. |
| `--host-mode` | Windows/macOS: host of a farm VM. |
| `--vm-backend` / `PF_VM_BACKEND` | What runs the VM (Hyper-V, VirtualBox, …). |
| `--allow-commands` / `PF_ALLOW_COMMANDS` | Hosts: allow the farm's commands (full mode sets it). |
| `--pairing-code` | Print the computer's approval code. |
| `--passport` | Print what the agent knows about the computer (JSON). |
| `--log-file` / `PF_LOG_FILE` | Agent log file. |
| `--once`, `--dry-run`, `--heartbeats N`, `--poll-secs N` | For tests. |
| `PF_IFACE`, `PF_BATTERY_LIMIT` | Farm NIC; laptop charge limit. |

---

## 14. HTTP API

Everything the panel does: `Authorization: Bearer <admin_token>` (or a session token after a 2FA sign-in).

| Method and path | What it does |
|---|---|
| `GET /api/v1/nodes` | Computers. `POST …/{id}/approve\|retire\|promote\|demote\|sleep\|wake\|reinstall\|role\|usb`, `PUT …/{id}/label`. `reinstall` takes `{"system":"farm\|debian\|kali\|netboot","confirm":"<computer name>"}` |
| `GET /api/v1/micro` | Micro-agents (small devices with a capability passport). `POST /api/v1/micro/code`, `POST /api/v1/micro/tasks {cap,args,place?,device?}`, `GET /api/v1/micro/tasks/{id}`, `DELETE /api/v1/micro/device/{name}`; devices: `POST /api/v1/micro/hello`, `/poll`. See `agents/micro/README.md`. |
| `GET /api/v1/links` | Device links of every computer (USB network, Thunderbolt, Bluetooth, serial, CAN, JTAG/SWD, PCIe cards). `POST {node,id,on,internet?,speed?,target?}`: the computer becomes the device's gateway (10.79.N.0/29; farm networks only unless `internet`), PPP on a serial line, a CAN bitrate, OpenOCD on :3333. Console: `/links`, `/link @pc usb0 on`. |
| `GET /api/v1/ot` | OT consent: `POST {allow, confirm:"ALLOW OT"}`. Without it the farm does not touch industrial ports, CAN buses or OT capabilities. Console: `/ot`. `GET/PUT /api/v1/micro/networks`: the small devices' networks (only micro-agent calls are open from them; 10.79.0.0/16 always). The browser agent: `/m`. |
| `GET /api/v1/pool` | The common pool: capacity (computers, small devices, browsers) and jobs. `POST {lang: py\|js, code, range:"1-1000000" or items, chunk? (the most items per part; none: sized by each worker's speed for ~30 s), reduce: list\|sum\|min\|max\|count, on: all\|computers\|devices, mem_mb? (memory per part), part_secs? (1–60)}`, `GET/DELETE /api/v1/pool/{id}` (adds `items`, `computed`, `partial`, `missing`), `GET /api/v1/pool/{id}/result` (the whole list; the summary shows the first 10 000). A part returns what it managed at 60 s or ~12 KB and the rest goes back in line; a part killed for time is halved; one item over 2 minutes fails plainly. Jobs survive a restart and a change of the main computer. A computer takes parts for its free threads (its own load and memory counted). An incomplete result says `partial: true` and what is missing. Farm computers run Python chunks as nobody at nice 19; micro-agents take `compute.py`, browsers (`/m`) `compute.js`. Console: `/pool`, `/pool run py range=1-1000 sum def f(x): return x*x`. |
| `GET /api/v1/plan` | The task planner (module "Task planner", off by default): plans and whether plans run without confirmation. `POST {words}` (the connected AI makes the structure) or `POST {task: {code, lang, range, items, reduce, command, image, divisible, text, files, recipe}}` makes a plan without starting it: the way (engines job, pool, /split, one free computer, or refused) chosen by fixed rules, why, the workers, how it is divided, what leaves the farm, risky or not. `POST /api/v1/plan/{id}/run` starts it; `GET /api/v1/plan/{id}`: number, way, state, progress, result, partial. Console and Telegram: `/do task in words or JSON`, `/do yes ID`, `/do no ID`, `/do ID`. Option `plan_autorun` (off): start without confirmation, never a risky plan. The brain gets `pool_run`, `pool_result`, `engine_job`, `engine_job_result`, `plan_task`; code for `pool_run` passes the same risk check as commands. |
| `GET /api/v1/apps` | Apps. `POST /api/v1/apps/{name}/install?lite=true&node=pc1`, `…/remove`, `GET …/logs` |
| `POST /api/v1/console` | A console line `{text}` → the answer (section 4). `GET`: the router's words. |
| `GET /api/v1/sessions` | Program windows. `POST` starts `{node, distro, command, title}`; `GET/DELETE /api/v1/sessions/{node}/{id}`; `POST …/input` |
| `GET /api/v1/history?q=&via=&limit=` | The log. |
| `GET /api/v1/brain` · `PUT /api/v1/brain/settings` | The assistant. `POST /api/v1/brain/tasks`, `…/{id}/approve\|cancel\|message`, `GET /api/v1/brain/models?provider=`, `POST /api/v1/brain/pull`, `GET /api/v1/brain/presets` |
| `GET/PUT /api/v1/brain/files/{path}` | Assistant files (attachments). |
| `GET /api/v1/update`, `POST /api/v1/update` | Update state / update now. |
| `GET /api/v1/remote` · `POST /api/v1/remote/enable` | VPN; `…/peers`, `…/endpoint`, `…/notify`, `…/notify/test` |
| `GET /api/v1/auth/2fa` · `POST …/setup\|enable\|disable` | Two-factor sign-in. |
| `GET /api/v1/telegram` · `PUT` | The Telegram bot. |
| `GET /api/v1/settings` · `PUT …/approval\|storage` | Farm settings. |
| `GET/PUT /api/v1/options` | Options (section 18): `{autosleep, sleep_after_min, auto_lite, split_by_default, discover_devices, auto_update}`. |
| `GET /api/v1/vpn` · `POST /api/v1/vpn/detect` · `PUT\|DELETE /api/v1/vpn/{farm\|pentest}` | Outside VPN (section 20): `{config \| path \| client, name, kill_switch, user, password}`. |
| `PUT /api/v1/ssh2fa` | Two-factor SSH `{on}`. |
| `GET /api/v1/found` · `POST /api/v1/found/{ip or MAC}/adopt\|hide` | Devices found on the farm network (section 19); adopt takes `{name, kind, lang}` → `{device, next}`. |
| `POST /api/v1/jobs` · `GET /api/v1/jobs/{name}/result?tail=` | A computation `{shell, image, items[], range_from, range_to, completions, parallelism, auto}` → `{name, parts, parallel}`; every part's output. |
| `/api/v1/devices`, `/api/v1/custom-apps`, `/api/v1/jobs`, `/api/v1/chat/keys` | Devices, own apps, compute jobs, chat keys. |
| `POST /v1/chat/completions`, `GET /v1/models` | Chat with the assistant, OpenAI protocol. |
| `GET /healthz`, `GET /metrics`, `GET /api/v1/cluster`, `GET /api/v1/leader` | Alive, metrics, cluster, who leads. |

---

## 15. Files and folders

| Path | Contents |
|---|---|
| `/etc/pf/registry.toml`, `/etc/pf/ca.crt` | Farm config and certificate. |
| `/var/lib/pf-registry/` | Farm database, `history.jsonl`, assistant files. |
| `/opt/pentaframe/` | Release scripts (`deploy/`, `pxe/`). |
| `/var/lib/pf-update/` | Update log and state. |
| `/var/lib/pf-data/` | App data. |
| `/var/lib/pf-distro/<name>` | Homes of Kali/Ubuntu/… for program windows. |
| `/var/lib/pf-brain/` | Working folder of assistant and console commands. |
| `/srv/pf-pxe/http/` | The farm file server: `install-node.sh`, `install-host.*`, agents. |
| `%USERPROFILE%\PENTAFRAME-VM\` | Windows: the VM disk, `logs\` (install, VM console). |
| `C:\ProgramData\Pentaframe\` | Windows plugin: agent, key, `agent.log`, `sessions\` (full-mode windows). |

---

## 16. Repository layout

| Folder | Contents |
|---|---|
| `crates/pf-registry` | The farm: API, panel (`src/panel.html`), bot (`telegram.rs`, `tgcmd.rs`), console (`console.rs`), windows (`sessions.rs`), log (`audit.rs`), AI (`brain.rs`, `presets.rs`, `mcp.rs`), apps (`orchestrator.rs`, `catalog/builtin.toml`). |
| `crates/pf-agent` | The computer agent. |
| `crates/pf-proto` | Messages shared by agent and farm. |
| `deploy/` | Installers, systemd units, VPN, NFS, VM. |
| `pxe/` | Network boot, image, computer installs, Windows/macOS plugins. |
| `hardware/` | Rack, 48 V bus and step-down converters. |
| `lab/e2e/` | End-to-end checks (`spider-e2e.sh`, `vm-appliance.sh`). |
| `docs/` | Documentation (`docs/ru/` in Russian). |

---

## 17. Languages and the pf command

**Languages.** Russian and English are built in; any other language is a JSON file ([lang/README.md](../lang/README.md)).
- Template: [lang/TEMPLATE.json](../lang/TEMPLATE.json), Settings → Languages → Download the template, `GET /api/v1/lang/template` or `pf-registry --lang-template`. Every text of the program: `key` (what it is found by), `ru`, `en`, `where` (panel / farm message / bot and console) and an empty `text` for the translation.
- Upload: Settings → Languages → Upload a translation, `PUT /api/v1/lang/<code>` or `<code>.json` in `/var/lib/pf-registry/lang/`. There too: the share translated, "finish" (the template with your translations so far) and Remove.
- Pick: the language list in the panel (also on the sign-in screen), `/lang <code>` in Telegram, `PF_LANG=<code>` for `pf`. The assistant (AI) answers in the chosen language.
- Untranslated texts show in the `fallback` language (English or Russian). `{1}`, `{2}`… hold names and numbers.

**Translating with the AI:** `/translate es` in the console, Telegram or `pf` (or Settings → Languages → Translate with the AI). The connected AI translates every text 40 at a time (texts that lost a `{1}`… are dropped) and saves `/var/lib/pf-registry/lang/es.json` after each part: the share grows as you watch, and a panel in that language refreshes itself. A copy of the packs is kept in the cluster (`pf-registry-lang`), so any control computer that becomes the leader has them. Running `/translate es` again brings what was added by updates to 100%. Languages the AI translated are topped up by the AI itself after an update (2 minutes after start, then daily), when an AI is connected; the template, `/translate` and the top-up all cover the panel, the bot, the console and the messages (also the found-device texts).

**pf — the farm console in a terminal (SSH).** On the main computer, as root:
| Command | What it does |
|---|---|
| `pf /help` | Farm commands (the same as the panel and Telegram). |
| `pf df -h`, `pf @pc1 apt install -y htop` | A command on a computer (section 4). |
| `pf "install Nextcloud"` | A task for the AI. |
| `pf` | Line by line (`pf>`), Ctrl-D to leave. |
| `PF_LANG=en pf …` | Answer language (ru, en or a pack's code). |
| `PF_URL=https://<farm>:7700 PF_TOKEN=<token> pf …` | From another computer. |

---

## 18. Options and divide and rule

**Options** (menu → Options, `GET/PUT /api/v1/options`, `/options` and `/option key on|off` in the console and Telegram). **Every automatic action has a switch**; what is off is done only by hand. **Everything by hand** (one button, or `{"all_manual": true}`) switches all of it off at once, makes new computers wait for approval and turns off device finding and automatic updates. Kept in the farm's settings and copied to every control computer.

| Option | Default | What it does |
|---|---|---|
| Autosleep for worker computers | off | A worker with no apps, no jobs and no program windows for N minutes (default 30, 1–1440) is drained and powered off; when work cannot find a place (a pod waits for room), the biggest sleeper is woken by Wake-on-LAN (once every 3 minutes at most). A command to a sleeping computer wakes it too ("asleep, sent Wake-on-LAN, send again"). Never sleep: control computers, Windows/macOS hosts and their VMs, laptops, computers without a wired network card. Wake-on-LAN must be on in the BIOS/UEFI. |
| Split computations over every computer | on | A job with no number of parts given is cut into 2 parts per awake computer (at most the number of list items / numbers, 1000 at most). |
| The AI takes tasks (`ai_tasks`) | on | Plain text in the console, Telegram, chat apps and scheduled tasks go to the AI. Off: only farm commands work. |
| The farm picks the computer for an app (`auto_place`) | on | Off: every install names its computer (`@pc1 /install files`, Where in Apps). |
| Apps move off a failed computer (`auto_move`) | on | Off: the farm picks a computer once (the most free memory) and pins the app to it; it waits for that computer instead of moving. |
| New computers install the system by themselves (`auto_install`) | on | A computer that boots from the network installs the farm system on its disk. Off: it boots from its own disk until Reinstall is pressed for it. |
| Add -y to package installs (`auto_yes`) | on | `apt install x` from the console runs as `apt install -y x`. Off: the command goes as written. |
| Fast network between farm computers (`net_tune`) | on | TCP on the farm's computers: BBR, bigger buffers. Off: the system's defaults. |
| The farm writes about trouble (`alerts`) | on | A computer gone, an app crashing, a certificate ending, no room, an update's result: to Telegram and e-mail. Off: only in the logs. |
| The farm installs what it needs (`auto_packages`) | on | python3 for the pool, pdftotext for jobs over PDF, in the background. Off: nothing is installed unless asked. |
| Laptops do not sleep (`laptop_power`) | on | Lid closed, the laptop works; the charge held at its limit. Off: the laptop's own sleep settings come back. |
| Automatic takeover (`auto_failover`) | on | When the main computer is gone, another control computer takes over. Off: the farm waits for it or for you. |
| The owner's hidden log | always | Every action of people, the AI and the automation, chained so nothing changes unnoticed. It has no switch on purpose: it is how everything else is checked. |
| The AI tops up its translations after updates (`lang_topup`) | on | Off: only with `/translate`. |
| Look up a device's maker by its MAC (`mac_lookup`) | off | For found devices the farm asks api.maclookup.app who made them (Hikvision, Synology, HP…); only the maker part of the MAC (first 3 bytes) leaves the farm. Off: only with the "Look up the maker" button next to a device. Random (private) MACs of phones and laptops are recognised without asking. |
| Find new devices on the network | **off** | Turned on only with "this is my network, or I have its owner's permission" (a checkbox in Options, `/discover on mine`, or `{"discover_devices": true, "my_network": true}`); when and how it was turned on is kept. Section 19. |
| Light install when memory is short | on | An app no computer has memory for installs as a demo with small reservations. Off: the install refuses and says why. |
| Automatic updates | on | Check for a release at every start and nightly. Off: no update at start or nightly (`/var/lib/pf-registry/no-auto-update`); update with Update now or `/update`. |

**Everything else is a switch too**: new computers join by themselves, two-factor sign-in (opens Settings, it needs a code), the VPN into the farm (off keeps its keys and devices), the whole farm or Kali/Parrot through an outside VPN, the "farm is online" email and the Telegram bot (off keeps their settings), the AI working, shared storage; the AI's step approval is three buttons (risky / every step / all by itself). The page also lists what is set elsewhere: joining (trusted / checked), 2FA, VPN, email, Telegram, AI, step approval, languages, storage.

**Divide and rule — one big computation over every computer.** The farm's computers are small, so a big job is cut into parts and every computer takes its share at once (a Kubernetes Indexed Job spread over the computers).
- Each part runs the command with `sh -c` in a container (default `alpine:3.22`; any image: `instrumentisto/nmap`, `python:3-alpine`, `kalilinux/kali-rolling`…) and knows its share:
  - `PF_PART` (0…) and `PF_PARTS` — always;
  - a **list** (hosts, files, URLs; up to 100 000 lines): `$PF_ITEMS` is a file with this part's lines (contiguous chunks);
  - a **range** of numbers: `$PF_FROM` … `$PF_TO`, both included (`seq $PF_FROM $PF_TO`).
- What a part prints goes into the joint result: Compute → **Result**, `/result name`, `GET /api/v1/jobs/{name}/result` — the parts in order, each under `===== part N · computer · state =====`.
- Ways in: the Compute form; `/split` in the console, Telegram (🔐 2FA code) and `pf`; the assistant splits big work itself (`split_job`, then `job_result`).
- **Through the pentest VPN** (`vpn=pentest`, and by itself for `image=kali` / `image=parrot` while the pentest point is on): every computer that takes a part gets a namespace `pfpt` whose only way out is a WireGuard bridge (UDP 51840) to the main computer's pentest point, and the part runs inside it with the VPN's DNS. If the bridge or the tunnel falls, the parts are cut off instead of going out with the farm's address; an image without `nsenter` refuses to run. A computer whose bridge does not come up is left out. Such a split is never shared with other farms. With the pentest point off, `vpn=pentest` is refused.

Examples:
```
/split items=192.168.1.1,192.168.1.2,192.168.1.3,192.168.1.4 image=instrumentisto/nmap nmap -sV -T4 $(cat $PF_ITEMS)
/split range=1-1000000 image=python:3-alpine python3 -c "import os; print(sum(range(int(os.environ['PF_FROM']), int(os.environ['PF_TO']) + 1)))"
/split 8 echo "part $PF_PART of $PF_PARTS on $(hostname)"
/split image=kali items=10.10.0.1,10.10.0.2,10.10.0.3 nmap -sV $(cat $PF_ITEMS)   # through the pentest VPN
/jobs
/result split-ab12cd
```

---

## 19. Devices found on the farm network

**Off by default:** finding asks every device on the network the farm is plugged into, so the farm does it only after you confirm the network is yours or you have permission — never on a hotel, office or café network. Then plug a camera, video recorder, NAS, printer, PLC or router into the farm switch: within a minute the farm notices it, works out what it is, tells the panel (Devices → Found on the farm network) and Telegram, and connects it with one button or `/adopt`. Only your own devices, or ones you have permission for.

**How it finds them** (on the leader control computer, once a minute; Options → Find new devices):
- the DHCP leases the farm network hands out (`/var/lib/misc/dnsmasq.leases`): address, MAC, the device's own name;
- the ARP table: devices with fixed addresses once they talk;
- ONVIF WS-Discovery: cameras answer a multicast question with their name and model.

Farm computers, devices already connected and hidden ones are left out. Devices there when the farm starts are listed but not announced; new ones are announced once.

**How it tells what a device is:** a TCP connect to 25 well-known ports (nothing is sent to them), the title and server header of its web page, its ONVIF answer and its DHCP name. Industrial ports (Modbus 502, S7 102, EtherNet/IP 44818) mark it as an industrial controller: the farm only watches and never writes to it.

| What | Signs |
|---|---|
| Camera or video recorder | ONVIF answer; RTSP 554; Dahua 37777; a page saying NVR, DVR, Hikvision, Dahua, Reolink, Axis… |
| Printer | 9100, IPP 631, LPD 515; a page saying LaserJet, Epson, Brother, Canon… |
| NAS | NFS 2049, AFP 548, SMB 445 with 5000/5001; Synology, QNAP, TrueNAS… |
| Industrial controller | Modbus 502, S7 102, EtherNet/IP 44818 |
| Router | DNS 53; OpenWrt, MikroTik, Keenetic… |
| Computer | SSH 22, RDP 3389, VNC 5900, SMB 445 |

A device that shows no open ports yet (still starting) is looked at again every minute.

**Connecting** (`/adopt 10.77.0.23 [name] [kind]`, the Connect button, or the assistant's `adopt_device`): it becomes an external device — farm apps reach it as `<name>.pf-ext.svc.cluster.local` on its open ports. The name comes from its DHCP or ONVIF name (or kind + last number of the address). The answer says what to do next: for a camera `/install cameras`, `/install cctv` or `/recorder add <name> rtsp://user:password@<address>:554/…` (the stream's login is the camera's own); for a NAS, app storage in Settings → Farm. `/hide` stops announcing a device.

---

## 20. Outside VPN and two-factor SSH

**Outside VPN** (Access → Outside VPN, `/vpn`). The farm goes out to the internet through your VPN: NordVPN, Proton, Mullvad, Surfshark or your own server. Both points live on the main computer.

| Point | What goes through it | Takes |
|---|---|---|
| **Whole farm** (`farm`) | the main computer and the farm network it routes; the farm's LAN, k3s and the remote-access VPN stay direct. **Kill switch**: farm computers have no internet without the VPN. | WireGuard, AmneziaWG, OpenVPN (with login and password if needed), or a VPN client installed on the main computer (`nordvpn`, `mullvad`, `protonvpn`, `expressvpn`, `windscribe`) |
| **Kali and Parrot** (`pentest`) | only the pentest systems (program windows, `/shell kali`, `/run kali: …`): the tunnel sits in its own network namespace `pfpt`, their only way out. If it falls they are cut off, not leaking the real address. They start only on the computer that holds the point. | WireGuard, AmneziaWG |

- **Find**: the button (or `/vpn detect`) looks on the main computer for WireGuard/AmneziaWG/OpenVPN files (`/etc/wireguard`, `/etc/amnezia/amneziawg`, `/etc/openvpn`, `/root`), installed clients and running tunnels; one click uses what it found.
- **Your own file**: WireGuard `.conf`, AmneziaWG `.conf` or OpenVPN `.ovpn` from your VPN account (NordVPN, Proton, Mullvad and Surfshark give them on their sites). Lines that run commands (`PostUp`, `PreUp`, `up`, `script-security`…) are dropped: a config never runs commands as root. Addresses are checked.
- **DPI**: where WireGuard and OpenVPN are recognised and cut (DPI, SORM), use an **AmneziaWG** file (WireGuard with junk packets and changed headers; Amnezia servers, or your own server with AmneziaVPN). The main computer needs AmneziaWG installed (`awg`); the farm says so when it is missing.
- The farm keeps the points up: after a reboot or a dropped connection they come back within a minute.
- A Windows/macOS computer's own VPN app does not cover the farm VM (bridged to the network): use a config file for the farm point.

**Two-factor SSH** (Options → SSH with a 2FA code, `/ssh2fa on`). On every working Linux computer of the farm SSH asks, after the password or key, for the code from the same authenticator app as the panel (`libpam-google-authenticator`, the panel's secret). A password alone or a key alone no longer opens SSH. Needs two-factor sign-in to the panel first. New computers get it within ten minutes. If the SSH settings do not pass `sshd -t`, nothing is changed. Turning it off from Telegram asks for a fresh 2FA code.

---

## 21. The farm's certificate: no red padlock

The panel runs on HTTPS with the farm's own certificate authority (made once, `/etc/pf/ca.crt`). Browsers warn until they know that authority.

- **Install it once on each of your devices**: Access → "The farm's certificate", or straight from `https://<farm>:7700/ca.crt` (PEM) and `/ca.cer` (DER, for Windows, Android, iPhone). Instructions there for Windows, macOS, Linux, Android, iPhone and Firefox.
- **The ready VM installer does it on Windows** (`install-vm.ps1`: into the current user's trusted roots, Windows asks to confirm; `PF_NO_CA=1` skips it) and on macOS (`install-vm.sh`: into the login keychain); on Linux it prints the command.
- **The panel's certificate covers** `pentaframe.local`, `<hostname>.local`, the hostname, `localhost` and **every address of the computer**; when the VM moves to another network and gets a new address, the certificate is reissued within 30 seconds, no restart. `GET /api/v1/tls` lists the names and the CA fingerprint; Access shows when the address the panel was opened on is not in it yet.
- Install the CA only on your own devices, and keep `/etc/pf/ca.key` secret: whoever has it can issue certificates your devices trust.
- A new farm's certificate authority is **limited by name**: it signs only local names (`.local`, `localhost`, `.ts.net`, `.home.arpa`, `.lan`, `.internal`) and private addresses (10/8, 172.16/12, 192.168/16, 100.64/10, 127/8, IPv6 fd00::/8). Even a stolen key cannot make a certificate for a real website: browsers refuse it. So the panel opens by address or by `name.local`, not by the bare computer name. A farm on a VPS (reached by a public address) makes an unlimited one; farms made earlier keep theirs.

## 22. Tunnel: the farm from anywhere, and VLESS

**Tunnel** (Access → "Tunnel", `/tunnel` in Telegram). The farm connects out to a tunnel service and gets a name there, so the panel, SSH, RustDesk and the apps open from any network — a hotel, mobile data — without a public IP and without forwarding ports.

- **Tailscale** (default, free account): leave the key empty and the farm shows a sign-in link (in the panel and in Telegram after `/tunnel on`); open it once. Or paste an auth key from login.tailscale.com → Settings → Keys. *On every Linux computer* gives each its own name. On your phone and laptop: the Tailscale app, same account.
- **Headscale**: the same with your own server (its address and `headscale preauthkeys create --user farm`).
- **Cloudflare Tunnel**: the token from Zero Trust → Networks → Tunnels; the routes (panel → `https://localhost:7700`, SSH → `ssh://localhost:22`) are set in Cloudflare.
- Then: panel `https://<name>:7700`, SSH `ssh root@<name>` (still with the farm's 2FA code: Tailscale's own SSH is not used), RustDesk — ID server = the farm's 100.x address; `/apps` and the panel show a 🌐 link for every running app.
- Keys and tokens are used once and not kept.

**VLESS** (Access → Outside VPN, or `/vpn use vless://… farm|pentest`): a `vless://` link (Reality, XTLS-Vision, WebSocket, gRPC, HTTPUpgrade), or `vmess://`, `trojan://`, `ss://` (Shadowsocks, no plugins), `hysteria2://` or a sing-box outbound in JSON goes in the same field as a WireGuard file. The farm runs it through sing-box (pinned version, installed by itself) with a TUN interface: the whole farm (with kill switch) or only Kali and Parrot (the TUN lives in their own namespace, so without the tunnel they have no network). xhttp links are Xray-only: switch the server's inbound to tcp/ws/grpc.

**Your own VLESS server**: "Set up your own VLESS server on a VPS" — the address, SSH login and password of any Debian/Ubuntu VPS; the farm signs in once, installs Xray with Reality (`xtls-rprx-vision`, looking like www.microsoft.com by default), and puts the ready link into the form. The password is not kept.

**The way into the farm over VLESS** (Access → "Way into the farm over VLESS", `/entry` in Telegram). For networks where VPNs and Tailscale are cut and only VLESS gets through. Your VPS becomes the *entry*; the farm keeps an outgoing connection to it (Xray VLESS Reverse), so no public IP at home is needed.

- Each phone or laptop gets its own `vless://` link and QR (v2rayNG, Hiddify, Streisand, v2RayTun, Happ). With it the device has the internet through the VPS and the farm at **10.77.77.77**: panel `https://10.77.77.77:7700`, SSH `ssh root@10.77.77.77` (with the farm's 2FA), apps `http://10.77.77.77:<port>`. Only devices with their own link reach the farm; removing a device removes its link on the server.
- *Chain for whitelists*: the entry is a VPS at a whitelisted (Russian) provider looking like a whitelisted site (presets: ya.ru, vk.com, ozon.ru…); its internet traffic goes on to an *exit* VPS abroad. The farm sets up both.
- The farm signs in to the VPS once with the password, then uses its own SSH key (`/etc/pf/vpn/vps_key`); passwords are not kept. The farm's side restarts by itself if it stops or the farm's address changes.
- `/entry` — state and device links; `/entry add <name>` — a new device (with the 2FA code). CI runs the whole path with the latest Xray: phone → entry → farm → a page on the farm.

## 23. Family: a page for each person at home

The panel's **Family** section: add your partner, the children — a name, a picture (emoji), adult or child, a PIN of 4–8 digits, which apps they see and whether they get the AI chat. Each of them opens **`https://<farm>:7700/me`** (or `/me` through the tunnel or the VLESS entrance), taps their face and enters the PIN; "Remember on this device" keeps a phone signed in, "Switch" goes back to the faces.

- **AI chat, chat only**: no commands, no tools, no access to the farm — the family AI only talks. Its model is set once for the family (empty: the assistant's chain; `local`: the farm's own model, nothing leaves the home; or a cheap `provider/model`). For a child the AI keeps to what suits a child and helps with homework by hints. Each person's chats are their own (history, new, delete; `/new` and `/clear` in the input).
- **Apps**: the chosen apps as tiles with a link (NAS, media, cameras, chat…), running or not. The apps still ask for their own passwords: the list is a door, not a lock.
- **VLESS**: "+ VLESS" next to a person gives their phone its own way in; the QR shows on their page.
- **Telegram**: "Link Telegram" on their page gives an 8-digit code for the farm's bot; their chat then only talks with the family AI (`/new`, `/apps`), never commands.
- A profile never gets the panel, the console or the farm's AI with tools. Five wrong PINs: that profile waits 5 minutes; 20 over all profiles in 10 minutes: all wait. Removing a person ends their sessions and removes their chats, Telegram link and VLESS devices.

## 24. Accounts: who runs the farm with you

Access → "Who runs the farm". For a colleague or a team, when the farm sits in a company or a dev environment. Each account has a login name, a generated password and its own 2FA (required): both are shown once, as text and a QR code; "New password and 2FA" makes new ones. To sign in: the panel's *user* field, the password and the code (the owner leaves *user* empty and uses the admin token).

| Role | Can | Cannot |
|---|---|---|
| **admin** | everything the owner does | the owner's own 2FA |
| **operator** | apps, computers (sleep, wake, USB), consoles and windows, the AI, computations, devices found | access and settings: VPN, tunnel, VLESS entrance, Telegram, AI keys, accounts, family, options, approving or promoting computers; console commands for those (`/tunnel`, `/vpn`, `/2fa`, `/key`…) |
| **operator, some computers** | the same on their computers only: `@name command` in the console, that computer's windows and actions; reading everything | the AI and apps (they reach every computer), commands without `@name` except `/status`, `/apps`, `/help`… |
| **viewer** | sees everything | changes anything; app passwords, Telegram, keys |

The rules are checked in one place, in front of every API call. Everything an account does is in the log as `panel:<name>`. A new role or removing an account ends its sessions at once. Five wrong sign-ins: that account waits 10 minutes.

## 25. Invitations: the only way in

Besides the owner (the admin token), people get into the farm only with an **invitation token** (menu **Invitations**). A token carries:

- the access level: viewer, operator or admin;
- the computers, for an operator (empty: all);
- where it works: registration in the panel (e-mail and password, or a company account through SSO) and/or pairing a Telegram chat with the farm's bot;
- how many times (1 to 100) and how long (1 hour to 90 days).

The token (`pfi_…`) is shown once, with a link that opens the registration with it filled in, and the `/start pfi_…` line for Telegram; the farm keeps only its hash. The list shows who used each token; deleting a token stops new sign-ups with it (people already registered stay: remove them in Access → Who runs the farm, Telegram chats in Settings).

- **E-mail and password**: on the login page, "Register with an invitation": token, e-mail, password (10 characters or more, kept as PBKDF2-SHA256 with 100 000 rounds), then the 2FA QR code and the first code. Sign in afterwards: e-mail, password, code.
- **Company account (SSO)**: "Register with …" with the token typed first, or "Sign in with …" and the token on the next page. Afterwards the company account signs in straight away. Without an account and a token nobody gets in, whatever the provider says.
- **Telegram**: send the bot `/start pfi_…`. The chat gets the token's rights, the same rules as an account in the panel: a viewer only `/status`, `/apps`, `/nodes`, `/jobs`, `/version`; an operator no access commands, and with some computers only `@name …`. Risky actions still ask for the owner's 2FA code if Telegram 2FA is on.
- 20 wrong tokens in 10 minutes: everyone waits 10 minutes.

**Company sign-in (SSO)** — besides any OpenID Connect provider, **GitHub**, **Yandex ID** and **VK ID** (plain OAuth 2 with PKCE; the farm takes the verified primary e-mail from their API). Each gets its own button. The ID token of OpenID Connect providers is checked against the provider's published keys (JWKS, RS256/ES256). Access → "Who runs the farm" → "Sign-in with company accounts". Any OpenID Connect provider: Google Workspace (`https://accounts.google.com`), Microsoft Entra (`https://login.microsoftonline.com/<tenant>/v2.0`), Keycloak (`https://<host>/realms/<realm>`), Authentik, Okta. At the provider create a web application with the redirect address the panel shows (`https://<farm>:7700/api/v1/sso/callback`), then paste the issuer, client ID and secret. The login page gets a "Sign in with …" button.

Only people with an account get in: the first time with an invitation (section 25). The password and 2FA are the provider's; the farm checks the issuer, the audience, the expiry and a one-time nonce, uses PKCE and a one-time state, and keeps the client secret to itself.

## 26. Chats

The **Chats** menu: your own conversations with the farm's AI (each account sees only its own; the owner also sees those from Telegram and chat apps). A new chat keeps the old ones; any can be continued, renamed (click the title), searched, exported as Markdown or deleted. `/new` starts a new chat, `/clear` clears the screen (the conversation stays).

**In Telegram, the console and `pf`:** plain text goes on in the current chat. `/chats` lists your chats (the latest first, ▶ the current one, ⏳ still working, ✋ waiting for you) with a button for each; a button or `/chat 3` (the number in that list) goes back to it and shows where it stopped; the next message continues it. `/chats word` searches, `/new` starts a new chat. Everyone sees only their own: an invited Telegram member the chats started from that chat, an account its own, the owner all of the owner's (from the panel, Telegram and chat apps), so a chat started in the panel can be continued from Telegram.

The outside VPN's config is kept with the farm's settings (never shown back), so when another control computer becomes the main one, it brings the VPN points up by itself, and the old one takes its own down.

## 27. Virtual machines on farm computers

`@tiny1 /vm kali` — a QEMU/KVM machine on that computer's Debian (Farm → Virtual machines in the panel does the same). Systems: `kali` (the official Kali QEMU image), `debian`, `ubuntu` (cloud images, user `pf` with a generated password), `cirros` (20 MB, for a check), `image=https://…qcow2` (any cloud image), `iso=/path/x.iso` (an installer: Windows, Parrot… — finish the install on the screen). Options: `mem=4G cpus=2 disk=40 name=lab`; without them the farm takes half of the free memory (up to 4 GB) and half of the cores, and refuses if the memory is not there.

- Screen: in the browser (noVNC) at `http://<computer>:6080+N`, with its own 8-character password; SSH: `ssh -p 2200+N user@<computer>` (the machine sits behind NAT).
- Without VT-x/AMD-V the machine runs, slowly (software emulation) — the farm says so.
- The image stays clean: each machine's disk is a layer over it. Snapshots: `/vm snap name [label]` (with the machine running, of its memory too), `/vm restore name label`, listed in `/vm list` and the panel.
- `/vm list`, `/vm screen name`, `/vm stop|start name`, `/vm delete name` (deleting and rolling back ask for the 2FA code in Telegram). Off: Options → Virtual machines.

## 28. Your own domain with a Let's Encrypt certificate

Access → "Your own domain with a Let's Encrypt certificate": the domain, the DNS provider (Cloudflare, DuckDNS, REG.RU, Hetzner, DigitalOcean, Route 53, GoDaddy, Namecheap, Selectel, Yandex Cloud) and its key. The farm gets the certificate by DNS-01 through acme.sh — no port open to the internet; the domain's A record may point at a home address. The panel then answers `https://farm.example.org:7700` with the public certificate and everything else (addresses, `.local`, tunnel names) with the farm's own. acme.sh renews it; the panel takes the new one up within half a minute. The provider's key is passed once (acme.sh keeps it for renewals in `/root/.acme.sh`).

**Apps: Update** — downloads the app's new image (a newer tag from the catalog, or a fresh pull of the same tag) and restarts it; the data stays.

**Mail without an app password** — Access → Mail → "No app password: sign in with Microsoft or Yandex". Your own app registration (Microsoft: App registrations, personal accounts, "Allow public client flows"; Yandex: oauth.yandex.ru with "mail:smtp"), its client ID, the mailbox; the farm shows a code — enter it on any device. Then mail goes over SMTP with OAuth (XOAUTH2); the refresh token is kept in the farm's settings and never shown. Outlook.com takes no passwords over SMTP any more, so there this is the only way; Gmail does not allow mail through this kind of sign-in — keep the app password.

## 29. Other farms in one panel

Menu **Farms**: every farm you have — here 2 computers, there 3, elsewhere 50 — as islands with their computers online, apps and VMs. Tap an island and the whole panel works with that farm (computers, apps, console, AI, log…); the bar on top says which farm, and "← Own farm" goes back.

- Access is given by the farm being entered: Invitations → a token with **Another farm** and a level (viewer, operator, admin, operators optionally on some computers only) → the **connection string** `https://<address>:7700/?pfi=…&ca=<fingerprint>`. On the other farm: Farms → Connect a farm → paste it. The certificate is pinned by its full SHA-256.
- One way by default. **Both ways**: tick it and choose the level that farm gets here; it is connected back in the same step.
- The entered farm keeps an account `farm:<name>` with a long key only the connecting farm knows; it checks every call by that level, and its log shows `panel:farm:<name>`. Removing that account (Access) takes the access away at once; "Disconnect" on an island removes the link on both sides.
- **Going on to further farms.** By default another farm works only on this one: it never reaches the farms this one is connected to. For a farm with the **admin** level the owner (only the owner) picks, in Farms → Who sees this farm: *no access to other farms*, *limited: look only* (it sees this farm's islands and opens them read-only, `/status`-type lines in the chat), or *full access to other farms* (as this farm's owner may; each next farm still checks its own level). Then its panel opens islands inside islands (A → B → C). A call never passes more than 3 farms in a row.
- **In the same chat** (console, Telegram) as with your own computers: `@farm@computer command` goes to that computer of that farm (`@office@pc1 df -h`, `@office@pc1 /install files`); `@farm command` or a question lets that farm's orchestrator decide where (`@office /status`, `@office install nextcloud`); `@farm` alone shows its status. Its buttons and its AI's answer come back into this chat. A computer here with the same name as a farm wins; write `@office@ …` for the farm. Only the owner and admins; from Telegram a change asks for the 2FA code here first, reading does not.
- The farm's AI can hand work to connected farms (level operator or admin) with `farm_task`.

## 30. Passwords

Menu **Passwords**: a password manager, a vault per person (the owner and each account). Everything is encrypted in the browser with the master password — PBKDF2-SHA256 with 600 000 rounds into an AES-256-GCM key; the farm stores only ciphertext and never sees the master password, so neither it nor someone with its disk can read the vault. Seeing or copying a password also needs a fresh **2FA code** (each code works once; after a good one, a minute without a new one). Without a 2FA of your own (an SSO account, an owner without 2FA) the vault gets its own QR at creation. A generator makes 20-character passwords; the clipboard is cleared after 30 seconds; the vault locks after 10 minutes idle. A forgotten master password cannot be recovered.

## 31. Backups

Access → **Backups** (or `/backup`, `/backup now`). Every night each farm computer copies its apps' data (`/var/lib/pf-data`), and the main computer also the farm itself: a consistent copy of the database, settings, certificates (`/etc/pf`), the log and the hidden log. One [restic](https://restic.net) repository holds it all:

| Where | Example |
|---|---|
| a folder: a NAS share or a USB disk mounted on the computers (not their own disk) | `/mnt/nas/pf-backup` |
| any server with SSH: another computer, a NAS, a VPS island | `sftp:pf@192.168.1.20:/backup` (the farm shows its key for that server's `authorized_keys`) |
| S3, Backblaze B2, MinIO, a restic REST server | `s3:https://…/bucket`, `b2:bucket:path`, `rest:https://…` + keys as `KEY=value` lines |

- The copies are **encrypted**. The recovery key is shown once when backups are first saved: keep it outside the farm. Later only the owner sees it again, with a fresh 2FA code. Without it nobody — the NAS, the VPS, the cloud, you — can open the copies.
- Kept: 7 daily, 4 weekly, 6 monthly (adjustable); unchanged data is not copied again. A failed night is an alert in Telegram and mail.
- **Restore an app:** Copies and restore → the app → Restore. The app stops, its folder comes back from the copy (the current one stays beside it as `<app>.before-restore-<time>`), the app starts.
- **The whole farm lost:** install a new control computer, then with the recovery key: `RESTIC_PASSWORD=… restic -r <where> restore latest --host <old main computer> --target /` (the database comes back as `backup-snapshot.db`: stop pf-registry and put it in place of `registry.db`).
- Apps keep running during the copy: a database inside an app is copied as it is at that moment (like after a power cut); for strict consistency, stop it at night or use its own dump.

## 32. The owner's hidden log

Besides the ordinary **Log** there is a second one, for working out afterwards what really happened. It is not in the menus; at the bottom of the Log page the owner (only the owner — not admin accounts, not other farms) opens it with a fresh 2FA code.

- It keeps every call that changes something, every sign-in (failed ones too, with the address they came from), reads of sensitive things (passwords, logs, exports, other farms, backups) and every Telegram message and button, also from chats that are not paired. Keys, tokens and codes are masked.
- It is never trimmed by size and is kept for a year in `forensic/<year>-<month>.jsonl` next to the database, readable by root only.
- Each record carries the hash of the one before (a chain): a removed or changed line shows, and where. The newest link is copied every hour into the settings that all control computers hold, so cutting off the end shows too.
- Reading it is recorded in it. The code used for it is the same one-use record as for signing in: a code seen once opens nothing else. Search by words or by who; download as JSON lines to keep elsewhere.

## 33. One-time download links

Access → **Send a file by link** (or `/share files/report.pdf 10`; from Telegram after a 2FA code). A file or a folder from the farm's data (the apps' data — `files/…` is the Files app — or the AI's files) for someone outside: the link works for a few minutes (10 by default, 5 to 24 h) and a set number of times (once by default); a folder comes as `.tar.gz`.

- The link reaches only a small server of its own that gives files by link, never the panel. From the internet it goes through a temporary Cloudflare quick tunnel (no account, a random `*.trycloudflare.com` name; the farm installs `cloudflared` the first time); the tunnel closes by itself when the last link runs out or is revoked. Untick "through the internet" for a link that works only in the farm's network.
- Each download is in the hidden log with the address it came from and is told to you in Telegram and mail; a used or expired link answers "expired".
- **A file on another farm computer or on the NAS** is not copied to the main one: the link is served right where the data is. The farm starts a small pod on that computer (for NAS storage, any computer that mounts it) with the app's data mounted read-only, a one-shot web server and its own Cloudflare tunnel; Kubernetes ends the pod at the deadline at the latest, and the farm removes it after the last use. Such a link always goes through the internet.
- Links live in memory: a restart of the farm ends them all (pods of links on other computers end at their deadline anyway).
