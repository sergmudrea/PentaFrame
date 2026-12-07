# A ready farm as a virtual machine (VirtualBox, VMware)

**English** · [Русский](ru/vm.md)

The fastest start on a computer you already use: download a ready VM, and it becomes the farm's first control node by itself. Any Windows (10 or 11, Home or Pro), Linux, or an Intel Mac. No USB stick, no network boot, no Linux knowledge.

## One command

**Windows**, PowerShell as your **normal user, not as administrator** (VirtualBox hides an elevated session's VMs from its window):

```powershell
irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.ps1 | iex
```

**Linux / Intel Mac** (VirtualBox installed):

```bash
curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.sh | sh
```

What happens:
1. **VirtualBox:** it is used if installed; on Windows it is installed with `winget` if missing. If you have **VMware Workstation/Player**, it is used instead (`$env:PF_HYPERVISOR='vmware'` to choose).
2. **Downloads** `pentaframe-vm.zip` from the latest release: about 500 MB, a 32 GB disk with Debian 13, k3s, the registry, the agent and the brain.
3. **Creates the VM:**
   - sized from the computer: 1/3 of the threads (1/2 on machines with more than 8), at least 1; memory 1/3 of RAM, at least 2 GB, at most half (and 16 GB). `PF_VM_RAM_MB`, `PF_VM_CPUS` override. Running the installer again with the VM stopped re-applies the sizing;
   - disk by type: on an HDD VirtualBox merges the VM's writes in RAM (host I/O cache); on an SSD the VM reports freed space (TRIM);
   - the network card **bridged** to the one you use for the internet, cable or Wi-Fi.
4. **Creates an admin token** and hands it to the VM: through the BIOS serial number in VirtualBox, `guestinfo` in VMware. It is also saved in `PENTAFRAME-VM\admin-token.txt`.
5. **Starts the VM headless** (it shows up in the VirtualBox window, where "Show" opens its screen) and starts it at your login: a "PENTAFRAME VM" shortcut in your Startup folder, listed in Task Manager → Startup. A PENTAFRAME folder in the Start menu has the panel, the VM folder and the logs. Windows stops sleeping on mains power.
6. **First start, 5–15 minutes.** The VM:
   - gets an address from your router;
   - becomes the first control node (`bootstrap-control.sh`);
   - sets up the file server for `install-node.sh`;
   - announces itself as **`pentaframe.local`**.
7. **Prints** `https://pentaframe.local:7700/` and the token.

The browser warns about the certificate (the farm's own CA). Open it anyway, or install `/etc/pf/ca.crt` from the VM on your devices.

## Then

- **The farm works now:**
  - the brain and its chat windows ([personal-agent.md](personal-agent.md));
  - services from the catalog;
  - VPN, email and Telegram ([remote-access.md](remote-access.md)).
- **Other computers join:**
  - Linux ones with `curl -sfL http://<VM address>:8080/install-node.sh | sudo sh`;
  - laptops without Ethernet with the USB stick ([any-hardware.md](any-hardware.md#usb-installer-stick));
  - Windows/Mac ones with the plugin ([other-os.md](other-os.md)).
- **Two-factor login** is off at first, because the code could not be shown on a headless VM. Turn it on in the VM: `pf-registry --config /etc/pf/registry.toml --init-totp`, then add the printed lines as the panel shows.
- **Network boot for other machines** from the VM (proxy DHCP on your home LAN) is optional: `sudo sh /opt/pentaframe/pxe/setup-pxe.sh SERVER=<VM address> MODE=proxy NETWORK=<e.g. 192.168.1.0>`, then build the node image ([quickstart.md](quickstart.md)).

## Updates

The farm updates itself in place: data, settings, apps and the cluster stay.
- **Run the same install command again.** It restarts the VM, and at start the VM takes the latest programs from the release.
- **Or press "Update now"** in the panel (Settings → Updates), or send `/update` to the Telegram bot.
- It also checks once a night. To switch that off: Options → Automatic updates in the panel (or `touch /etc/pf/no-auto-update` on the VM).

The programs (`pf-registry`, `pf-agent`) are checked against the release's SHA-256 sums before they are installed; the scripts in `/opt/pentaframe` come from the repository. The log of the last update is in the panel. VMs installed before December 7, 2026 have no updater yet: reinstall them once.

## Disk running full

The ready VM has a 64 GB disk (32 GB before December 7, 2026); it is a file that takes space on your computer only as the farm fills it. When the farm's disk is 80% full, the console and the Apps page say so with a slider: pick a size and run the command it shows on the computer the VM is on, for example:

```powershell
$env:PF_DISK_GB='128'; irm https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.ps1 | iex
```

```bash
curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vm.sh | PF_DISK_GB=128 sh
```

The installer stops the VM, grows the disk (VirtualBox copies a `.vmdk` once to `.vdi`, the format it can grow; VMware uses `vmware-vdiskmanager`), starts it, and the farm takes the new space at start. A disk only grows. **Free space now** in the warning deletes program images nothing uses.

## Good to know

- **Few disk writes.** A VM disk is a file on your HDD or SSD; constant small writes make an HDD slow and wear an SSD. The VM batches writes (commit every 60 s, `noatime`), keeps its journal small (64 MB, written every 10 min), rotates container logs at 10 MB and runs k3s on SQLite instead of etcd. When you add a second control node, k3s switches to etcd by itself. Add the `PENTAFRAME-VM` folder to your antivirus exclusions: scanning every write of a VM disk doubles the load.
- **Logs.** Every step of the installer, every command it runs and everything they print go to `%USERPROFILE%\PENTAFRAME-VM\logs\install-vm-<date>.log` (`~/PENTAFRAME-VM/logs/` on Linux/macOS). The VM's own screen (boot and first setup) is written to `logs\vm-console.log`, and the installer shows its latest line while it waits. Send both files when asking for help.
- **The VM runs while the computer runs.** For a farm that is always on, make two other machines control nodes later (three in total, in the panel): then the farm keeps working with the VM switched off.
- **USB ports.** The VM gets USB 3 ports (USB 1.1 without the VirtualBox Extension Pack; VMware: USB 2 and 3). Nothing is passed through by itself, or the VM would take this computer's keyboard and mouse: give it a device in the VirtualBox window (Devices → USB → the device), or always with a filter, e.g. `VBoxManage usbfilter add 0 --target PENTAFRAME --name adapter --vendorid 0403`. Drivers are in the VM: USB storage, USB-serial adapters (FTDI, CP210x, CH340, PL2303), Realtek and Atheros Wi-Fi adapters; `lsusb` lists them. Devices of other computers reach the farm over the network: panel → Devices → USB.
- **Wi-Fi bridging works** for the VM itself. Other machines still need a cable for network boot.
- **Apple Silicon Macs** cannot run this x86 VM. Use the agent ([personal-agent.md](personal-agent.md)) and a Linux/Windows machine as the control node.
- **Hyper-V** (Windows Pro) users can use the plugin route ([windows.md](windows.md)). Hyper-V and VirtualBox can coexist on current versions, but VirtualBox is slower when Hyper-V is on.
- **Remove:** VirtualBox `VBoxManage unregistervm PENTAFRAME --delete`, VMware: delete the VM in its library, then the `PENTAFRAME-VM` folder, the "PENTAFRAME VM" shortcut in your Startup folder (`shell:startup`) and the PENTAFRAME folder in the Start menu.

**Status:** CI checks the VM itself:
- the installer writes the VM disk;
- a fresh copy boots in QEMU like a new VirtualBox VM, with the token in its BIOS serial;
- it becomes a working control node with that token, without showing it on the screen, and serves `install-node.sh`;
- the disk is packed for VirtualBox/VMware and published.

The PowerShell installer is checked on real Windows only for syntax. **Not yet run:** in real VirtualBox or VMware, with mDNS on a home network.
