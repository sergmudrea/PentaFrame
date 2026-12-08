# Contributing to PENTAFRAME

Thank you for looking. PENTAFRAME turns any old computer into part of a home lab: a pentest farm, a NAS, cameras, an AI admin and a family hub. It is written in Rust (`crates/`), the panel is one HTML file (`crates/pf-registry/src/panel.html`), the app catalog is TOML (`crates/pf-registry/catalog/builtin.toml`).

## Getting started

```bash
git clone https://github.com/sergmudrea/PentaFrame && cd PentaFrame
cargo build
cargo test --workspace
B=target/debug bash lab/e2e/spider-e2e.sh     # the main end-to-end test, no root needed
```

Before every push: `sh lab/quick-check.sh` (about a minute: formatting, lint, unit tests, the panel's scripts, language lists).

The other `lab/e2e/*.sh` scripts need root, k3s or KVM. CI runs only what a change touches: Rust code → tests and e2e; `pxe/`, `deploy/` → the node image, the VM, the VPS install; the agent → the Windows/macOS/FreeBSD plugins; docs → nothing. The release keeps the files that were not rebuilt.

## Before a pull request

1. `cargo fmt --all` and `cargo clippy --workspace -- -D warnings`.
2. `cargo test --workspace` and `B=target/debug bash lab/e2e/spider-e2e.sh`.
3. If you changed texts in the panel, Telegram or the console: `python3 lab/lang/extract.py`, then `cargo run -q -p pf-registry -- --lang-template > lang/TEMPLATE.json` (a debug build).
4. A new feature comes with a test (unit test in the module, or a step in an e2e script) and a line in `docs/reference.md` (and `docs/ru/reference.md`).

## Rules the code keeps

- **Security first.** Anything risky asks for the owner's 2FA code; secrets are never logged or shown back; access is checked in one place (`accounts::guard`), not per handler. Do not weaken this.
- **Every automatic action has a switch** in Options.
- **Plain words** in the interface: say what happens, not how it is built. Russian and English for every text.
- **Scripts** run as root on farm computers: quote every variable that comes from a user, validate it in Rust first.

## Good first issues

- **A language pack**: translate `lang/TEMPLATE.json` into your language (see `lang/README.md`).
- **A catalog app**: add a self-hosted service to `catalog/builtin.toml` (Nextcloud, Immich, Home Assistant, Vaultwarden, Paperless-ngx…) with a sensible port, memory and data path.
- **A training target**: more deliberately vulnerable labs (WebGoat, bWAPP, Metasploitable via `/vm`) with a clear "never expose it" note.
- **A VM image**: Parrot or Alpine in `vm.rs` (`IMAGES` and the `case` in `VM_UP`).
- **An MCP tool preset** for the farm's AI.
- **Docs**: a how-to with screenshots for one feature (VLESS entrance, family page, invitations).
- **Tests**: a missing e2e step for a feature you use.

## Talking

Issues and Discussions on GitHub. Security problems: please write privately to the maintainer first (see the profile), not in a public issue.
