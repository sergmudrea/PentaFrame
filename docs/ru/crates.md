# Rust workspace

[English](../../crates/README.md) · **Русский**

| Крейт | Где работает | Что делает |
|---|---|---|
| `pf-proto` | везде | общие типы: паспорт узла, API |
| `pf-registry` | каждый главный узел | регистрация, одобрение, одноразовые токены, оркестратор, веб-панель на `:7700`, выборы лидера |
| `pf-agent` | каждый узел | паспорт железа → регистрация → токен → вступление в k3s → heartbeat; повышение до главного и обратно |

## Поток вступления

```
pf-agent                                   pf-registry
   │ POST /api/v1/nodes/register (паспорт)    │  → pending (strict) / approved (trusted)
   │ GET  /api/v1/nodes/{id}/ticket  … ждёт ← │  админ: POST /api/v1/nodes/{id}/approve
   │ ← одноразовый токен (10 мин)             │
   │ POST /api/v1/join/redeem                 │  токен сгорает
   │ ← JoinConfig: имя, адрес, роль, метки,   │
   │   k3s server+token, ключ узла            │
   │ применяет: hostname, systemd-networkd,   │
   │   /etc/rancher/k3s/config.yaml, k3s-agent│
   │ POST /api/v1/nodes/{id}/heartbeat (30 с) │  3 пропуска → offline
```

## API реестра (основное)

| Путь | Что |
|---|---|
| `POST /api/v1/login` | вход: токен + код 2FA → сессия |
| `GET /api/v1/nodes`, `/cluster`, `/leader`, `/settings` | состояние фермы |
| `POST /api/v1/nodes/{id}/approve?code=` · `retire` · `promote` · `demote` · `sleep` · `wake` · `reinstall` | действия с узлом |
| `POST /api/v1/nodes/{id}/role` `{"role":"none|worker|control"}` | роль компьютера с Windows/macOS/FreeBSD (его ВМ) |
| `POST /api/v1/nodes/{id}/usb` `{"busid","share"}` | раздать USB-устройство узла по сети |
| `GET /api/v1/brain` · `PUT .../settings` · `POST .../tasks` · `GET .../tasks/{id}` · `POST .../tasks/{id}/approve` `{"allow"}` · `.../cancel` · `POST .../tasks/{id}/message` `{"text"}` | мозг фермы: ИИ-задачи и разговоры (задачи — и по ключу для чата) |
| `PUT/GET /api/v1/brain/files/{путь}` (админ или ключ для чата) | файлы для задач мозга: загрузить исходники, список папки, скачать результат |
| `GET/POST /api/v1/chat/keys` · `DELETE .../{name}` · `GET/PUT /api/v1/telegram` · `DELETE /api/v1/telegram/chats/{id}` | окна чата: ключи для чат-приложений, бот Telegram |
| `GET /v1/models` · `POST /v1/chat/completions` (Bearer `pfk_…`) | OpenAI-совместимый API для Open WebUI, LibreChat, Chatbox и других |
| `GET /api/v1/remote` · `PUT .../endpoint` · `POST/DELETE .../peers` · `PUT .../notify` · `POST .../notify/test` | удалённый доступ: VPN-устройства, письмо |
| `PUT /api/v1/settings/approval` · `/settings/storage` | режим подключения, хранилище |
| `POST/DELETE /api/v1/devices` | внешние устройства (NAS, принтер, камера…) |
| `POST/DELETE /api/v1/custom-apps` | свои приложения |
| `GET /api/v1/apps` · `POST .../install` · `remove` · `GET .../logs` | сервисы |
| `GET/POST/DELETE /api/v1/jobs` | распределённые задачи |
| `GET /metrics` | Prometheus |
| `GET :8081/pxe/boot/{mac}` | решение загрузки по сети |

## Сборка

```bash
cargo build --release
cargo test
```

Под старые Tiny лучше собирать статический бинарник на основном компьютере:

```bash
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
```

## Проверка без железа

```bash
# терминал 1
cp deploy/registry.example.toml /tmp/reg.toml   # поправить пути и admin_token
target/release/pf-registry -c /tmp/reg.toml

# терминал 2 — агент ничего не меняет в системе, пишет файлы в ./state/dry-run
target/release/pf-agent --registry http://127.0.0.1:7700 --dry-run --state-dir ./state --once

# терминал 3 — одобрить узел
curl -H "Authorization: Bearer <admin_token>" http://127.0.0.1:7700/api/v1/nodes
curl -X POST -H "Authorization: Bearer <admin_token>" http://127.0.0.1:7700/api/v1/nodes/<id>/approve
```

Паспорт железа текущей машины: `pf-agent --passport`.
