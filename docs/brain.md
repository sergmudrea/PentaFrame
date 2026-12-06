# Farm brain: an AI that does tasks

**English** · [Русский](ru/brain.md)

Write a task in the panel in plain words and the AI carries it out on the farm: installs programs, writes scripts and files, checks its own work. A second AI checks the result.

```
you: "Install Nextcloud with data in /srv/cloud"
        │
        ▼
 worker: DeepSeek (deepseek-flash) ── commands ──► control node or any Linux node (root, logged)
        │                             risky ones ─► wait for your "Allow" in the panel
        ▼
 verifier: DeepSeek Pro, or the farm's local AI
        │  rejected → the worker fixes it (up to 2 rounds)
        ▼
 done: summary in the panel, every step with its command output
```

## Why our own, not OpenClaw or HexStrike

- **OpenClaw** is a personal assistant for messengers, not a server task orchestrator. It has a long record of vulnerabilities and malicious "skills", so it should not get root on a control node.
- **HexStrike** is a set of pentest tools for an AI (an MCP server), not a brain. The brain can use it as a tool — see [External tools](#external-tools-mcp-hexstrike-and-others) below.
- **The farm brain** knows the farm, works from the 2FA-protected panel, keeps the API key inside the registry only, and logs every step.

## Settings

**Panel → Farm brain → Brain settings:**

| Field | Default | What it is |
|---|---|---|
| API key | — | a DeepSeek key from platform.deepseek.com; never shown in the panel |
| API address | `https://api.deepseek.com` | any OpenAI-compatible API (DeepSeek, OpenRouter, your own) |
| Worker model | `deepseek-flash` | cheap and fast, supports tool calls |
| Verifier | external AI | `deepseek-v4-pro`, **the farm's local AI**, or no verification |
| Local AI | `http://127.0.0.1:31434/v1`, `qwen3:4b` | the **Local AI** service (Ollama) from the catalog |
| Local AI only | no | the local model does everything; nothing leaves home (slower and weaker) |
| Step approval | ask for risky steps only | or "ask for everything", or "never ask" |
| More AIs | — | extra OpenAI-compatible providers, one per line: `name address key` |
| Worker / verifier chain | — | `provider/model` in order, e.g. `main/deepseek-flash, openrouter/qwen/qwen3-coder`; the next one takes over if one fails |
| Other farms | — | farms this brain can hand tasks to (`farm_task`), one per line: `name address token` (or a chat key of that farm) |
| Scheduled tasks | — | `when \| what to do`: `03:00`, `mon,fri 04:30`, `every 6 h`; results go to Telegram and email |
| Memory | — | facts the brain keeps between conversations (it adds them itself with `remember`) |
| Speech to text | — | for Telegram voice messages: the **Speech to text** service or OpenAI/Groq |

Chat with the brain from the panel (every task is a conversation), from Open WebUI / LibreChat / Chatbox over the OpenAI-compatible API, or from Telegram — see [personal-agent.md](personal-agent.md). The same page explains running the brain on one ordinary computer.

The local verifier needs a model: install **Local AI** and give the brain the task "pull the qwen3:4b model into Ollama". On a Tiny with an i5, 3–4B models are usable; bigger ones are very slow.

## What counts as risky

These steps wait for **Allow** (default mode):

- **Disks:** mkfs, dd, partitioning, cryptsetup.
- **Mass deletion:** `rm -rf` of absolute paths.
- **Power:** reboot, shutdown.
- **Network and firewall:** ip, nft, iptables, WireGuard.
- **Access:** users, passwords, sudo, SSH keys.
- **The farm's core:** k3s, registry, agent, `/etc/pf` — reading too, it holds tokens.
- **Boot:** fstab, grub, `/boot`.
- **Stopping essential services.**

Everything else (apt, docker, downloads, your own folders and services) runs by itself. **Deny** does not break the task: the AI is told and looks for another way.

## Where it runs

- **By default on the control node,** as root. Each command is its own `systemd-run` unit, working directory `/var/lib/pf-brain`, 15 minutes per command; output is in the panel and in `journalctl`.
- **On any Linux node of the farm.** The AI gets the node list (name, role, threads, memory) and picks where to work: heavy work on a strong node, storage on a node with disks. The command goes through the `pf-brain-exec` system pod on that node (`nsenter` into the node's system, root). The step log shows `[node-name]`.
- **Windows, macOS and FreeBSD computers** take no commands themselves; work goes to their VM node.

## External tools (MCP): HexStrike and others

The brain connects to any MCP server and gets two tools: "list a server's tools" and "call a tool". The tool list is not sent with every request, which saves tokens. To connect HexStrike (150+ pentest tools):

1. **HexStrike service:** `cp deploy/catalog/hexstrike.toml /etc/pf/catalog/`, then **Install** in the panel.
2. **MCP client on the control node:** `sudo sh deploy/setup-hexstrike-mcp.sh`.
3. **Connect it to the brain:** add the printed `[[brain.mcp]]` block to `/etc/pf/registry.toml` and restart `pf-registry`.

By default **every external tool call waits for Allow** (`approve = true`), except in "never ask" mode. For attack tools that is right: you see the target and the tool before anything runs. Only your own lab, or an engagement you have a contract for.

Example: "Scan the lab stand 10.77.0.50 (my OpenPLC), find open services, check Modbus, write a report to /srv/reports/stand.md".

## What it costs

A task like "install and configure a service" usually takes 10–30 steps: tens to hundreds of thousands of tokens, a few cents with `deepseek-flash`. The panel shows the token count of every task. DeepSeek prices change — see api-docs.deepseek.com.

## Example tasks

- "Install Nextcloud in Docker, data in /srv/cloud, port 8443, check that it opens."
- "Merge the PDFs in /srv/reports into one docx report: contents, findings for each file."
- "Set up a daily backup of /srv to the NAS nas.pf-ext at 3 am, check the first run."
- "Install OpenPLC and a Modbus simulator for the lab, tell me how to connect."
- "Pull the qwen3:4b model into Ollama and check that it answers."
- "On the strongest node, re-encode the videos in /srv/media/raw to H.265."

**Status:** covered by CI tests. With a simulated AI: steps, approval, denial, verifier rejection and fix, hidden key, an MCP tool call, work on another node. On real k3s: a command on a node as root through `pf-brain-exec`. Not yet run with the real DeepSeek or HexStrike.
