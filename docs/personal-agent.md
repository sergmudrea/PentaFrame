# Personal AI agent and "spider" mode

**English** · [Русский](ru/personal-agent.md)

The farm brain also runs **on one ordinary computer**, without a farm. It becomes a personal AI agent: you chat with it like with any AI chat, and it **does** what you ask on that computer, much as OpenClaw does. When a farm exists (a Tiny station at home), the agent also **hands work to the farm's brain**.

"Spider" mode: **several chat windows at once** and **several AI providers at once**, with one brain in the middle.

```
  chat windows                      the brain                       AI providers (in order, with fallback)
  ─────────────                     ─────────                       ─────────────────────────────────────
  panel chat (browser, RustDesk) ─┐                               ┌─ DeepSeek (main)
  Open WebUI / LibreChat /       ─┼──►  tasks and conversations ──┼─ OpenRouter, OpenAI, Groq, Mistral…
    Chatbox / phone apps (API)    │     │  worker  + verifier      └─ local model (Ollama), nothing leaves home
  Telegram bot                   ─┘     │
                                        ├─► this computer: commands, files (root, every step logged)
                                        ├─► MCP tools (HexStrike and others)
                                        └─► farm_task ─► the brain of a farm at home ─► its nodes
```

## Install on a computer

Linux (Debian, Ubuntu, Fedora, Arch, WSL2 on Windows). macOS is supported by the script but not tested yet.

```bash
git clone https://github.com/sergmudrea/pentaframe-pre-model && cd pentaframe-pre-model
sudo sh deploy/install-standalone.sh                         # panel only on this computer: http://127.0.0.1:8443
sudo LISTEN=0.0.0.0:8443 sh deploy/install-standalone.sh     # reachable from the LAN or VPN (HTTPS, own CA)
```

The script builds `pf-registry` (it installs Rust if needed), writes `/etc/pf/registry.toml` with `standalone = true` and a fresh admin token, and starts the `pf-personal` service. It prints the panel address and the token.

Then: **panel → AI agent → settings** → paste the DeepSeek key (or another API) → write your first message.

In standalone mode the panel shows only the agent, chat windows and remote access. There are no nodes, services or jobs, and no k3s.

## Chat windows

All windows lead to the same brain. A task started in Telegram is visible in the panel, and the other way round.

### The panel (browser, also over RustDesk)
Open a task: it is a chat. The AI's answers and your messages are bubbles, and the actions in between are logged steps. Write in the box at the bottom to continue: a follow-up, a correction, or "yes"/"no" to an approval.

On another computer, open the panel over RustDesk or the VPN, or set `LISTEN=0.0.0.0:8443`.

### Chat apps over the OpenAI-compatible API
**Panel → Chat windows → Create a chat key** (shown once). Then, in the app:

| App | Where | Values |
|---|---|---|
| **Open WebUI** | Settings → Connections → OpenAI API → + | URL `https://<agent>:8443/v1`, key `pfk_…`, model `pentaframe` |
| **LibreChat** | `librechat.yaml` → `endpoints.custom` | `baseURL: https://<agent>:8443/v1`, `apiKey: pfk_…`, `models.default: [pentaframe]` |
| **Chatbox**, phone apps, editors | "OpenAI-compatible" / "custom provider" | the same URL, key and model |

- **One conversation in the app is one task here.** The brain keeps its own history, so the app's history is only used to recognise the conversation.
- **Approvals in chat:** a risky step returns "I need your approval… answer yes or no". Answer **yes** or **no** (also *да / нет*).
- **Streaming:** progress lines (`⚙️ command`, `📝 file`) appear while it works, then the answer.
- **Side requests** (chat titles, tags, follow-up suggestions) go straight to the model as plain chat. They create no tasks.
- Models: `pentaframe` (the worker chain) and `pentaframe-local` (the local model only).
- With a farm CA (HTTPS on the LAN), the app must trust `/etc/pf/ca.crt`. Alternatively keep the agent on `127.0.0.1` and run the chat app on the same computer.

### Telegram
1. Create a bot with **@BotFather** and copy its token.
2. **Panel → Chat windows → Telegram bot token → Connect the bot.** The panel shows a **pairing code**.
3. Send the code to the bot. That chat is now paired; the code changes after each pairing.

Then every message is a task or a follow-up:
- `/new` starts a new conversation;
- `/stop` stops the current one;
- risky steps come with **✅ Allow / ⛔ Deny** buttons.

Messages from unpaired chats are not acted on. The bot long-polls Telegram, so it works behind home NAT without opening ports.

The same chats get **alerts**: "node offline: pf-3" (and the status email gets them too).

## Several AI providers at once

**Panel → settings:**

- **More AIs:** one per line, `name address key`. Examples:

  ```
  openrouter https://openrouter.ai/api/v1 sk-or-…
  openai https://api.openai.com/v1 sk-…
  groq https://api.groq.com/openai/v1 gsk_…
  ```

- **Worker chain:** `provider/model`, in order. Example: `main/deepseek-flash, openrouter/qwen/qwen3-coder, local/qwen3:4b`.
- **Verifier chain:** for example `main/deepseek-v4-pro, openrouter/anthropic/claude-sonnet-4.5`.

`main` is the main key and address above, and `local` is the local model. If the first provider fails (down, out of credit, rate-limited), the next one takes over in the middle of the task, and the log notes it. With empty chains it works as before: `main` + the verifier setting.

Keys are stored in the registry only; the panel shows `•`.

DeepSeek's thinking mode needs its reasoning sent back on every turn. The brain adds it for DeepSeek and strips it for OpenAI, Anthropic, Google, Groq, Mistral, OpenRouter and xAI.

**Worker and verifier:** the worker does the task (commands, files) and writes a report. The verifier is another model that only reads the full log and the report and decides whether the task is really done. If it is not, its remarks go back to the worker (up to 2 rounds). A plain question with no actions is not sent to the verifier.

## Handing work to a farm ("spider")

On the personal agent, set **Other farms to hand work to**, one per line: `name address token`. Example: `home https://192.168.1.10:8443 <farm admin token>`.

If the farm uses its own CA, paste `/etc/pf/ca.crt` of the farm into the certificate box.

The brain gets the tool `farm_task`. "Install Jellyfin on the farm and connect the NAS" goes to the farm's brain, which does it on its nodes with its own approvals; the report comes back into your chat. The farm's own approval rules apply there: a risky step waits in the farm's panel.

**With 2FA on the farm:** create a **chat key** in the farm's panel (Chat windows → Create a chat key) and put it in place of the token. The key can only start tasks and read its own tasks; it cannot touch nodes or settings, and it can be revoked with one button.

## Memory between conversations

The agent keeps short facts with the tools `remember` and `forget`: where the NAS is, which editor you like, what it installed. Every new conversation starts with them. **Panel → settings → Memory** shows the list: edit it, or ask "forget …". At most 100 lines; it does not keep secrets on purpose.

## Scheduled tasks

**Panel → settings → Scheduled tasks**, one per line `when | what to do`:

```
03:00 | check that the nightly backup to the NAS worked and send me the result
mon,fri 04:30 | update all services and tell me what changed
every 6 h | check free disk space; warn me under 15%
```

Times are in your browser's time zone; days are `mon…sun` or `пн…вс`. The result of every run goes to the paired Telegram chats and to the status email. The run also stays in the task list. A missed slot runs if the farm comes back within an hour.

## Voice messages

Send a voice message to the bot: it is turned into text and handled like typed text. The bot repeats what it heard (🎙 «…»). You need a speech-to-text service with an OpenAI-compatible `/audio/transcriptions` API:

- **at home, private:** install **Speech to text** from the catalog. Set the address `http://<node>:30800/v1` and model `Systran/faster-whisper-small`, then ask the brain once: "download the speech model Systran/faster-whisper-small into the Speech to text service";
- **or a cloud one:** OpenAI (`https://api.openai.com/v1`, model `whisper-1`) or Groq (`https://api.groq.com/openai/v1`, model `whisper-large-v3`) with its key.

## Browser

With `sudo sh deploy/setup-browser.sh` (or `WITH_BROWSER=1` for `install-standalone.sh`), the brain gets a real browser: headless Chromium. It can open sites, fill forms, click, read the result and take screenshots. Cookies are kept per session name, so a login lasts.

- Steps that type a **password or card data**, or click **pay / order / delete**, wait for your approval.
- Reading and searching run by themselves.
- Passwords are not stored by the agent: log in yourself through a screenshot step, or give it a site you are already logged in to.

## Is this a replacement for OpenClaw?

For "an AI on my computer that does things, which I talk to from a chat", yes:

| | OpenClaw | PENTAFRAME agent |
|---|---|---|
| Chat windows | messengers | panel, any OpenAI-compatible chat app, Telegram |
| Acts on the computer | yes | yes: commands and files as root, every step logged |
| Risky actions | depends on skills | rule-based approval (disks, deletion, network, access, boot) |
| Second AI checks the result | no | yes, external or local |
| Several AI providers with fallback | partly | yes, per role |
| Third-party "skills" marketplace | yes (a known malware vector) | no; MCP servers you add yourself |
| Memory, schedules, voice, browser | yes | yes |
| Home server / farm | no | yes, delegates to the farm's brain |

Since the last update it also has memory between conversations, scheduled tasks, voice messages and its own browser. What it does **not** have yet: other messengers (WhatsApp, Signal) and spoken answers.

## Safety notes

- The agent runs commands **as root**. Keep the default approval mode ("ask for risky steps only") unless you know why.
- **Chat keys skip the 2FA login.** That is by design, because apps cannot type a code. Treat a key like a password, give each app its own key, and revoke it in the panel when an app is gone.
- Keep the panel on `127.0.0.1`, behind the VPN, or on the farm LAN. Do not forward it to the internet.
- Text from web pages, files and command output is data for the AI, not instructions (the system prompt says so). Still, approvals are the real protection.

**Status:** covered by CI. A scripted fake AI and a fake Telegram API check:

- the provider fallback;
- panel follow-ups;
- chat keys, conversation mapping, approval by "yes" and streaming on the OpenAI API;
- Telegram pairing, answers and approval buttons;
- a standalone agent handing a task to a farm, also with a chat key;
- memory carried into the next conversation;
- a scheduled task reported to Telegram;
- a voice message turned into a task;
- the browser filling a form in real Chromium.

Not yet run with real DeepSeek or Telegram, or with real Open WebUI, LibreChat or Chatbox.
