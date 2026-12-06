# Design notes, stage 4: any computer can become a control node

**English** · [Русский](ru/stage4-control-nodes.md)

**Goal:** the farm has no single irreplaceable "head". Any node becomes a control node with one button in the panel. With several control nodes, if one goes down the others keep making decisions.

## What a control node runs

| Component | What it is |
|---|---|
| **k3s server** with embedded etcd | cluster management; the database is replicated to every control node |
| **pf-registry** | node registry, orchestrator, panel; every control node has its own replica |

Every node already has `pf-agent`, `pf-registry` and both k3s modes. The "control node plugin" is not a separate install but a role switch the agent performs itself.

## How a node becomes a control node

```
Panel: "Make control"
   │
   ▼
pf-registry (leader) records: this node should be control
   │  in the reply to its next heartbeat (≤30 s)
   ▼
pf-agent on the node:
   1. k3s config → server mode, joining the existing control nodes
   2. k3s-agent off, k3s server on, waits until ready (up to 3 min)
   3. fetches the shared registry config from the cluster (secret pf-registry-config)
   4. writes its own id and address, starts pf-registry
   5. reports in its heartbeat: "I am control"
   ▼
Panel: "control" badge
```

Stepping down runs in reverse: the node leaves etcd, pf-registry and k3s server stop, the local database copy is removed, and the node rejoins as a worker.

Guards: the last control node cannot step down until another is promoted. Only an active node with 2+ GB RAM can be promoted.

## Leader election

There are several registry replicas, but at any moment one decides — the **leader**.

- Leadership is a Kubernetes `Lease` (in the same replicated etcd).
- Every 5 seconds each replica tries to update it. The update carries the version the replica read, so two replicas **cannot** both win: the second gets a conflict.
- The leader renews the lease. If it is silent for more than 15 seconds, another replica takes over.
- Followers transparently forward every request to the leader and return its answer, so the panel and API work on any control node. A redirect would not do: browsers and HTTP clients drop the Authorization header when redirected to another host.
- The agent knows all control node addresses (they come with every heartbeat reply) and switches to the next one if one is down.

## Keeping the data

- About every 10 seconds the leader saves the node table and settings to the `pf-registry-state` secret in the cluster (etcd, on all control nodes).
- A replica that becomes leader first restores the table from there, then starts answering.
- One-time tickets are not copied: they live 10 minutes, and a node simply asks for a new one.

What can be lost: changes from the last ~10 seconds before the leader died (e.g. a just-approved node may need approving again).

## How many control nodes

etcd decides by majority:

| Control nodes | Survives the loss of | Comment |
|---|---|---|
| 1 | 0 | simple, but one head |
| 2 | 0 | **worse than one**: if either fails, the other has no majority |
| 3 | 1 | recommended minimum |
| 5 | 2 | for big farms |

The panel warns with 2 control nodes, or with 1 on a farm of 3+ machines.

## The first control node

```bash
sudo sh deploy/bootstrap-control.sh 192.168.1.10 [VIP] [IFACE]
```

It starts k3s server with a fresh etcd, creates the registry config with the admin token, CA and TOTP secret, optionally a floating address (kube-vip), and starts pf-registry and the agent marked "already control". Other machines join over the network, and any of them can then be promoted from the panel.

## Tested

Election, forwarding, joining, services, jobs and leader failover are tested on a real k3s in GitHub Actions ([lab/e2e/k3s-e2e.sh](../lab/e2e/k3s-e2e.sh)).
