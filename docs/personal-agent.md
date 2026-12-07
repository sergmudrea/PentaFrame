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

Linux (Debian, Ubuntu, Fedora, Arch). **On Windows** (Home too) use the one-line installer: see [windows.md](windows.md). macOS is supported by the script but not tested yet.

```bash
git clone https://github.com/sergmudrea/PentaFrame && cd PentaFrame
sudo sh deploy/install-standalone.sh                         # panel only on this computer: http://127.0.0.1:8443
sudo LISTEN=0.0.0.0:8443 sh deploy/install-standalone.sh     # reachable from the LAN or VPN (HTTPS, own CA)
```

The script builds `pf-registry` (it installs Rust if needed), writes `/etc/pf/registry.toml` with `standalone = true` and a fresh admin token, and starts the `pf-personal` service. It prints the panel address and the token.

Then: **panel → AI agent → settings** → paste the DeepSeek key (or another API) → write your first message.

In standalone mode the panel shows only the agent, chat windows and remote access. There are no nodes, services or jobs, and no k3s.

## One line for everything: where it goes

The panel's main page is the **farm console**, and the Telegram bot reads lines the same way. The colour badge under the input shows where a line will go before you press Enter.

Four kinds of line; the computer always goes first:

| You type | Goes to | Example |
|---|---|---|
| `@name command` | a Linux/Windows command on that computer (`@this` — the main one, also `@main`) | `@pc1 df -h`, `@pc1 apt install htop`, `@laptop dir C:\`, `@this df -h` |
| `@name /command` | a farm command for that computer; `@name` or `@name /help` — what it is and what works there | `@pc1 /help`, `@pc1 /install files`, `@pc1 /run htop`, `@pc1 /shell kali` |
| `/command` | the farm; a command that needs a computer goes to the main one, or to the freest working computer (memory and load) when the main one is busy | `/status`, `/apps`, `/install files`, `/sh df -h`, `/run htop` |
| plain words | the connected AI: it works out what you want and sends it to a fitting computer, minding resources and how busy they are | `install Nextcloud on /srv/cloud` |

`/install files @pc1` (the computer after the command) is not accepted: the farm answers with the right form, `@pc1 /install files`, so an `@` inside a Linux command is never taken for a computer. Also understood, for convenience: a bare Linux/Windows command (`df -h`, known by its first word) or `$ anything` goes to the main computer, like `@this`.

**Short names.** A computer's farm name is long (`pf-virtualbox-15704f`); give it a short one in the panel (Farm → ✎ next to the name) or with `/name pf-virtualbox-15704f laptop`, then write `@laptop df -h`. `/name laptop -` removes it.

Text with Cyrillic letters always goes to the AI ("ip адрес фермы?" is a question, not the `ip` program). Computer commands and farm commands work with no AI connected. In Telegram every computer command asks for a fresh 2FA code; the panel is already signed in. Windows and Mac computers take commands only when their owner allowed it ([remote-access.md](remote-access.md#6-windows-computers-of-the-farm)).

### The farm at a glance

Panel → **Farm** (at the bottom of the menu): a tile per computer with its state, load and disk, the apps running on it and its program windows (click one to open it). Click a tile and a command line for that computer opens under the tiles; for a Windows or Mac computer that does not take commands, it shows how to reach its screen instead (RustDesk ID, Remote Desktop).

### The log

Everything sent from the panel console and from Telegram is kept with its answer: when, from where (panel or which chat), where it went (farm, which computer, the AI), the reply and whether it worked (✅/❌; an AI task shows how it ended and opens with its steps). Panel buttons that change something (install an app, save settings, node buttons) are there too. Keys, tokens and 2FA codes are masked before anything is written.
- Panel: **Log** in the menu or **📜 Log** in the console; search, channel, "errors only".
- Telegram: `/log` (last 15), `/log 50 nmap` (50 lines with "nmap").
- Panel actions are written in words ("Install the app «files»", "Short name for computer …") with what was sent and, on failure, the reason from the farm.
- **TXT**, **CSV** (opens in Excel and Google Sheets) and **PDF** (print → Save as PDF) export what the filters show.
- `cd` works between console lines: the console remembers the folder on each computer.
- It is `history.jsonl` next to the farm's database; the oldest half goes past 8 MB.

## AIs: who works, who checks

Panel → Settings → **Who works**: the worker, the verifier and the fallback each pick a service and a model.
- The service list has the connected AIs and, below them, **20 cloud services** (DeepSeek, OpenAI, Anthropic, Gemini, OpenRouter, Groq, Mistral, xAI, Together, Perplexity, Qwen, Kimi, Z.ai, Fireworks, Cerebras, SambaNova, DeepInfra, NVIDIA NIM, Cohere, Novita) and **6 home servers** (Ollama, LM Studio, llama.cpp, vLLM, LocalAI, Jan). Picking one that is not connected adds it with its address filled in; only the key is left.
- The model field offers 3–5 models of that service marked fast, smart, for code, reasons, searches the web; **↻ all models** loads the service's full list with your key.
- **The farm's own AI** (the Local AI app, Ollama) offers 20 models with the memory each needs, plus GGUF models from Hugging Face (`hf.co/...`); **⬇ download into the farm** fetches the chosen one.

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

### The farm console

The panel opens on one screen for everything: type `/command` to manage the farm (the same commands as the Telegram bot: `/status`, `/apps`, `/install`, `/logs`, `/run`, `/programs`…), `$ command` to run a Linux command on the farm (`@node $ command` on a given computer), or anything else as a task for the assistant. Answers, buttons and the assistant's replies appear right there, and the program windows sit below.

### Programs in windows

Panel → **Programs** starts a program in its own window on any farm computer: a shell, nmap, a tshark capture, htop, Python or your own command. Each one runs on its own (in tmux on that computer), keeps running when you close the panel, and the farm lists every window with the computer it runs on. Click a window to watch its output and type into it (Ctrl+C, Tab, arrows). The assistant has the same abilities (`program_start`, `program_output`, `program_input`, `program_list`, `program_stop`), so "run nmap on node 1 and tshark on node 2, tell me what you see" works from any chat. In Telegram, `/programs` lists the windows and `/programs id` shows one's screen. Graphical programs (Wireshark itself) run in the Desktop app. A program can also run inside another Linux on that computer: `/shell kali` opens a Kali console, `/run kali: nmap -sV 192.168.1.1` runs one command there (also Ubuntu, Debian, Fedora, Arch, Alpine); its home folder is kept between runs.

### Telegram
1. Create a bot with **@BotFather** and copy its token.
2. **Panel → Assistant → Connect a Telegram bot.** The panel shows a **pairing code**.
3. Send the code to the bot. That chat is now paired; the code changes after each pairing.

Then every message is a task or a follow-up:
- `/new` starts a new conversation;
- `/stop` stops the current one;
- risky steps come with **✅ Allow / ⛔ Deny** buttons. **Allow** (and `/remove`) works only with two-factor sign-in turned on (Panel → Settings → Signing in): the bot asks for a fresh 6-digit code from the authenticator app every time. Without 2FA, allow it in the panel.

The "/" button in Telegram lists the commands; `/menu` shows them as buttons. Anything that is not a command goes to the assistant as a chat message.

| Command | What it does |
|---|---|
| `/status`, `/nodes`, `/tasks` | the farm, its computers (with RustDesk IDs), recent tasks |
| `/apps`, `/install name`, `/remove name` | apps: installed and available, install with a button |
| `/devices`, `/access`, `/settings` | external devices and USB; VPN, email, chats, 2FA; the assistant's settings |
| `/key sk-…` | the main DeepSeek key |
| `/ai name key [model]` | another AI: deepseek, openai, openrouter, anthropic, gemini, groq, mistral, xai, together, perplexity, qwen, kimi |
| `/ai name https://address/v1 key model` | any OpenAI-compatible API |
| `/ais`, `/delai name` | list and remove AIs |
| `/mcp name https://address [bearer=token] [noask]` | an MCP tool over HTTP |
| `/mcp name command args [KEY=value] [noask]` | an MCP tool as a program |
| `/mcps`, `/delmcp name` | list and remove MCP tools |

A message with a key is deleted from the chat right after it is saved, and keys are shown masked.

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

## Tools: MCP servers (Canva, ElevenLabs, GitHub and others)

MCP is the common way to give an AI tools. Add servers in **panel → settings → MCP tools**, one per line:

```
canva npx -y mcp-remote https://mcp.canva.com/mcp
elevenlabs uvx elevenlabs-mcp ELEVENLABS_API_KEY=sk_... ELEVENLABS_MCP_BASE_PATH=/var/lib/pf-brain
github https://api.githubcopilot.com/mcp/ bearer=ghp_...
files npx -y @modelcontextprotocol/server-filesystem /home/me/Documents
```

- **A command** (`npx …`, `uvx …`, any program) starts a local server. `NAME=value` words become its environment, typically API keys.
- **An address** (`https://…`) connects to a remote server over Streamable HTTP. `bearer=…` or `Header=value` words become headers.
- **Sign-in through a browser (OAuth), as Canva does:** run it through `npx -y mcp-remote <address>`. The first call opens the browser on this computer to sign in, and the sign-in is remembered after that.
- Every tool call waits for your **Allow** unless the line ends with `noask`.
- Keys and tokens are stored in the registry only and shown as `•`.
- `npx` and `uvx` come from `sudo sh deploy/setup-toolbox.sh` (Node.js and uv).
- **OpenAI** is not an MCP server: add it as an AI provider (worker or verifier chain), see above.

## Documents, OCR, sound and video

The agent knows a toolbox and installs what a task needs. `sudo sh deploy/setup-toolbox.sh` installs it all up front.

| Task | Tools |
|---|---|
| OCR, searchable PDF | tesseract (Russian and English), ocrmypdf |
| PDF: text, pages, merge, split | poppler-utils, qpdf, pypdf |
| Word, Excel, PowerPoint: read, edit, create, convert | python-docx, openpyxl, python-pptx, LibreOffice headless, pandoc |
| Images | ImageMagick |
| Sound and video: cut, join, convert, subtitles, extract audio | ffmpeg, sox; speech to text through the **Speech to text** service |

Examples:
- "Make /home/me/scan.pdf searchable and pull out the table on page 3 into Excel."
- "In report.docx replace the company name everywhere, add a chapter from notes.md, save as report-v2.docx and PDF."
- "Cut the first 30 seconds from video.mp4, add subtitles from speech, compress to 1080p."

## Files: heavy work on the farm

The personal agent decides where to work. Light work runs on your computer. Heavy work goes to the farm with the files: `farm_task` with `send`.

1. Your agent uploads the files to the farm (`PUT /api/v1/brain/files/…`, your key's own folder).
2. The farm's brain gets the task with the folder of the inputs. It runs the work on the right node (a GPU for video, many threads for batches) and writes results to `out/`.
3. Your agent downloads `out/` to `/var/lib/pf-registry/brain-files/from-<farm>/<job>/` on your computer and tells you the paths.

Say it plainly, for example: "re-encode these 20 videos to H.265 on the farm, return them here". Big files stream through without being held in memory.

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
- the browser filling a form in real Chromium;
- a remote MCP server over HTTP with a token (kept, hidden, called);
- files sent to a farm with a task and the results downloaded back (5 MB check).

Not yet run with real DeepSeek or Telegram, or with real Open WebUI, LibreChat or Chatbox.
