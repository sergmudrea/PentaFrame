# Architecture

**English** · [Русский](ru/architecture.md)

```
                    home router ── internet (VPN in: UDP 51820)
                          │
            ┌─────────────┴──────────────┐
            │  control node(s)            │  pf-registry: panel, API, orchestrator, brain,
            │  e.g. Lenovo M600 Tiny      │    leader election, network-boot decisions
            │                             │  k3s server (embedded etcd) · dnsmasq · nginx
            └─────────────┬──────────────┘  WireGuard VPN · NAT for the farm subnet
                          │ station switch = the farm "bus" (10.77.0.0/24)
      ┌──────────────┬────┴─────────┬──────────────┬────────────────┐
  ┌───┴───┐      ┌───┴───┐      ┌───┴────┐     ┌───┴─────┐      ┌───┴────┐
  │ Tiny  │      │ Tiny  │      │ Linux  │     │ Windows │      │  NAS / │
  │ node  │      │ node  │      │  PC    │     │ /Mac PC │      │printer │
  │pf-agent      │pf-agent      │pf-agent│     │ plugin  │      │external│
  │k3s agent     │k3s agent     │k3s     │     │ + VM node      │ device │
  └───────┘      └───────┘      └────────┘     └─────────┘      └────────┘
```

## Pieces

| Piece | Runs on | Role |
|---|---|---|
| `pf-agent` | every node | hardware passport → join → heartbeat; promote/demote, sleep, reboot; USB sharing; on Windows/macOS/FreeBSD: runs the farm VM |
| `pf-registry` | every control node | node registry, leader election, orchestrator, panel (`:7700`), network-boot decisions (`:8081`), remote access, farm brain |
| k3s | every node | Kubernetes: runs containers, moves them off failed nodes |
| `pxe/` | control node | DHCP/TFTP (dnsmasq), Debian 13 image, disk installer |
| `pf-brain-exec` | every Linux node (DaemonSet) | the brain's hands on that node |

## A node's life

1. It powers on and boots over the network from the control node.
2. A new machine installs Debian to its disk; a known one boots from disk.
3. The agent sends its passport (CPU, RAM, disks, NICs, identity key).
4. Trusted mode: approved at once. Strict mode: approved in the panel with the code from the node's screen.
5. It redeems a one-time signed ticket and gets its name, labels, k3s token and node key.
6. It joins k3s and sends heartbeats; the registry answers with directives (promote, demote, power off, reboot, start/stop the VM, USB shares).
7. Three missed heartbeats → offline; its work moves elsewhere.

## Decisions

- **Debian 13** on every node; plug-and-play in the Linux udev style: event → rule → action ([stage2-autojoin.md](stage2-autojoin.md)).
- **k3s** as the scheduler (embedded etcd); the farm orchestrator only decides *what* runs and *where it may* ([stage3-orchestrator-panel.md](stage3-orchestrator-panel.md)).
- **No single head**: any node can be promoted; leader election on a Lease ([stage4-control-nodes.md](stage4-control-nodes.md)).
- **Rust** for agent and registry: one static binary each, little RAM, memory safety for network services.
- **Other OSes** through a VM, because k3s needs Linux ([other-os.md](other-os.md)).
