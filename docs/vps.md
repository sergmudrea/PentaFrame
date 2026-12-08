# A farm on a rented VPS

**English** · [Русский](ru/vps.md)

A VPS becomes a farm of its own: an island in your home farm's panel, and the same chat for both (`@vps /status`, `@vps@this docker ps`, `@vps install nextcloud`). Farms stay separate clusters joined by a link, not one k3s cluster: a slow or broken internet line between them breaks nothing inside either farm.

```sh
curl -sfL https://github.com/sergmudrea/PentaFrame/releases/download/latest/install-vps.sh | sudo sh
```

Debian 12/13 or Ubuntu 22.04/24.04, x86_64 or arm64, 2 GB of memory or more (4 GB for a few apps).

## Who reaches it

A VPS has a public address, so the firewall goes up **before** the farm starts:

| Setting | What it does |
|---|---|
| `ACCESS=tailscale` (default) | the panel, apps and the farm link only over Tailscale. `TS_AUTHKEY=tskey-…` signs in without a browser. |
| `ALLOW="203.0.113.7 198.51.100.0/24"` | these addresses too (your home's public IP), with any `ACCESS` |
| `ACCESS=allow` | only the `ALLOW` addresses, no Tailscale |
| `ACCESS=open` | the panel open to the internet (TLS, 2FA and invitations only); apps stay closed. Not advised. |
| `SSH=open` (default) / `SSH=closed` | SSH reachable from anywhere (it asks for the farm's 2FA code) or only over Tailscale / `ALLOW` |

Example: `curl -sfL …/install-vps.sh | sudo ACCESS=tailscale ALLOW="203.0.113.7" TS_AUTHKEY=tskey-xxx sh`

Also on a VPS: new computers are not let in by themselves (`approval = "strict"`: each is approved with its code), device finding stays off. The firewall is the `inet pf_vps` table of nftables, restored at boot by `pf-firewall.service`; it also stops new connections from the internet to apps that k3s forwards.

## Join it to the home farm

1. On the **VPS** panel: Invitations → a new token with **Another farm** and a level (admin to run everything from home).
2. On the **home** farm: Farms → Connect a farm → paste the connection string. Its address must be one the home farm reaches: the VPS's Tailscale address, or its public one if your home IP is in `ALLOW`.
3. Tick **Both ways** if the VPS should see the home farm too.

## What a VPS cannot do

- Boot other computers from the network, find devices on a LAN, USB.
- Virtual machines only where the provider gives KVM; the installer says which.
- **Hosting rules:** most providers shut a server down for scanning networks that are not yours. Use a VPS for pentest only against your own targets, or with a provider that allows it.
