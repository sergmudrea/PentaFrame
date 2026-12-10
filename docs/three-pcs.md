# A farm of three computers in an hour

**English** · [Русский](ru/three-pcs.md)

For someone who has never set up a server. Three ordinary computers (old office PCs, mini PCs, a
laptop), one network switch or your home router, cables. Times are what each step usually takes.

## What you need

- 3 computers, x86-64 (any Intel/AMD from the last ten years) or Raspberry Pi 4/5, 2 GB of memory
  or more each (4 GB is comfortable for the first one).
- A USB stick of 4 GB or more, to install Debian.
- Cables to your router or a switch. Wi-Fi works for the others but is slower.
- A phone with an authenticator app (Google Authenticator, Aegis, FreeOTP) for the 6-digit codes.

## 1. Debian on each computer (about 15 minutes each, the three at once)

1. Download the Debian 13 "netinst" image from debian.org and write it to the USB stick with
   balenaEtcher or Rufus.
2. Boot each computer from the stick (F12, F2 or Esc at power-on opens the boot menu).
3. In the installer take the defaults; at "Software selection" untick the desktop and tick only
   **SSH server** and **standard system utilities**. Remember the user and password you give.

## 2. The first computer becomes the farm (about 5 minutes)

Sign in on it (or over SSH) and run:

```sh
su -c "apt-get install -y curl sudo"
curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-home.sh | sudo sh
```

At the end it prints:

- the **panel** address, `https://<this computer>:7700/`;
- the **admin token** and an `otpauth://…` line: add that line to the authenticator app (most apps
  scan it as a QR code from the panel's Settings later; typing the secret works too);
- the **command for the other computers**: `curl -sfL http://<this computer>:8080/install-node.sh | sudo sh`.

The token is also kept in `/etc/pf/panel.txt` (only root reads it).

Open the panel in a browser, sign in with the token and the 6-digit code. The browser warns about
the certificate: the farm has its own; accept it (or install `/etc/pf/ca.crt` as trusted).

## 3. The other two computers join (about 3 minutes each)

On each, run the command the first computer printed:

```sh
su -c "apt-get install -y curl sudo"
curl -sfL http://<first computer>:8080/install-node.sh | sudo sh
```

It prints the farm's certificate fingerprint (compare it with the panel, Settings) and the
computer's **code**, like `482 913`. In the panel, the computer appears within a minute as
"waiting for approval": press **Approve** and type its code. A computer that shows another code is
not yours: do not approve it.

## 4. Check (2 minutes)

- Panel → **Farm**: three computers "up".
- Panel → **Console**: type `/status`.

## What to switch on next

The farm starts with the core and the apps. Everything else is in **Options → Modules**: the AI
assistant, AI engines (models on your own computers), remote access, Telegram, and more. Each
module says what it does before you switch it on.

## If something goes wrong

| What you see | What to do |
| --- | --- |
| `no network address` | plug in the cable and run the command again |
| the panel does not open | the first computer's address may have changed: give it a fixed address in your router (DHCP reservation) |
| a computer does not appear | on it: `sudo journalctl -u pf-agent -n 30` |
| the code is lost | on that computer: `sudo pf-agent --pairing-code` |

Network boot of computers without any system, a separate farm network, several control computers:
[quickstart.md](quickstart.md).
