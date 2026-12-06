# orchestrator

**English** · [Русский](../docs/ru/orchestrator.md)

The orchestrator code lives in `crates/pf-registry/src/`: `orchestrator.rs` (services, jobs, devices and the brain's exec pods on top of k3s), `leader.rs` (leader election), `brain.rs` and `mcp.rs` (the farm brain). Design notes: [docs/stage3-orchestrator-panel.md](../docs/stage3-orchestrator-panel.md), [docs/stage4-control-nodes.md](../docs/stage4-control-nodes.md), [docs/brain.md](../docs/brain.md).

The service catalog is in TOML files: built-in [crates/pf-registry/catalog/builtin.toml](../crates/pf-registry/catalog/builtin.toml), your own in `/etc/pf/catalog/`.
