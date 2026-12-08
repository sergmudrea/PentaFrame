# PENTAFRAME on Windows

**English** · [Русский](ru/windows.md)

There are three ways, for different situations:

| You have | Use | What you get |
|---|---|---|
| **Any Windows**, and you want a farm now | **The ready VM** (`install-vm.ps1`, VirtualBox or VMware) → [vm.md](vm.md) | a VM on your home network that is the farm's first control node; the simplest start |
| **Only a Windows computer** (a laptop at home), Home or Pro | **Installer from scratch** (`install-windows.ps1`, through WSL2) | the personal AI agent on this computer, or the **first control node** of a new farm |
| **A farm already running**, and a Windows computer to add | **The plugin** (`install-host.ps1`, through Hyper-V) | the computer joins the farm and lends it a VM as a worker or control node |

## 1. From scratch: `install-windows.ps1` (WSL2)

WSL2 is the Linux built into Windows 10 and 11, in every edition including Home. The installer imports a small Debian 13 with systemd, made by CI. Then it sets up inside it one of two things.

**Personal agent (default).** PowerShell **as administrator**:

```powershell
irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-windows.ps1 | iex
```

**First control node of a farm** (Windows 11 22H2 or newer):

```powershell
$env:PF_MODE='farm'; irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-windows.ps1 | iex
```

What it does, step by step:
1. **Turns on WSL** if it is off. That needs one reboot; the setup continues by itself at your next login.
2. **Writes `%USERPROFILE%\.wslconfig`:** the VM never stops when idle. In farm mode it also sets **mirrored networking**, so the computer's own LAN address serves the farm.
3. **Imports Debian 13** (`pentaframe-wsl-x86_64.tar.gz` from the latest release) as the distribution `Pentaframe`, with systemd.
4. **Inside it:**
   - **agent mode:** `deploy/install-standalone.sh`, the ready program from the latest release;
   - **farm mode:** `deploy/wsl-farm.sh`, which installs k3s, the registry and the agent (`bootstrap-control.sh`) and the file server for `install-node.sh`.
5. **Keeps it running** with a scheduled task at your login.
6. **Prints the panel address and the admin token.**

What opens on the computer:

| Mode | Address | Who can reach it |
|---|---|---|
| agent | `http://localhost:8443` | only this computer (and you through RustDesk/remote desktop) |
| farm | `https://<this PC's LAN IP>:7700` (panel), `:8080` (install files), `:6443` (k3s), UDP `:51830` (VPN) | the LAN; the installer adds Windows firewall rules for these ports and lets the LAN into the WSL VM |

In farm mode the installer also stops the computer from sleeping on mains power and with the lid closed.

**Limits:**
- WSL runs while you are logged in to Windows: keep the user logged in (or locked) and the computer on mains power.
- A WSL farm does not do network boot for other machines. They join with `install-node.sh`, the USB stick ([any-hardware.md](any-hardware.md#usb-installer-stick)) or the plugin.
- k3s inside WSL is less common than on plain Debian. If the farm misbehaves, a spare Linux machine as the control node is the reliable path; the Windows computer then joins as a worker.

**Log:** every step, every command and everything printed, including the setup inside Linux, go to `%ProgramData%\Pentaframe\logs\install-windows-<date>.log`. Send it when asking for help.

Remove: `wsl --unregister Pentaframe` and `Unregister-ScheduledTask -TaskName 'PENTAFRAME (WSL)'`.

## 2. Joining an existing farm: the plugin (`install-host.ps1`, Hyper-V)

When a farm already runs (a Tiny PC, a Linux laptop, or the WSL farm above), add a Windows computer from **Farm settings → Windows, macOS, FreeBSD** in the panel:

```powershell
irm http://<control node>:8080/install-host.ps1 | iex
```

- It installs `pf-agent.exe` in `C:\ProgramData\Pentaframe` as a task that starts with Windows (as SYSTEM). It also turns on **Hyper-V**, which needs one reboot.
- The computer appears in the panel as a **host**. Choose **Worker** or **Control**: the farm creates a Hyper-V VM there with half the threads and half the memory, Debian from network boot. That VM becomes an ordinary node.
- **None** deletes the VM; the computer is yours again.
- Needs **Windows Pro/Enterprise/Server** (Home has no Hyper-V: the panel says so) and a **cable**. The VM boots from the network through a bridge on the wired card; Wi-Fi bridges do not carry network boot.

Windows itself never runs farm commands: the agent there only manages the VM. Everything farm-side happens inside the VM.

## USB devices of the Windows computer (usbipd-win)

With the plugin, the farm can share this computer's USB devices (a camera, a flash drive, a programmer) over the network: install [usbipd-win](https://github.com/dorssel/usbipd-win) once (PowerShell as administrator: `winget install usbipd`). Its devices then show in the panel, Devices → USB over the network; "Share" binds one with usbipd, and the farm VM on this computer attaches it by itself, as if plugged into it. Any other Linux computer of the farm or a laptop on the VPN attaches it with `usbip attach`. macOS has no maintained USB/IP server, so a Mac cannot share USB this way.

## Which one for a laptop at home

1. **Start with the agent** (WSL, mode `agent`): chat with it, give it tasks, connect Telegram and MCP tools ([personal-agent.md](personal-agent.md)).
2. **When the second computer arrives:**
   - **with Windows 11 22H2+:** reinstall in **farm** mode and add the other computers with `install-node.sh`, the USB stick or the plugin;
   - **otherwise:** put Linux on the second computer as the control node and add the Windows laptop with the plugin (Pro) or keep the agent and hand tasks to the farm.

**Status:**
- CI checks that both installers parse in real PowerShell on Windows, builds the WSL root filesystem (with systemd on) and publishes it with the binaries.
- **Not yet run on a real Windows machine:** WSL import, mirrored networking, k3s inside WSL and Hyper-V VMs.
