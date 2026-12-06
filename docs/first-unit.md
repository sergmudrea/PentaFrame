# The first unit: connecting any Tiny PC to the farm

**English** · [Русский](ru/first-unit.md)

A guide for an ordinary user, using the **Lenovo ThinkCentre M600 Tiny** as the example. Other Tiny PCs (Lenovo M700/M900, Dell OptiPlex Micro, HP EliteDesk Mini) follow the same steps; only BIOS menu names differ.

There are two cases, depending on whether a control node exists yet.

| Case | What to do |
|---|---|
| **This is the farm's very first computer** | it becomes the control node: install Debian by hand and run the scripts. See part A |
| **A control node already exists** | set up the BIOS and plug in the cable — everything else happens by itself. See part B |

---

## A. The very first computer (control node)

Details: [quickstart.md](quickstart.md), section 1. In short:

1. **Prepare the machine:** 8 GB DDR3L, an SSD, a USB-Ethernet adapter for the station switch (second network).
2. **Install Debian 13** from a USB stick: minimal install plus SSH server.
3. **Install the farm software** (.deb from [Actions](https://github.com/sergmudrea/pentaframe-pre-model/actions) → `pentaframe-binaries`) and k3s.
4. **Run three scripts:**
   ```bash
   sudo sh deploy/bootstrap-control.sh 192.168.1.10              # farm, keys, panel
   sudo sh pxe/setup-farm-network.sh FARM_IF=<second NIC>         # own subnet on the station switch
   sudo sh pxe/setup-pxe.sh SERVER=10.77.0.1 MODE=farm             # network boot for the others
   ```
5. **Build the node image** (`pxe/build-image.sh`) and add the `[pxe]` block printed by `setup-pxe.sh` to `/etc/pf/registry.toml`.
6. **Open the panel** at `https://192.168.1.10:7700`. Sign in with the token and the code from your phone's authenticator app.

BIOS settings for the control node are as in part B, except **network boot**: the control node boots from its own disk.

---

## B. Every next computer

Nothing needs installing on it: the network card already has a boot client (PXE). Set the BIOS once.

### 1. Enter the BIOS

Power on and keep pressing **F1** until the setup utility opens. **F12** at power-on opens the one-time boot menu, handy to test network boot once.

### 2. What to change

Names below are from the ThinkCentre M600 BIOS; other models have similar items.

| Where | Set to | Why |
|---|---|---|
| **Power → After Power Loss** | **Power On** | the node starts by itself after a power cut |
| **Power → Automatic Power On → Wake on LAN** | **Enabled** (or **Primary**) | the panel can wake the node over the network |
| **Power → Enhanced Power Saving Mode / ErP** | **Disabled** | otherwise Wake on LAN does not work |
| **Devices → Network Setup → PXE Option ROM** (or **Boot Agent**) | **Enabled** | network boot |
| **Startup → Primary Boot Sequence** | **Network** first, **disk** second | the farm decides on every boot: install, or boot from disk |
| **Startup → Boot Mode / CSM** | **Auto** (Legacy and UEFI both work) | |
| **Security → Secure Boot** | **Disabled** | the farm's boot loader is not signed yet |
| **Security → Security Chip** (TPM) | **Enabled** | the data disk is encrypted with a key held by this chip |

Save: **F10 → Yes**.

### 3. Plug it in

1. Put the node into a station tray, or simply plug in the **network cable from the station switch** and **power**.
2. Power it on.

From here it is automatic:

```
power on → the NIC asks for a boot → the control node sends the installer
→ Debian 13 is installed to disk (~24 GB system, the rest is data, TPM-encrypted)
→ reboot → the farm tells it to boot from disk
→ the agent registers → the node joins the cluster and appears in the panel
```

The first time takes 3–5 minutes; later boots take about a minute.

### 4. If something goes wrong

| What you see | What to do |
|---|---|
| "PXE-E…" / "No boot device" | no network boot: check the cable goes to the **station switch** and `PXE Option ROM` is on |
| The installer says "holds other data" | the disk has an old system. Set `wipe_foreign_disks = true` in `[pxe]` (the disk will be **erased**) or fit an empty SSD |
| The panel shows the node "waiting for approval" | strict join mode is on. Type the code from the node's screen, or switch the mode in **Farm settings** |
| "no TPM 2.0 found" in the logs | enable `Security Chip` in the BIOS; without it the data disk is not encrypted |
| The node does not wake with **Wake** | is `Wake on LAN` on and `ErP` off? |

---

## C. A big computer or a server

If it **already runs Linux** (Debian/Ubuntu), the panel's **Farm settings** has a "Connect an ordinary computer" command. Run it on that computer:

```bash
curl -sfL http://10.77.0.1:8080/install-node.sh | sudo sh
```

The computer keeps its own system and files; the farm uses its CPU and memory. A computer with **Windows, macOS or FreeBSD** joins with a plugin: the farm runs a small VM on it, and its role is chosen in the panel. See [other-os.md](other-os.md).

To **reinstall such a computer as an ordinary node**, set up the BIOS as in part B and fit an empty disk.
