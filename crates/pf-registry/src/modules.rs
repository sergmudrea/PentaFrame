//! The farm's core and its modules. The core (computers, shared compute, console, settings,
//! log) is always on; everything else is a module the owner switches on in Options → Modules.
//! A module that is off leaves the menu, and its API and commands answer "the module is off".
//! Farms that existed before keep every module on; a fresh install may start with the core.

use crate::*;
use serde::Deserialize;

/// (key, Russian name, English name, what it gives).
pub const MODULES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "apps",
        "Приложения",
        "Apps",
        "Каталог в один клик (файлы, медиа, локальный ИИ, мониторинг…) и передача файлов по ссылке",
        "One-click catalog (files, media, local AI, monitoring…) and file sharing by link",
    ),
    (
        "ai",
        "ИИ-админ",
        "AI admin",
        "Чаты с ИИ, ИИ в консоли («просто скажи»), API для чат-приложений",
        "AI chats, the AI in the console (\"just say it\"), the API for chat apps",
    ),
    ("pentest", "Пентест", "Pentest", "Консоли Kali/Parrot, виртуальные машины, USB по сети", "Kali/Parrot consoles, virtual machines, USB over the network"),
    (
        "remote",
        "Доступ снаружи",
        "Remote access",
        "WireGuard, туннель, VLESS, внешний VPN, RustDesk, письмо «ферма в сети»",
        "WireGuard, tunnel, VLESS, outside VPN, RustDesk, the \"farm is online\" email",
    ),
    (
        "team",
        "Команда и приглашения",
        "Team and invitations",
        "Приглашения по токену, вход через Google/Microsoft/Keycloak для команды",
        "Invitation tokens, sign-in with Google/Microsoft/Keycloak for a team",
    ),
    ("family", "Семья", "Family", "Страница /me для каждого дома с PIN", "A /me page for everyone at home, with a PIN"),
    ("vault", "Пароли", "Passwords", "Менеджер паролей, шифрованный в браузере", "A password manager encrypted in the browser"),
    ("farms", "Несколько ферм", "Several farms", "Другие фермы в этой панели, старшая и младшая", "Other farms in this panel, senior and junior"),
    (
        "devices",
        "Устройства",
        "Devices",
        "Микро-агенты, связи без сетевой карты, IoT и OT, поиск устройств в сети",
        "Micro-agents, links without a network card, IoT and OT, finding devices on the network",
    ),
    ("telegram", "Telegram", "Telegram", "Бот фермы в Telegram", "The farm's Telegram bot"),
    (
        "engines",
        "Движки ИИ",
        "AI engines",
        "llama.cpp на компьютерах фермы, один адрес /v1 в формате OpenAI",
        "llama.cpp on the farm's computers, one OpenAI-style /v1 address",
    ),
    (
        "desk",
        "Рабочий стол",
        "Desk",
        "Одна мышь и клавиатура на компьютеры фермы, телефон как пульт, экран узла в браузере, файлы и терминал между узлами",
        "One mouse and keyboard for the farm's computers, a phone as the remote, a computer's screen in the browser, files and a terminal between computers",
    ),
    (
        "planner",
        "Планировщик задач",
        "Task planner",
        "/do: задача словами или структурой — ферма сама выбирает способ (пул, /split, один компьютер, движки), показывает план и запускает после подтверждения",
        "/do: a task in words or as a structure; the farm picks the way (pool, /split, one computer, engines), shows the plan and starts it once confirmed",
    ),
];

/// Modules that stay off until the owner switches them on, on old farms too.
pub const OFF_BY_DEFAULT: &[&str] = &["desk", "planner"];

/// The modules a fresh install starts with when it asks for the simple start.
pub const SIMPLE: &[&str] = &["apps"];

pub fn known(m: &str) -> bool {
    MODULES.iter().any(|x| x.0 == m)
}

/// A module is on unless the owner switched it off (old farms: all on), except the ones that
/// start off.
pub fn on(st: &AppState, m: &str) -> bool {
    st.settings.read().unwrap().modules.get(m).copied().unwrap_or(!OFF_BY_DEFAULT.contains(&m))
}

/// A fresh farm: only the core and the simple modules.
pub fn simple_start(s: &mut settings::Settings) {
    for (k, ..) in MODULES {
        s.modules.insert(k.to_string(), SIMPLE.contains(k));
    }
}

/// Which module an API path belongs to (None: the core).
pub fn of_path(p: &str) -> Option<&'static str> {
    let p = p.strip_prefix("/api/v1/").unwrap_or(p);
    let first = p.split('/').next().unwrap_or("");
    Some(match first {
        "apps" | "custom-apps" | "shares" => "apps",
        "brain" | "chat" | "chats" => "ai",
        "vms" => "pentest",
        "remote" | "vpn" | "tunnel" | "entry" => "remote",
        "sso" | "sso-config" | "invites" => "team",
        "family" | "me" => "family",
        "vault" => "vault",
        "farms" | "farms-name" | "farm-guests" | "peer" | "farm-relation" | "farm-link" => "farms",
        "micro" | "links" | "ot" | "found" | "serial" => "devices",
        "telegram" => "telegram",
        "engines" => "engines",
        "desk" => "desk",
        "plan" => "planner",
        _ => return None,
    })
}

/// Which module a console / Telegram command belongs to.
pub fn of_command(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "install" | "uninstall" | "apps" | "app" | "share" | "shares" => "apps",
        "new" | "chats" | "ask" => "ai",
        "vm" | "vms" | "kali" | "parrot" | "usb" => "pentest",
        "vpn" | "tunnel" | "entry" | "vless" | "remote" | "wg" => "remote",
        "family" => "family",
        "engines" | "engine" => "engines",
        "do" => "planner",
        "invites" | "invite" => "team",
        "chat" => "ai",
        "devices" | "serial" => "devices",
        "farms" | "farm-name" => "farms",
        "micro" | "links" | "link" | "ot" | "discover" | "found" => "devices",
        _ => return None,
    })
}

fn names(m: &str, ru: bool) -> String {
    MODULES.iter().find(|x| x.0 == m).map(|x| if ru { x.1 } else { x.2 }).unwrap_or(m).to_string()
}

pub fn off_text(m: &str, ru: bool) -> String {
    if ru {
        format!("⛔ Модуль «{}» выключен. Включить: Опции → Модули или /module {m} on", names(m, true))
    } else {
        format!("⛔ The \"{}\" module is off. Switch it on: Options → Modules or /module {m} on", names(m, false))
    }
}

/// Everything under a module that is off answers 404 with how to switch it on.
pub async fn guard(axum::extract::State(st): axum::extract::State<Shared>, req: Request, next: axum::middleware::Next) -> axum::response::Response {
    let path = req.uri().path();
    let m = if path == "/me" || path.starts_with("/me/") { Some("family") } else { of_path(path) };
    if let Some(m) = m {
        if !on(&st, m) {
            return err(StatusCode::NOT_FOUND, &off_text(m, false)).into_response();
        }
    }
    next.run(req).await
}

pub async fn api_get(State(st): State<Shared>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    require_admin(&st, &headers)?;
    let s = st.settings.read().unwrap().clone();
    let list: Vec<_> = MODULES
        .iter()
        .map(|(k, ru, en, dru, den)| serde_json::json!({ "key": k, "ru": ru, "en": en, "about_ru": dru, "about_en": den, "on": s.modules.get(*k).copied().unwrap_or(true) }))
        .collect();
    Ok(Json(
        serde_json::json!({ "core_ru": "Компьютеры фермы, общая мощность (пул и /split), консоль, настройки, журнал", "core_en": "The farm's computers, shared compute (pool and /split), console, settings, log", "modules": list }),
    ))
}

#[derive(Deserialize)]
pub struct SetReq {
    /// A module and its state, or `all` to switch every module.
    #[serde(default)]
    module: String,
    on: bool,
}

pub fn set(st: &AppState, module: &str, v: bool) -> Result<(), String> {
    let mut s = st.settings.read().unwrap().clone();
    if module == "all" {
        for (k, ..) in MODULES {
            s.modules.insert(k.to_string(), v);
        }
    } else if known(module) {
        s.modules.insert(module.to_string(), v);
    } else {
        return Err(format!("no module {module}: {}", MODULES.iter().map(|m| m.0).collect::<Vec<_>>().join(", ")));
    }
    st.save_settings(s).map_err(|e| e.to_string())?;
    tracing::warn!(module, on = v, "farm module switched");
    Ok(())
}

pub async fn api_set(State(st): State<Shared>, headers: HeaderMap, Json(r): Json<SetReq>) -> Result<StatusCode, AppError> {
    require_admin(&st, &headers)?;
    set(&st, r.module.trim(), r.on).map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    Ok(StatusCode::NO_CONTENT)
}

/// /modules and /module NAME on|off.
pub fn command(st: &AppState, cmd: &str, args: &[&str], ru: bool) -> String {
    if cmd == "module" {
        let v = match args.get(1).map(|x| x.to_lowercase()).as_deref() {
            Some("on") | Some("вкл") => true,
            Some("off") | Some("выкл") => false,
            _ => {
                return if ru {
                    "Пример: /module pentest on (список — /modules)".into()
                } else {
                    "Example: /module pentest on (the list: /modules)".into()
                }
            }
        };
        let m = args[0].to_lowercase();
        return match set(st, &m, v) {
            Ok(()) => format!(
                "{} {}",
                if v { "✅" } else { "⚪" },
                if m == "all" {
                    if ru {
                        "все модули".to_string()
                    } else {
                        "every module".to_string()
                    }
                } else {
                    names(&m, ru)
                }
            ),
            Err(e) => format!("⚠️ {e}"),
        };
    }
    let mut out = vec![if ru {
        "🧩 Ядро (всегда): компьютеры, общая мощность, консоль, настройки, журнал.\nМодули (/module имя on|off):".to_string()
    } else {
        "🧩 The core (always): computers, shared compute, console, settings, log.\nModules (/module name on|off):".to_string()
    }];
    for (k, r, e, dr, de) in MODULES {
        out.push(format!("{} {} — {k}: {}", if on(st, k) { "✅" } else { "⚪" }, if ru { r } else { e }, if ru { dr } else { de }));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_commands() {
        assert_eq!(of_path("/api/v1/vault/items"), Some("vault"));
        assert_eq!(of_path("/api/v1/brain/tasks"), Some("ai"));
        assert_eq!(of_path("/api/v1/nodes"), None);
        assert_eq!(of_path("/api/v1/pool"), None);
        assert_eq!(of_path("/api/v1/farm-summary"), None, "another farm still reads this one's summary");
        assert_eq!(of_command("install"), Some("apps"));
        assert_eq!(of_command("split"), None);
        assert!(MODULES.iter().all(|m| known(m.0)));
    }
}
