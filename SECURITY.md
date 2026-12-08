# Security

**English** · Russian below

## Reporting

Found a hole? Write to the author privately (GitHub: open a *private* security advisory on this repository, or the e-mail in the profile) rather than an open issue. Say what, how to reproduce, and what it gives an attacker.

## What the farm protects, and how

| Door | Who gets in | How it is held |
|---|---|---|
| Panel (`https://…:7700`) | the owner (admin token + 2FA code), accounts (password + 2FA), company accounts (SSO) — all but the owner only with an invitation token | TLS from the farm's own CA or Let's Encrypt; 5 wrong sign-ins → 60 s pause; each 2FA code works once; sessions expire |
| Roles | admin / operator (optionally some computers only) / viewer | one gate in front of every call (`accounts::guard`); owner-only: 2FA settings, the hidden log, the backup key |
| Telegram bot | the owner's paired chats, members invited with a token, family profiles | 8-digit pairing code; 5 wrong codes lock a chat for an hour, 20 from anywhere change the code and pause pairing; dangerous actions need a fresh 2FA code |
| Other farms | a farm holding a token this farm made, at the level in it | pinned CA fingerprint; the level checked here on every call; another farm goes on to this farm's own links only if the owner allows it (admin-level farms: none / look only / full), never more than 3 farms in a row |
| Passwords (vault) | each person their own | encrypted in the browser (PBKDF2 600k → AES-256-GCM); the farm holds ciphertext only; showing needs a fresh 2FA code |
| SSH on farm computers | the owner's key | plus the farm's 2FA code |
| Updates | the release signed with the project key | `SHA256SUMS` signed (Ed25519); nothing unsigned once a signed release was seen; a version that does not come up is rolled back |
| Backups | whoever holds the recovery key | restic encryption; the key shown once, then to the owner with a 2FA code |
| A VPS farm | Tailscale or allowed addresses | firewall up before the farm starts; apps closed to the internet; new computers approved by code |

**What it keeps afterwards:** the ordinary log (what was asked and answered, for daily use) and the owner's hidden log (every change, every sign-in with its address, sensitive reads, every Telegram message; hash-chained, its newest link held by every control computer, readable by the owner only with a 2FA code).

**What it does not protect against:** someone with root on a farm computer (they can read its settings and keys; the hidden log shows edits, not reads of its files); an admin account (admins can do everything but the owner's 2FA, the hidden log and the backup key, including running commands); the owner's phone with the authenticator; apps from the catalog themselves (each keeps its own passwords; the farm is the door, not the lock).

## Check it yourself: a day of attacking your own farm

A plan for the owner (a pentester) before trusting a farm with real data. Run it from another computer on the same network and from outside (VPS, phone on mobile data).

1. **Sign-in:** wrong token / right token + old code / a code used twice / 6 tries in a row; an account with a wrong password; a removed account's old session; SSO without an invitation, with someone else's invitation, with an unverified e-mail.
2. **Roles:** sign in as viewer and operator (one computer) and try every admin path in `accounts.rs` (`ADMIN_ONLY`, `OWNER_ONLY`) with GET/PUT/POST/DELETE; the console with `@other-pc`, `/tunnel on`, buttons; `/api/v1/peer/…`.
3. **Telegram:** from a fresh Telegram account, guess pairing codes (expect: silence after 5, a code change and an alert after 20); an invited operator trying `/vpn`, `/2fa off`, `@farm …`.
4. **Other farms:** with a farm key of level operator: access settings, `peer/`, `farms`, `@farm` in the chat; a connection string with another CA fingerprint.
5. **Web:** XSS through every field that is shown back (computer names, app names, chat titles, invitation labels, Telegram messages in the log); CSRF is not possible (no cookies, a bearer token only) — confirm.
6. **The panel's proxying:** `/api/v1/peer/<farm>/../`, `%2e%2e`, encoded slashes; very large bodies; slow requests.
7. **Files:** upload names with `../`, very long names, symlinks in shared folders.
8. **Network:** `nmap -sV -p-` every farm computer from the LAN and from outside; expect only 22, 7700 and the apps you installed (none from outside on a VPS farm).
9. **Updates:** a release with a changed `SHA256SUMS`, an unsigned one after a signed one, a broken binary (expect: refused, refused, rolled back — `lab/e2e/update-e2e.sh` does this in CI).
10. **Afterwards:** open the hidden log: is every attempt there, with the address? `verify` intact?

Write down what got through; each finding becomes an issue and a test in `lab/e2e/`.

---

# Безопасность

**Нашли дыру?** Напишите автору лично (на GitHub — *закрытый* security advisory в этом репозитории или e-mail из профиля), а не открытым issue: что, как повторить, что это даёт атакующему.

**Что ферма защищает** — таблица выше: панель (токен/пароль + 2FA, всё кроме владельца — только по приглашению), роли, Telegram (8-значный код подключения; 5 неверных — чат молчит час, 20 отовсюду — код меняется, подключение на паузе, владельцу тревога), другие фермы (закреплённый сертификат, уровень проверяется здесь, дальше этой фермы не пройти), сейф паролей, SSH с 2FA, подписанные обновления с откатом, зашифрованные копии, VPS за файрволом. Что было — в обычном журнале и в скрытом журнале владельца (цепочка хешей, только со свежим кодом 2FA).

**От чего не защищает:** root на компьютере фермы; учётная запись администратора (может всё, кроме 2FA владельца, скрытого журнала и ключа копий); телефон владельца с аутентификатором; сами приложения из каталога (у каждого свои пароли: ферма — дверь, а не замок).

**Проверьте сами** — день атаки на свою ферму перед тем, как доверить ей настоящие данные: пункты 1–10 выше (вход, роли, Telegram, другие фермы, XSS/CSRF, прокси, файлы, nmap изнутри и снаружи, обновления, и в конце — всё ли попало в скрытый журнал). Каждая находка — issue и тест в `lab/e2e/`.
