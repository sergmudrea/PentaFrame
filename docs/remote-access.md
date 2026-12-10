# Remote access: your farm from anywhere

**English** · [Русский](ru/remote-access.md)

How to reach your home farm from a phone or laptop away from home and work as if you were inside: the panel, services, a desktop, USB devices.

```
laptop / phone ──VPN (WireGuard)──► home router ──► control node ──► farm network 10.77.0.0/24
   │                                 (UDP 51830)      panel :7700      nodes, desktop, RustDesk,
   └─ "farm is online" email ◄────────── mail ◄────── once a day       USB over IP, Windows PCs (RDP)
```

Nothing but the VPN faces the internet. One UDP port is open, and only devices added in the panel can come in through it.

## 1. VPN — the way in

**Easiest:** panel → **Access** → VPN → **Switch VPN on**. Or on the control node, once:

```bash
sudo sh deploy/setup-remote.sh
```

Either way WireGuard (`pf-remote`) comes up and VPN devices reach only the home network the control node is on (and the farm network, if there is one); nothing to add to `registry.toml`.

**On the router** forward **UDP 51830** to the control node's home address (the script prints it). If your provider gives you no public IP (CGNAT), ask for one or use a cheap VPS as a relay.

**In the panel → Remote access:**

1. **The farm's internet address.** A DDNS name is best (e.g. a free `myfarm.duckdns.org:51830`) because a home IP changes.
2. **Add device to VPN** → a name (`my-phone`) → a **QR code** appears. In the WireGuard app (Android, iOS, Windows, macOS, Linux) tap Add and scan it. For a laptop there is a **Download file** link.
3. The QR code is shown **once**: the farm does not keep the device's key. Lost the phone? Press **Disconnect** and that key never gets in again.

With the VPN on, open the panel at its farm address (`https://10.77.0.1:7700`) and sign in with the token and your **2FA code**.

**Where WireGuard is blocked**, two more entrances sit next to it, each switched on with one button in the same card; forward their UDP port too:

| Entrance | Port | For | App |
|---|---|---|---|
| WireGuard | UDP 51830 | everywhere it works | WireGuard |
| AmneziaWG | UDP 51831 | networks that recognise and cut WireGuard (DPI) | AmneziaVPN, AmneziaWG |
| Hysteria2 | UDP 51832 | networks that cut AmneziaWG too, poor mobile links: QUIC that looks like HTTP/3, Salamander disguise | Hiddify, v2rayNG, Streisand, NekoBox |

A Hysteria2 device gets a `hysteria2://` link and its QR (shown once). Each device has its own password; the server's certificate is self-signed and pinned in the link (`pinSHA256`). Through it a device reaches the farm's networks and nothing else, as through WireGuard. Removing the device closes it at once.

## 2. "The farm is online" email

**Panel → Remote access → email.** Fill in:

- where to send;
- the SMTP server;
- the login and password of the mailbox that sends.

For Gmail: `smtp.gmail.com`, port 587, and an **app password** from your Google account settings (not your normal password).

The farm writes **on every start** (and when the control node changes) and **once a day**. The email has:

- the farm's ID (`PF-…`, made once at random: the email names the farm, not its address);
- the time;
- the RustDesk IDs of the control computers (connect by ID through any NAT);
- the home's public address **only if you turn it on** (Access → email → "Public IP in the email"; off by default, and then the farm does not even look it up);
- the VPN address;
- how many nodes are up;
- which nodes are control nodes;
- how to get in.

No email means the farm is offline (power, internet, router). **Send test** checks the settings right away. The mail password cannot be read back from the panel.

## 3. A desktop in the browser

**Catalog → Desktop → Install.** Linux with XFCE in the browser, running on a farm node. Files persist: on the node's disk, or on the NAS if one is chosen as storage.

- **Address:** through the VPN, `http://<node>:30300`; the link is on the card.
- **Login:** user `pf`, password on the service card (hover to reveal). The farm generates it at install.
- **This is your remote workstation:** browser, terminal, files, programs — everything runs at home; the laptop only shows it.

## 4. Your own RustDesk (an AnyDesk alternative)

**Catalog → Own RustDesk → Install.** The RustDesk server runs on a farm node, so connections go through your farm, not someone else's servers.

1. **Server key** — in the service's **Logs**, the `Key: …` line.
2. **On every computer you want to reach** (Windows, Mac, Linux) install the [RustDesk](https://rustdesk.com) client. In "ID/Relay server" set the address of the node running the service and the key.
3. **Connect** from your laptop through the VPN by the computer's ID, as with AnyDesk: screen, files and TCP tunnels.

## 5. USB over the network

RustDesk and AnyDesk do not forward USB, so USB is handled separately with **USB/IP**.

**Panel → Remote access → USB over the network** lists the USB devices of every node: sticks, dongles, programmers, adapters. Press **Share over network** and the node starts serving that device (TCP 3240).

On the laptop (through the VPN or on the farm network):

| System | How to attach |
|---|---|
| Linux | `sudo apt install usbip` (Ubuntu: `linux-tools-generic`), `sudo modprobe vhci-hcd`, then the command from the table: `sudo usbip attach -r <node> -b <bus id>` |
| Windows | [usbip-win2](https://github.com/vadimgrn/usbip-win2), the same `usbip attach -r … -b …` command |

The device appears as if plugged into the laptop. Detach: `usbip detach -p 0`, or **Stop sharing** in the panel.

> USB/IP asks for no password: anyone on the farm network or the VPN can attach. Share a device only while you work with it.

## 6. Windows computers of the farm

Computers with the farm plugin ([other-os.md](other-os.md)) are reachable through the VPN with ordinary **Remote Desktop (RDP)**: `mstsc` → the computer's farm address. RDP must be enabled in Windows settings. RustDesk works too.

**Commands from the console.** A Windows or Mac computer is its owner's, so the farm does not run commands there unless the owner allows it: install the plugin with `$env:PF_ALLOW_COMMANDS='1'` set first (Windows) or `PF_ALLOW_COMMANDS=1` (macOS). Then `@laptop Get-Process`, `@laptop winget install VideoLAN.VLC` in the panel console run there (PowerShell, as SYSTEM; 2 minutes at most per command). In Telegram each such command asks for a 2FA code.

## With several control nodes

The VPN lives on the control node where `setup-remote.sh` ran, and the router forward points there. Devices are written to the leader. Keep the VPN on the node that is usually the leader, or run the script on every control node with the same key (`/etc/wireguard/pf-remote.key`).

**Status:** covered by CI tests: VPN devices, QR, peer file, email settings, service passwords, USB sharing. Not yet tested live with real WireGuard, a real mailbox or real USB hardware.
