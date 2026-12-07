# Windows, macOS and FreeBSD in the farm

**English** · [Русский](ru/other-os.md)

> **No farm yet, only a Windows computer?** Start with [windows.md](windows.md): the personal agent or the first control node in WSL2 (Home too).

A computer with another OS joins the farm with a **plugin**: the farm agent built for that system. The computer stays yours — your programs and files keep working — and its role in the farm is chosen in the panel.

## How it works

Kubernetes (k3s) runs only on Linux. So to do farm work the plugin runs **a small VM with the farm's Debian** on the computer, and that VM joins the farm as an ordinary node.

| Role in the panel | What happens |
|---|---|
| **None** | the computer is only listed; its VM does not exist or is stopped |
| **Worker** | the VM runs and obeys the control nodes: services and jobs run on it |
| **Control** | the VM becomes a control node: k3s server plus a registry replica that takes part in leader election |

The VM gets **half the computer's threads and half its memory** and a 64 GB disk. The computer needs at least 4 GB RAM.

| OS | Hypervisor | Where the VM's Debian comes from |
|---|---|---|
| Windows 10/11 Pro, Enterprise, Server | Hyper-V | boots over the network like a Tiny PC and installs to its own disk |
| macOS (Apple Silicon and Intel) | Lima (Apple Virtualization) | a stock Debian image plus the farm installer |
| FreeBSD 14+ | bhyve (vm-bhyve) | boots over the network (UEFI) |

The farm gives the VM a **fixed MAC address**. By it the farm recognises the VM and links it to its computer: the panel shows which computer it runs on.

## Installing the plugin

The computer must be **wired to the station switch** (the farm network). The commands are in the panel, **Farm settings → Windows, macOS, FreeBSD**.

**Windows** — PowerShell **as administrator**:

```powershell
irm http://10.77.0.1:8080/install-host.ps1 | iex
```

The installer enables Hyper-V (one reboot needed) and registers the agent as a task that starts with Windows as SYSTEM. It also disables sleep on mains power. Windows Home has no Hyper-V: the computer will be listed, but the panel will say it cannot take a role.

**macOS** — Terminal, from your own account:

```bash
curl -sfL http://10.77.0.1:8080/install-host.sh | sudo sh
```

Needs [Homebrew](https://brew.sh). The installer adds Lima and socket_vmnet (so the VM gets its own address on the farm network) and runs the agent as a system service (launchd). The VM runs under your account and **no Mac folders are shared into it**. A sleeping Mac freezes the VM too; to keep it awake on power: `sudo pmset -c sleep 0`.

**FreeBSD** — as root:

```bash
curl -sfL http://10.77.0.1:8080/install-host.sh | sh
```

The installer adds vm-bhyve, creates the VM datastore (ZFS if available) and a `public` bridge on the farm NIC. The agent runs as the `pf_agent` service.

At the end the installer prints the **pairing code** (for strict join mode) and the CA fingerprint — compare it with the panel.

## Windows in full mode

Besides the farm VM, a Windows computer can join **itself**, driven by the farm. It suits test machines and computers you own; the two ways work together or apart.

```powershell
$env:PF_FULL='1'; $env:PF_NO_VM='1'; irm http://<farm>:8080/install-host.ps1 | iex
```

- The installer says plainly what this allows and asks you to type `FULL` (for unattended installs: `$env:PF_ACCEPT_FULL='1'`). Any edition works, Home too; drop `PF_NO_VM` to keep the VM as well.
- **Commands:** `@laptop Get-Process`, `@laptop winget install VideoLAN.VLC`, `@laptop cd C:\Users` in the console, Telegram (2FA code each time) or the Farm view. They run in PowerShell as SYSTEM, up to 2 minutes each, output in UTF-8.
- **Programs in windows:** pick the computer in Console → Programs in windows, or `@laptop /run …`:
  - background with output kept: `@laptop /run ping -t 8.8.8.8`;
  - an interactive PowerShell console (type lines into the window): `@laptop /run`;
  - on the screen of whoever is logged on (programs with a window): `@laptop /run screen: notepad`.
- The Farm view marks the computer **full mode**; everything done there is in the log.
- Switch it off: run the installer again without `PF_FULL`. Leave: see below.

## Then, in the panel

1. The computer appears with an OS badge and role **None**.
2. Press **Worker** or **Control**.
3. Within minutes the computer shows "VM running → node pf-…", and that node appears in the list, marked as a VM on this computer.
4. **None** moves work off the VM and stops it. The VM disk is kept, so the next role starts fast.
5. **Retire** deletes the VM and its disk. Only the agent stays on the computer; the installer printed the command that removes it.

Safety: a control VM must be switched to **Worker** first, and the farm's last control node cannot step down until another one exists.

## Where to look when it does not work

| OS | Agent log |
|---|---|
| Windows | `C:\ProgramData\Pentaframe\agent.log` |
| macOS | `/Library/Logs/pentaframe-agent.log` |
| FreeBSD | `/var/log/pentaframe-agent.log` |

The panel shows in red under the computer what is missing, e.g. "Hyper-V is not enabled" or "Lima not found".

## For the farm admin

CI builds the plugins (artifact **pentaframe-plugins**). Unpack it on the control node into `/usr/local/share/pentaframe/plugins` and run `pxe/setup-pxe.sh` again: it publishes the plugins and installers on the boot server.

**Status:** CI builds and runs the plugins on real Windows, macOS and FreeBSD: the computer's passport and the whole role flow with a simulated hypervisor. **Not yet tested with real Hyper-V, Lima or bhyve.**
