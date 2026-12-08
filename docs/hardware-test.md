# The hardware pass before 1.0

**English** · [Русский](ru/hardware-test.md)

Everything below is already checked in CI on emulators. This pass checks what an emulator cannot: network cards, BIOS, clocks, a provider's NAT, phones, real VPSes. A passed step is an `[x]` in [CHECKLIST.md](../CHECKLIST.md); a failure is an issue with what was seen (a screenshot, `pf /log 20`, `journalctl -u pf-registry -n 100`).

**You need:** a Lenovo M600 (the main computer), 1–2 Tiny PCs on a cable with network boot on, a Windows laptop, a phone with Telegram and v2rayNG/Hiddify, a switch, a NAS or USB disk, one VPS (Debian/Ubuntu, 2 GB+). About a day. Keep the order: each block builds on the one before.

1. **Main computer:** `bootstrap-control.sh`; the farm's certificate on laptop and phone; sign in with 2FA, the same code twice is refused; reboot without internet (clock fixed over HTTPS); `pf-registry --reset-2fa` alerts.
2. **Other computers:** Tiny PC by network boot, approved by its code; pull a cable (offline alert, apps move); a Linux laptop with one command, Windows by plugin; autosleep and Wake-on-LAN; SSH asks for the farm's 2FA code.
3. **Apps and devices:** Files, Media, Cameras, AdGuard, Uptime Kuma; device discovery; a USB camera in camera view; RustDesk from laptop and phone; fill a disk to 91% and 97% (alerts); a crashing app (alert).
4. **AI and chats:** a real DeepSeek key, a task with an approval; `/chats`, buttons, `/chat 2`; a panel chat continued in Telegram; MCP and Open WebUI; a voice message.
5. **From outside:** Tailscale tunnel from mobile data; the VPN entrance QR (UDP 51830); the VLESS entrance through a VPS (and a two-VPS chain); outside VPN for Kali only (`curl ifconfig.me`); "farm online" mail; Let's Encrypt on your domain.
6. **People:** an operator invited for one computer; a view-only Telegram member; family /me on real phones; SSO with and without an invitation; the vault with 2FA.
7. **Farms and a VPS:** `install-vps.sh` (only SSH visible from outside); the VPS as an island at home; `@vps …` in the chat; both ways view-only; disconnect.
8. **What saves you later:** backups to a NAS or over SFTP (keep the recovery key); back up now, `/backup`; break a file and restore the app; open the copies with plain restic from the laptop; the hidden log with every attempt; the signing key as the `PF_SIGN_KEY` secret and a `signature: good` update.
9. **Self-pentest:** [SECURITY.md](../SECURITY.md#check-it-yourself-a-day-of-attacking-your-own-farm); afterwards every attempt is in the hidden log.

All passed, or every failure fixed with a test → `1.0.0` instead of `1.0.0-rc` in `Cargo.toml`, and the next green CI publishes **PENTAFRAME 1.0**.
