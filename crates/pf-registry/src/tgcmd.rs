//! Telegram commands: the same settings and actions as the panel, from the chat.
//! The menu (setMyCommands) shows them under the "/" button in Telegram.

use crate::*;

/// (command, Russian, English) — the menu Telegram shows.
pub const MENU: &[(&str, &str, &str)] = &[
    ("menu", "Меню с кнопками", "Menu with buttons"),
    ("status", "Состояние фермы", "Farm status"),
    ("nodes", "Компьютеры фермы", "The farm's computers"),
    ("tasks", "Последние задачи", "Recent tasks"),
    ("log", "Журнал: что отправлено и что ответили", "Log: what was sent and the answers"),
    ("translate", "Перевести ферму на другой язык силами ИИ: /translate es", "Translate the farm into another language with the AI: /translate es"),
    ("split", "Разделить большую задачу по всем компьютерам: /split команда", "Split a big job over every computer: /split command"),
    ("jobs", "Вычисления: ход по частям", "Computations: progress by parts"),
    ("found", "Новые устройства в сети фермы: камеры, NAS, принтеры", "New devices on the farm network: cameras, NAS, printers"),
    ("discover", "Поиск устройств в сети: вкл. только для своей сети", "Finding devices: on only for your own network"),
    ("version", "Версия фермы, компьютеров и последняя на GitHub", "Versions: the farm, its computers, the latest on GitHub"),
    ("vm", "Виртуальная машина на компьютере: @pc /vm kali", "A virtual machine on a computer: @pc /vm kali"),
    ("tunnel", "Доступ из любой сети: Tailscale", "Reach the farm from anywhere: Tailscale"),
    ("entry", "Вход в ферму через свой VPS (VLESS): ссылки устройств", "The way in through your VPS (VLESS): device links"),
    ("options", "Вся автоматика фермы: что включено, что выключено", "All the farm's automation: what is on and off"),
    ("modules", "Модули: включить и выключить части фермы", "Modules: switch parts of the farm on and off"),
    ("engines", "Движки ИИ: модели на компьютерах, адрес /v1, задания", "AI engines: models on the computers, the /v1 address, jobs"),
    ("farms", "Подключённые фермы", "Connected farms"),
    ("invites", "Приглашения: список и новое", "Invitations: the list and a new one"),
    ("chats", "Чаты с ИИ: список и возврат к любому", "AI chats: the list, back to any"),
    ("pool", "Общий пул: мощность и задачи", "The common pool: power and jobs"),
    ("vpn", "Внешний VPN: вся ферма или только Kali/Parrot", "Outside VPN: the whole farm or only Kali/Parrot"),
    ("ssh2fa", "SSH с кодом 2FA на компьютерах фермы", "SSH with a 2FA code on farm computers"),
    ("name", "Короткое имя компьютеру: /name длинное короткое", "A short name for a computer: /name long short"),
    ("programs", "Программы в окнах на компьютерах фермы", "Programs in windows on the farm's computers"),
    ("run", "Запустить программу в окне: /run команда", "Start a program in a window: /run command"),
    ("logs", "Логи приложения или окна: /logs имя", "Logs of an app or window: /logs name"),
    ("shell", "Консоль Kali, Ubuntu, Fedora…: /shell kali", "A Kali, Ubuntu, Fedora… console: /shell kali"),
    ("recorder", "Видеорегистратор: камеры, место, режим", "Camera recorder: cameras, space, mode"),
    ("usb", "Флешки и USB-диски: подключить, отключить", "Flash drives and USB disks: mount, let go"),
    ("serial", "Консоль устройства через USB-serial: /serial ttyUSB0 115200", "A device's console through USB-serial: /serial ttyUSB0 115200"),
    ("ipmi", "Серверы с IPMI: питание, датчики, консоль", "IPMI servers: power, sensors, console"),
    ("gpu", "Видеокарты: память, кто занял, закрепить карту за приложением", "Graphics cards: memory, who holds it, pin a card to an app"),
    ("apps", "Приложения: что стоит, что можно поставить", "Apps: installed and available"),
    ("ais", "Подключённые ИИ", "Connected AIs"),
    ("mcps", "Инструменты MCP", "MCP tools"),
    ("devices", "Внешние устройства и USB", "External devices and USB"),
    ("access", "Доступ: VPN, почта, чаты", "Access: VPN, email, chats"),
    ("settings", "Настройки ассистента и фермы", "Assistant and farm settings"),
    (
        "ai",
        "ИИ фермы: /ai — подключить, /ai status, /ai test, /ai remove, /ai help",
        "The farm's AI: /ai to connect, /ai status, /ai test, /ai remove, /ai help",
    ),
    ("voice", "Голосовые сообщения: /voice openai|groq КЛЮЧ, /voice farm, /voice off", "Voice messages: /voice openai|groq KEY, /voice farm, /voice off"),
    ("mcp", "Подключить инструмент MCP", "Connect an MCP tool"),
    ("update", "Обновить ферму из последнего релиза", "Update the farm from the latest release"),
    ("new", "Новый разговор", "New conversation"),
    ("stop", "Остановить текущую задачу", "Stop the current task"),
    ("lang", "Язык: /lang ru или /lang en", "Language: /lang ru or /lang en"),
    ("cancel", "Отменить пошаговую настройку", "Cancel the step-by-step setup"),
    ("help", "Все команды и примеры", "All commands with examples"),
];

/// The button menu: (command, Russian, English), two per row.
const BUTTONS: &[(&str, &str, &str)] = &[
    ("status", "📊 Ферма", "📊 Farm"),
    ("modules", "🧩 Модули", "🧩 Modules"),
    ("engines", "🧠 Движки ИИ", "🧠 AI engines"),
    ("jobs", "🧮 Вычисления", "🧮 Computations"),
    ("chats", "💬 Чаты", "💬 Chats"),
    ("farms", "🏝 Фермы", "🏝 Farms"),
    ("invites", "🎟 Приглашения", "🎟 Invitations"),
    ("nodes", "🖥 Узлы", "🖥 Nodes"),
    ("tasks", "📝 Задачи", "📝 Tasks"),
    ("apps", "📦 Приложения", "📦 Apps"),
    ("programs", "🖥 Программы", "🖥 Programs"),
    ("ais", "🤖 ИИ", "🤖 AI"),
    ("mcps", "🧰 MCP", "🧰 MCP"),
    ("devices", "🔌 Устройства", "🔌 Devices"),
    ("access", "🌐 Доступ", "🌐 Access"),
    ("settings", "⚙️ Настройки", "⚙️ Settings"),
    ("options", "🎛 Опции", "🎛 Options"),
    ("log", "📜 Журнал", "📜 Log"),
    ("ai", "➕ Подключить ИИ", "➕ Connect an AI"),
    ("mcp", "➕ Подключить MCP", "➕ Connect MCP"),
    ("lang", "🌐 Язык", "🌐 Language"),
    ("help", "❔ Помощь", "❔ Help"),
];

pub fn menu_keyboard(ru: bool) -> serde_json::Value {
    menu_keyboard_for(ru, &|_| true)
}

/// The button menu without the modules that are switched off.
pub fn menu_keyboard_for(ru: bool, on: &dyn Fn(&str) -> bool) -> serde_json::Value {
    let row: Vec<serde_json::Value> = BUTTONS
        .iter()
        .filter(|(c, ..)| crate::modules::of_command(c).is_none_or(on))
        .map(|(c, r, e)| serde_json::json!({"text": if ru { r } else { e }, "callback_data": format!("m:{c}")}))
        .collect();
    serde_json::json!({ "inline_keyboard": row.chunks(2).map(|c| c.to_vec()).collect::<Vec<_>>() })
}

pub fn help(ru: bool) -> String {
    let names: Vec<&str> = presets::AI.iter().filter(|p| !p.local).map(|p| p.id).collect();
    if ru {
        format!(
            "Куда идёт строка — пять видов:\n\
             • @имя команда — команда Linux/Windows этому компьютеру: @pc1 df -h, @pc1 apt install htop, @win dir C:\\ (@this — главный)\n\
             • @имя /команда — команда фермы для этого компьютера: @pc1 /help, @pc1 /install files, @pc1 /run htop\n\
             • @ферма@имя команда — компьютер другой подключённой фермы: @офис@pc1 df -h; @ферма команда или вопрос — её оркестратор сам решит, куда: @офис /status, @офис поставь nextcloud\n\
             • /команда — ферме; если нужен компьютер — главному, а если он занят, самому свободному по памяти и нагрузке: /status, /install files, /sh df -h\n\
             • обычные слова — ИИ: сам поймёт, что нужно, и отправит на подходящий компьютер: «поставь Nextcloud на /srv/cloud»\n\
             Компьютер всегда впереди: @pc1 /install files, а не /install files @pc1.\n\
             Полный лог по ходу: -v в конце команды фермы (/update -v, /install files -v), --log — у команды компьютеру (@pc1 apt upgrade --log).\n\n\
             Разговор с ИИ: /new — новый, /stop — остановить, /chats — список чатов и возврат к любому, /chat номер.\n\
             Ферма: /status, /version, /nodes, /tasks, /apps, /install имя, /remove имя, /logs имя, /devices, /access, /settings, /update, /backup, /share.\n\
             Журнал: /log — что отправлено ферме, компьютерам и ИИ и что ответили; /log 50 nmap — 50 строк со словом nmap.\n\
             Язык: /lang — выбрать; /translate es — ИИ переведёт всю ферму на новый язык.\n\
             Программы: /run команда — в окне; /run kali: команда или /shell kali — внутри Kali, Parrot, Ubuntu, Debian, Fedora, Arch, Alpine; /programs — окна; /programs id — экран; /kill id — закрыть; /sh команда — выполнить разово. На другом компьютере: @pc1 /run htop.\n\
             Камеры: /recorder — видеорегистратор (место, режим, камеры).\n\
             Флешки: /usb — список; /usb mount sdb1 — подключить (для копий и файлов); /usb eject sdb1 — отключить.\n\
             Консоль устройства (роутер, свитч, сервер, ESP32) через USB-serial: /serial — адаптеры; /serial ttyUSB0 115200 — окно консоли.\n\
             Общий пул: /pool — мощность и задачи; /pool run py range=1-1000000 sum def f(x): return x * x — функцию считают все: компьютеры фермы, телефоны, роутеры, браузеры.\n\
             Каналы для устройств (USB как сетевая карта, UART/PPP, CAN, JTAG/SWD, Bluetooth, Thunderbolt): /links — список; /link @компьютер usb0 on — компьютер станет шлюзом устройства.\n\
             Микро-устройства (ESP32, роутер, Pi Zero, телефон): /micro — список и показания; /micro code — код подключения; /micro do relay kitchen {{\"on\":true}} — ферма сама выберет устройство по паспорту.\n\
             Видеокарты: /gpu — карты, память и кто её занял (карта общая для всех GPU-приложений компьютера); /gpu ai 1 — закрепить карту за приложением.\n\
             Серверы с IPMI (iDRAC, iLO, XClarity, Supermicro): /ipmi — список и питание; /ipmi имя on|off|cycle|reset — питание (из Telegram с кодом); /ipmi имя sensors; /ipmi имя sol — консоль.\n\
             🔐 Опасное (команды компьютерам, разрешить шаг, /remove) — в Telegram только с двухфакторным входом: каждый раз спрошу код из приложения.\n\n\
             🤖 ИИ — проще всего по шагам: /ai без параметров (я спрошу сервис, ключ и модель; сообщение с ключом сотру).\n\
             Или одной строкой:\n\
             /key sk-… — основной ключ DeepSeek\n\
             /ai имя ключ [модель] — готовые: {}\n\
             /ai имя https://адрес/v1 ключ модель — любой OpenAI-совместимый\n\
             пример: /ai openrouter sk-or-… qwen/qwen3-coder\n\
             /ais — список, /delai имя — убрать\n\n\
             🧰 Инструменты MCP — проще всего по шагам: /mcp без параметров (имя → адрес → токен → спрашивать ли).\n\
             Или одной строкой, без квадратных скобок:\n\
             /mcp имя https://адрес [bearer=токен] [Заголовок=значение] [noask]\n\
             /mcp имя команда аргументы [КЛЮЧ=значение] [noask]\n\
             примеры:\n/mcp github https://api.githubcopilot.com/mcp/ bearer=ghp_…\n\
             /mcp elevenlabs uvx elevenlabs-mcp ELEVENLABS_API_KEY=sk_…\n\
             noask — шаги инструмента без подтверждения (по умолчанию спрашиваю).\n\
             /mcps — список, /mcps check — проверить связь, /delmcp имя — убрать",
            names.join(", ")
        )
    } else {
        format!(
            "Where a line goes — five kinds:\n\
             • @name command — a Linux/Windows command for that computer: @pc1 df -h, @pc1 apt install htop, @win dir C:\\ (@this — the main one)\n\
             • @name /command — a farm command for that computer: @pc1 /help, @pc1 /install files, @pc1 /run htop\n\
             • @farm@name command — a computer of another connected farm: @office@pc1 df -h; @farm command or question — its orchestrator decides where: @office /status, @office install nextcloud\n\
             • /command — the farm; when it needs a computer, the main one, or the freest by memory and load when it is busy: /status, /install files, /sh df -h\n\
             • plain words — the AI: it works out what you want and sends it to a fitting computer: \"install Nextcloud on /srv/cloud\"\n\
             The computer always goes first: @pc1 /install files, not /install files @pc1.\n\
             The full log as it runs: -v at the end of a farm command (/update -v, /install files -v), --log for a computer's command (@pc1 apt upgrade --log).\n\n\
             AI conversation: /new, /stop, /chats (the list, go back to one), /chat number.\nFarm: /status, /version, /nodes, /tasks, /apps, /install name, /remove name, /logs name, /devices, /access, /settings, /update, /backup, /share.\n\
             Log: /log — what was sent to the farm, computers and the AI, and the answers; /log 50 nmap — 50 lines with nmap.\n\
             Language: /lang — pick one; /translate es — the AI translates the whole farm into a new language.\n\
             Programs: /run command in a window; /run kali: command or /shell kali — inside Kali, Parrot, Ubuntu, Debian, Fedora, Arch, Alpine; /programs — windows; /programs id — screen; /kill id — close; /sh command — run once. On another computer: @pc1 /run htop.\n\
             Cameras: /recorder — the camera recorder (space, mode, cameras).\n\
             Flash drives: /usb lists them; /usb mount sdb1 mounts one (for backups and files); /usb eject sdb1 lets it go.\n\
             A device's console (router, switch, server, ESP32) through USB-serial: /serial lists adapters; /serial ttyUSB0 115200 opens a console window.\n\
             Common pool: /pool — capacity and jobs; /pool run py range=1-1000000 sum def f(x): return x * x — every computer, phone, router and browser computes a share.\n\
             Device links (USB as a network card, UART/PPP, CAN, JTAG/SWD, Bluetooth, Thunderbolt): /links lists them; /link @computer usb0 on makes the computer the device's gateway.\n\
             Micro devices (ESP32, router, Pi Zero, phone): /micro lists them with readings; /micro code — a join code; /micro do relay kitchen {{\"on\":true}} — the farm picks the device by its passport.\n\
             Graphics cards: /gpu — cards, memory and who holds it (a card is shared by every GPU app of its computer); /gpu ai 1 — pin a card to an app.\n\
             IPMI servers (iDRAC, iLO, XClarity, Supermicro): /ipmi lists them with their power; /ipmi name on|off|cycle|reset (with a code from Telegram); /ipmi name sensors; /ipmi name sol — the console.\n\
             🔐 Dangerous things (commands for computers, allowing a step, /remove) need two-factor sign-in: I ask for a code from the app every time.\n\n\
             🤖 AI — easiest step by step: /ai alone (I ask for the service, key and model; I delete the key message).\n\
             Or in one line:\n\
             /key sk-… — the main DeepSeek key\n\
             /ai name key [model] — ready: {}\n\
             /ai name https://address/v1 key model — any OpenAI-compatible API\n\
             example: /ai openrouter sk-or-… qwen/qwen3-coder\n\
             /ais — list, /delai name — remove\n\n\
             🧰 MCP tools — easiest step by step: /mcp alone (name → address → token → ask or not).\n\
             Or in one line, without square brackets:\n\
             /mcp name https://address [bearer=token] [Header=value] [noask]\n\
             /mcp name command args [KEY=value] [noask]\n\
             examples:\n/mcp github https://api.githubcopilot.com/mcp/ bearer=ghp_…\n\
             /mcp elevenlabs uvx elevenlabs-mcp ELEVENLABS_API_KEY=sk_…\n\
             noask — the tool's steps run without asking (by default I ask).\n\
             /mcps — list, /mcps check — check they answer, /delmcp name — remove",
            names.join(", ")
        )
    }
}

/// Shows the command menu in Telegram (Russian and default English).
pub async fn set_menu(st: &AppState, t: &settings::Telegram) {
    for (lang, ru) in [(None, false), (Some("ru"), true)] {
        // The "/" menu shows only what is switched on (a module off takes its commands away).
        let cmds: Vec<_> = MENU
            .iter()
            .filter(|(c, ..)| crate::modules::of_command(c).is_none_or(|m| crate::modules::on(st, m)))
            .map(|(c, r, e)| serde_json::json!({"command": c, "description": if ru { r } else { e }}))
            .collect();
        let mut body = serde_json::json!({ "commands": cmds });
        if let Some(l) = lang {
            body["language_code"] = serde_json::json!(l);
        }
        if let Err(e) = telegram::call(st, t, "setMyCommands", body).await {
            tracing::warn!("telegram menu: {e:#}");
        }
    }
}

fn mask(k: &str) -> String {
    if k.is_empty() {
        "—".into()
    } else if k.chars().count() <= 8 {
        "••••".into()
    } else {
        format!("{}…{}", k.chars().take(4).collect::<String>(), k.chars().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<String>())
    }
}

fn edit_brain(st: &AppState, f: impl FnOnce(&mut brain::BrainSettings) -> Result<String, String>) -> Result<String, String> {
    let mut s = st.settings.read().unwrap().clone();
    let mut b = s.brain.clone().unwrap_or_default();
    let msg = f(&mut b)?;
    s.brain = Some(b);
    st.save_settings(s).map_err(|e| format!("{e:#}"))?;
    Ok(msg)
}

fn ident_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 40 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A reply to a command, and whether the user's message held a secret (then it is deleted).
pub struct Reply {
    pub text: String,
    pub secret: bool,
    /// Inline buttons under the reply.
    pub keyboard: Option<serde_json::Value>,
    /// A dangerous action: done only after a 2FA code from the authenticator app.
    pub danger: Option<Danger>,
    /// A program window to show (node, id): the panel opens it.
    pub open: Option<(String, String)>,
}

/// Actions that need a fresh 2FA code when they come from Telegram.
#[derive(Clone, Debug)]
pub enum Danger {
    /// Allow a risky step of an AI task.
    Approve(String),
    /// Remove an installed app (its data stays on disk).
    RemoveApp(String),
    /// Run a shell command on a farm computer (from Telegram).
    Shell { node: String, command: String },
    /// Start a program in a window (distro: empty, or kali, ubuntu...).
    Run { node: String, distro: String, command: String },
    /// A computation split over the farm's computers (/split).
    Split(Box<orchestrator::JobRequest>),
    /// Turning two-factor SSH off lowers protection: a fresh code in Telegram.
    Ssh2faOff,
    /// Opening a way in from anywhere (Tailscale): on the main computer or every one.
    TunnelOn(bool),
    /// A new device link into the farm through the VLESS entrance.
    EntryDevice(String),
    /// Deleting a virtual machine or rolling it back to a snapshot: (name, what, snapshot).
    Vm(String, String, String),
    /// A line or a button for another farm ("@office@pc1 apt upgrade"), sent after the code.
    Peer { farm: String, text: String, button: String },
    /// A one-time download link for someone outside: (path, minutes).
    Share(String, u64),
    /// A USB disk: mount or eject a partition on a computer.
    Usb { node: String, action: String, dev: String },
    /// A server's power through its management controller: (name, on|off|cycle|reset|soft).
    Ipmi(String, String),
}

impl Danger {
    pub fn describe(&self, ru: bool) -> String {
        match (self, ru) {
            (Danger::Approve(_), true) => "разрешить опасный шаг".into(),
            (Danger::Approve(_), false) => "allow the risky step".into(),
            (Danger::RemoveApp(a), true) => format!("удалить приложение {a}"),
            (Danger::RemoveApp(a), false) => format!("remove the app {a}"),
            (Danger::Shell { command, .. }, true) => format!("выполнить «{command}»"),
            (Danger::Shell { command, .. }, false) => format!("run \"{command}\""),
            (Danger::Run { command, distro, .. }, true) if command.trim().is_empty() => {
                format!("открыть консоль {}", if distro.is_empty() { "компьютера" } else { distro.as_str() })
            }
            (Danger::Run { command, distro, .. }, false) if command.trim().is_empty() => {
                format!("open a {} console", if distro.is_empty() { "computer" } else { distro.as_str() })
            }
            (Danger::Run { command, .. }, true) => format!("запустить в окне «{command}»"),
            (Danger::Run { command, .. }, false) => format!("start \"{command}\" in a window"),
            (Danger::Split(j), true) => format!("разделить по ферме «{}»", j.shell),
            (Danger::Split(j), false) => format!("split over the farm \"{}\"", j.shell),
            (Danger::Ssh2faOff, true) => "выключить двухфакторный SSH".to_string(),
            (Danger::Ssh2faOff, false) => "turn two-factor SSH off".to_string(),
            (Danger::TunnelOn(_), true) => "открыть туннель Tailscale к ферме".to_string(),
            (Danger::TunnelOn(_), false) => "open a Tailscale tunnel to the farm".to_string(),
            (Danger::EntryDevice(n), true) => format!("выдать устройству «{n}» вход в ферму через VLESS"),
            (Danger::EntryDevice(n), false) => format!("give the device \"{n}\" a VLESS way into the farm"),
            (Danger::Vm(n, w, _), true) => format!("{} виртуальную машину {n}", if w == "delete" { "удалить" } else { "откатить" }),
            (Danger::Vm(n, w, _), false) => format!("{} the virtual machine {n}", if w == "delete" { "delete" } else { "roll back" }),
            (Danger::Peer { farm, button, .. }, true) if button.starts_with("y:") => format!("разрешить опасный шаг на ферме {farm}"),
            (Danger::Peer { farm, button, .. }, false) if button.starts_with("y:") => format!("allow the risky step on the farm {farm}"),
            (Danger::Peer { farm, text, .. }, true) => format!("на ферме {farm}: «{text}»"),
            (Danger::Peer { farm, text, .. }, false) => format!("on the farm {farm}: \"{text}\""),
            (Danger::Ipmi(n, a), true) => format!(
                "{} сервер {n} (IPMI)",
                match a.as_str() {
                    "on" => "включить",
                    "off" => "выключить",
                    "cycle" => "выключить и включить",
                    "soft" => "мягко выключить",
                    _ => "перезагрузить",
                }
            ),
            (Danger::Ipmi(n, a), false) => format!("power {a} the server {n} (IPMI)"),
            (Danger::Usb { action, dev, .. }, true) => format!("{} USB-диск {dev}", if action == "mount" { "подключить" } else { "отключить" }),
            (Danger::Usb { action, dev, .. }, false) => format!("{} the USB disk {dev}", if action == "mount" { "mount" } else { "eject" }),
            (Danger::Share(p, m), true) => format!("дать ссылку на скачивание «{p}» на {m} мин"),
            (Danger::Share(p, m), false) => format!("give a download link to \"{p}\" for {m} min"),
        }
    }
}

/// Handles "/command ..."; None: not one of these commands.
pub async fn handle(st: &Shared, chat: i64, text: &str, ru: bool) -> Option<Reply> {
    let mut words = text.split_whitespace();
    let cmd = words.next()?.trim_start_matches('/').split('@').next().unwrap_or("").to_lowercase();
    let args: Vec<&str> = words.collect();
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let plain = |text: String| Some(Reply { text, secret: false, keyboard: None, danger: None, open: None });
    if let Some(m) = crate::modules::of_command(&cmd).filter(|m| !crate::modules::on(st, m)) {
        return plain(crate::modules::off_text(m, ru));
    }
    match cmd.as_str() {
        "modules" | "module" => Some(crate::tgmirror::modules(st, &cmd, &args, ru)),
        "engines" | "engine" => Some(crate::tgmirror::engines(st, &args, text, ru, &format!("telegram:{chat}"))),
        "farms" => Some(crate::tgmirror::farms(st, ru)),
        "invites" | "invite" => Some(crate::tgmirror::invites(st, &args, ru, &format!("telegram:{chat}"))),
        "help" | "commands" => plain(help(ru)),
        "menu" | "start" => {
            Some(Reply { text: say("Что показать?", "What to show?"), secret: false, keyboard: Some(menu_keyboard_for(ru, &|m| crate::modules::on(st, m))), danger: None, open: None })
        }
        "nodes" => plain(nodes(st, ru)),
        "devices" => plain(devices(st, ru)),
        "access" => plain(access(st, ru)),
        "settings" => plain(settings_text(st, ru)),
        "key" => {
            let Some(k) = args.first() else { return plain(say("Пример: /key sk-…", "Example: /key sk-…")) };
            let k = k.to_string();
            let r = edit_brain(st, |b| {
                b.api_key = k;
                Ok(say("✅ Ключ DeepSeek сохранён. Можно писать задачу.", "✅ DeepSeek key saved. You can write a task."))
            });
            Some(Reply { text: r.unwrap_or_else(|e| format!("⚠️ {e}")), secret: true, keyboard: None, danger: None, open: None })
        }
        "ai" if args.is_empty() => Some(wiz_start(chat, Wiz::AiPick, ru)),
        "mcp" if args.is_empty() => Some(wiz_start(chat, Wiz::McpPick, ru)),
        "lang" => {
            let Some(code) = args.first().map(|c| c.to_lowercase()) else {
                // Every language there is: the two built in and the farm's packs.
                let rows: Vec<serde_json::Value> = lang::list()
                    .iter()
                    .map(|l| serde_json::json!({"text": format!("{} ({})", l.name, l.code), "callback_data": format!("m:lang {}", l.code)}))
                    .collect();
                return Some(Reply {
                    text: say(
                        "Язык бота и ассистента. Нужен другой? /translate es — ИИ переведёт всю ферму (или файл перевода: «Настройки → Языки»).",
                        "Language of the bot and the assistant. Need another? /translate es — the AI translates the whole farm (or a translation file: Settings → Languages).",
                    ),
                    secret: false,
                    keyboard: Some(serde_json::json!({"inline_keyboard": rows.chunks(2).map(|c| c.to_vec()).collect::<Vec<_>>()})),
                    danger: None,
                    open: None,
                });
            };
            if !lang::known(&code) {
                let have = lang::list().iter().map(|l| l.code.clone()).collect::<Vec<_>>().join(", ");
                return plain(if ru {
                    format!("Языка «{code}» на ферме нет. Есть: {have}. Перевести силами ИИ: /translate {code}")
                } else {
                    format!("No \"{code}\" language on the farm. There are: {have}. Have the AI translate it: /translate {code}")
                });
            }
            let mut s = st.settings.read().unwrap().clone();
            if let Some(t) = s.telegram.as_mut() {
                t.lang.insert(chat.to_string(), code.clone());
            }
            let _ = st.save_settings(s);
            let ru = code == "ru";
            Some(Reply {
                text: if ru {
                    "✅ Язык: русский. Ассистент тоже отвечает по-русски.".into()
                } else if code == "en" {
                    "✅ Language: English. The assistant answers in English too.".into()
                } else {
                    format!("✅ Language: {}. The assistant answers in it too.", lang::ai_name(&code))
                },
                secret: false,
                keyboard: Some(menu_keyboard_for(ru, &|m| crate::modules::on(st, m))),
                danger: None,
                open: None,
            })
        }
        "voice" | "голос" => Some(Reply { text: voice_cmd(st, &args, ru), secret: args.len() > 1, keyboard: None, danger: None, open: None }),
        "ai" if args.first() == Some(&"test") => plain(ai_test(st, args.get(1).copied(), ru).await),
        "ai" if matches!(args.first().copied(), Some("help") | Some("помощь")) => plain(ai_help(ru)),
        "ai" if matches!(args.first().copied(), Some("status") | Some("list") | Some("статус")) => plain(ai_status(st, ru)),
        "ai" if matches!(args.first().copied(), Some("remove") | Some("rm") | Some("удалить")) => plain(ai_remove(st, args.get(1).copied(), ru)),
        "ai" if args.first() == Some(&"workspace") => plain(ai_workspace(st, &args[1..], ru)),
        "ai" => Some(Reply { text: add_ai(st, &args, ru).unwrap_or_else(|e| format!("⚠️ {e}")), secret: true, keyboard: None, danger: None, open: None }),
        "ais" => {
            let b = brain_settings(st);
            let mut out = vec![format!("main (DeepSeek): {} · {}", mask(&b.api_key), b.planner_model)];
            for p in &b.providers {
                out.push(format!("{}: {} · {}", p.name, p.base_url, mask(&p.api_key)));
            }
            if b.local_only {
                out.push(say("только внутренний ИИ фермы", "local AI only"));
            }
            if !b.planner_chain.is_empty() {
                out.push(format!("{}: {}", say("исполнители", "workers"), b.planner_chain.join(" → ")));
            }
            if !b.verifier_chain.is_empty() {
                out.push(format!("{}: {}", say("проверяющие", "verifiers"), b.verifier_chain.join(" → ")));
            }
            plain(out.join("\n"))
        }
        "delai" => {
            let Some(n) = args.first().map(|s| s.to_string()) else { return plain(say("Пример: /delai openrouter", "Example: /delai openrouter")) };
            let r = edit_brain(st, |b| {
                if n == "deepseek" || n == "main" {
                    b.api_key.clear();
                } else if !b.providers.iter().any(|p| p.name == n) {
                    return Err(say("Нет такого ИИ. Список: /ais", "No such AI. List: /ais"));
                }
                b.providers.retain(|p| p.name != n);
                let pre = format!("{n}/");
                b.planner_chain.retain(|c| !c.starts_with(&pre));
                b.verifier_chain.retain(|c| !c.starts_with(&pre));
                Ok(say("🗑 Убрано.", "🗑 Removed."))
            });
            plain(r.unwrap_or_else(|e| format!("⚠️ {e}")))
        }
        "mcp" => {
            let line = args.join(" ");
            let secret = args.iter().any(|a| a.contains('='));
            let r = match mcp::parse_line(&line) {
                Ok(m) if m.valid() => {
                    let name = m.name.clone();
                    edit_brain(st, |b| {
                        if b.mcp.len() >= 30 && !b.mcp.iter().any(|x| x.name == m.name) {
                            return Err(say("Слишком много инструментов (30).", "Too many tools (30)."));
                        }
                        b.mcp.retain(|x| x.name != m.name);
                        b.mcp.push(m);
                        Ok(if ru {
                            format!("✅ Инструмент «{name}» подключён. Ассистент увидит его в следующей задаче.")
                        } else {
                            format!("✅ Tool \"{name}\" connected. The assistant sees it from the next task.")
                        })
                    })
                }
                Ok(_) => Err(say(
                    "Проверь имя (латиница, цифры, - _) и адрес https://… или команду.",
                    "Check the name (letters, digits, - _) and the https://… address or the command.",
                )),
                Err(e) => Err(format!(
                    "{e}\n\n{}",
                    say(
                        "Формат: /mcp имя https://адрес [bearer=токен] [noask] или /mcp имя команда [КЛЮЧ=значение]",
                        "Format: /mcp name https://address [bearer=token] [noask] or /mcp name command [KEY=value]"
                    )
                )),
            };
            Some(Reply { text: r.unwrap_or_else(|e| format!("⚠️ {e}")), secret, keyboard: None, danger: None, open: None })
        }
        // "/mcps check" or "/mcps name": connect to each tool server and list what it offers.
        "mcps" if !args.is_empty() => {
            let want = args[0].to_lowercase();
            let list: Vec<_> = all_mcp(st).into_iter().filter(|m| want == "check" || m.name.to_lowercase() == want).collect();
            if list.is_empty() {
                return plain(say("Нет такого инструмента. Список: /mcps", "No such tool. List: /mcps"));
            }
            let mut out = vec![];
            for m in &list {
                match tokio::time::timeout(std::time::Duration::from_secs(90), crate::mcp::list(m, "")).await {
                    Ok(Ok(text)) => {
                        let names: Vec<&str> = text.lines().filter_map(|l| l.split('(').next()).filter(|n| !n.is_empty() && !n.starts_with('…')).collect();
                        let shown: Vec<&str> = names.iter().take(12).copied().collect();
                        out.push(format!(
                            "✅ {}: {} {} — {}{}",
                            m.name,
                            names.len(),
                            say("инструментов", "tools"),
                            shown.join(", "),
                            if names.len() > shown.len() { ", …" } else { "" }
                        ));
                    }
                    Ok(Err(e)) => out.push(format!("❌ {}: {}", m.name, brain::tail(&format!("{e:#}"), 300))),
                    Err(_) => out.push(format!("❌ {}: {}", m.name, say("не ответил за 90 с", "no answer in 90 s"))),
                }
            }
            out.push(say(
                "\nПроверить в деле: включи ИИ и попроси задачу, где нужен инструмент — в задаче будут шаги «mcp: имя.инструмент».",
                "\nTry it for real: switch the AI on and ask for a task that needs the tool; the task shows steps \"mcp: name.tool\".",
            ));
            plain(out.join("\n"))
        }
        "mcps" => {
            let mut out: Vec<String> = all_mcp(st)
                .iter()
                .map(|m| {
                    let what = if m.url.is_empty() { m.command.join(" ") } else { m.url.clone() };
                    format!("{}: {}{}", m.name, what, if m.approve { "" } else { " (noask)" })
                })
                .collect();
            if out.is_empty() {
                out.push(say("Инструментов нет. Подключить: /mcp (примеры в /help)", "No tools. Connect one: /mcp (examples in /help)"));
            } else {
                out.push(say("\nПроверить связь: /mcps check (или /mcps имя)", "\nCheck they answer: /mcps check (or /mcps name)"));
            }
            plain(out.join("\n"))
        }
        "delmcp" => {
            let Some(n) = args.first().map(|s| s.to_string()) else { return plain(say("Пример: /delmcp github", "Example: /delmcp github")) };
            let r = edit_brain(st, |b| {
                let before = b.mcp.len();
                b.mcp.retain(|x| x.name != n);
                if b.mcp.len() == before {
                    Err(say("Нет такого (из registry.toml убираются только в файле).", "No such tool (those from registry.toml are removed in the file)."))
                } else {
                    Ok(say("🗑 Убрано.", "🗑 Removed."))
                }
            });
            plain(r.unwrap_or_else(|e| format!("⚠️ {e}")))
        }
        "status" => {
            let (node, _) = at_node(&args);
            plain(if node.is_empty() { status_full(st, ru).await } else { node_status(st, &node, ru).await })
        }
        "tasks" => {
            let list = st.db.lock().unwrap().brain_list(8).unwrap_or_default();
            if list.is_empty() {
                return plain(say("Задач пока нет.", "No tasks yet."));
            }
            plain(
                list.iter()
                    .map(|t| {
                        let icon = match t.status {
                            brain::Status::Done => "✅",
                            brain::Status::Failed => "❌",
                            brain::Status::Cancelled => "⏹",
                            brain::Status::WaitingApproval => "❓",
                            _ => "⏳",
                        };
                        format!("{icon} {}", t.goal.chars().take(70).collect::<String>().replace('\n', " "))
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        "apps" => {
            if st.cfg.standalone {
                return plain(say("Это компьютер без фермы: приложений нет.", "This computer has no farm: no apps."));
            }
            let apps = st.all_apps();
            let status = st.kube.app_statuses(&apps).await.unwrap_or_default();
            let mut out = vec![];
            for a in &apps {
                let s = status.iter().find(|x| x.app.name == a.name);
                let mark = match s {
                    Some(x) if x.ready => "✅",
                    Some(x) if x.installed => "⏳",
                    _ => "▫️",
                };
                let title = if ru { a.title_ru.clone().unwrap_or_else(|| a.title.clone()) } else { a.title.clone() };
                let why = match s.map(|x| x.reason.as_str()) {
                    Some("no_memory") | Some("no_node") => {
                        if ru {
                            format!("\n   ⚠️ не хватает памяти узлов (нужно от {} ГБ). Демо-режим: /install {} lite", a.min_node_ram_gb, a.name)
                        } else {
                            format!("\n   ⚠️ not enough memory on the nodes (needs {} GB). Demo mode: /install {} lite", a.min_node_ram_gb, a.name)
                        }
                    }
                    Some("pulling") => say("\n   ⬇️ скачивается образ", "\n   ⬇️ downloading the image"),
                    Some("crash") => say("\n   ❌ падает при запуске — смотри логи в панели", "\n   ❌ crashes on start; see the logs in the panel"),
                    _ => String::new(),
                };
                // A running app: where to open it (or, not a web page, how to connect).
                let open = match (s, farm_host(st)) {
                    (Some(x), Some(h)) if x.ready && a.no_web => {
                        let t = if ru { a.connect_ru.clone().or_else(|| a.connect.clone()) } else { a.connect.clone() };
                        t.map(|t| format!("\n   {}", t.replace("{host}", &h).replace("{key}", if ru { "строка Key: в /logs " } else { "the Key: line in /logs " }).replace("/logs ", &format!("/logs {}", a.name))))
                            .unwrap_or_default()
                    }
                    (Some(x), Some(h)) if x.ready => format!("\n   🔗 {}://{h}:{}", if a.tls { "https" } else { "http" }, a.node_port),
                    _ => String::new(),
                };
                // From anywhere, through the tunnel (Tailscale).
                let open = match (s, tunnel_host(st)) {
                    (Some(x), Some((_, ip))) if x.ready && a.no_web => {
                        format!("{open}\n   🌐 {} {ip}", if ru { "из любой сети (Tailscale): сервер" } else { "from anywhere (Tailscale): server" })
                    }
                    (Some(x), Some((name, _))) if x.ready => {
                        format!("{open}\n   🌐 {}://{name}:{}", if a.tls { "https" } else { "http" }, a.node_port)
                    }
                    _ => open,
                };
                out.push(format!("{mark} {} — {title}{why}{open}", a.name));
            }
            out.push(say(
                "\n✅ работает · ⏳ запускается · ▫️ не установлено\nОткрыть: ссылка под приложением (из домашней сети или через VPN фермы) · логи: /logs имя\nУстановить: кнопкой или /install имя",
                "\n✅ running · ⏳ starting · ▫️ not installed\nOpen: the link under the app (from the home network or over the farm's VPN) · logs: /logs name\nInstall: a button or /install name",
            ));
            let free: Vec<serde_json::Value> = apps
                .iter()
                .filter(|a| !status.iter().any(|x| x.app.name == a.name && x.installed))
                .take(16)
                .map(|a| serde_json::json!({"text": format!("➕ {}", a.name), "callback_data": format!("i:{}", a.name)}))
                .collect();
            let kb = (!free.is_empty()).then(|| serde_json::json!({ "inline_keyboard": free.chunks(2).map(|c| c.to_vec()).collect::<Vec<_>>() }));
            Some(Reply { text: out.join("\n"), secret: false, keyboard: kb, danger: None, open: None })
        }
        "install" => {
            if args.is_empty() {
                return plain(say("Пример: /install cctv", "Example: /install cctv"));
            }
            let lite = args.iter().any(|a| *a == "lite" || *a == "demo");
            if let Some(right) = misplaced_node("install", &args) {
                return plain(if ru { format!("Компьютер пишется впереди: {right}") } else { format!("The computer goes first: {right}") });
            }
            let (node, rest) = at_node(&args);
            let Some(n) = rest.split_whitespace().next() else { return plain(say("Пример: /install cctv", "Example: /install cctv")) };
            plain(match install_app_named(st, n, lite, &node).await {
                Ok(()) => say("📦 Ставлю — ферма сама выберет узел. Проверить: /apps", "📦 Installing; the farm picks the node. Check: /apps"),
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            })
        }
        "run" | "shell" => {
            if let Some(right) = misplaced_node(&cmd, &args) {
                return plain(if ru { format!("Компьютер пишется впереди: {right}") } else { format!("The computer goes first: {right}") });
            }
            let (node, rest) = at_node(&args);
            let mut words: Vec<&str> = rest.split_whitespace().collect();
            // "/run kali: nmap ..." or "/shell kali": inside that system.
            let distro = match words.first() {
                Some(w) if cmd == "shell" => w.trim_end_matches(':').to_lowercase(),
                Some(w) if w.ends_with(':') && (sessions::DISTROS.iter().any(|d| d.0 == w.trim_end_matches(':')) || *w == "screen:") => {
                    w.trim_end_matches(':').to_lowercase()
                }
                _ => String::new(),
            };
            if !distro.is_empty() {
                words.remove(0);
            }
            let command = words.join(" ");
            if cmd == "shell" && !sessions::DISTROS.iter().any(|d| d.0 == distro) {
                let list = sessions::DISTROS.iter().map(|d| d.0).collect::<Vec<_>>().join(", ");
                return plain(if ru {
                    format!("Пример: /shell kali или @pc1 /shell ubuntu. Системы: {list}")
                } else {
                    format!("Example: /shell kali or @pc1 /shell ubuntu. Systems: {list}")
                });
            }
            if command.is_empty() && distro.is_empty() && !sessions::win_host(st, &node) {
                return plain(say(
                    "Пример: /run nmap -sV 192.168.1.1, @pc1 /run htop, /run kali: nmap -sV 192.168.1.1",
                    "Example: /run nmap -sV 192.168.1.1, @pc1 /run htop, /run kali: nmap -sV 192.168.1.1",
                ));
            }
            Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Run { node, distro, command }), open: None })
        }
        "sh" => {
            if let Some(right) = misplaced_node("sh", &args) {
                return plain(if ru { format!("Компьютер пишется впереди: {right}") } else { format!("The computer goes first: {right}") });
            }
            let (node, cmd) = at_node(&args);
            if cmd.is_empty() {
                return plain(say(
                    "Пример: /sh df -h или @pc1 /sh ip a. Долгие программы — через /run.",
                    "Example: /sh df -h or @pc1 /sh ip a. Long programs: /run.",
                ));
            }
            Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Shell { node, command: cmd }), open: None })
        }
        "logs" => {
            let Some(n) = args.first() else {
                return plain(say(
                    "Пример: /logs cctv (приложение) или /logs pf-1a2b3c (окно программы)",
                    "Example: /logs cctv (an app) or /logs pf-1a2b3c (a program window)",
                ));
            };
            if sessions::valid_id(n) {
                return Box::pin(handle(st, chat, &format!("/programs {n}"), ru)).await;
            }
            let Some(app) = st.find_app(n) else {
                return plain(say("Нет такого приложения или окна. /apps, /programs", "No such app or window. /apps, /programs"));
            };
            plain(match st.kube.app_logs(&app, 60).await {
                Ok(l) if l.trim().is_empty() => say("Логов пока нет.", "No logs yet."),
                Ok(l) => format!("📜 {n}\n\n{}", brain::tail(&l, 3500)),
                Err(e) => format!("⚠️ {e:#}"),
            })
        }
        "kill" => {
            let Some(id) = args.first() else { return plain(say("Пример: /kill pf-1a2b3c", "Example: /kill pf-1a2b3c")) };
            let list = sessions::list(st).await;
            let Some(x) = list.iter().find(|x| x.id == *id) else { return plain(say("Нет такого окна. /programs", "No such window. /programs")) };
            plain(match sessions::stop(st, if x.node.is_empty() { "-" } else { &x.node }, id).await {
                Ok(()) => say("🗑 Окно закрыто.", "🗑 Window closed."),
                Err(e) => format!("⚠️ {e}"),
            })
        }
        "programs" => {
            if let Some(id) = args.first() {
                let list = sessions::list(st).await;
                let Some(x) = list.iter().find(|x| x.id == *id || x.title == *id) else {
                    return plain(say("Нет такого окна. Список: /programs", "No such window. List: /programs"));
                };
                let out = sessions::read(st, if x.node.is_empty() { "-" } else { &x.node }, &x.id, 60).await.unwrap_or_else(|e| e);
                return plain(format!("{} · {}\n\n{}", x.title, if x.node.is_empty() { "-" } else { &x.node }, brain::tail(&out, 3500)));
            }
            let list = sessions::list(st).await;
            if list.is_empty() {
                return plain(say(
                    "Окон нет. Запусти программу в панели (Программы) или попроси ассистента.",
                    "No windows. Start a program in the panel (Programs) or ask the assistant.",
                ));
            }
            let mut out: Vec<String> = list
                .iter()
                .map(|x| format!("{} {} — {} · {}", if x.finished { "⚪" } else { "🟢" }, x.id, x.title, if x.node.is_empty() { "-" } else { &x.node }))
                .collect();
            out.push(say("\nПоказать экран окна: /programs id", "\nShow a window's screen: /programs id"));
            plain(out.join("\n"))
        }
        "recorder" => Some(recorder_cmd(st, &args, ru).await),
        "log" | "history" => plain(history_text(st, &args, ru)),
        "split" => {
            let raw = text.trim_start().split_once(char::is_whitespace).map(|x| x.1).unwrap_or("").trim();
            match parse_split(raw) {
                Ok(j) => Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Split(Box::new(j))), open: None }),
                Err(_) if raw.is_empty() => plain(say(
                    "Разделяй и властвуй: одна большая задача — кусками на все компьютеры фермы.\n\
/split команда — ферма сама делит на части (по 2 на компьютер); в команде есть $PF_PART (0…) и $PF_PARTS\n\
/split 8 команда — ровно 8 частей\n\
/split range=1-1000000 команда — числа поровну: $PF_FROM…$PF_TO (оба включительно)\n\
/split items=192.168.1.1,192.168.1.2,192.168.1.3 команда — список поровну: файл $PF_ITEMS со своими строками\n\
/split image=instrumentisto/nmap items=… nmap -sV $(cat $PF_ITEMS) — своя программа (образ контейнера)\n\
/split image=kali items=… nmap -sV $(cat $PF_ITEMS) — Kali на всех компьютерах, только через пентест-VPN (vpn=pentest)\n\
Ход: /jobs · всё вместе: /result имя",
                    "Divide and rule: one big job in parts over every computer of the farm.\n\
/split command — the farm splits it (2 parts per computer); the command has $PF_PART (0…) and $PF_PARTS\n\
/split 8 command — exactly 8 parts\n\
/split range=1-1000000 command — numbers shared out: $PF_FROM…$PF_TO (both included)\n\
/split items=192.168.1.1,192.168.1.2,192.168.1.3 command — a list shared out: the file $PF_ITEMS with this part's lines\n\
/split image=instrumentisto/nmap items=… nmap -sV $(cat $PF_ITEMS) — your own program (a container image)\n\
/split image=kali items=… nmap -sV $(cat $PF_ITEMS) — Kali on every computer, only through the pentest VPN (vpn=pentest)\n\
Progress: /jobs · everything together: /result name",
                )),
                Err(e) => plain(format!("⚠️ {e}")),
            }
        }
        "jobs" => plain(jobs_text(st, ru).await),
        "found" => plain(found_text(st, ru)),
        "options" => Some(options_reply(st, ru)),
        "version" | "v" => plain(version_text(st, ru).await),
        "backup" | "backups" => plain(backup_text(st, &args, ru).await),
        "micro" => plain(crate::micro::command(st, &args, ru).await),
        "pool" => plain(crate::pool::command(st, &args, text, ru, &format!("telegram:{chat}"))),
        "do" => plain(crate::planner::command(st, &args, text, ru, &format!("telegram:{chat}")).await),
        "ot" => plain(crate::weak::ot_command(st, &args, ru, &format!("telegram:{chat}"))),
        "links" | "link" => plain(crate::links::command(st, cmd.as_str(), &args, ru)),
        "gpu" | "gpus" => {
            match args.as_slice() {
                [] => plain(crate::gpu::report(st, ru).await),
                [app, which] => {
                    let catalog = st.kube.catalog();
                    if !catalog.iter().chain(st.settings.read().unwrap().custom_apps.iter()).any(|a| a.name == *app) {
                        return plain(if ru { format!("⚠️ Нет приложения {app}: /apps") } else { format!("⚠️ No app {app}: /apps") });
                    }
                    let pin = match *which {
                        "all" | "все" => None,
                        n => match n.trim_start_matches('#').parse::<u32>() {
                            Ok(i) if i < 16 => Some(i),
                            _ => return plain(say("⚠️ Номер карты из /gpu (0, 1…) или all", "⚠️ A card number from /gpu (0, 1…) or all")),
                        },
                    };
                    let mut s = st.settings.read().unwrap().clone();
                    match pin {
                        Some(i) => s.gpu_cards.insert(app.to_string(), i),
                        None => s.gpu_cards.remove(*app),
                    };
                    if let Err(e) = st.save_settings(s) {
                        return plain(format!("⚠️ {e:#}"));
                    }
                    // An installed app is put in again with its card (the data stays).
                    let installed = st.kube.app_statuses(st.kube.catalog()).await.unwrap_or_default().into_iter().find(|a| a.app.name == *app && a.installed);
                    let redo = match installed {
                        Some(a) => match crate::install_app_named(st, app, a.lite_installed, "").await {
                            Ok(()) => say(" Приложение перезапускается с этой картой.", " The app restarts with this card."),
                            Err(AppError(_, e)) => format!(" ⚠️ {e}"),
                        },
                        None => say(" Действует при установке.", " It applies when it is installed."),
                    };
                    plain(match pin {
                        Some(i) => if ru { format!("🎮 {app} → карта #{i}.{redo}") } else { format!("🎮 {app} → card #{i}.{redo}") },
                        None => if ru { format!("🎮 {app} → все карты компьютера.{redo}") } else { format!("🎮 {app} → every card of its computer.{redo}") },
                    })
                }
                _ => plain(say("/gpu — карты и кто занял память; /gpu приложение номер — закрепить карту; /gpu приложение all — все", "/gpu — cards and who holds their memory; /gpu app number — pin a card; /gpu app all — every card")),
            }
        }
        "ipmi" => {
            let w: Vec<&str> = args.to_vec();
            match w.as_slice() {
                [] | ["list"] => plain(crate::ipmi::list_text(st, ru).await),
                ["add", name, host, user, password, rest @ ..] => {
                    let node = rest.first().and_then(|n| n.strip_prefix('@')).map(|n| resolve_node(st, n)).unwrap_or_default();
                    let h = crate::ipmi::IpmiHost { name: name.to_string(), host: host.to_string(), user: user.to_string(), password: password.to_string(), node };
                    let text = match crate::ipmi::add(st, h) {
                        Ok(()) => if ru { format!("✅ Сервер {name} добавлен. Проверка: /ipmi") } else { format!("✅ Server {name} added. Check: /ipmi") },
                        Err(e) => format!("⚠️ {e}"),
                    };
                    // The message carried a password: wiped from the chat.
                    Some(Reply { text, secret: true, keyboard: None, danger: None, open: None })
                }
                ["del" | "delete" | "remove", name] => plain(if crate::ipmi::remove(st, name) {
                    say("🗑 Убран.", "🗑 Removed.")
                } else {
                    say("⚠️ Нет такого сервера.", "⚠️ No such server.")
                }),
                [name, action] => {
                    let Some(h) = crate::ipmi::find(st, name) else {
                        return plain(if ru { format!("⚠️ Нет сервера {name}: /ipmi") } else { format!("⚠️ No server {name}: /ipmi") });
                    };
                    match *action {
                        "status" | "sensors" => plain(match crate::ipmi::run(st, &h, action).await {
                            Ok(o) => format!("🗄 {}: {}", h.name, if *action == "status" { o } else { brain::tail(&o, 3000).to_string() }),
                            Err(e) => format!("⚠️ {}: {e}", h.name),
                        }),
                        "on" | "off" | "cycle" | "reset" | "soft" => {
                            Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Ipmi(h.name.clone(), action.to_string())), open: None })
                        }
                        "sol" | "console" => match crate::ipmi::sol_command(st, &h).await {
                            Ok(command) => Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Run { node: h.node.clone(), distro: String::new(), command }), open: None }),
                            Err(e) => plain(format!("⚠️ {}: {e}", h.name)),
                        },
                        _ => plain(say("on | off | cycle | reset | soft | status | sensors | sol", "on | off | cycle | reset | soft | status | sensors | sol")),
                    }
                }
                _ => plain(crate::ipmi::list_text(st, ru).await),
            }
        }
        "serial" => {
            let (node, rest) = at_node(&args);
            let node = if node.is_empty() { String::new() } else { resolve_node(st, &node) };
            let w: Vec<&str> = rest.split_whitespace().collect();
            match w.as_slice() {
                [] | ["list"] => plain(crate::serial::list(st, &node, ru).await),
                [port, rest @ ..] if crate::serial::valid_port(port) => {
                    let speed = rest.first().and_then(|s| s.parse::<u32>().ok()).unwrap_or(115200);
                    if !crate::serial::SPEEDS.contains(&speed) {
                        return plain(say(&format!("⚠️ Скорость {speed}? Обычные: 9600, 115200"), &format!("⚠️ Speed {speed}? Usual ones: 9600, 115200")));
                    }
                    Some(Reply {
                        text: String::new(),
                        secret: false,
                        keyboard: None,
                        danger: Some(Danger::Run { node, distro: String::new(), command: crate::serial::console_command(port, speed) }),
                        open: None,
                    })
                }
                _ => plain(say(
                    "Консоль через USB-serial: /serial — адаптеры; /serial ttyUSB0 115200 — открыть. На другом компьютере: @pc1 /serial.",
                    "A console through USB-serial: /serial lists adapters; /serial ttyUSB0 115200 opens one. On another computer: @pc1 /serial.",
                )),
            }
        }
        "usb" => {
            let (node, rest) = at_node(&args);
            let node = if node.is_empty() { String::new() } else { resolve_node(st, &node) };
            let w: Vec<&str> = rest.split_whitespace().collect();
            match w.as_slice() {
                [] | ["list"] => plain(crate::usbdisk::list(st, &node, ru).await),
                [a @ ("mount" | "eject" | "umount" | "unmount"), dev] => {
                    let action = if *a == "mount" { "mount" } else { "eject" }.to_string();
                    Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Usb { node, action, dev: dev.to_string() }), open: None })
                }
                _ => plain(say(
                    "Флешки и USB-диски: /usb — список; /usb mount sdb1 — подключить; /usb eject sdb1 — отключить. На другом компьютере: @pc1 /usb.",
                    "Flash drives and USB disks: /usb lists them; /usb mount sdb1 mounts one; /usb eject sdb1 lets it go. On another computer: @pc1 /usb.",
                )),
            }
        }
        "share" => {
            let raw = text.trim_start().split_once(char::is_whitespace).map(|x| x.1).unwrap_or("").trim();
            // "/share files/report.pdf 10": the last word is the minutes when it is a number.
            let (path, minutes) = match raw.rsplit_once(char::is_whitespace) {
                Some((p, m)) if m.parse::<u64>().is_ok() => (p.trim().to_string(), m.parse::<u64>().unwrap_or(10)),
                _ => (raw.to_string(), 10),
            };
            if path.is_empty() {
                plain(say(
                    "Одноразовая ссылка на скачивание для кого-то снаружи: /share files/отчёт.pdf [минут, по умолчанию 10]. Путь — в данных приложений (files/… — приложение «Файлы») или полный. Папка придёт архивом. Ссылка работает один раз.",
                    "A one-time download link for someone outside: /share files/report.pdf [minutes, 10 by default]. The path is in the apps' data (files/… is the Files app) or full. A folder comes as an archive. The link works once.",
                ))
            } else {
                Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Share(path, minutes.clamp(1, 1440))), open: None })
            }
        }
        "tunnel" if matches!(args.first().map(|x| x.to_lowercase()).as_deref(), Some("on") | Some("tailscale")) => Some(Reply {
            text: String::new(),
            secret: false,
            keyboard: None,
            danger: Some(Danger::TunnelOn(args.iter().any(|x| x.eq_ignore_ascii_case("all")))),
            open: None,
        }),
        "tunnel" => plain(tunnel_cmd(st, &args, ru).await),
        "vm" => {
            let (node, rest) = at_node(&args);
            let words: Vec<&str> = rest.split_whitespace().collect();
            let first = words.first().map(|w| w.to_lowercase()).unwrap_or_default();
            let name = words.get(1).map(|w| w.to_lowercase()).unwrap_or_default();
            let label = words.get(2).map(|w| w.to_string()).unwrap_or_default();
            match first.as_str() {
                "" | "list" => plain(vm_list_text(st, ru).await),
                "delete" | "rm" | "restore" | "rollback" if !name.is_empty() => {
                    let what = if first == "delete" || first == "rm" { "delete" } else { "restore" };
                    if what == "restore" && label.is_empty() {
                        return plain(say("Какой снимок: /vm restore имя снимок", "Which snapshot: /vm restore name snapshot"));
                    }
                    Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Vm(name, what.into(), label)), open: None })
                }
                "start" | "stop" | "snap" | "snapshot" | "save" if !name.is_empty() => {
                    let what = match first.as_str() {
                        "start" => "start",
                        "stop" => "stop",
                        _ => "save",
                    };
                    plain(match crate::vm::act(st, &name, what, &label).await {
                        Err(AppError(StatusCode::ACCEPTED, e)) => e,
                        Ok(out) => format!("✅ {name}: {what}\n{}", brain::tail(&out, 500)),
                        Err(AppError(_, e)) => format!("⚠️ {e}"),
                    })
                }
                "screen" | "show" if !name.is_empty() => plain(match crate::vm::find(st, &name) {
                    Ok(v) => vm_access_text(st, &v, ru),
                    Err(AppError(_, e)) => format!("⚠️ {e}"),
                }),
                _ => match crate::vm::parse(&rest) {
                    Ok(w) => {
                        let msg = match crate::vm::create(st, &node, w).await {
                            Ok((v, out)) => {
                                let note = out.lines().find_map(|l| l.strip_prefix("NOTE ")).map(|n| format!("\n⚠️ {n}")).unwrap_or_default();
                                format!("🖥 {} {}{}\n{}", v.name, if ru { "запущена" } else { "is running" }, note, vm_access_text(st, &v, ru))
                            }
                            Err(AppError(StatusCode::ACCEPTED, e)) => e,
                            Err(AppError(_, e)) => format!("⚠️ {e}"),
                        };
                        Some(Reply { text: msg, secret: true, keyboard: None, danger: None, open: None })
                    }
                    Err(e) => plain(if ru {
                        format!("⚠️ {e}\nПример: @pc1 /vm kali mem=4G cpus=2 · /vm debian · /vm cirros (проверка) · /vm iso=/srv/nas/win11.iso mem=8G disk=64 · /vm image=https://…qcow2\n/vm list · /vm screen имя · /vm stop|start имя · /vm snap имя [снимок] · /vm restore имя снимок · /vm delete имя")
                    } else {
                        format!("⚠️ {e}\nExample: @pc1 /vm kali mem=4G cpus=2 · /vm debian · /vm cirros (a check) · /vm iso=/srv/nas/win11.iso mem=8G disk=64 · /vm image=https://…qcow2\n/vm list · /vm screen name · /vm stop|start name · /vm snap name [snapshot] · /vm restore name snapshot · /vm delete name")
                    }),
                },
            }
        }
        "entry" if args.first().map(|x| x.eq_ignore_ascii_case("add")).unwrap_or(false) && args.len() > 1 => Some(Reply {
            text: String::new(),
            secret: false,
            keyboard: None,
            danger: Some(Danger::EntryDevice(args[1..].join(" "))),
            open: None,
        }),
        "entry" => Some(Reply { text: entry_text(st, ru), secret: true, keyboard: None, danger: None, open: None }),
        "2fa" => {
            let (node_for, rest) = at_node(&args);
            let args: Vec<&str> = rest.split_whitespace().collect();
            let mode = match args.first().map(|x| x.to_lowercase()).as_deref() {
                Some("off") | Some("never") | Some("выкл") => Some("off"),
                Some("risky") | Some("changes") | Some("изменения") => Some("risky"),
                Some("all") | Some("always") | Some("всегда") => Some("all"),
                _ => None,
            };
            let node_for = if node_for.is_empty() { String::new() } else { resolve_node(st, &node_for) };
            let cur = {
                let s = st.settings.read().unwrap();
                let all = if s.tg_2fa.is_empty() { "risky".to_string() } else { s.tg_2fa.clone() };
                if node_for.is_empty() { all } else { s.tg_2fa_nodes.get(&node_for).cloned().unwrap_or(all) }
            };
            match mode {
                // Loosening it from the chat itself would let a stolen Telegram account switch it off.
                Some(m) if m == "all" || cur == "off" || (m == "risky" && cur == "risky") => {
                    let mut s = st.settings.read().unwrap().clone();
                    if node_for.is_empty() {
                        s.tg_2fa = m.to_string();
                    } else {
                        s.tg_2fa_nodes.insert(node_for.clone(), m.to_string());
                    }
                    plain(match st.save_settings(s) {
                        Ok(()) => if ru { format!("Код 2FA в Telegram: {m}.") } else { format!("2FA code in Telegram: {m}.") },
                        Err(e) => format!("⚠️ {e:#}"),
                    })
                }
                Some(_) => plain(say(
                    "Ослабить защиту можно только в панели: Опции → «Код 2FA в Telegram» (иначе её выключил бы и тот, кто украл Telegram).",
                    "Protection can be loosened only in the panel: Options → \"2FA code in Telegram\" (else whoever stole the Telegram account could switch it off).",
                )),
                None => plain(if ru {
                    format!("Код 2FA в Telegram сейчас: {cur}.\nall — для каждого действия на компьютерах; risky — только для того, что меняет диски, пакеты, систему, доступы или ферму; off — никогда.\n/2fa all — строже (из чата можно только усилить; ослабить — в панели, Опции).")
                } else {
                    format!("2FA code in Telegram now: {cur}.\nall — for every action on computers; risky — only for what changes disks, packages, the system, access or the farm; off — never.\n/2fa all — stricter (the chat can only tighten it; loosen it in the panel, Options).")
                }),
            }
        }
        "ssh2fa" => match args.first().map(|x| x.to_lowercase()).as_deref() {
            Some("on") => plain(match ssh_2fa_switch(st, true).await {
                Ok(r) => format!("{}\n{}", if ru { "🔐 Двухфакторный SSH включён: после пароля или ключа SSH спросит код из того же приложения, что и панель." } else { "🔐 Two-factor SSH is on: after the password or key, SSH asks for the code from the same app as the panel." }, r.join("\n")),
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            }),
            Some("off") => Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::Ssh2faOff), open: None }),
            _ => {
                let s = st.settings.read().unwrap().clone();
                plain(if ru {
                    format!("Двухфакторный SSH: {}. Компьютеры: {}.\n/ssh2fa on — включить на всех Linux-компьютерах фермы (нужен 2FA панели), /ssh2fa off — выключить.", if s.ssh_2fa { "вкл" } else { "выкл" }, if s.ssh_2fa_nodes.is_empty() { "—".into() } else { s.ssh_2fa_nodes.join(", ") })
                } else {
                    format!("Two-factor SSH: {}. Computers: {}.\n/ssh2fa on — turn on for every Linux computer of the farm (needs the panel's 2FA), /ssh2fa off — turn off.", if s.ssh_2fa { "on" } else { "off" }, if s.ssh_2fa_nodes.is_empty() { "—".into() } else { s.ssh_2fa_nodes.join(", ") })
                })
            }
        },
        "vpn" => plain(vpn_cmd(st, &args, ru).await),
        "option" => {
            let key = args.first().map(|x| x.to_lowercase()).unwrap_or_default();
            let on = match args.get(1).map(|x| x.to_lowercase()).as_deref() {
                Some("on") | Some("вкл") => Some(true),
                Some("off") | Some("выкл") => Some(false),
                _ => None,
            };
            let mut s = st.settings.read().unwrap().clone();
            // The "farm is online" email: paused or back, its mail settings kept.
            let email = key == "notify" && on.is_some() && s.notify.is_some();
            if email {
                if let (Some(n), Some(v)) = (s.notify.as_mut(), on) {
                    n.off = !v;
                }
            }
            match on {
                Some(v) if email || s.options.set(&key, v) => match st.save_settings(s) {
                    Ok(()) => {
                        tracing::info!(option = %key, on = v, "farm option changed from the chat");
                        // The list again, with its buttons: the next switch is one tap away.
                        let mut r = options_reply(st, ru);
                        r.text = format!(
                            "{}\n\n{}",
                            if ru { format!("Готово: {key} — {}.", if v { "вкл" } else { "выкл" }) } else { format!("Done: {key} is {}.", if v { "on" } else { "off" }) },
                            r.text
                        );
                        Some(r)
                    }
                    Err(e) => plain(format!("⚠️ {e:#}")),
                },
                _ => plain(say("Пример: /option auto_place off (список — /options)", "Example: /option auto_place off (the list: /options)")),
            }
        }
        "discover" => {
            let a: Vec<String> = args.iter().map(|x| x.to_lowercase()).collect();
            let mut s = st.settings.read().unwrap().clone();
            match a.first().map(String::as_str) {
                Some("off") => {
                    let _ = set_discovery(&mut s.options, false, false, "chat");
                    plain(match st.save_settings(s) {
                        Ok(()) => say("Поиск устройств выключен: ферма больше не смотрит сеть.", "Finding devices is off: the farm no longer looks at the network."),
                        Err(e) => format!("⚠️ {e:#}"),
                    })
                }
                Some("on") if a.get(1).is_some_and(|x| x == "mine" || x == "моя") => {
                    let _ = set_discovery(&mut s.options, true, true, "chat");
                    plain(match st.save_settings(s) {
                        Ok(()) => say(
                            "Поиск устройств включён: раз в минуту ферма смотрит свою сеть (адреса DHCP, ARP, ONVIF) и сообщает о новых устройствах. Выключить: /discover off",
                            "Finding devices is on: once a minute the farm looks at its network (DHCP addresses, ARP, ONVIF) and tells you about new devices. Turn off: /discover off",
                        ),
                        Err(e) => format!("⚠️ {e:#}"),
                    })
                }
                _ => plain(say(
                    "Поиск устройств опрашивает каждое устройство в сети, к которой подключена ферма: камеры по ONVIF и 25 портов у каждого. Делайте это только в своей сети или с разрешения её владельца — не в сети отеля, офиса или кафе.\n\
Включить, если это ваша сеть или у вас есть разрешение: /discover on mine\n\
Выключить: /discover off",
                    "Finding devices asks every device on the network the farm is plugged into: cameras over ONVIF and 25 ports on each. Do it only on your own network or with its owner's permission — not on a hotel, office or café network.\n\
Turn on, if it is your network or you have permission: /discover on mine\n\
Turn off: /discover off",
                )),
            }
        }
        "adopt" => match args.first() {
            Some(key) => plain(match adopt_found(st, key, args.get(1).map(|x| x.to_string()), args.get(2).map(|x| x.to_string()), ru).await {
                Ok((d, next)) => {
                    if ru {
                        format!("✅ «{}» ({}) подключено: приложения фермы видят его по имени. {next}", d.name, d.address)
                    } else {
                        format!("✅ \"{}\" ({}) connected: farm apps reach it by name. {next}", d.name, d.address)
                    }
                }
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            }),
            None => plain(say("Пример: /adopt 10.77.0.23 [имя] [nas|printer|camera|server|other] (что найдено — /found)", "Example: /adopt 10.77.0.23 [name] [nas|printer|camera|server|other] (what was found: /found)")),
        },
        "hide" => match args.first() {
            Some(key) => plain(match hide_found(st, key) {
                Ok(ip) => if ru { format!("Скрыто: {ip}. Больше не напомню.") } else { format!("Hidden: {ip}. It will not be announced again.") },
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            }),
            None => plain(say("Пример: /hide 10.77.0.23", "Example: /hide 10.77.0.23")),
        },
        "result" => match args.first() {
            Some(name) => plain(match st.kube.job_result(name, 200).await {
                Ok(r) if r.trim().is_empty() => say("Вывода пока нет: части ещё не начали работу.", "No output yet: the parts have not started."),
                Ok(r) => brain::tail(&r, 3800).to_string(),
                Err(e) => format!("⚠️ {}", brain::tail(&format!("{e:#}"), 300)),
            }),
            None => plain(say("Пример: /result split-ab12cd (имена — /jobs)", "Example: /result split-ab12cd (names: /jobs)")),
        },
        "translate" => plain(match args.split_first() {
            Some((code, name)) => {
                let code = code.to_lowercase();
                let s = brain_settings(st);
                // The same test as everywhere else: a key of its own, a chain of providers, or local only.
                if s.api_key.is_empty() && s.planner_chain.is_empty() && !s.local_only {
                    say("Сначала подключите ИИ (/key или /ai): он и переведёт.", "Connect an AI first (/key or /ai): it does the translating.")
                } else {
                    match lang::start_ai(st.clone(), code.clone(), name.join(" ")) {
                        Ok(0) => if ru {
                            format!("✅ В языке «{code}» всё уже переведено.")
                        } else {
                            format!("✅ Everything in \"{code}\" is translated already.")
                        },
                        Ok(n) => if ru {
                            format!("🌐 ИИ переводит интерфейс на «{code}»: {n} текстов, частями по 40 — несколько минут. Процент растёт в «Настройки → Языки»; когда закончит, напишу. Файл: lang/{code}.json на главном компьютере, копия — в кластере для остальных управляющих.")
                        } else {
                            format!("🌐 The AI is translating the interface into \"{code}\": {n} texts, 40 at a time — a few minutes. The share grows in Settings → Languages; I will write when it is done. File: lang/{code}.json on the main computer, a copy in the cluster for the other control computers.")
                        },
                        Err(e) => format!("⚠️ {e}"),
                    }
                }
            }
            None => say(
                "Перевести всю ферму на другой язык силами подключённого ИИ:\n/translate es — на испанский (fr, de, it, pt-br, zh, ja, tr, uk, ro…)\n/translate es Español — с названием языка\nЕщё раз та же команда — доперевести то, что добавилось после обновления.",
                "Translate the whole farm into another language with the connected AI:\n/translate es — into Spanish (fr, de, it, pt-br, zh, ja, tr, uk, ro…)\n/translate es Español — with the language's name\nThe same command again finishes what was added after an update.",
            ),
        }),
        "name" | "rename" => plain(match args.as_slice() {
            [who, new] => {
                let rows = st.db.lock().unwrap().list().unwrap_or_default();
                let target = resolve_node(st, who.trim_start_matches('@'));
                match rows.iter().find(|n| n.name.eq_ignore_ascii_case(&target) || n.node_id.starts_with(*who)) {
                    Some(n) => match set_node_label(st, &n.node_id, if *new == "-" { "" } else { new }) {
                        Ok(()) => {
                            if ru {
                                format!("✅ {} теперь @{} — например: @{} df -h", n.name, new.trim_start_matches('@'), new.trim_start_matches('@'))
                            } else {
                                format!("✅ {} is now @{} — e.g. @{} df -h", n.name, new.trim_start_matches('@'), new.trim_start_matches('@'))
                            }
                        }
                        Err(e) => format!("⚠️ {e}"),
                    },
                    None => say(&format!("⚠️ Нет компьютера «{who}». Список: /nodes"), &format!("⚠️ No computer \"{who}\". List: /nodes")),
                }
            }
            _ => {
                let first = st.db.lock().unwrap().list().unwrap_or_default().into_iter().find(|n| n.status == NodeStatus::Active).map(|n| n.name).unwrap_or_else(|| "pc-long-name".into());
                say(
                    &format!("Короткое имя компьютеру: /name {first} laptop — дальше @laptop df -h. Убрать: /name laptop -"),
                    &format!("A short name for a computer: /name {first} laptop — then @laptop df -h. Remove: /name laptop -"),
                )
            }
        }),
        "update" => {
            if args.first() == Some(&"log") {
                let u = update_state(st);
                return plain(format!("{}\n{}", u["last"].as_str().unwrap_or("—"), u["log"].as_str().unwrap_or("")));
            }
            // "/update files": that app gets the catalog's current version again; its data stays.
            if let Some(n) = args.first().filter(|n| st.find_app(n).is_some()) {
                let installed = st.kube.app_statuses(st.kube.catalog()).await.map(|l| l.iter().any(|a| a.installed && a.app.name == **n)).unwrap_or(false);
                if !installed {
                    return plain(if ru { format!("Приложение {n} не установлено: /install {n}") } else { format!("The app {n} is not installed: /install {n}") });
                }
                return plain(match install_app_named(st, n, false, "").await {
                    Ok(()) => {
                        if ru {
                            format!("📦 Обновляю приложение {n}: версия из каталога фермы, данные остаются. Проверить: /apps")
                        } else {
                            format!("📦 Updating the app {n} to the farm catalog's version; its data stays. Check: /apps")
                        }
                    }
                    Err(AppError(_, e)) => format!("⚠️ {e}"),
                });
            }
            plain(match request_update(st) {
                Ok(()) => say(
                    "🔄 Обновляюсь из последнего релиза: программы фермы перезапустятся сами, данные и настройки остаются. Итог: /update log через пару минут.",
                    "🔄 Updating from the latest release: the farm's programs restart by themselves; data and settings stay. Result: /update log in a couple of minutes.",
                ),
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            })
        }
        "remove" => {
            let Some(n) = args.first() else { return plain(say("Пример: /remove cctv", "Example: /remove cctv")) };
            if st.find_app(n).is_none() {
                return plain(say("Нет такого приложения. Список: /apps", "No such app. List: /apps"));
            }
            Some(Reply { text: String::new(), secret: false, keyboard: None, danger: Some(Danger::RemoveApp(n.to_string())), open: None })
        }
        _ => None,
    }
}

/// /ai test [name]: one short question to each AI of the chain (or the named one), the answer or
/// the reason in plain words.
async fn ai_test(st: &AppState, name: Option<&str>, ru: bool) -> String {
    let s = st.settings.read().unwrap().brain.clone().unwrap_or_default();
    let mut list: Vec<(String, brain::Model)> = vec![];
    match name {
        Some(n) => {
            let Some(p) = brain::all_providers(&s).into_iter().find(|p| p.name == n) else {
                return if ru { format!("⚠️ Нет ИИ «{n}»: /ai") } else { format!("⚠️ No AI \"{n}\": /ai") };
            };
            let model = s
                .planner_chain
                .iter()
                .chain(s.verifier_chain.iter())
                .find_map(|c| c.strip_prefix(&format!("{n}/")).map(String::from))
                .unwrap_or_else(|| s.planner_model.clone());
            list.push((format!("{n}/{model}"), brain::Model { url: p.base_url, key: p.api_key, model, workspace: p.workspace }));
        }
        None => {
            for c in s.planner_chain.iter() {
                if let Some(m) = brain::resolve(&s, c) {
                    list.push((c.clone(), m));
                }
            }
            if list.is_empty() {
                list.push((format!("main/{}", s.planner_model), brain::planner(&s)));
            }
        }
    }
    let http = reqwest::Client::new();
    let ask = [serde_json::json!({ "role": "user", "content": "Reply with one word: OK" })];
    let mut out = vec![if ru { "🧪 Проверка ИИ:".to_string() } else { "🧪 AI check:".to_string() }];
    for (label, m) in list {
        let t0 = std::time::Instant::now();
        match tokio::time::timeout(std::time::Duration::from_secs(60), brain::chat(&http, &m, &ask, None)).await {
            Ok(Ok((msg, _, _))) => {
                let a: String = msg["content"].as_str().unwrap_or("").chars().take(40).collect();
                out.push(format!("✅ {label}: «{}» {:.1} {}", a.trim(), t0.elapsed().as_secs_f32(), if ru { "с" } else { "s" }));
            }
            Ok(Err(e)) => {
                let e = format!("{e:#}");
                out.push(format!("❌ {label}: {}", e.chars().take(300).collect::<String>()));
                if let Some(h) = brain::explain(&e, ru) {
                    out.push(format!("   💡 {h}"));
                }
            }
            Err(_) => out.push(format!("❌ {label}: {}", if ru { "нет ответа за минуту" } else { "no answer in a minute" })),
        }
    }
    out.join("\n")
}

/// /voice: speech to text for voice messages. /voice openai|groq [KEY] · /voice farm · /voice
/// URL KEY MODEL · /voice off.
fn voice_cmd(st: &AppState, args: &[&str], ru: bool) -> String {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let b = st.settings.read().unwrap().brain.clone().unwrap_or_default();
    // A key already given for that service as an AI is used again.
    let known_key = |svc: &str| b.providers.iter().find(|p| p.name == svc).map(|p| p.api_key.clone()).unwrap_or_default();
    let set = |url: &str, key: &str, model: &str| {
        edit_brain(st, |x| {
            x.stt_url = url.to_string();
            x.stt_key = key.to_string();
            if !model.is_empty() {
                x.stt_model = model.to_string();
            }
            Ok(String::new())
        })
    };
    let r = match args.first().map(|x| x.to_lowercase()).as_deref() {
        None | Some("status") => {
            return if b.stt_url.is_empty() {
                say(
                    "🎙 Голосовые выключены. Включить:\n/voice openai КЛЮЧ — Whisper от OpenAI\n/voice groq КЛЮЧ — Whisper на Groq (быстро, есть бесплатный лимит)\n/voice farm — своё приложение «Распознавание речи» (сначала /install speech), ничего не уходит из дома\n/voice АДРЕС/v1 КЛЮЧ МОДЕЛЬ — любой совместимый сервис\nЕсли ключ OpenAI или Groq уже дан для ИИ, его можно не писать.",
                    "🎙 Voice messages are off. To switch them on:\n/voice openai KEY — OpenAI's Whisper\n/voice groq KEY — Whisper on Groq (fast, has a free tier)\n/voice farm — the farm's own \"Speech to text\" app (/install speech first); nothing leaves home\n/voice ADDRESS/v1 KEY MODEL — any compatible service\nIf the OpenAI or Groq key was already given for the AI, it can be left out.",
                )
            } else {
                format!(
                    "🎙 {} {} · {} · {}",
                    say("Голосовые включены:", "Voice messages on:"),
                    b.stt_url,
                    b.stt_model,
                    say("выключить: /voice off", "switch off: /voice off")
                )
            };
        }
        Some("off") | Some("выкл") => set("", "", ""),
        Some("openai") => {
            let key = args.get(1).map(|k| k.to_string()).unwrap_or_else(|| known_key("openai"));
            if key.is_empty() {
                return say("Нужен ключ: /voice openai sk-…", "A key is needed: /voice openai sk-…");
            }
            set("https://api.openai.com/v1", &key, "whisper-1")
        }
        Some("groq") => {
            let key = args.get(1).map(|k| k.to_string()).unwrap_or_else(|| known_key("groq"));
            if key.is_empty() {
                return say("Нужен ключ: /voice groq gsk_…", "A key is needed: /voice groq gsk_…");
            }
            set("https://api.groq.com/openai/v1", &key, "whisper-large-v3-turbo")
        }
        Some("farm") | Some("local") => set("http://127.0.0.1:30800/v1", "", "Systran/faster-whisper-small"),
        Some(u) if u.starts_with("http://") || u.starts_with("https://") => {
            let key = args.get(1).copied().filter(|k| *k != "-").unwrap_or("");
            set(args[0], key, args.get(2).copied().unwrap_or(""))
        }
        Some(_) => {
            return say(
                "Как: /voice openai КЛЮЧ · /voice groq КЛЮЧ · /voice farm · /voice off",
                "Usage: /voice openai KEY · /voice groq KEY · /voice farm · /voice off",
            )
        }
    };
    match r {
        Ok(_) if args.first().is_some_and(|a| *a == "off" || *a == "выкл") => say("🔇 Голосовые выключены.", "🔇 Voice messages off."),
        Ok(_) => say(
            "🎙 Готово: присылайте голосовые — ферма превратит их в текст и выполнит.",
            "🎙 Done: send voice messages, the farm turns them into text and acts on them.",
        ),
        Err(e) => format!("⚠️ {e}"),
    }
}

fn ai_help(ru: bool) -> String {
    if ru {
        "🤖 ИИ фермы:\n/ai — подключить ИИ по шагам (сервис, ключ, модель кнопкой)\n/ai status — какие ИИ подключены, кто работает и кто проверяет\n/ai test [имя] — спросить каждый ИИ, ответ или причина ошибки простыми словами\n/ai remove имя — убрать ИИ целиком; /ai remove имя/модель — только эту модель\n/ai имя ключ модель — подключить одной строкой (модель: opus, sonnet, haiku…)\n/ai workspace anthropic wrkspc_… — ключ Anthropic без рабочего пространства\n/new — новый разговор, /chats — прошлые"
            .into()
    } else {
        "🤖 The farm's AI:\n/ai — connect an AI step by step (service, key, model by button)\n/ai status — which AIs are connected, who works and who checks\n/ai test [name] — ask each AI: the answer, or the reason in plain words\n/ai remove name — remove an AI; /ai remove name/model — only that model\n/ai name key model — connect in one line (model: opus, sonnet, haiku…)\n/ai workspace anthropic wrkspc_… — an Anthropic key without a workspace\n/new — a new conversation, /chats — earlier ones"
            .into()
    }
}

fn ai_status(st: &AppState, ru: bool) -> String {
    let b = st.settings.read().unwrap().brain.clone().unwrap_or_default();
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let mut out = vec![say("🤖 ИИ фермы", "🤖 The farm's AI")];
    if b.local_only {
        out.push(say("🏠 Только локальная модель: ", "🏠 Local model only: ") + &b.local_model);
    }
    let workers: Vec<String> = if b.planner_chain.is_empty() { vec![format!("main/{}", b.planner_model)] } else { b.planner_chain.clone() };
    out.push(format!("{} {}", say("Работает (по очереди):", "Works (in turn):"), workers.join(" → ")));
    let check = match b.verifier.as_str() {
        "off" => say("не проверяет", "no check"),
        "local" => format!("local/{}", b.local_model),
        _ if b.verifier_chain.is_empty() => format!("main/{}", b.verifier_model),
        _ => b.verifier_chain.join(" → "),
    };
    out.push(format!("{} {check}", say("Проверяет:", "Checks:")));
    out.push(say("Подключены:", "Connected:"));
    if !b.api_key.is_empty() {
        out.push(format!("• deepseek (main) · {}", say("ключ есть", "key set")));
    }
    for p in &b.providers {
        let host = p.base_url.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or("").to_string();
        out.push(format!(
            "• {} · {host} · {}{}",
            p.name,
            if p.api_key.is_empty() { say("без ключа", "no key") } else { say("ключ есть", "key set") },
            if p.workspace.is_empty() { String::new() } else { format!(" · {}", p.workspace) }
        ));
    }
    if b.api_key.is_empty() && b.providers.is_empty() {
        out.push(say("— никого. Подключить: /ai", "— none. Connect one: /ai"));
    }
    out.push(say("Проверить связь: /ai test · команды: /ai help", "Check them: /ai test · commands: /ai help"));
    out.join("\n")
}

/// /ai remove NAME (the whole AI) or /ai remove NAME/MODEL (that model only).
fn ai_remove(st: &AppState, what: Option<&str>, ru: bool) -> String {
    let Some(what) = what else {
        return if ru {
            "Как: /ai remove имя или /ai remove имя/модель (список — /ai status)".into()
        } else {
            "Usage: /ai remove name or /ai remove name/model (the list: /ai status)".into()
        };
    };
    let r = edit_brain(st, |b| {
        if let Some((n, m)) = what.split_once('/') {
            let spec = format!("{n}/{}", presets::model_name(n, m));
            let before = b.planner_chain.len() + b.verifier_chain.len();
            b.planner_chain.retain(|c| *c != spec);
            b.verifier_chain.retain(|c| *c != spec);
            if b.planner_chain.len() + b.verifier_chain.len() == before {
                return Err(if ru {
                    format!("Модели {spec} в цепочке нет (/ai status)")
                } else {
                    format!("No {spec} in the chain (/ai status)")
                });
            }
            return Ok(if ru { format!("🗑 {spec} убрана. Сейчас: /ai status") } else { format!("🗑 {spec} removed. Now: /ai status") });
        }
        let n = what.to_lowercase();
        if n == "deepseek" || n == "main" {
            b.api_key.clear();
            b.planner_chain.retain(|c| !c.starts_with("main/"));
            b.verifier_chain.retain(|c| !c.starts_with("main/"));
            return Ok(if ru { "🗑 Ключ DeepSeek убран.".into() } else { "🗑 The DeepSeek key removed.".into() });
        }
        if !b.providers.iter().any(|p| p.name == n) {
            return Err(if ru { format!("Нет ИИ «{n}» (/ai status)") } else { format!("No AI \"{n}\" (/ai status)") });
        }
        b.providers.retain(|p| p.name != n);
        let mine = format!("{n}/");
        b.planner_chain.retain(|c| !c.starts_with(&mine));
        b.verifier_chain.retain(|c| !c.starts_with(&mine));
        Ok(if ru { format!("🗑 ИИ «{n}» убран вместе с ключом.") } else { format!("🗑 AI \"{n}\" removed with its key.") })
    });
    r.unwrap_or_else(|e| format!("⚠️ {e}"))
}

/// /ai workspace NAME wrkspc_…: an Anthropic key that is not bound to a workspace.
fn ai_workspace(st: &AppState, args: &[&str], ru: bool) -> String {
    let (Some(n), Some(w)) = (args.first(), args.get(1)) else {
        return if ru { "Как: /ai workspace anthropic wrkspc_…".into() } else { "Usage: /ai workspace anthropic wrkspc_…".into() };
    };
    let w = if *w == "-" { "" } else { *w };
    if !w.is_empty() && (!w.starts_with("wrkspc_") || w.len() > 64 || !w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
        return if ru {
            "⚠️ ID рабочего пространства начинается с wrkspc_".into()
        } else {
            "⚠️ A workspace ID starts with wrkspc_".into()
        };
    }
    let r = edit_brain(st, |b| match b.providers.iter_mut().find(|p| p.name == *n) {
        Some(p) => {
            p.workspace = w.to_string();
            Ok(if ru {
                format!("✅ {n}: рабочее пространство {}. Проверить: /ai test {n}", if w.is_empty() { "убрано" } else { w })
            } else {
                format!("✅ {n}: workspace {}. Check: /ai test {n}", if w.is_empty() { "removed" } else { w })
            })
        }
        None => Err(if ru { format!("Нет ИИ «{n}»") } else { format!("No AI \"{n}\"") }),
    });
    r.unwrap_or_else(|e| format!("⚠️ {e}"))
}

fn add_ai(st: &AppState, args: &[&str], ru: bool) -> Result<String, String> {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let usage = || {
        say(
            "Пример: /ai openrouter sk-or-… qwen/qwen3-coder\nили: /ai имя https://адрес/v1 ключ модель",
            "Example: /ai openrouter sk-or-… qwen/qwen3-coder\nor: /ai name https://address/v1 key model",
        )
    };
    let name = args.first().ok_or_else(usage)?.to_lowercase();
    if !ident_ok(&name) || name == "main" || name == "local" {
        return Err(say("Имя: латиница, цифры, - _ (не main и не local).", "Name: letters, digits, - _ (not main or local)."));
    }
    let with_url = args.get(1).is_some_and(|u| u.starts_with("http://") || u.starts_with("https://"));
    let model_at = if with_url { 3 } else { 2 };
    let joined;
    let args: Vec<&str> = if args.len() > model_at + 1 {
        // "Claude sonnet": the model name typed with a space.
        joined = args[model_at..].join(" ");
        args[..model_at].iter().copied().chain(std::iter::once(joined.as_str())).collect()
    } else {
        args.to_vec()
    };
    let (url, key, model) = match args.get(1) {
        Some(u) if u.starts_with("http://") || u.starts_with("https://") => (u.to_string(), args.get(2).copied().ok_or_else(usage)?, args.get(3).copied()),
        Some(k) => {
            let url = presets::ai(&name).filter(|p| !p.local).map(|p| p.url.to_string()).ok_or_else(|| {
                say(
                    "Такого готового нет: добавь адрес API, например /ai имя https://адрес/v1 ключ модель",
                    "Not a ready one: give its API address, e.g. /ai name https://address/v1 key model",
                )
            })?;
            (url, *k, args.get(2).copied())
        }
        None => return Err(usage()),
    };
    let key = if key == "-" { "" } else { key };
    let friendly = model.map(|m| presets::model_name(&name, m));
    let model = friendly.as_deref();
    if let Some(m) = model.filter(|m| m.contains(char::is_whitespace) || m.chars().any(|c| c.is_uppercase()) && name == "anthropic") {
        return Err(if ru {
            format!("«{m}» — не имя модели. Имя — как в документации сервиса, без пробелов (например claude-sonnet-5-5); «-» — взять готовую.")
        } else {
            format!("\"{m}\" is not a model name. The name as in the service's docs, no spaces (e.g. claude-sonnet-5-5); \"-\" for the ready one.")
        });
    }
    if name == "deepseek" {
        return edit_brain(st, |b| {
            b.api_key = key.to_string();
            if let Some(m) = model {
                b.planner_model = m.to_string();
            }
            Ok(say("✅ Ключ DeepSeek сохранён.", "✅ DeepSeek key saved."))
        });
    }
    edit_brain(st, |b| {
        let workspace = b.providers.iter().find(|p| p.name == name).map(|p| p.workspace.clone()).unwrap_or_default();
        b.providers.retain(|p| p.name != name);
        b.providers.push(brain::Provider { name: name.clone(), base_url: url, api_key: key.to_string(), workspace });
        let mut note = String::new();
        if let Some(m) = model {
            let spec = format!("{name}/{m}");
            // Connected again: its new model replaces the old one, nothing piles up.
            let mine = format!("{name}/");
            b.planner_chain.retain(|c| !c.starts_with(&mine));
            b.verifier_chain.retain(|c| !c.starts_with(&mine));
            // Without the main key this AI does the work; with it, it is the backup.
            if b.api_key.is_empty() {
                b.planner_chain.retain(|c| c != &spec);
                b.planner_chain.insert(0, spec.clone());
                if b.verifier_chain.is_empty() {
                    b.verifier_chain.push(spec.clone());
                }
                note = say(" Он теперь основной исполнитель.", " It is now the main worker.");
            } else if !b.planner_chain.contains(&spec) {
                if b.planner_chain.is_empty() {
                    b.planner_chain.push(format!("main/{}", b.planner_model));
                }
                b.planner_chain.push(spec);
                note = say(" Он подхватит работу, если DeepSeek не ответит.", " It takes over when DeepSeek does not answer.");
            }
        } else if b.api_key.is_empty() {
            note = say(" Укажи модель, чтобы он начал работать: /ai имя ключ модель.", " Give a model so it starts working: /ai name key model.");
        }
        Ok(if ru {
            format!("✅ ИИ «{name}» подключён.{note} Проверить: /ai test {name}")
        } else {
            format!("✅ AI \"{name}\" connected.{note} Check it: /ai test {name}")
        })
    })
}

fn status(st: &AppState, ru: bool) -> String {
    let b = brain_settings(st);
    let ai = if !b.api_key.is_empty() || !b.planner_chain.is_empty() || b.local_only {
        if ru {
            "🤖 ИИ подключён"
        } else {
            "🤖 AI connected"
        }
    } else if ru {
        "🤖 ИИ не подключён: /key или /ai"
    } else {
        "🤖 No AI yet: /key or /ai"
    };
    if st.cfg.standalone {
        return ai.to_string();
    }
    let nodes = st.db.lock().unwrap().list().unwrap_or_default();
    let count = |s: NodeStatus| nodes.iter().filter(|n| n.status == s).count();
    let active: Vec<_> = nodes.iter().filter(|n| n.status == NodeStatus::Active && n.host.is_none()).collect();
    let threads: u64 = active.iter().map(|n| n.passport.cpu_threads as u64).sum();
    let ram: u64 = active.iter().map(|n| n.passport.ram_gb()).sum();
    if ru {
        format!(
            "🖥 Узлов в работе: {} из {}\n⏳ Ждут одобрения: {}\n🔴 Без связи: {}\n⚙️ Потоков: {threads}, памяти: {ram} ГБ\n{ai}",
            active.len(),
            nodes.iter().filter(|n| n.status != NodeStatus::Retired).count(),
            count(NodeStatus::Pending),
            count(NodeStatus::Offline)
        )
    } else {
        format!(
            "🖥 Nodes up: {} of {}\n⏳ Waiting for approval: {}\n🔴 Offline: {}\n⚙️ Threads: {threads}, memory: {ram} GB\n{ai}",
            active.len(),
            nodes.iter().filter(|n| n.status != NodeStatus::Retired).count(),
            count(NodeStatus::Pending),
            count(NodeStatus::Offline)
        )
    }
}

fn ago(t: Option<u64>, ru: bool) -> String {
    let Some(t) = t else { return "—".into() };
    let d = now().saturating_sub(t);
    match (d, ru) {
        (0..=59, true) => format!("{d} с назад"),
        (0..=59, false) => format!("{d} s ago"),
        (60..=3599, true) => format!("{} мин назад", d / 60),
        (60..=3599, false) => format!("{} min ago", d / 60),
        (_, true) => format!("{} ч назад", d / 3600),
        (_, false) => format!("{} h ago", d / 3600),
    }
}

/// "/status": the farm in one screen — totals, then every computer: state, system,
/// resources, apps and windows on it. "@pc /status": one computer in full.
async fn status_full(st: &AppState, ru: bool) -> String {
    let head = status(st, ru);
    if st.cfg.standalone {
        return head;
    }
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let apps = st.all_apps();
    let statuses = st.kube.app_statuses(&apps).await.unwrap_or_default();
    let windows = crate::sessions::list(st).await;
    let jobs = st.kube.job_statuses().await.unwrap_or_default();
    let set = st.settings.read().unwrap().clone();
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let mut out = vec![head];
    // The farm as a whole.
    let installed: Vec<String> = statuses.iter().filter(|x| x.installed).map(|x| format!("{}{}", x.app.name, if x.ready { "" } else { " ⏳" })).collect();
    out.push(format!("📦 {}: {}", say("Приложения", "Apps"), if installed.is_empty() { say("нет (/apps)", "none (/apps)") } else { installed.join(", ") }));
    if !jobs.is_empty() {
        out.push(format!("🧮 {}: {}", say("Вычисления", "Computations"), jobs.len()));
    }
    if !windows.is_empty() {
        out.push(format!("🪟 {}: {}", say("Окна программ", "Program windows"), windows.len()));
    }
    let vpn_farm = set.vpn.farm.is_some();
    let vpn_pt = set.vpn.pentest.is_some();
    out.push(format!(
        "🌐 VPN: {} · {}: {} · {}: {} · Telegram 2FA: {}",
        if vpn_farm {
            say("ферма через внешний VPN", "farm via outside VPN")
        } else if vpn_pt {
            say("только пентест-точка", "pentest point only")
        } else {
            say("выключен", "off")
        },
        say("SSH 2FA", "SSH 2FA"),
        if set.ssh_2fa { "on" } else { "off" },
        say("поиск устройств", "device search"),
        if set.options.discover_allowed { "on" } else { "off" },
        if set.tg_2fa.is_empty() { "risky" } else { set.tg_2fa.as_str() }
    ));
    if !set.devices.is_empty() {
        out.push(format!(
            "🔌 {}: {}",
            say("Внешние устройства", "External devices"),
            set.devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>().join(", ")
        ));
    }
    // Every computer, short.
    out.push(String::new());
    let live: Vec<_> = rows.iter().filter(|n| n.status != NodeStatus::Retired).collect();
    let single = live.iter().filter(|n| n.host.is_none()).count() == 1;
    for n in &live {
        out.push(node_lines(st, n, &statuses, &windows, ru, false, single));
    }
    out.push(say("\nПодробно по компьютеру: @имя /status", "\nOne computer in full: @name /status"));
    out.join("\n")
}

async fn node_status(st: &AppState, name: &str, ru: bool) -> String {
    let name = if THIS.contains(&name.to_lowercase().as_str()) {
        let local = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
        let rows = st.db.lock().unwrap().list().unwrap_or_default();
        rows.iter().find(|n| n.name.eq_ignore_ascii_case(&local)).or_else(|| rows.iter().find(|n| n.control_actual)).map(|n| n.name.clone()).unwrap_or(local)
    } else {
        resolve_node(st, name)
    };
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let Some(n) = rows.iter().find(|n| n.name.eq_ignore_ascii_case(&name) && n.status != NodeStatus::Retired) else {
        return if ru {
            format!("⚠️ Нет компьютера «{name}». Список: /nodes")
        } else {
            format!("⚠️ No computer \"{name}\". List: /nodes")
        };
    };
    let apps = st.all_apps();
    let statuses = st.kube.app_statuses(&apps).await.unwrap_or_default();
    let windows = crate::sessions::list(st).await;
    let single = rows.iter().filter(|n| n.status != NodeStatus::Retired && n.host.is_none()).count() == 1;
    let mut out = node_lines(st, n, &statuses, &windows, ru, true, single);
    // Open ports, asked on the computer itself (what listens, TCP and UDP).
    if n.status == NodeStatus::Active && n.host.is_none() {
        let target = if n.control_actual { None } else { Some(n.name.as_str()) };
        let (code, ports) = brain_exec(st, target, "ss -Htuln 2>/dev/null | awk '{print $1, $5}'", None).await;
        if code == 0 {
            out.push_str(&format!("\n   🚪 {}", open_ports_text(&ports, ru)));
        }
    }
    out
}

/// "tcp 0.0.0.0:22" lines from ss → "TCP 22 SSH, 7700 panel… · UDP 53 DNS…" (loopback-only left out).
fn open_ports_text(ss: &str, ru: bool) -> String {
    let name = |p: u16| match p {
        22 => "SSH",
        53 => "DNS",
        80 => "web",
        443 => "https",
        5353 => "mDNS",
        6443 => "k3s",
        7700 => {
            if ru {
                "панель"
            } else {
                "panel"
            }
        }
        8080 => {
            if ru {
                "файлы установки"
            } else {
                "install files"
            }
        }
        10250 => "kubelet",
        51820 => "flannel-wg",
        51830 => "VPN",
        21115..=21119 => "RustDesk",
        30000..=32767 => {
            if ru {
                "приложение"
            } else {
                "app"
            }
        }
        _ => "",
    };
    let mut tcp = std::collections::BTreeSet::new();
    let mut udp = std::collections::BTreeSet::new();
    for l in ss.lines() {
        let mut w = l.split_whitespace();
        let (Some(proto), Some(addr)) = (w.next(), w.next()) else { continue };
        if addr.starts_with("127.") || addr.starts_with("[::1]") || addr.contains("%lo") {
            continue;
        }
        let Some(port) = addr.rsplit(':').next().and_then(|p| p.parse::<u16>().ok()) else { continue };
        if proto.starts_with("tcp") {
            tcp.insert(port);
        } else {
            udp.insert(port);
        }
    }
    let show = |set: &std::collections::BTreeSet<u16>| {
        set.iter().map(|p| if name(*p).is_empty() { p.to_string() } else { format!("{p} {}", name(*p)) }).collect::<Vec<_>>().join(", ")
    };
    format!(
        "{}: TCP {} · UDP {}",
        if ru { "открытые порты" } else { "open ports" },
        if tcp.is_empty() { "—".into() } else { show(&tcp) },
        if udp.is_empty() { "—".into() } else { show(&udp) }
    )
}

/// One computer: state, system, resources, what runs on it; `full` adds disks, network, USB, GPU.
fn node_lines(
    st: &AppState,
    n: &crate::db::NodeRow,
    statuses: &[crate::orchestrator::AppStatus],
    windows: &[crate::sessions::Session],
    ru: bool,
    full: bool,
    // The only computer of the farm: every app runs on it, whatever name the cluster uses.
    single: bool,
) -> String {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let label = st.settings.read().unwrap().node_labels.get(&n.node_id).cloned();
    let shown = match &label {
        Some(l) => format!("@{l} ({})", n.name),
        None => format!("@{}", n.name),
    };
    let (icon, word) = match (n.status, n.asleep) {
        (_, true) => ("💤", say("спит", "asleep")),
        (NodeStatus::Active, _) => ("✅", say("работает", "up")),
        (NodeStatus::Pending, _) => ("⏳", say("ждёт одобрения", "waiting for approval")),
        (NodeStatus::Approved, _) => ("🔄", say("подключается", "joining")),
        (NodeStatus::Offline, _) => ("🔴", say("без связи", "offline")),
        (NodeStatus::Retired, _) => ("⚫", String::new()),
    };
    let p = &n.passport;
    let role = if n.control_actual { say(" · главный", " · control") } else { String::new() };
    let kind = match (&n.host, &p.vm_backend) {
        (Some(_), _) => say(" · личный компьютер", " · personal computer"),
        (_, Some(v)) if !v.is_empty() => format!(" · {} {v}", say("виртуалка", "VM")),
        _ => String::new(),
    };
    let os = format!("{} {}", p.os, p.os_version).trim().to_string();
    let hw = format!("{} {}", p.vendor, p.model).trim().to_string();
    let live = st.live.lock().unwrap().get(&n.node_id).copied();
    let disk = live
        .and_then(|l| l.0)
        .map(|d| format!("{} {}/{} {} ({}%)", say("диск", "disk"), (d.total_mb - d.free_mb) / 1024, d.total_mb / 1024, say("ГБ", "GB"), d.used_percent()))
        .unwrap_or_else(|| format!("{} {} {}", say("диск", "disk"), p.disk_total_gb(), say("ГБ", "GB")));
    let mem = match n.mem_available_mb {
        Some(free) => format!("RAM {:.1}/{} {}", (p.ram_mb.saturating_sub(free)) as f64 / 1024.0, p.ram_gb(), say("ГБ занято", "GB used")),
        None => format!("RAM {} {}", p.ram_gb(), say("ГБ", "GB")),
    };
    let load = n.load1.map(|l| format!(" · load {l:.1}")).unwrap_or_default();
    let temp = n.temp_c.map(|c| format!(" · {c:.0}°C")).unwrap_or_default();
    let bat = battery_text(st, &n.node_id, ru);
    let mut out = vec![
        format!("{icon} {shown} — {word}{role}{kind} · {}", ago(n.last_seen, ru)),
        format!("   🧠 {} · {} {} · {}", if os.is_empty() { "?".into() } else { os }, p.cpu_threads, say("потоков", "threads"), p.cpu_model.trim()),
        format!("   📊 {} · {}{load}{temp}{bat}", mem.trim(), disk),
    ];
    if full && !hw.is_empty() {
        out.push(format!("   🏷 {hw}"));
    }
    let here: Vec<String> = statuses
        .iter()
        .filter(|x| x.installed && (x.node.as_deref().is_some_and(|z| z.eq_ignore_ascii_case(&n.name)) || (single && n.host.is_none())))
        .map(|x| format!("{} :{}{}", x.app.name, x.app.node_port, if x.ready { "" } else { " ⏳" }))
        .collect();
    out.push(format!("   📦 {}: {}", say("приложения", "apps"), if here.is_empty() { say("нет", "none") } else { here.join(", ") }));
    let is_local = n.control_actual;
    let wins: Vec<String> =
        windows.iter().filter(|w| w.node.eq_ignore_ascii_case(&n.name) || (w.node.is_empty() && is_local)).map(|w| format!("{} ({})", w.title, w.id)).collect();
    if !wins.is_empty() {
        out.push(format!("   🪟 {}: {}", say("окна", "windows"), wins.join(", ")));
    }
    if !p.rustdesk_id.is_empty() {
        out.push(format!("   🖥 RustDesk ID: {}", p.rustdesk_id));
    }
    if full {
        if !p.disks.is_empty() {
            out.push(format!(
                "   💽 {}: {}",
                say("диски", "disks"),
                p.disks
                    .iter()
                    .map(|d| format!("{} {} {}{}", d.name, d.size_gb, say("ГБ", "GB"), if d.rotational { " HDD" } else { " SSD" }))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let ip = n.last_ip.clone().or_else(|| n.address.clone()).unwrap_or_default();
        if !ip.is_empty() || !p.nics.is_empty() {
            out.push(format!("   🌐 {} {ip} · {}", say("адрес", "address"), p.nics.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join(", ")));
        }
        if !p.gpus.is_empty() {
            out.push(format!("   🎮 GPU: {}", p.gpus.join(", ")));
        }
        if !p.usb.is_empty() {
            out.push(format!("   🔌 USB: {}", p.usb.iter().map(|u| u.name.clone()).collect::<Vec<_>>().join(", ")));
        }
        out.push(format!(
            "   {} @{} /help · {} @{} df -h",
            say("Команды:", "Commands:"),
            label.as_deref().unwrap_or(&n.name),
            say("например", "e.g."),
            label.as_deref().unwrap_or(&n.name)
        ));
    }
    out.join("\n")
}

fn nodes(st: &AppState, ru: bool) -> String {
    if st.cfg.standalone {
        return if ru { "Это компьютер без фермы.".into() } else { "This computer has no farm.".into() };
    }
    let labels = st.settings.read().unwrap().node_labels.clone();
    let list = st.db.lock().unwrap().list().unwrap_or_default();
    let mut out = vec![];
    for n in list.iter().filter(|n| n.status != NodeStatus::Retired) {
        let (icon, word) = match (n.status, n.asleep) {
            (_, true) => ("💤", if ru { "спит" } else { "asleep" }),
            (NodeStatus::Active, _) => ("✅", if ru { "работает" } else { "up" }),
            (NodeStatus::Pending, _) => ("⏳", if ru { "ждёт одобрения" } else { "waiting for approval" }),
            (NodeStatus::Approved, _) => ("🔄", if ru { "подключается" } else { "joining" }),
            (NodeStatus::Offline, _) => ("🔴", if ru { "без связи" } else { "offline" }),
            (NodeStatus::Retired, _) => ("⚫", ""),
        };
        let crown = if n.control_actual {
            if ru {
                " · главный"
            } else {
                " · control"
            }
        } else {
            ""
        };
        let p = &n.passport;
        let load = n.load1.map(|l| format!(" · load {l:.1}")).unwrap_or_default();
        let temp = n.temp_c.map(|c| format!(" · {c:.0}°C")).unwrap_or_default();
        let bat = battery_text(st, &n.node_id, ru);
        let shown = match labels.get(&n.node_id) {
            Some(l) => format!("@{l} ({})", n.name),
            None => format!("@{}", n.name),
        };
        out.push(format!(
            "{icon} {} — {word}{crown}\n   {} {} · {} {} · {} {}{load}{temp}{bat} · {}",
            shown,
            p.cpu_threads,
            if ru { "потоков" } else { "threads" },
            p.ram_gb(),
            if ru { "ГБ" } else { "GB" },
            p.disk_total_gb(),
            if ru { "ГБ диска" } else { "GB disk" },
            ago(n.last_seen, ru)
        ));
        if !p.rustdesk_id.is_empty() {
            out.push(format!("   RustDesk ID: {}", p.rustdesk_id));
        }
    }
    if out.is_empty() {
        out.push(if ru { "Узлов пока нет.".into() } else { "No nodes yet.".into() });
    } else {
        out.push(if ru {
            "\nКороткое имя: /name длинное-имя laptop — потом @laptop df -h. Оркестратор — всегда @this.".into()
        } else {
            "\nA short name: /name long-name laptop — then @laptop df -h. The orchestrator is always @this.".into()
        });
    }
    out.join("\n")
}

fn devices(st: &AppState, ru: bool) -> String {
    let s = st.settings.read().unwrap().clone();
    let mut out = vec![if ru { "🔌 Внешние устройства:".to_string() } else { "🔌 External devices:".to_string() }];
    if s.devices.is_empty() {
        out.push(if ru {
            "  нет (добавляются в панели: Устройства)".into()
        } else {
            "  none (add them in the panel: Devices)".into()
        });
    }
    for d in &s.devices {
        let ports = d.ports.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ");
        let data = if s.storage_device.as_deref() == Some(d.name.as_str()) {
            if ru {
                " · хранит данные приложений"
            } else {
                " · holds app data"
            }
        } else {
            ""
        };
        out.push(format!("  {} ({}) {} : {ports}{data}", d.name, d.kind, d.address));
    }
    let list = st.db.lock().unwrap().list().unwrap_or_default();
    let usb: Vec<String> = list
        .iter()
        .filter(|n| n.status == NodeStatus::Active)
        .flat_map(|n| n.passport.usb.iter().map(move |u| format!("  {} — {} ({})", u.name, n.name, u.busid)))
        .collect();
    out.push(if ru { "\n🔗 USB на узлах:".into() } else { "\n🔗 USB on nodes:".into() });
    if usb.is_empty() {
        out.push(if ru { "  нет".into() } else { "  none".into() });
    }
    out.extend(usb);
    out.join("\n")
}

fn access(st: &AppState, ru: bool) -> String {
    let s = st.settings.read().unwrap().clone();
    let vpn_on = st.remote_cfg().as_ref().is_some_and(|c| remote::server_public(c).is_some());
    let mut out = vec![];
    out.push(if vpn_on {
        format!("🛡 VPN: {} · {} {}", if ru { "включён" } else { "on" }, s.vpn_peers.len(), if ru { "устройств" } else { "devices" })
    } else if ru {
        "🛡 VPN: выключен".into()
    } else {
        "🛡 VPN: off".into()
    });
    if let Some(e) = s.remote_endpoint.as_ref().filter(|e| vpn_on && !e.is_empty()) {
        out.push(format!("   {}: {e}", if ru { "адрес" } else { "address" }));
    }
    for p in &s.vpn_peers {
        out.push(format!("   • {} {}", p.name, p.ip));
    }
    out.push(match &s.notify {
        Some(n) => format!("✉️ {}: {} ({})", if ru { "Почта" } else { "Email" }, n.email, n.smtp_host),
        None => {
            if ru {
                "✉️ Почта: выключена".into()
            } else {
                "✉️ Email: off".into()
            }
        }
    });
    let keys = s.chat_keys.len();
    out.push(format!("💬 {}: {keys}", if ru { "Ключей чат-приложений" } else { "Chat-app keys" }));
    let chats = s.telegram.as_ref().map(|t| t.chats.len()).unwrap_or(0);
    out.push(format!("✈️ Telegram: {chats} {}", if ru { "чатов" } else { "chats" }));
    out.push(format!(
        "🔐 2FA: {}",
        if st.totp_secret().is_some() {
            if ru {
                "включена"
            } else {
                "on"
            }
        } else if ru {
            "выключена (включается в панели: Настройки)"
        } else {
            "off (turn it on in the panel: Settings)"
        }
    ));
    out.join("\n")
}

fn settings_text(st: &AppState, ru: bool) -> String {
    let b = brain_settings(st);
    let policy = match (b.policy.as_str(), ru) {
        ("ask_all", true) => "спрашивать всё",
        ("ask_all", false) => "ask for everything",
        ("auto_all", true) => "ничего не спрашивать",
        ("auto_all", false) => "never ask",
        (_, true) => "спрашивать только опасные",
        (_, false) => "ask for risky steps only",
    };
    let verifier = match b.verifier.as_str() {
        "local" => if ru { "внутренний ИИ" } else { "local AI" }.to_string(),
        "off" => if ru { "без проверки" } else { "none" }.to_string(),
        _ => b.verifier_model.clone(),
    };
    let mut out = vec![
        format!(
            "🤖 {}: {}",
            if ru { "Исполнитель" } else { "Worker" },
            if b.planner_chain.is_empty() { b.planner_model.clone() } else { b.planner_chain.join(" → ") }
        ),
        format!("🔍 {}: {verifier}", if ru { "Проверяющий" } else { "Verifier" }),
        format!(
            "🏠 {}: {} ({})",
            if ru { "Внутренний ИИ" } else { "Local AI" },
            b.local_model,
            if b.local_only {
                if ru {
                    "только он"
                } else {
                    "only it"
                }
            } else if ru {
                "запасной"
            } else {
                "backup"
            }
        ),
        format!("✋ {}: {policy}", if ru { "Одобрение шагов" } else { "Step approval" }),
        format!("🔢 {}: {}", if ru { "Лимит шагов" } else { "Step limit" }, b.max_steps),
        format!("🧰 MCP: {}", all_mcp(st).len()),
        format!("🕒 {}: {}", if ru { "Задач по расписанию" } else { "Scheduled tasks" }, b.schedules.len()),
        format!("🧠 {}: {}", if ru { "Строк памяти" } else { "Memory lines" }, b.memory.len()),
        format!(
            "🎙 {}: {}",
            if ru { "Голосовые" } else { "Voice" },
            if b.stt_url.is_empty() {
                if ru {
                    "выключены"
                } else {
                    "off"
                }
            } else if ru {
                "включены"
            } else {
                "on"
            }
        ),
    ];
    if !st.cfg.standalone {
        out.push(format!(
            "🔓 {}: {}",
            if ru { "Подключение узлов" } else { "Joining nodes" },
            match (settings::approval_str(st.approval()), ru) {
                ("trusted", true) => "без проверки",
                ("trusted", false) => "trusted",
                (_, true) => "с проверкой кода",
                (_, false) => "with a code check",
            }
        ));
    }
    for x in &b.schedules {
        out.push(format!("   • {} {} | {}", x.days, x.at, x.goal.chars().take(60).collect::<String>()));
    }
    out.push(if ru {
        "\nМенять: в панели (Настройки) или словами ассистенту.".into()
    } else {
        "\nChange them in the panel (Settings) or ask the assistant.".into()
    });
    out.join("\n")
}

/// The first screen: with no AI connected yet, how to connect one; otherwise what to do.
pub fn welcome(st: &AppState, ru: bool) -> String {
    let b = brain_settings(st);
    let ready = !b.api_key.is_empty() || !b.planner_chain.is_empty() || b.local_only;
    match (ready, ru) {
        (true, true) => "👋 Я ассистент фермы PENTAFRAME. Напиши задачу обычным текстом или выбери раздел кнопкой. Все команды: /help".into(),
        (true, false) => "👋 I am the PENTAFRAME farm assistant. Write a task in plain text or pick a section below. All commands: /help".into(),
        (false, true) => "👋 Я ассистент фермы PENTAFRAME. Сначала подключи ИИ — одной командой (ключ я сразу сотру из чата):\n\n\
            /key sk-… — DeepSeek (основной)\n\
            /ai — выбрать из 20 сервисов по шагам (или 🏠 Ollama на своём компьютере)\n\n\
            Без ИИ уже работает: команды ферме (/status, /install files), компьютерам (df -h, @имя apt install -y htop) и кнопки ниже. Все команды: /help"
            .into(),
        (false, false) => "👋 I am the PENTAFRAME farm assistant. First connect an AI with one command (I delete the key from the chat at once):\n\n\
            /key sk-… — DeepSeek (main)\n\
            /ai — pick one of 20 services step by step (or 🏠 Ollama on your own computer)\n\n\
            Without an AI these work already: farm commands (/status, /install files), computer commands (df -h, @name apt install -y htop) and the buttons below. All commands: /help"
            .into(),
    }
}

// ---------- step-by-step setup (wizard) ----------

#[derive(Clone, Debug)]
pub enum Wiz {
    McpPick,
    McpPresetAddr { id: String },
    McpPresetKey { id: String, addr: String },
    AiLocalAddr { id: String },
    McpName,
    McpTarget { name: String },
    McpAuth { name: String, target: String },
    McpAsk { name: String, line: String },
    AiPick,
    AiCustomName,
    AiCustomUrl { name: String },
    AiKey { name: String, url: Option<String> },
    AiModel { name: String, url: Option<String>, key: String },
}

static WIZ: std::sync::Mutex<Vec<(i64, Wiz, u64)>> = std::sync::Mutex::new(Vec::new());

fn wiz_set(chat: i64, w: Option<Wiz>) {
    let mut g = WIZ.lock().unwrap();
    g.retain(|(c, _, until)| *c != chat && *until > now());
    if let Some(w) = w {
        g.push((chat, w, now() + 900));
    }
}

pub fn wiz_cancel(chat: i64) -> bool {
    let had = WIZ.lock().unwrap().iter().any(|(c, _, _)| *c == chat);
    wiz_set(chat, None);
    had
}

fn reply(text: String, keyboard: Option<serde_json::Value>, secret: bool) -> Reply {
    Reply { text, secret, keyboard, danger: None, open: None }
}

fn wiz_start(chat: i64, w: Wiz, ru: bool) -> Reply {
    let r = wiz_prompt(&w, ru);
    wiz_set(chat, Some(w));
    r
}

/// What each step asks.
fn wiz_prompt(w: &Wiz, ru: bool) -> Reply {
    let t = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let cancel = t("\n\nОтмена: /cancel", "\n\nCancel: /cancel");
    match w {
        Wiz::McpPick => {
            let mut rows: Vec<Vec<serde_json::Value>> = presets::MCP
                .chunks(3)
                .map(|c| c.iter().map(|p| serde_json::json!({"text": p.title, "callback_data": format!("w:{}", p.id)})).collect())
                .collect();
            rows.push(vec![serde_json::json!({"text": t("✏️ Другое (свой адрес или команда)", "✏️ Other (own address or command)"), "callback_data": "w:custom"})]);
            let list: Vec<String> = presets::MCP.iter().map(|p| format!("• {} — {}", p.title, if ru { p.ru } else { p.en })).collect();
            reply(
                t("🧰 Подключаем инструмент MCP. Выбери готовый — я сам подставлю адрес и спрошу только ключ:\n\n", "🧰 Connecting an MCP tool. Pick a ready one; I fill in the address and ask only for the key:\n\n")
                    + &list.join("\n")
                    + &cancel,
                Some(serde_json::json!({ "inline_keyboard": rows })),
                false,
            )
        }
        Wiz::McpPresetAddr { id } => {
            let p = presets::mcp(id);
            reply(
                if ru {
                    format!("Пришли адрес {} (ссылку целиком). {}", p.map(|p| p.title).unwrap_or(""), p.map(|p| p.ru).unwrap_or(""))
                } else {
                    format!("Send the address of {} (the whole link). {}", p.map(|p| p.title).unwrap_or(""), p.map(|p| p.en).unwrap_or(""))
                } + &cancel,
                None,
                false,
            )
        }
        Wiz::McpPresetKey { id, .. } => {
            let p = presets::mcp(id);
            let page = p.map(|p| p.key_page).filter(|k| !k.is_empty()).map(|k| if ru { format!("\nГде взять: {k}") } else { format!("\nWhere to get it: {k}") }).unwrap_or_default();
            let opt = if p.is_some_and(|p| p.optional) { t("\nКлюч необязателен: «-» — без него.", "\nThe key is optional: \"-\" for none.") } else { String::new() };
            reply(
                if ru { format!("Пришли ключ для {}.{page}{opt}\nСообщение с ключом я сразу сотру.", p.map(|p| p.title).unwrap_or("")) } else { format!("Send the key for {}.{page}{opt}\nI delete the message at once.", p.map(|p| p.title).unwrap_or("")) }
                    + &cancel,
                None,
                false,
            )
        }
        Wiz::AiLocalAddr { id } => reply(
            if ru {
                format!("На каком компьютере работает {}? Пришли его IP-адрес или имя (например 192.168.1.50) или полный адрес API.", presets::ai(id).map(|p| p.title).unwrap_or(""))
            } else {
                format!("Which computer runs {}? Send its IP address or name (e.g. 192.168.1.50) or the full API address.", presets::ai(id).map(|p| p.title).unwrap_or(""))
            } + &cancel,
            None,
            false,
        ),
        Wiz::McpName => reply(
            t("🧰 Подключаем инструмент MCP. Шаг 1 из 4.\nКак его назвать? Латиница, цифры, - или _, например: muapi", "🧰 Connecting an MCP tool. Step 1 of 4.\nWhat to call it? Letters, digits, - or _, e.g. muapi") + &cancel,
            None,
            false,
        ),
        Wiz::McpTarget { .. } => reply(
            t(
                "Шаг 2 из 4. Где он работает?\n• адрес сервера, если сервис дал ссылку: https://mcp.muapi.ai\n• или команда запуска программы: npx -y пакет или uvx пакет",
                "Step 2 of 4. Where does it run?\n• the server address, if the service gave you a link: https://mcp.muapi.ai\n• or the command that starts the program: npx -y package or uvx package",
            ) + &cancel,
            None,
            false,
        ),
        Wiz::McpAuth { target, .. } if target.starts_with("http") => reply(
            t(
                "Шаг 3 из 4. Ключ доступа.\n• Пришли ключ (токен) из кабинета сервиса — я передам его как «Authorization: Bearer …».\n• Если сервис просит особый заголовок, пришли так: x-api-key=ключ\n• Если ключ не нужен: -\nСообщение с ключом я сразу сотру из чата.",
                "Step 3 of 4. Access key.\n• Send the key (token) from the service's account page; I pass it as \"Authorization: Bearer …\".\n• If the service wants its own header, send: x-api-key=key\n• No key needed: -\nI delete the message with the key at once.",
            ) + &cancel,
            None,
            false,
        ),
        Wiz::McpAuth { .. } => reply(
            t(
                "Шаг 3 из 4. Ключи для программы — как ИМЯ=значение, через пробел, например:\nELEVENLABS_API_KEY=sk_…\nЕсли не нужны: -\nСообщение с ключами я сразу сотру.",
                "Step 3 of 4. Keys for the program as NAME=value, separated by spaces, e.g.:\nELEVENLABS_API_KEY=sk_…\nNone needed: -\nI delete the message with the keys at once.",
            ) + &cancel,
            None,
            false,
        ),
        Wiz::McpAsk { .. } => reply(
            t("Шаг 4 из 4. Спрашивать тебя перед каждым действием этого инструмента?", "Step 4 of 4. Ask you before each action of this tool?"),
            Some(serde_json::json!({"inline_keyboard": [[
                {"text": t("✋ Спрашивать (надёжнее)", "✋ Ask (safer)"), "callback_data": "w:ask"},
                {"text": t("⚡ Не спрашивать", "⚡ Don't ask"), "callback_data": "w:noask"}
            ]]})),
            false,
        ),
        Wiz::AiPick => {
            let mut rows: Vec<Vec<serde_json::Value>> = presets::AI
                .chunks(3)
                .map(|c| {
                    c.iter()
                        .map(|p| serde_json::json!({"text": if p.local { format!("🏠 {}", p.title) } else { p.title.to_string() }, "callback_data": format!("w:{}", p.id)}))
                        .collect()
                })
                .collect();
            rows.push(vec![serde_json::json!({"text": t("✏️ Другой (свой адрес)", "✏️ Another (own address)"), "callback_data": "w:custom"})]);
            reply(
                t("🤖 Подключаем ИИ. Шаг 1 из 3.\nВыбери сервис. 🏠 — модели на твоём компьютере (Ollama, LM Studio…): ключ не нужен.", "🤖 Connecting an AI. Step 1 of 3.\nPick the service. 🏠 — models on your own computer (Ollama, LM Studio…): no key needed.")
                    + &cancel,
                Some(serde_json::json!({ "inline_keyboard": rows })),
                false,
            )
        }
        Wiz::AiCustomName => reply(t("Как назвать этот ИИ? Латиница, цифры, - _", "What to call this AI? Letters, digits, - _") + &cancel, None, false),
        Wiz::AiCustomUrl { .. } => reply(
            t("Адрес его OpenAI-совместимого API, например: https://api.example.com/v1", "The address of its OpenAI-compatible API, e.g. https://api.example.com/v1") + &cancel,
            None,
            false,
        ),
        Wiz::AiKey { name, .. } => reply(
            {
                let page = presets::ai(name).map(|p| p.key_page).filter(|k| !k.is_empty());
                let page = page.map(|k| if ru { format!("\nГде взять: {k}") } else { format!("\nWhere to get it: {k}") }).unwrap_or_default();
                if ru { format!("Шаг 2 из 3. Пришли ключ API для {name}.{page}\nСообщение с ключом я сразу сотру.") } else { format!("Step 2 of 3. Send the API key for {name}.{page}\nI delete the message at once.") }
            } + &cancel,
            None,
            false,
        ),
        Wiz::AiModel { name, .. } => reply(
            if let Some(m) = presets::ai(name).map(|p| p.model).filter(|m| !m.is_empty() && name != "deepseek") {
                if ru { format!("Шаг 3 из 3. Выбери модель кнопкой или пришли её имя («-» — {m}).") } else { format!("Step 3 of 3. Pick a model with a button or send its name (\"-\" for {m}).") }
            } else if name == "deepseek" {
                t("Шаг 3 из 3. Модель: - (оставить как есть) или имя модели из документации DeepSeek.", "Step 3 of 3. Model: - (keep as is) or a model name from DeepSeek's docs.")
            } else {
                t(
                    "Шаг 3 из 3. Какую модель брать? Имя — как в документации сервиса (например у OpenRouter: qwen/qwen3-coder).\nБез модели ИИ сохранится, но работать начнёт, только когда модель указана.",
                    "Step 3 of 3. Which model? Its name as in the service's docs (e.g. on OpenRouter: qwen/qwen3-coder).\nWithout a model the AI is saved but starts working only once a model is given.",
                )
            } + &cancel,
            presets::ai(name).filter(|p| !p.models.is_empty() && !p.local).map(|p| {
                let kind = |k: &'static str| -> &'static str { match (k, ru) {
                    ("fast", true) => "быстрая",
                    ("smart", true) => "умная",
                    ("reason", true) => "самая сильная",
                    ("code", true) => "для кода",
                    ("small", true) => "лёгкая",
                    (k, _) => k,
                } };
                serde_json::json!({ "inline_keyboard": p.models.iter().map(|m| vec![serde_json::json!({ "text": format!("{} · {}", m.0, kind(m.1)), "callback_data": format!("w:{}", m.0) })]).collect::<Vec<_>>() })
            }),
            false,
        ),
    }
}

/// A message (or a button) while a setup is in progress; None: no setup for this chat.
pub fn wiz_input(st: &AppState, chat: i64, ru: bool, input: &str) -> Option<Reply> {
    let cur = {
        let g = WIZ.lock().unwrap();
        g.iter().find(|(c, _, until)| *c == chat && *until > now()).map(|(_, w, _)| w.clone())
    }?;
    let input = input.trim();
    let skip = input == "-" || input == "—";
    let t = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let again = |msg: String, w: &Wiz| {
        let mut r = wiz_prompt(w, ru);
        r.text = format!("⚠️ {msg}\n\n{}", r.text);
        Some(r)
    };
    let next = |w: Wiz, secret: bool| {
        let mut r = wiz_prompt(&w, ru);
        r.secret = secret;
        wiz_set(chat, Some(w));
        Some(r)
    };
    match cur {
        Wiz::McpPick => {
            if input == "custom" {
                return next(Wiz::McpName, false);
            }
            let Some(p) = presets::mcp(&input.to_lowercase()) else {
                return again(t("Выбери кнопкой или «Другое».", "Pick a button or \"Other\"."), &cur);
            };
            let id = p.id.to_string();
            if p.url == "PASTE" {
                next(Wiz::McpPresetAddr { id }, false)
            } else if matches!(p.auth, presets::Auth::None) {
                next(Wiz::McpAsk { name: id, line: presets::mcp_line(p, "", "") }, false)
            } else {
                next(Wiz::McpPresetKey { id, addr: String::new() }, false)
            }
        }
        Wiz::McpPresetAddr { id } => {
            let p = presets::mcp(&id)?;
            if !(input.starts_with("https://") || input.starts_with("http://")) || input.contains(char::is_whitespace) {
                return again(t("Нужна ссылка целиком: https://…", "The whole link, please: https://…"), &Wiz::McpPresetAddr { id });
            }
            if matches!(p.auth, presets::Auth::None) {
                next(Wiz::McpAsk { name: id, line: presets::mcp_line(p, input, "") }, false)
            } else {
                next(Wiz::McpPresetKey { id, addr: input.to_string() }, false)
            }
        }
        Wiz::McpPresetKey { id, addr } => {
            let p = presets::mcp(&id)?;
            if skip && !p.optional {
                return again(t("Без ключа этот сервис не пустит.", "This service needs the key."), &Wiz::McpPresetKey { id, addr });
            }
            let key = if skip { "" } else { input.trim_start_matches("Bearer ").trim() };
            next(Wiz::McpAsk { name: id.clone(), line: presets::mcp_line(p, &addr, key) }, !skip)
        }
        Wiz::AiLocalAddr { id } => {
            let p = presets::ai(&id)?;
            let url = if input.starts_with("http://") || input.starts_with("https://") {
                input.to_string()
            } else if !input.is_empty() && input.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':') {
                p.url.replace("ADDRESS", input)
            } else {
                return again(
                    t("Пришли IP-адрес, имя компьютера или адрес http://…", "Send an IP address, a computer name or an http://… address."),
                    &Wiz::AiLocalAddr { id },
                );
            };
            next(Wiz::AiModel { name: id, url: Some(url), key: String::new() }, false)
        }
        Wiz::McpName => {
            if !ident_ok(input) {
                return again(t("Имя: только латиница, цифры, - и _.", "Name: letters, digits, - and _ only."), &cur);
            }
            next(Wiz::McpTarget { name: input.to_string() }, false)
        }
        Wiz::McpTarget { name } => {
            let target = input.trim_matches(|c| matches!(c, '[' | ']' | '<' | '>')).to_string();
            if target.is_empty() || (target.contains("://") && !target.starts_with("http")) {
                return again(t("Нужен адрес https://… или команда.", "An https://… address or a command, please."), &Wiz::McpTarget { name });
            }
            next(Wiz::McpAuth { name, target }, false)
        }
        Wiz::McpAuth { name, target } => {
            let auth = if skip {
                String::new()
            } else if target.starts_with("http") && !input.contains('=') {
                format!("bearer={}", input.trim_start_matches("Bearer ").trim_start_matches("bearer ").trim())
            } else {
                input.to_string()
            };
            next(Wiz::McpAsk { name: name.clone(), line: format!("{name} {target} {auth}") }, !skip)
        }
        Wiz::McpAsk { name, line } => {
            let noask = input == "noask";
            let full = if noask { format!("{line} noask") } else { line };
            wiz_set(chat, None);
            let prog = m_needs(&full);
            let r = match mcp::parse_line(&full) {
                Ok(m) if m.valid() => edit_brain(st, |b| {
                    b.mcp.retain(|x| x.name != m.name);
                    b.mcp.push(m);
                    Ok(if ru {
                        format!("✅ Инструмент «{name}» подключён.{} Проверь: напиши ассистенту «какие инструменты {name} у тебя есть?». Список: /mcps, убрать: /delmcp {name}", if prog { " Ему нужны Node.js/uv на ферме: если не запустится, скажи ассистенту «поставь Node.js и uv»." } else { "" })
                    } else {
                        format!("✅ Tool \"{name}\" connected.{} Check it: ask the assistant \"what {name} tools do you have?\". List: /mcps, remove: /delmcp {name}", if prog { " It needs Node.js/uv on the farm: if it does not start, ask the assistant to install Node.js and uv." } else { "" })
                    })
                }),
                Ok(_) => Err(t(
                    "Не получилось: проверь адрес или команду. Начать заново: /mcp",
                    "That did not work: check the address or the command. Start again: /mcp",
                )),
                Err(e) => Err(format!("{e}. {}", t("Начать заново: /mcp", "Start again: /mcp"))),
            };
            Some(reply(r.unwrap_or_else(|e| format!("⚠️ {e}")), None, false))
        }
        Wiz::AiPick => {
            if input == "custom" {
                return next(Wiz::AiCustomName, false);
            }
            let name = input.to_lowercase();
            let Some(p) = presets::ai(&name) else {
                return again(t("Выбери кнопкой или напиши имя из списка.", "Pick a button or type a name from the list."), &cur);
            };
            if p.local {
                return next(Wiz::AiLocalAddr { id: name }, false);
            }
            next(Wiz::AiKey { name, url: None }, false)
        }
        Wiz::AiCustomName => {
            let name = input.to_lowercase();
            if !ident_ok(&name) || name == "main" || name == "local" {
                return again(t("Имя: латиница, цифры, - _ (не main и не local).", "Name: letters, digits, - _ (not main or local)."), &cur);
            }
            next(Wiz::AiCustomUrl { name }, false)
        }
        Wiz::AiCustomUrl { name } => {
            if !(input.starts_with("https://") || input.starts_with("http://")) || input.contains(char::is_whitespace) {
                return again(t("Нужен адрес вида https://…", "An address like https://…, please."), &Wiz::AiCustomUrl { name });
            }
            next(Wiz::AiKey { name, url: Some(input.to_string()) }, false)
        }
        Wiz::AiKey { name, url } => {
            if skip || input.contains(char::is_whitespace) {
                return again(t("Пришли ключ одним словом, без пробелов.", "Send the key as one word, without spaces."), &Wiz::AiKey { name, url });
            }
            next(Wiz::AiModel { name, url, key: input.to_string() }, true)
        }
        Wiz::AiModel { name, url, key } => {
            wiz_set(chat, None);
            let preset_model = presets::ai(&name).map(|p| p.model).filter(|m| !m.is_empty() && name != "deepseek");
            let typed = presets::model_name(&name, input);
            let model = if skip { preset_model.unwrap_or("") } else { typed.as_str() };
            let key = if key.is_empty() { "-".to_string() } else { key };
            let mut args: Vec<&str> = vec![&name];
            if let Some(u) = &url {
                args.push(u);
            }
            args.push(&key);
            if !model.is_empty() {
                args.push(model);
            }
            Some(reply(add_ai(st, &args, ru).unwrap_or_else(|e| format!("⚠️ {e}")), None, false))
        }
    }
}

/// A program tool started with npx or uvx (needs Node.js or uv on the farm).
fn m_needs(line: &str) -> bool {
    line.split_whitespace().nth(1).is_some_and(|w| w == "npx" || w == "uvx")
}

/// The 2FA level for an action: the computer's own, else the farm's.
pub fn level_for(st: &AppState, d: &Danger) -> String {
    let s = st.settings.read().unwrap();
    let node = match d {
        Danger::Shell { node, .. } | Danger::Run { node, .. } => node.clone(),
        _ => return s.tg_2fa.clone(),
    };
    drop(s);
    let node = if node.is_empty() { sessions::default_node(st) } else { resolve_node(st, &node) };
    let s = st.settings.read().unwrap();
    s.tg_2fa_nodes.get(&node).cloned().unwrap_or_else(|| s.tg_2fa.clone())
}

/// Does this action need the 2FA code in Telegram? mode: "all", "risky" or "off".
pub fn needs_code(d: &Danger, mode: &str) -> bool {
    match mode {
        "off" => false,
        "all" => true,
        _ => match d {
            Danger::Shell { command, .. } | Danger::Run { command, .. } => changes_system(command),
            Danger::Split(j) => changes_system(&j.shell),
            Danger::Approve(_) | Danger::RemoveApp(_) | Danger::Ssh2faOff | Danger::TunnelOn(_) | Danger::EntryDevice(_) | Danger::Vm(..) => true,
            Danger::Peer { text, button, .. } => peer_needs_code(text, button),
            Danger::Share(..) | Danger::Usb { .. } | Danger::Ipmi(..) => true,
        },
    }
}

/// What another farm is asked from Telegram: reading needs no code, changing does
/// (that farm runs it at once: here is where the owner proves it is them).
pub fn peer_needs_code(text: &str, button: &str) -> bool {
    if let Some((kind, _)) = button.split_once(':') {
        return kind == "y" || kind == "i";
    }
    match route(text) {
        Route::NodeHelp(_) | Route::Ai(_) => false,
        Route::Shell { command, .. } => changes_system(&command),
        Route::Farm(c) => {
            let w = c.trim_start_matches('/').split_whitespace().next().unwrap_or("").to_lowercase();
            !crate::invites::VIEW_CMDS.contains(&w.as_str())
        }
    }
}

/// Commands that change disks, packages, the system's setup, access or the farm itself.
pub fn changes_system(cmd: &str) -> bool {
    if brain::risk_of_command(cmd).is_some() {
        return true;
    }
    let c = format!(" {} ", cmd.to_lowercase().replace(['\n', '\t', ';', '&', '|', '(', ')', '`'], " "));
    let words: Vec<&str> = c.split_whitespace().collect();
    let pkg = ["apt", "apt-get", "dnf", "yum", "zypper", "apk", "pacman", "snap", "flatpak", "dpkg", "pip", "pip3", "npm"];
    let change = [
        "install",
        "remove",
        "purge",
        "upgrade",
        "dist-upgrade",
        "full-upgrade",
        "autoremove",
        "erase",
        "add",
        "del",
        "-s",
        "-r",
        "-i",
        "-p",
        "-syu",
        "-rns",
        "uninstall",
    ];
    for (i, w) in words.iter().enumerate() {
        if pkg.contains(w) && words.get(i + 1).is_some_and(|n| change.contains(n)) {
            return true;
        }
    }
    let marks = [
        " rm -r",
        " rm -f",
        " rm -rf",
        " rmdir ",
        " mv /",
        " mount ",
        " umount ",
        " swapoff",
        " swapon",
        " mkswap",
        " losetup ",
        " lvremove",
        " vgremove",
        " pvremove",
        " systemctl stop",
        " systemctl disable",
        " systemctl mask",
        " systemctl enable",
        " chmod ",
        " chown ",
        " sed -i /etc",
        " tee /etc",
        "> /etc",
        ">> /etc",
        " truncate ",
        " shred ",
        " hostnamectl",
        " timedatectl set",
        " sysctl -w",
        " modprobe ",
        " rmmod ",
        " crontab -r",
        " kill -9 1 ",
        " killall ",
    ];
    marks.iter().any(|m| c.contains(m))
}

/// The computer a farm command is for: only from "@pc1 /command …" (the router marks it "@@pc1").
fn at_node(args: &[&str]) -> (String, String) {
    match args.first().and_then(|a| a.strip_prefix("@@")) {
        Some(n) if !n.is_empty() => (n.to_string(), args[1..].join(" ")),
        _ => (String::new(), args.join(" ")),
    }
}

/// "/install files @pc1", "/run @pc1 htop": the computer goes first — "@pc1 /install files".
fn misplaced_node(cmd: &str, args: &[&str]) -> Option<String> {
    let bad = |a: &&&str| a.starts_with('@') && !a.starts_with("@@") && a.len() > 1;
    let n = args.first().filter(bad).or_else(|| args.last().filter(bad))?;
    let rest: Vec<&str> = args.iter().filter(|a| *a != n).copied().collect();
    Some(format!("{n} /{cmd} {}", rest.join(" ")).trim_end().to_string())
}

/// Does a dangerous action (after the 2FA code in Telegram; right away in the panel).
pub async fn do_danger(st: &Shared, d: Danger, ru: bool) -> String {
    match d {
        Danger::Approve(id) => match brain_decide(st, &id, true) {
            Ok(()) => "✅".into(),
            Err(AppError(_, e)) => format!("⚠️ {e}"),
        },
        Danger::RemoveApp(name) => {
            let r = match st.find_app(&name) {
                Some(app) => st.kube.remove_app(&app).await.map_err(|e| format!("{e:#}")),
                None => Err("no such app".into()),
            };
            if r.is_ok() {
                crate::shared::forget(st, &name).await;
            }
            match (r, ru) {
                (Ok(()), true) => format!("🗑 {name} удалено, данные на диске сохранены."),
                (Ok(()), false) => format!("🗑 {name} removed; its data stays on disk."),
                (Err(e), _) => format!("⚠️ {e}"),
            }
        }
        Danger::Ipmi(name, action) => match crate::ipmi::find(st, &name) {
            None => {
                if ru {
                    format!("⚠️ Нет сервера {name}: /ipmi")
                } else {
                    format!("⚠️ No server {name}: /ipmi")
                }
            }
            Some(h) => match crate::ipmi::run(st, &h, &action).await {
                Ok(o) => format!("🗄 {name}: {action} ✅\n{}", brain::tail(&o, 300)),
                Err(e) => format!("⚠️ {name}: {e}"),
            },
        },
        Danger::Usb { node, action, dev } => {
            let node = if node.is_empty() { String::new() } else { resolve_node(st, &node) };
            if action == "mount" {
                crate::usbdisk::mount(st, &node, &dev, ru).await
            } else {
                crate::usbdisk::eject(st, &node, &dev, ru).await
            }
        }
        Danger::TunnelOn(all) => tunnel_on_text(st, all, ru).await,
        Danger::Share(path, minutes) => match crate::shares::make(st, &path, minutes, 1, true, "owner").await {
            Ok(m) => {
                let mb = m.size.div_ceil(1_000_000);
                let mut t = if ru {
                    format!("📤 Ссылка на «{}»{} ({mb} МБ), один раз, {minutes} мин:\n{}", m.name, if m.dir { " (папка, .tar.gz)" } else { "" }, m.url)
                } else {
                    format!("📤 A link to \"{}\"{} ({mb} MB), once, {minutes} min:\n{}", m.name, if m.dir { " (folder, .tar.gz)" } else { "" }, m.url)
                };
                if !m.warning.is_empty() {
                    t.push_str(&format!("\n⚠️ {}", m.warning));
                }
                t
            }
            Err(AppError(_, e)) => format!("⚠️ {e}"),
        },
        Danger::Peer { farm, text, button } => {
            let l = st.settings.read().unwrap().links.iter().find(|l| l.name == farm).cloned();
            match l {
                Some(l) => crate::farms::send(st, &l, &text, &button, if ru { "ru" } else { "en" }, true, 0).await.text,
                None => format!("⚠️ no farm {farm}"),
            }
        }
        Danger::Vm(name, what, label) => match crate::vm::act(st, &name, &what, &label).await {
            Err(AppError(StatusCode::ACCEPTED, e)) => e,
            Ok(out) => format!("✅ {name}: {what}\n{}", brain::tail(&out, 600)),
            Err(AppError(_, e)) => format!("⚠️ {e}"),
        },
        Danger::EntryDevice(name) => match crate::entry_add_device(st, &name, "").await {
            Ok(d) => {
                let e = st.settings.read().unwrap().entry.clone();
                format!(
                    "{}\n{}",
                    if ru {
                        format!("🔐 Вход для «{}» — вставьте ссылку в v2rayNG / Hiddify / Streisand (импорт из буфера):", d.name)
                    } else {
                        format!("🔐 The way in for \"{}\": paste the link into v2rayNG / Hiddify / Streisand (import from clipboard):", d.name)
                    },
                    crate::entry::device_link(&e, &d)
                )
            }
            Err(AppError(_, e)) => format!("⚠️ {e}"),
        },
        Danger::Ssh2faOff => match ssh_2fa_switch(st, false).await {
            Ok(r) => format!("{}\n{}", if ru { "🔓 Двухфакторный SSH выключен:" } else { "🔓 Two-factor SSH is off:" }, r.join("\n")),
            Err(AppError(_, e)) => format!("⚠️ {e}"),
        },
        Danger::Split(j) => match start_split(st, *j).await {
            Ok(j) => {
                let farms = crate::farms::split_note(&j.name);
                let farms = if farms.is_empty() { String::new() } else { format!("\n{}", farms.join("\n")) };
                (if ru {
                    format!(
                        "🧩 «{}»: {} частей, по {} одновременно на компьютерах фермы. Ход: /jobs · результат: /result {}",
                        j.name, j.completions, j.parallelism, j.name
                    )
                } else {
                    format!(
                        "🧩 \"{}\": {} parts, {} at a time over the farm's computers. Progress: /jobs · result: /result {}",
                        j.name, j.completions, j.parallelism, j.name
                    )
                }) + &farms
            }
            Err(AppError(_, e)) => format!("⚠️ {e}"),
        },
        Danger::Run { node, distro, command } => match sessions::start_in(st, &node, &distro, &command, "").await {
            Ok(x) => {
                if ru {
                    format!("▶ Запущено в окне {} на {}. Экран: /programs {}", x.id, if x.node.is_empty() { "этом компьютере" } else { &x.node }, x.id)
                } else {
                    format!("▶ Started in window {} on {}. Screen: /programs {}", x.id, if x.node.is_empty() { "this computer" } else { &x.node }, x.id)
                }
            }
            Err(e) => format!("⚠️ {e}"),
        },
        Danger::Shell { node, command } => {
            let node = if node.is_empty() { sessions::default_node(st) } else { node };
            // Nobody can answer "Do you want to continue? [Y/n]" here: say yes up front.
            let command = if st.settings.read().unwrap().options.auto_yes { auto_yes(&command) } else { command };
            // Each line runs in a fresh shell; the console remembers the folder per computer,
            // so "cd .." works like in a terminal.
            let key = resolve_node(st, &node);
            let cwd = CWD.lock().unwrap().get(&key).cloned();
            let win = sessions::win_host(st, &node);
            let go = match (cwd.as_deref(), win) {
                (Some(d), true) => format!("Set-Location -LiteralPath '{}' -EA 0; ", d.replace('\'', "''")),
                (Some(d), false) => format!("cd {} 2>/dev/null; ", brain::sh_quote(d)),
                (None, _) => String::new(),
            };
            let is_cd = command == "cd" || command.starts_with("cd ") || command.eq_ignore_ascii_case("cd..");
            let script = if is_cd {
                let to = command[2..].trim();
                if win {
                    format!("{go}Set-Location {}; (Get-Location).Path", if to.is_empty() { "~" } else { to })
                } else {
                    format!("{go}cd {} && pwd", if to.is_empty() { "~" } else { to })
                }
            } else {
                // Farm commands already run as root, and the VM has no sudo: "sudo x" is just x.
                let plain = command.strip_prefix("sudo ").map(str::trim_start).unwrap_or(&command);
                format!("{go}{plain}")
            };
            let (code, out) = brain_exec(st, (!node.is_empty()).then_some(node.as_str()), &script, None).await;
            if is_cd && code == 0 {
                let dir = out.trim().lines().last().unwrap_or("").to_string();
                if dir.starts_with('/') || dir.get(1..3) == Some(":\\") {
                    CWD.lock().unwrap().insert(key.clone(), dir.clone());
                    let at = if node.is_empty() { String::new() } else { format!("[{node}] ") };
                    return format!("{at}📁 {dir}");
                }
            }
            let place = CWD.lock().unwrap().get(&key).cloned().map(|d| format!(":{d}")).unwrap_or_default();
            let at = match (node.is_empty(), place.is_empty()) {
                (true, true) => String::new(),
                (true, false) => format!("[{}] ", &place[1..]),
                _ => format!("[{node}{place}] "),
            };
            let why = match (code, out.trim().is_empty()) {
                (0, _) => String::new(),
                (200..=243, true) => {
                    if ru {
                        format!("\n(exit {code}: команда не запустилась — ошибка запуска на стороне фермы, не самой команды; обнови ферму)")
                    } else {
                        format!("\n(exit {code}: the command did not start — a farm-side start error, not the command's; update the farm)")
                    }
                }
                (100, _) if command.contains("apt") => {
                    if ru {
                        format!("\n(exit {code}: apt не нашёл пакет или не смог поставить; поиск: apt search слово)")
                    } else {
                        format!("\n(exit {code}: apt could not find or install it; search: apt search word)")
                    }
                }
                (127, _) => {
                    if ru {
                        "\n(exit 127: такой программы нет на этом компьютере)".into()
                    } else {
                        "\n(exit 127: no such program on this computer)".into()
                    }
                }
                _ => format!("\n(exit {code})"),
            };
            let off = if code == 0 && powers_off(&command) {
                if ru {
                    "\n\nℹ️ Выключенный компьютер ферма сама включить не может (виртуалку — тоже): включи его кнопкой, \
в VirtualBox («Запустить» или меню Пуск → PENTAFRAME → Start the farm) или /wake имя, если у него Wake-on-LAN по кабелю. \
Перезагрузить без этого: reboot. Отменить выключение по таймеру: shutdown -c"
                } else {
                    "\n\nℹ️ The farm cannot power a switched-off computer back on (a VM neither): use its button, \
VirtualBox (Start, or Start menu → PENTAFRAME → Start the farm) or /wake name if it has Wake-on-LAN by cable. \
Restart instead: reboot. Cancel a timed shutdown: shutdown -c"
                }
            } else {
                ""
            };
            format!("{at}$ {command}\n{}{why}{off}", brain::tail(&out, 3500))
        }
    }
}

// ---------- the camera recorder (catalog app "recorder") ----------

/// Runs a script in the recorder's container (its files are in /data).
pub async fn recorder_exec(st: &AppState, script: &str) -> Result<String, String> {
    st.kube.kubectl(&["-n", orchestrator::APPS_NS, "exec", "deploy/recorder", "--", "sh", "-c", script], None).await.map_err(|e| format!("{e:#}"))
}

async fn recorder_cmd(st: &AppState, args: &[&str], ru: bool) -> Reply {
    let say = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    let out = |text: String, secret: bool| Reply { text, secret, keyboard: None, danger: None, open: None };
    let set = |k: &str, v: &str| format!("sed -i '/^{k}=/d' /data/settings.env && echo '{k}={v}' >> /data/settings.env");
    let (script, secret, done) = match args {
        [] | ["status"] => (
            "echo \"$(cat /data/STATUS 2>/dev/null)\"; . /data/settings.env; echo \"space: $(du -sh /data/rec | cut -f1) of ${LIMIT_GB} GB, mode: $MODE\"; echo cameras:; grep -v '^[[:space:]]*#' /data/cameras.txt | awk 'NF {print \"  \" $1}'".to_string(),
            false,
            String::new(),
        ),
        ["add", name, url] if ident_ok(name) && url.starts_with("rtsp") => {
            (format!("echo {} >> /data/cameras.txt", brain::sh_quote(&format!("{name} {url}"))), true, say("✅ Камера добавлена, запись начнётся в течение минуты.", "✅ Camera added; recording starts within a minute."))
        }
        ["del", name] if ident_ok(name) => (format!("sed -i '/^{name} /d' /data/cameras.txt"), false, say("🗑 Камера убрана.", "🗑 Camera removed.")),
        ["limit", n] if n.parse::<u32>().is_ok_and(|n| (1..=100_000).contains(&n)) => {
            (set("LIMIT_GB", n), false, if ru { format!("✅ Записи держатся в пределах {n} ГБ.") } else { format!("✅ Recordings are kept under {n} GB.") })
        }
        ["mode", m] if *m == "ask" || *m == "overwrite" => (
            format!("{} && rm -f /data/OVERWRITE_OK", set("MODE", m)),
            false,
            if *m == "ask" {
                say("✅ Когда место кончится, запись остановится и я спрошу. Продолжить с перезаписью: /recorder ok", "✅ When the space is full, recording pauses and I ask. Go on overwriting: /recorder ok")
            } else {
                say("✅ Когда место кончится, самые старые записи будут перезаписываться молча.", "✅ When the space is full, the oldest recordings are overwritten quietly.")
            },
        ),
        ["ok"] => ("touch /data/OVERWRITE_OK".to_string(), false, say("✅ Продолжаю запись поверх самых старых.", "✅ Going on, overwriting the oldest.")),
        _ => {
            return out(
                say(
                    "Видеорегистратор (сначала /install recorder):\n/recorder — состояние\n/recorder add имя rtsp://логин:пароль@адрес:554/поток — камера\n/recorder del имя\n/recorder limit 50 — сколько ГБ держать\n/recorder mode overwrite — писать поверх старого молча\n/recorder mode ask — остановиться и спросить\n/recorder ok — продолжить с перезаписью",
                    "Camera recorder (first /install recorder):\n/recorder — status\n/recorder add name rtsp://user:password@address:554/stream — a camera\n/recorder del name\n/recorder limit 50 — GB to keep\n/recorder mode overwrite — overwrite the oldest quietly\n/recorder mode ask — pause and ask\n/recorder ok — go on overwriting",
                ),
                false,
            )
        }
    };
    match recorder_exec(st, &script).await {
        Ok(o) => out(if done.is_empty() { format!("📹 {}", o.trim()) } else { done }, secret),
        Err(e) => out(
            if ru {
                format!("⚠️ Регистратор не отвечает (он установлен? /install recorder): {}", brain::tail(&e, 300))
            } else {
                format!("⚠️ The recorder does not answer (installed? /install recorder): {}", brain::tail(&e, 300))
            },
            secret,
        ),
    }
}

// ---------- one input for everything: who gets a line ----------

/// Commands of the farm itself (the menu); everything else after "/" is a program.
pub const FARM_CMDS: &[&str] = &[
    "pool",
    "ot",
    "links",
    "link",
    "micro",
    "gpu",
    "gpus",
    "ipmi",
    "serial",
    "usb",
    "backup",
    "share",
    "chats",
    "chat",
    "vm",
    "tunnel",
    "entry",
    "version",
    "v",
    "split",
    "jobs",
    "result",
    "found",
    "discover",
    "options",
    "option",
    "ssh2fa",
    "vpn",
    "2fa",
    "adopt",
    "hide",
    "translate",
    "log",
    "history",
    "name",
    "rename",
    "help",
    "commands",
    "menu",
    "start",
    "nodes",
    "devices",
    "access",
    "settings",
    "key",
    "ai",
    "ais",
    "delai",
    "mcp",
    "mcps",
    "delmcp",
    "lang",
    "status",
    "tasks",
    "apps",
    "install",
    "remove",
    "update",
    "programs",
    "run",
    "shell",
    "sh",
    "logs",
    "kill",
    "recorder",
    "cancel",
    "new",
    "stop",
];

/// First words that are programs on a computer, not a request to the AI.
pub const SHELL_WORDS: &[&str] = &[
    "ls",
    "cd",
    "pwd",
    "cat",
    "less",
    "head",
    "tail",
    "grep",
    "find",
    "df",
    "du",
    "free",
    "usbip",
    "usbipd",
    "modprobe",
    "lsmod",
    "v4l2-ctl",
    "ffmpeg",
    "top",
    "htop",
    "btop",
    "ps",
    "pkill",
    "killall",
    "uname",
    "uptime",
    "whoami",
    "id",
    "ip",
    "ifconfig",
    "ping",
    "traceroute",
    "tracepath",
    "mtr",
    "dig",
    "nslookup",
    "host",
    "curl",
    "wget",
    "ss",
    "netstat",
    "nmap",
    "masscan",
    "tcpdump",
    "tshark",
    "arp",
    "apt",
    "apt-get",
    "apt-cache",
    "dpkg",
    "dnf",
    "yum",
    "rpm",
    "pacman",
    "apk",
    "zypper",
    "snap",
    "flatpak",
    "brew",
    "systemctl",
    "journalctl",
    "service",
    "docker",
    "podman",
    "kubectl",
    "k3s",
    "crictl",
    "man",
    "which",
    "whereis",
    "lsblk",
    "lscpu",
    "lsusb",
    "lspci",
    "lsof",
    "mount",
    "umount",
    "sudo",
    "chmod",
    "chown",
    "mkdir",
    "rmdir",
    "rm",
    "cp",
    "mv",
    "ln",
    "touch",
    "echo",
    "tar",
    "zip",
    "unzip",
    "gzip",
    "python3",
    "python",
    "pip",
    "pip3",
    "node",
    "npm",
    "git",
    "nano",
    "vim",
    "vi",
    "sensors",
    "nmcli",
    "iw",
    "iwconfig",
    "hostname",
    "hostnamectl",
    "date",
    "timedatectl",
    "dmesg",
    "env",
    "export",
    "wc",
    "sort",
    "uniq",
    "awk",
    "sed",
    "ssh",
    "scp",
    "rsync",
    "openssl",
    "smartctl",
    "nvidia-smi",
    "reboot",
    "shutdown",
    "poweroff",
    "ipconfig",
    "dir",
    "tasklist",
    "taskkill",
    "systeminfo",
    "winget",
    "choco",
    "scoop",
    "powershell",
    "pwsh",
    "cmd",
    "netsh",
    "sc",
    "wmic",
    "type",
    "cls",
    "get-process",
    "get-service",
    "get-childitem",
    "get-netipaddress",
    "get-computerinfo",
    "test-netconnection",
    "stop-process",
    "restart-computer",
    "get-volume",
];

/// Names for the orchestrator's own computer: "@this df -h".
pub const THIS: &[&str] = &["this", "main", "orchestrator", "оркестратор", "главный"];

/// Where a line typed into the console (or the Telegram chat) goes.
#[derive(Debug, PartialEq)]
pub enum Route {
    /// A farm command ("/install files", or "/install @@node files" from "@node /install files"), handled by `handle`.
    Farm(String),
    /// A program to run on a computer ("" = the main one).
    Shell { node: String, command: String },
    /// "@node /help": what that computer is and what works there.
    NodeHelp(String),
    /// Anything else: the AI.
    Ai(String),
}

/// "/help" farm, "@pc /help" that computer, "/apt install x" or "apt install x" a program on the
/// main computer, "@pc apt install x" on that one, "$ cmd" always a program, other text the AI.
pub fn route(text: &str) -> Route {
    let text = text.trim();
    let (node, rest) = match text.split_once(char::is_whitespace) {
        Some((n, rest)) if n.starts_with('@') && n.len() > 1 => (n[1..].to_string(), rest.trim()),
        _ if text.starts_with('@') && !text.contains(' ') && text.len() > 1 => (text[1..].to_string(), ""),
        _ => (String::new(), text),
    };
    // "@this" (also @main, @orchestrator): the computer the farm's orchestrator runs on.
    let this = THIS.contains(&node.to_lowercase().as_str());
    if this && rest.is_empty() {
        return Route::NodeHelp("this".into());
    }
    if this && !rest.starts_with('/') {
        let cmd = rest.strip_prefix('$').or_else(|| rest.strip_prefix('!')).unwrap_or(rest);
        return Route::Shell { node: String::new(), command: cmd.trim().to_string() };
    }
    let node = if this { String::new() } else { node };
    if this {
        let word = rest[1..].split_whitespace().next().unwrap_or("").to_lowercase();
        if matches!(word.as_str(), "help" | "commands" | "start" | "menu" | "") {
            return Route::NodeHelp("this".into());
        }
        if !FARM_CMDS.contains(&word.as_str()) {
            return Route::Shell { node, command: rest[1..].trim().to_string() };
        }
    }
    if !node.is_empty() && rest.is_empty() {
        return Route::NodeHelp(node);
    }
    if let Some(cmd) = rest.strip_prefix('$').or_else(|| rest.strip_prefix('!')) {
        return Route::Shell { node, command: cmd.trim().to_string() };
    }
    if let Some(body) = rest.strip_prefix('/') {
        let word = body.split_whitespace().next().unwrap_or("").split('@').next().unwrap_or("").to_lowercase();
        if !node.is_empty() && matches!(word.as_str(), "help" | "commands" | "start" | "menu" | "") {
            return Route::NodeHelp(node);
        }
        if FARM_CMDS.contains(&word.as_str()) {
            // "@pc1 /install files" -> "/install @@pc1 files": the computer travels as a marked
            // first word, so "@" inside a command (user@host) is never taken for a computer.
            return Route::Farm(if node.is_empty() {
                rest.to_string()
            } else {
                let (w, a) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
                format!("/{w} @@{node} {}", a.trim()).trim_end().to_string()
            });
        }
        if SHELL_WORDS.contains(&word.as_str()) || !node.is_empty() {
            return Route::Shell { node, command: body.trim().to_string() };
        }
        return Route::Farm(rest.to_string());
    }
    if !node.is_empty() {
        return Route::Shell { node, command: rest.to_string() };
    }
    let first = rest.split_whitespace().next().unwrap_or("").to_lowercase();
    let cyrillic = rest.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c));
    if !cyrillic && !rest.contains('\n') && (SHELL_WORDS.contains(&first.as_str()) || first.starts_with("./")) {
        return Route::Shell { node, command: rest.to_string() };
    }
    Route::Ai(rest.to_string())
}

/// "/backup": the last copy on each computer; "/backup now": one more right away.
async fn backup_text(st: &Shared, args: &[&str], ru: bool) -> String {
    let b = st.settings.read().unwrap().backup.clone();
    if b.repo.is_empty() {
        return if ru {
            "Резервные копии не настроены: панель → Доступ → Резервные копии.".into()
        } else {
            "Backups are not set up: panel → Access → Backups.".into()
        };
    }
    if args.first().is_some_and(|a| a.eq_ignore_ascii_case("now")) {
        return match crate::backup::run_all(st.clone()).await {
            Ok(n) => {
                if ru {
                    format!("💾 Копия началась на {n} компьютерах. Итог: /backup")
                } else {
                    format!("💾 The backup started on {n} computers. Result: /backup")
                }
            }
            Err(e) => format!("⚠️ {e}"),
        };
    }
    let mut out = vec![if ru {
        format!("💾 {} → {}", if b.enabled { format!("каждую ночь в {}", b.at) } else { "ночные копии выключены".into() }, b.repo)
    } else {
        format!("💾 {} → {}", if b.enabled { format!("every night at {}", b.at) } else { "nightly copies off".into() }, b.repo)
    }];
    for (who, r) in &b.results {
        let ago = now().saturating_sub(r.finished.max(r.started)) / 3600;
        out.push(match r.state.as_str() {
            "ok" => format!("✅ {who}: {} {} · +{} MB · {}h", if ru { "копия" } else { "copy" }, r.snapshot, r.added / 1_000_000, ago),
            "running" => format!("⏳ {who}"),
            _ => format!("⚠️ {who}: {}", r.error),
        });
    }
    out.push(if ru { "Сейчас: /backup now".into() } else { "Now: /backup now".into() });
    out.join("\n")
}

/// "@node /help": the computer, how to talk to it, examples for its system.
pub fn node_help(st: &AppState, name: &str, ru: bool) -> String {
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    let local = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
    let name = if THIS.contains(&name.to_lowercase().as_str()) {
        let found = rows.iter().find(|n| n.name.eq_ignore_ascii_case(&local)).or_else(|| rows.iter().find(|n| n.control_actual)).map(|n| n.name.clone());
        match found {
            Some(n) => n,
            None => {
                return if ru {
                    format!("🖥 @this — компьютер оркестратора ({local}). Команды ему: @this df -h, @this apt install -y htop или просто df -h без @.")
                } else {
                    format!(
                        "🖥 @this — the orchestrator's computer ({local}). Commands for it: @this df -h, @this apt install -y htop, or just df -h without @."
                    )
                }
            }
        }
    } else {
        resolve_node(st, name)
    };
    let name = name.as_str();
    let Some(n) = rows.iter().find(|n| n.name.eq_ignore_ascii_case(name) && n.status != NodeStatus::Retired) else {
        let names: Vec<String> = rows.iter().filter(|n| n.status == NodeStatus::Active).map(|n| format!("@{}", n.name)).collect();
        return if ru {
            format!("Нет компьютера «{name}». В ферме: {}", if names.is_empty() { "пока только главный".into() } else { names.join(", ") })
        } else {
            format!("No computer \"{name}\". In the farm: {}", if names.is_empty() { "only the main one so far".into() } else { names.join(", ") })
        };
    };
    let p = &n.passport;
    let os = format!("{} {}", p.os, p.os_version).trim().to_string();
    let osl = os.to_lowercase();
    let at = format!("@{}", n.name);
    let (pkg, ex): (&str, &str) = if n.host.is_some() && p.os == "windows" {
        ("winget install VideoLAN.VLC", "Get-Process | Sort CPU -desc | Select -first 5")
    } else if n.host.is_some() && p.os == "macos" {
        ("brew install htop", "top -l 1 | head -12")
    } else if osl.contains("fedora") || osl.contains("rhel") || osl.contains("centos") || osl.contains("rocky") {
        ("dnf install -y htop", "df -h")
    } else if osl.contains("arch") {
        ("pacman -S --noconfirm htop", "df -h")
    } else if osl.contains("alpine") {
        ("apk add htop", "df -h")
    } else {
        ("apt install -y htop", "df -h")
    };
    let live = st.live.lock().unwrap().get(&n.node_id).copied();
    let accepts = n.host.is_none() || live.is_some_and(|l| l.1);
    let disk = live
        .and_then(|l| l.0)
        .map(|d| format!(" · {} {}/{} GB ({}%)", if ru { "диск" } else { "disk" }, (d.total_mb - d.free_mb) / 1024, d.total_mb / 1024, d.used_percent()))
        .unwrap_or_default();
    let bat = battery_text(st, &n.node_id, ru);
    let head = format!(
        "🖥 {at} — {os}, {}, {} {} {} GB RAM{disk}{bat}{}",
        p.cpu_model,
        p.cpu_threads,
        if ru { "потоков," } else { "threads," },
        p.ram_mb / 1024,
        if n.status == NodeStatus::Active {
            ""
        } else if ru {
            " · не в работе"
        } else {
            " · not active"
        }
    );
    if n.host.is_some() && !accepts {
        return if ru {
            format!("{head}\n\nЭто личный компьютер владельца ({os}): команды фермы на нём выключены. Включить: на нём заново поставить агент с PF_ALLOW_COMMANDS=1 (Windows: $env:PF_ALLOW_COMMANDS='1' перед установкой).")
        } else {
            format!(
                "{head}\n\nThe owner's own computer ({os}): farm commands are off there. Switch on: install the agent on it again with PF_ALLOW_COMMANDS=1."
            )
        };
    }
    let farm = if n.host.is_some() && p.os == "windows" {
        if ru {
            format!("\n/run {at} — консоль PowerShell в окне\n/run {at} ping -t 8.8.8.8 — программа в фоне, вывод в окне\n/run {at} screen: notepad — программа на экране пользователя")
        } else {
            format!("\n/run {at} — a PowerShell console in a window\n/run {at} ping -t 8.8.8.8 — a background program, output in a window\n/run {at} screen: notepad — a program on the user's screen")
        }
    } else if n.host.is_some() {
        String::new()
    } else if ru {
        format!("\n/install files {at} — поставить приложение на этот компьютер\n/run {at} htop — программа в окне\n/shell kali {at} — консоль Kali на нём")
    } else {
        format!("\n/install files {at} — put an app on this computer\n/run {at} htop — a program in a window\n/shell kali {at} — a Kali console on it")
    };
    if ru {
        format!("{head}\n\nКоманда этому компьютеру — начните строку с {at}:\n{at} {ex}\n{at} /{pkg} — то же со слешем\n{at} $ любая команда{farm}\n\nБез {at} команда идёт на главный компьютер, а обычный текст — ИИ.")
    } else {
        format!("{head}\n\nA command for this computer — start the line with {at}:\n{at} {ex}\n{at} /{pkg} — the same with a slash\n{at} $ any command{farm}\n\nWithout {at} a command goes to the main computer, and plain text to the AI.")
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn lines_go_where_they_belong() {
        assert_eq!(route("/help"), Route::Farm("/help".into()));
        assert!(!super::peer_needs_code("df -h", "") && !super::peer_needs_code("/status", "") && !super::peer_needs_code("поставь nextcloud", ""));
        assert!(super::peer_needs_code("@pc1 apt install htop", "") && super::peer_needs_code("/install files", ""));
        assert!(super::peer_needs_code("", "y:abc") && !super::peer_needs_code("", "m:status") && !super::peer_needs_code("", "n:abc"));
        assert_eq!(route("@pc1 /help"), Route::NodeHelp("pc1".into()));
        assert_eq!(route("@pc1"), Route::NodeHelp("pc1".into()));
        assert_eq!(route("/install files"), Route::Farm("/install files".into()));
        assert_eq!(route("@pc1 /install files"), Route::Farm("/install @@pc1 files".into()));
        assert_eq!(route("@pc1 /run htop"), Route::Farm("/run @@pc1 htop".into()));
        assert_eq!(route("/install files @pc1"), Route::Farm("/install files @pc1".into()));
        assert_eq!(super::misplaced_node("install", &["files", "@pc1"]).unwrap(), "@pc1 /install files");
        assert_eq!(super::misplaced_node("run", &["@pc1", "htop"]).unwrap(), "@pc1 /run htop");
        assert!(super::misplaced_node("sh", &["@@pc1", "ssh", "me@host"]).is_none());
        assert_eq!(super::at_node(&["@@pc1", "ip", "a"]), ("pc1".to_string(), "ip a".to_string()));
        assert_eq!(super::at_node(&["@pc1", "ip", "a"]).0, "");
        for safe in ["log", "df -h", "apt search radio", "ls -la /etc", "cat /var/log/syslog", "ping 8.8.8.8", "apt list --upgradable"] {
            assert!(!super::changes_system(safe), "{safe}");
        }
        for risky in [
            "apt update && apt upgrade",
            "apt install htop",
            "rm -rf /tmp/x",
            "mount /dev/sdb1 /mnt",
            "systemctl stop k3s",
            "pip install x",
            "echo 1 > /etc/hosts",
            "dd if=/dev/zero of=/dev/sda",
        ] {
            assert!(super::changes_system(risky), "{risky}");
        }
        let d = super::Danger::Shell { node: String::new(), command: "df -h".into() };
        assert!(!super::needs_code(&d, "risky") && super::needs_code(&d, "all") && !super::needs_code(&super::Danger::Ssh2faOff, "off"));
        assert_eq!(route("@pc1 /apt install htop"), Route::Shell { node: "pc1".into(), command: "apt install htop".into() });
        assert_eq!(route("/apt install htop"), Route::Shell { node: "".into(), command: "apt install htop".into() });
        assert_eq!(route("@win dir C:\\"), Route::Shell { node: "win".into(), command: "dir C:\\".into() });
        assert_eq!(route("man ls"), Route::Shell { node: "".into(), command: "man ls".into() });
        assert_eq!(route("$ echo hi"), Route::Shell { node: "".into(), command: "echo hi".into() });
        assert_eq!(route("ip адрес фермы?"), Route::Ai("ip адрес фермы?".into()));
        assert_eq!(route("поставь nextcloud"), Route::Ai("поставь nextcloud".into()));
        assert_eq!(route("/nosuch"), Route::Farm("/nosuch".into()));
        assert_eq!(route("@this df -h"), Route::Shell { node: "".into(), command: "df -h".into() });
        assert_eq!(route("@this"), Route::NodeHelp("this".into()));
        assert_eq!(route("@this /help"), Route::NodeHelp("this".into()));
        assert_eq!(route("@this /apt install htop"), Route::Shell { node: "".into(), command: "apt install htop".into() });
        assert_eq!(route("@main /install files"), Route::Farm("/install files".into()));
    }
}

/// "/log [N] [word]": the latest lines sent to the farm and its answers, from every channel.
fn history_text(st: &AppState, args: &[&str], ru: bool) -> String {
    let n = args.first().and_then(|a| a.parse::<usize>().ok()).unwrap_or(15).clamp(1, 60);
    let q = args.iter().filter(|a| a.parse::<usize>().is_err()).copied().collect::<Vec<_>>().join(" ");
    let list = audit::read(st, n * 2, &q, "");
    if list.is_empty() {
        return if ru { "Журнал пуст.".into() } else { "The log is empty.".into() };
    }
    let mut out = String::from(if ru {
        "📜 Журнал, время UTC (новое внизу; весь — в панели, кнопка «Журнал»):\n"
    } else {
        "📜 Log, times in UTC (newest last; all of it in the panel, the Log button):\n"
    });
    for e in list.iter().rev().take(n * 2).collect::<Vec<_>>().into_iter().rev() {
        let ts = e["ts"].as_u64().unwrap_or(0);
        let time = format!("{:02}:{:02}", ts / 3600 % 24, ts / 60 % 60);
        let via = e["via"].as_str().unwrap_or("");
        let via = if via == "panel" { "🖥" } else { "✈️" };
        let to = e["to"].as_str().unwrap_or("");
        let text = e["text"].as_str().unwrap_or("");
        let first: String = text.lines().next().unwrap_or("").chars().take(140).collect();
        let more = if text.lines().count() > 1 { " …" } else { "" };
        if e["dir"] == "in" {
            let to = match to {
                "ai" => (if ru { "→ ИИ" } else { "→ AI" }).to_string(),
                "farm" => (if ru { "→ ферма" } else { "→ farm" }).to_string(),
                "button" => (if ru { "→ кнопка" } else { "→ button" }).to_string(),
                x if x.starts_with("pc:") => format!(
                    "→ {}",
                    if x.len() > 3 {
                        &x[3..]
                    } else if ru {
                        "главный"
                    } else {
                        "main"
                    }
                ),
                x => x.to_string(),
            };
            out.push_str(&format!("\n{time} {via} {to}: {first}{more}"));
        } else {
            let mark = match e["ok"].as_bool() {
                Some(true) => "✅",
                Some(false) => "❌",
                None if e["pending"].as_bool() == Some(true) => "⏳",
                None => "↩",
            };
            let task = e["task_status"].as_str().map(|s| format!(" [{s}]")).unwrap_or_default();
            out.push_str(&format!("\n      {mark} {first}{more}{task}"));
        }
    }
    out
}

/// "apt install x" → "apt install -y x" (and dnf/yum/apt-get/zypper; pacman --noconfirm).
pub fn auto_yes(cmd: &str) -> String {
    let t = cmd.trim();
    let w: Vec<&str> = t.split_whitespace().collect();
    let (pre, rest) = if w.first() == Some(&"sudo") { ("sudo ", &w[1..]) } else { ("", &w[..]) };
    let has = |f: &str| rest.contains(&f);
    match rest {
        [m @ ("apt" | "apt-get" | "dnf" | "yum" | "zypper"), sub @ ("install" | "remove" | "purge" | "upgrade" | "dist-upgrade" | "full-upgrade" | "autoremove" | "update"), args @ ..]
            if !has("-y") && !has("--yes") && !has("--assume-yes") && *sub != "update" || (*m == "dnf" && *sub == "update" && !has("-y")) =>
        {
            format!("{pre}{m} {sub} -y {}", args.join(" ")).trim_end().to_string()
        }
        ["pacman", flag, args @ ..] if flag.starts_with("-S") && !has("--noconfirm") => {
            format!("{pre}pacman {flag} --noconfirm {}", args.join(" ")).trim_end().to_string()
        }
        _ => t.to_string(),
    }
}

#[cfg(test)]
mod yes_tests {
    use super::auto_yes;
    #[test]
    fn installs_do_not_wait_for_a_yes() {
        assert_eq!(auto_yes("apt install htop"), "apt install -y htop");
        assert_eq!(auto_yes("sudo apt-get install -y htop"), "sudo apt-get install -y htop");
        assert_eq!(auto_yes("apt update"), "apt update");
        assert_eq!(auto_yes("dnf install nmap"), "dnf install -y nmap");
        assert_eq!(auto_yes("pacman -S htop"), "pacman -S --noconfirm htop");
        assert_eq!(auto_yes("df -h"), "df -h");
    }
}

/// The console's current folder on each computer ("cd" between lines).
static CWD: std::sync::LazyLock<Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

/// "/split [N] [image=…] [items=a,b,c] [range=1-1000] command".
pub fn parse_split(raw: &str) -> Result<orchestrator::JobRequest, String> {
    let mut j = orchestrator::JobRequest {
        name: String::new(),
        image: String::new(),
        command: vec![],
        completions: 1,
        parallelism: 1,
        cpu_millis: 500,
        mem_mb: 256,
        min_node_ram_gb: 0,
        prefer_role: None,
        shell: String::new(),
        items: vec![],
        range_from: 0,
        range_to: 0,
        auto: true,
        vpn: String::new(),
        pentest: None,
    };
    let mut rest = raw.trim();
    let mut owned;
    loop {
        let (w, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        // "range 1-1000", "items a,b": the same as "range=1-1000", "items=a,b".
        let w = if matches!(w, "range" | "items" | "image" | "name" | "vpn") && !after.trim().is_empty() {
            let (v, after2) = after.trim_start().split_once(char::is_whitespace).unwrap_or((after.trim_start(), ""));
            owned = format!("{w}={v} {after2}");
            rest = owned.as_str();
            continue;
        } else {
            w
        };
        if let Ok(n) = w.parse::<u32>() {
            j.completions = n.clamp(1, 1000);
            j.parallelism = n.clamp(1, 100);
            j.auto = false;
        } else if let Some(v) = w.strip_prefix("image=") {
            j.image = v.to_string();
        } else if let Some(v) = w.strip_prefix("items=") {
            j.items = v.split(',').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect();
        } else if let Some(v) = w.strip_prefix("range=") {
            let (a, b) = v.split_once('-').ok_or("range=from-to, e.g. range=1-1000000")?;
            j.range_from = a.parse().map_err(|_| "range: numbers, e.g. range=1-1000000")?;
            j.range_to = b.parse().map_err(|_| "range: numbers, e.g. range=1-1000000")?;
        } else if let Some(v) = w.strip_prefix("name=") {
            j.name = v.to_string();
        } else if let Some(v) = w.strip_prefix("vpn=") {
            if v != "pentest" {
                return Err("vpn=pentest: every part goes out through the pentest VPN point".into());
            }
            j.vpn = v.to_string();
        } else {
            break;
        }
        rest = after.trim_start();
    }
    if rest.is_empty() {
        return Err("give the command each part runs".into());
    }
    j.shell = rest.to_string();
    Ok(j)
}

async fn jobs_text(st: &AppState, ru: bool) -> String {
    let list = st.kube.job_statuses().await.unwrap_or_default();
    if list.is_empty() {
        return if ru {
            "Вычислений нет. Начать: /split команда".into()
        } else {
            "No computations. Start one: /split command".into()
        };
    }
    let mut out = vec![if ru {
        "🧩 Вычисления (части: готово / всего · идут · ошибки):".to_string()
    } else {
        "🧩 Computations (parts: done / total · running · failed):".to_string()
    }];
    for j in list {
        let mark = if j.succeeded >= j.completions {
            "✅"
        } else if j.failed > 0 {
            "⚠️"
        } else {
            "⏳"
        };
        out.push(format!("{mark} {} — {}/{} · {} · {}   /result {}", j.name, j.succeeded, j.completions, j.active, j.failed, j.name));
    }
    out.join("\n")
}

#[cfg(test)]
mod split_tests {
    #[test]
    fn split_lines_parse() {
        let j = super::parse_split("vpn=pentest image=kali items=10.0.0.1,10.0.0.2 nmap -sV $(cat $PF_ITEMS)").unwrap();
        assert_eq!((j.vpn.as_str(), j.image.as_str(), j.items.len()), ("pentest", "kali", 2));
        assert!(super::parse_split("vpn=farm nmap x").is_err());
        let j = super::parse_split("range=1-1000 image=python:3-alpine python3 -c 'print(1)'").unwrap();
        assert_eq!((j.range_from, j.range_to, j.image.as_str(), j.shell.as_str(), j.auto), (1, 1000, "python:3-alpine", "python3 -c 'print(1)'", true));
        let j = super::parse_split("range 1-1000 sh -c 'echo $PF_FROM'").unwrap();
        assert_eq!((j.range_from, j.range_to), (1, 1000));
        assert_eq!(j.shell, "sh -c 'echo $PF_FROM'");
        let j = super::parse_split("4 items a,b echo x").unwrap();
        assert_eq!((j.items.len(), j.completions), (2, 4));
        let j = super::parse_split("8 items=a,b,c echo $PF_ITEMS").unwrap();
        assert_eq!((j.completions, j.items.len(), j.auto), (8, 3, false));
        assert!(super::parse_split("").is_err());
    }
}

fn found_text(st: &AppState, ru: bool) -> String {
    let list = st.found.lock().unwrap().clone();
    if !st.settings.read().unwrap().options.discover_allowed {
        return if ru {
            "Поиск устройств выключен — так по умолчанию: ферма не смотрит сеть без вашего разрешения. Если это ваша сеть: /discover on mine (или Опции)."
                .into()
        } else {
            "Finding devices is off by default: the farm does not look at a network without your permission. If it is your network: /discover on mine (or Options).".into()
        };
    }
    if list.is_empty() {
        return if ru {
            "Новых устройств в сети фермы нет. Воткните камеру, NAS или принтер в свитч фермы — ферма заметит его в течение минуты.".into()
        } else {
            "No new devices on the farm network. Plug a camera, NAS or printer into the farm switch: the farm notices it within a minute.".into()
        };
    }
    let mut out = vec![if ru { "🔌 Найдено в сети фермы:".to_string() } else { "🔌 Found on the farm network:".to_string() }];
    for f in list {
        out.push(format!(
            "• {} — {}{}\n  {}{}{}\n  /adopt {}   /hide {}",
            f.ip,
            crate::found_kind_word(&f.kind, ru),
            if f.hostname.is_empty() { String::new() } else { format!(" «{}»", f.hostname) },
            match (f.vendor.as_str(), ru) {
                ("", _) =>
                    if ru {
                        f.reason_ru.clone()
                    } else {
                        f.reason.clone()
                    },
                ("random", true) => format!("{} · случайный MAC (телефон или ноутбук)", f.reason_ru),
                ("random", false) => format!("{} · random MAC (a phone or laptop)", f.reason),
                (v, true) => format!("{} · производитель: {v}", f.reason_ru),
                (v, false) => format!("{} · maker: {v}", f.reason),
            },
            if f.hint.is_empty() { String::new() } else { format!(" · {}", f.hint) },
            if f.ports.is_empty() { String::new() } else { format!("\n  {}: {}", if ru { "порты" } else { "ports" }, discovery::port_words(&f.ports)) },
            f.ip,
            f.ip
        ));
    }
    out.join("\n")
}

/// "/version": this farm's version, each computer's agent and the newest release on GitHub.
async fn version_text(st: &AppState, ru: bool) -> String {
    let mine = format!("{} ({})", env!("PF_VERSION"), env!("PF_COMMIT"));
    let mut out = vec![format!("🏷 PENTAFRAME {mine}")];
    let labels = st.settings.read().unwrap().node_labels.clone();
    for n in st.db.lock().unwrap().list().unwrap_or_default().iter().filter(|n| n.status != NodeStatus::Retired) {
        let shown = labels.get(&n.node_id).map(|l| format!("@{l}")).unwrap_or_else(|| format!("@{}", n.name));
        let v = &n.passport.agent_version;
        let mark = if v.as_str() == env!("PF_VERSION") { "✅" } else { "🔄" };
        out.push(format!("   {mark} {shown}: {} {v}", if ru { "агент" } else { "agent" }));
    }
    // The release publishes a VERSION file: "0.5.12 abc1234".
    let url = "https://github.com/sergmudrea/PentaFrame/releases/download/latest/VERSION";
    // GitHub answers a release download with a redirect: the client that follows them.
    let latest = match st.web.get(url).timeout(std::time::Duration::from_secs(10)).send().await {
        Ok(r) if r.status().is_success() => r.text().await.ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()),
        _ => None,
    };
    match latest {
        Some(l) => {
            let lv = l.split_whitespace().next().unwrap_or("");
            let newer = lv != env!("PF_VERSION");
            out.push(format!(
                "🌐 {} {l}{}",
                if ru { "На GitHub:" } else { "On GitHub:" },
                if newer {
                    if ru {
                        " — есть новее: /update"
                    } else {
                        " — a newer one: /update"
                    }
                } else if ru {
                    " — у вас последняя"
                } else {
                    " — you have the latest"
                }
            ));
        }
        None => out.push(if ru {
            "🌐 На GitHub: не удалось узнать (нет интернета?)".into()
        } else {
            "🌐 On GitHub: could not check (no internet?)".into()
        }),
    }
    out.join("\n")
}

/// The main computer in the tunnel: (name or address, address), when the tunnel is up.
fn tunnel_host(st: &AppState) -> Option<(String, String)> {
    let t = st.settings.read().unwrap().tunnel.clone();
    t.nodes.values().find(|n| !n.ip.is_empty()).map(|n| (if n.name.is_empty() { n.ip.clone() } else { n.name.clone() }, n.ip.clone()))
}

pub fn farm_host_pub(st: &AppState) -> Option<String> {
    farm_host(st)
}

/// The farm's address for links: the advertised one, else the control computer's.
fn farm_host(st: &AppState) -> Option<String> {
    if let Some(u) = &st.election.url {
        let h = u.trim_start_matches("https://").trim_start_matches("http://").split([':', '/']).next().unwrap_or("");
        if !h.is_empty() && h != "127.0.0.1" && h != "localhost" {
            return Some(h.to_string());
        }
    }
    let rows = st.db.lock().unwrap().list().unwrap_or_default();
    rows.iter().find(|n| n.control_actual).and_then(|n| n.last_ip.clone().or_else(|| n.address.clone()))
}

/// The options with a button per switch: a tap turns it over.
fn options_reply(st: &AppState, ru: bool) -> Reply {
    let s = st.settings.read().unwrap().clone();
    let rows: Vec<serde_json::Value> = settings::AUTOMATIONS
        .iter()
        .map(|(k, r, e)| {
            let on = s.options.get(k).unwrap_or(false);
            serde_json::json!([{
                "text": format!("{} {}", if on { "✅" } else { "⛔" }, if ru { r } else { e }),
                "callback_data": format!("m:option {k} {}", if on { "off" } else { "on" })
            }])
        })
        .collect();
    let mut text = options_text(st, ru);
    text.push_str(if ru { "\n\nНажмите кнопку, чтобы переключить." } else { "\n\nTap a button to switch it." });
    Reply { text, secret: false, keyboard: Some(serde_json::json!({ "inline_keyboard": rows })), danger: None, open: None }
}

fn options_text(st: &AppState, ru: bool) -> String {
    let s = st.settings.read().unwrap().clone();
    let mut out = vec![if ru {
        "⚙️ Автоматика фермы (/option ключ on|off):".to_string()
    } else {
        "⚙️ The farm's automation (/option key on|off):".to_string()
    }];
    for (k, r, e) in settings::AUTOMATIONS {
        let on = s.options.get(k).unwrap_or(false);
        out.push(format!("{} {} — {}", if on { "✅" } else { "⛔" }, if ru { r } else { e }, k));
    }
    if let Some(n) = &s.notify {
        out.push(format!(
            "{} {} — notify",
            if n.off { "⛔" } else { "✅" },
            if ru {
                "Письмо «ферма в сети» (при включении и раз в сутки)"
            } else {
                "The \"farm is online\" email (at start and once a day)"
            }
        ));
    }
    let auto_update = !std::path::Path::new(crate::NO_AUTO_UPDATE).exists() && !std::path::Path::new("/etc/pf/no-auto-update").exists();
    out.push(format!(
        "{} {}",
        if auto_update { "✅" } else { "⛔" },
        if ru { "Автообновление — в панели, Опции" } else { "Automatic updates — in the panel, Options" }
    ));
    out.push(format!(
        "{} {}",
        if s.options.discover_allowed { "✅" } else { "⛔" },
        if ru { "Поиск устройств в сети — /discover" } else { "Finding devices on the network — /discover" }
    ));
    out.push(format!(
        "{} {}",
        if st.approval() == ApprovalMode::Trusted { "✅" } else { "⛔" },
        if ru {
            "Новые компьютеры вступают без одобрения — в панели, Опции"
        } else {
            "New computers join without approval — in the panel, Options"
        }
    ));
    out.join("\n")
}

async fn vpn_cmd(st: &Shared, args: &[&str], ru: bool) -> String {
    let a: Vec<String> = args.iter().map(|x| x.to_string()).collect();
    match a.first().map(|x| x.to_lowercase()).as_deref() {
        Some("detect") | Some("find") => {
            let (_, out) = brain_exec(st, None, vpn::DETECT, None).await;
            if out.trim().is_empty() {
                return if ru {
                    "На главном компьютере VPN не нашлось. Загрузите файл WireGuard/AmneziaWG/OpenVPN от своего VPN в панели: Доступ → Внешний VPN.".into()
                } else {
                    "No VPN found on the main computer. Upload a WireGuard/AmneziaWG/OpenVPN file from your VPN in the panel: Access → Outside VPN.".into()
                };
            }
            let mut lines =
                vec![if ru { "Найдено на главном компьютере:".to_string() } else { "Found on the main computer:".to_string() }];
            for l in out.lines() {
                let f: Vec<&str> = l.split_whitespace().collect();
                match f.as_slice() {
                    ["config", kind, path] => lines.push(format!("• {kind} {path} — /vpn use {path} farm  (или pentest)")),
                    ["client", name] => lines.push(format!("• {name} — /vpn use {name} farm")),
                    ["running", kind, iface] => lines.push(format!("• {kind} {iface} {}", if ru { "(уже работает)" } else { "(already running)" })),
                    _ => {}
                }
            }
            lines.join("\n")
        }
        Some("use") => {
            let (Some(what), scope) = (a.get(1), a.get(2).map(String::as_str).unwrap_or("farm")) else {
                return if ru {
                    "Пример: /vpn use /etc/wireguard/nord.conf farm (что есть — /vpn detect)".into()
                } else {
                    "Example: /vpn use /etc/wireguard/nord.conf farm (what there is: /vpn detect)".into()
                };
            };
            let kill = a.iter().any(|x| x == "kill");
            let r = if what.contains("://") && vpn::kind_of(what).is_some_and(|k| k == "vless" || k == "singbox") {
                crate::VpnReq { config: what.clone(), kill_switch: kill, ..Default::default() }
            } else if what.starts_with('/') {
                crate::VpnReq { path: what.clone(), kill_switch: kill, ..Default::default() }
            } else {
                crate::VpnReq { client: what.clone(), kill_switch: kill, ..Default::default() }
            };
            match crate::vpn_up(st, scope, r).await {
                Ok(out) => format!("🛡 {} {scope}: {}", if ru { "VPN включён," } else { "VPN is on," }, brain::tail(out.trim(), 400)),
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            }
        }
        Some("off") => {
            let scope = a.get(1).map(String::as_str).unwrap_or("farm");
            match crate::vpn_down(st, scope).await {
                Ok(_) => {
                    if ru {
                        format!("VPN {scope} выключен.")
                    } else {
                        format!("VPN {scope} is off.")
                    }
                }
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            }
        }
        _ => {
            let v = st.settings.read().unwrap().vpn.clone();
            let show = |x: &Option<vpn::VpnUse>| x.as_ref().map(|u| format!("✅ {} ({})", u.name, u.kind)).unwrap_or_else(|| "⛔".into());
            if ru {
                format!("🛡 Внешний VPN\nВся ферма: {}\nТочка для Kali/Parrot: {}\n\n/vpn detect — найти VPN на главном компьютере\n/vpn use <файл, nordvpn или vless://…> farm|pentest [kill] — включить (kill — без VPN фермы нет интернета)\n/vpn off farm|pentest — выключить\nСвой файл WireGuard/AmneziaWG/OpenVPN — в панели: Доступ → Внешний VPN.", show(&v.farm), show(&v.pentest))
            } else {
                format!("🛡 Outside VPN\nWhole farm: {}\nKali/Parrot point: {}\n\n/vpn detect — find VPNs on the main computer\n/vpn use <file, nordvpn or vless://…> farm|pentest [kill] — turn on (kill: no internet for the farm without the VPN)\n/vpn off farm|pentest — turn off\nYour own WireGuard/AmneziaWG/OpenVPN file: in the panel, Access → Outside VPN.", show(&v.farm), show(&v.pentest))
            }
        }
    }
}

/// Every virtual machine of the farm, with its state and snapshots.
async fn vm_list_text(st: &Shared, ru: bool) -> String {
    let vms = st.settings.read().unwrap().vms.clone();
    if vms.is_empty() {
        return if ru {
            "🖥 Виртуальных машин нет. @pc1 /vm kali — Kali на компьютере pc1; /vm cirros — крошечная для проверки; /vm iso=/путь/к.iso — с установщика.".into()
        } else {
            "🖥 No virtual machines. @pc1 /vm kali: Kali on pc1; /vm cirros: a tiny one for a check; /vm iso=/path/to.iso: from an installer.".into()
        };
    }
    let states = crate::vm::states(st).await;
    let mut out = vec![];
    for v in &vms {
        let (on, snaps) = states.get(&v.name).cloned().unwrap_or_default();
        out.push(format!(
            "{} {} — {} @{} · {} MB, {} CPU{}",
            if on { "🟢" } else { "⚪" },
            v.name,
            if v.image == "iso" { v.iso.as_str() } else { v.image.as_str() },
            if v.node.is_empty() { "main" } else { v.node.as_str() },
            v.mem_mb,
            v.cpus,
            if snaps.is_empty() { String::new() } else { format!(" · {}: {}", if ru { "снимки" } else { "snapshots" }, snaps.join(", ")) }
        ));
    }
    out.push(if ru {
        "\n/vm screen имя — экран и пароли · /vm stop|start|snap|restore|delete имя".into()
    } else {
        "\n/vm screen name: the screen and passwords · /vm stop|start|snap|restore|delete name".into()
    });
    out.join("\n")
}

fn vm_access_text(st: &AppState, v: &crate::vm::Vm, ru: bool) -> String {
    let host = crate::vm::host_of(st, v);
    let mut t = format!(
        "{}: {}\n{}: {}",
        if ru { "Экран" } else { "Screen" },
        crate::vm::screen_url(st, v),
        if ru { "пароль экрана" } else { "screen password" },
        v.vnc_password
    );
    match v.user() {
        "pf" => t.push_str(&format!("\nSSH: ssh -p {} pf@{host} ({} {})", v.ssh_port(), if ru { "пароль" } else { "password" }, v.password)),
        "" => t.push_str(if ru {
            "\nУстановщик: завершите установку на экране."
        } else {
            "\nInstaller: finish the install on the screen."
        }),
        u => t.push_str(&format!("\nSSH: ssh -p {} {u}@{host} ({u}/{u}{})", v.ssh_port(), if ru { " — смените пароль" } else { ": change the password" })),
    }
    if v.net == "lan" {
        t.push_str(&if ru {
            format!(
                "\n🌐 Своя карта в сети (MAC {}): адрес выдаст роутер; SSH — по этому адресу, порт 22.{}",
                crate::vm::mac(v),
                if v.join {
                    " Подключится к ферме отдельным компьютером после первой загрузки."
                } else {
                    ""
                }
            )
        } else {
            format!(
                "\n🌐 Its own card in the network (MAC {}): the router gives the address; SSH to it, port 22.{}",
                crate::vm::mac(v),
                if v.join { " It joins the farm as a computer of its own after the first boot." } else { "" }
            )
        });
    }
    t
}

/// "/entry": the VLESS entrance and the device links.
fn entry_text(st: &Shared, ru: bool) -> String {
    let e = st.settings.read().unwrap().entry.clone();
    if e.host.is_empty() {
        return if ru {
            "🔐 Вход через VLESS не настроен. Панель: Доступ → Вход в ферму через VLESS (нужен любой VPS; для белых списков — два).".into()
        } else {
            "🔐 The VLESS entrance is not set up. Panel: Access → Way in over VLESS (any VPS; two for whitelists).".into()
        };
    }
    let mut out = vec![format!(
        "🔐 {} {}:{}{}",
        if ru { "Вход через" } else { "The way in through" },
        e.host,
        e.vless_port,
        if e.exit_link.is_empty() {
            ""
        } else if ru {
            " → выход за границей"
        } else {
            " → exit abroad"
        }
    )];
    for d in &e.devices {
        out.push(format!("\n📱 {}:\n{}", d.name, crate::entry::device_link(&e, d)));
    }
    out.push(if ru {
        format!("\nПосле подключения: панель https://{0}:7700, SSH root@{0}. Новое устройство: /entry add имя", crate::entry::FARM_ADDR)
    } else {
        format!("\nOnce connected: the panel https://{0}:7700, SSH root@{0}. A new device: /entry add name", crate::entry::FARM_ADDR)
    });
    out.join("\n")
}

/// "/tunnel": the way in from anywhere. on [all] — Tailscale (a sign-in link comes back),
/// off, or the state.
async fn tunnel_cmd(st: &Shared, args: &[&str], ru: bool) -> String {
    let a: Vec<String> = args.iter().map(|x| x.to_lowercase()).collect();
    match a.first().map(String::as_str) {
        Some("on") | Some("tailscale") => tunnel_on_text(st, a.iter().any(|x| x == "all"), ru).await,
        Some("off") => match crate::tunnel_down(st).await {
            Ok(_) => (if ru { "Туннель выключен." } else { "The tunnel is off." }).into(),
            Err(AppError(_, e)) => format!("⚠️ {e}"),
        },
        _ => tunnel_state_text(st, ru).await,
    }
}

async fn tunnel_on_text(st: &Shared, all: bool, ru: bool) -> String {
    {
        {
            let r = crate::TunnelReq { kind: "tailscale".into(), all_nodes: all, ..Default::default() };
            match crate::tunnel_up(st, r).await {
                Ok(v) => {
                    let mut out = vec![if ru { "🌐 Туннель Tailscale:".to_string() } else { "🌐 Tailscale tunnel:".to_string() }];
                    for l in v["links"].as_array().into_iter().flatten() {
                        out.push(format!(
                            "🔑 {}: {} {}",
                            l["node"].as_str().unwrap_or(""),
                            if ru { "войдите один раз по ссылке —" } else { "sign in once —" },
                            l["url"].as_str().unwrap_or("")
                        ));
                    }
                    for r in v["results"].as_array().into_iter().flatten() {
                        out.push(format!("• {}", r.as_str().unwrap_or("")));
                    }
                    out.push(if ru {
                        "Потом с телефона или ноутбука с приложением Tailscale (тот же аккаунт): панель, SSH и RustDesk по имени или адресу 100.x. Состояние: /tunnel".into()
                    } else {
                        "Then from a phone or laptop with the Tailscale app (same account): the panel, SSH and RustDesk by name or 100.x address. State: /tunnel".into()
                    });
                    out.join("\n")
                }
                Err(AppError(_, e)) => format!("⚠️ {e}"),
            }
        }
    }
}

async fn tunnel_state_text(st: &Shared, ru: bool) -> String {
    {
        {
            let (t, links) = crate::tunnel_refresh(st).await;
            if t.kind.is_empty() {
                return if ru {
                    "🌐 Туннель наружу выключен: снаружи ферма видна только через VPN-вход с пробросом порта.\n/tunnel on — Tailscale на главном компьютере (бесплатный аккаунт; ссылка для входа придёт сюда)\n/tunnel on all — на всех Linux-компьютерах фермы\nHeadscale и Cloudflare Tunnel — в панели: Доступ → Туннель наружу.".into()
                } else {
                    "🌐 The tunnel is off: from outside the farm is reached only through the VPN entrance with a forwarded port.\n/tunnel on — Tailscale on the main computer (free account; the sign-in link comes here)\n/tunnel on all — on every Linux computer of the farm\nHeadscale and Cloudflare Tunnel: in the panel, Access → Tunnel.".into()
                };
            }
            let mut out = vec![format!("🌐 {}: {}", if ru { "Туннель" } else { "Tunnel" }, t.kind)];
            for (name, n) in &t.nodes {
                out.push(format!(
                    "{} {name}: {}{}",
                    if n.state == "Running" { "✅" } else { "⏳" },
                    if n.ip.is_empty() { n.state.clone() } else { n.ip.clone() },
                    if n.name.is_empty() { String::new() } else { format!(" · {}", n.name) }
                ));
            }
            for l in &links {
                out.push(format!("🔑 {}: {}", if ru { "войти" } else { "sign in" }, l["url"].as_str().unwrap_or("")));
            }
            if let Some(main) = t.nodes.values().find(|n| !n.ip.is_empty()) {
                let host = if main.name.is_empty() { main.ip.clone() } else { main.name.clone() };
                out.push(if ru {
                    format!("Панель: https://{host}:7700 · SSH: ssh root@{host} · RustDesk: ID-сервер {}", main.ip)
                } else {
                    format!("Panel: https://{host}:7700 · SSH: ssh root@{host} · RustDesk: ID server {}", main.ip)
                });
            }
            out.push("/tunnel off".into());
            out.join("\n")
        }
    }
}

/// " · 🔋 96% (on battery)" for computers with a battery (laptops; a VM sees its host's).
fn battery_text(st: &AppState, node_id: &str, ru: bool) -> String {
    match st.batteries.lock().unwrap().get(node_id) {
        Some(b) if b.on_ac => format!(" · 🔌 {}%{}", b.percent, if ru { " (от сети)" } else { " (on mains)" }),
        Some(b) => format!(" · 🔋 {}%{}", b.percent, if ru { " (на батарее)" } else { " (on battery)" }),
        None => String::new(),
    }
}

/// A command that switches the computer off (not a restart).
pub fn powers_off(cmd: &str) -> bool {
    let c = cmd.trim().trim_start_matches("sudo ").trim();
    let w: Vec<&str> = c.split_whitespace().collect();
    match w.first().copied() {
        Some("poweroff") | Some("halt") => true,
        Some("shutdown") => !w.iter().any(|a| *a == "-r" || *a == "-c" || a.starts_with("--reboot")),
        Some("systemctl") => w.get(1).is_some_and(|a| *a == "poweroff" || *a == "halt"),
        Some("init") => w.get(1) == Some(&"0"),
        Some("Stop-Computer") => true,
        _ => false,
    }
}

#[cfg(test)]
mod ports_tests {
    #[test]
    fn open_ports() {
        let t = super::open_ports_text("tcp 0.0.0.0:22\ntcp 127.0.0.1:631\ntcp *:7700\nudp 0.0.0.0:51830\ntcp [::]:31116\n", true);
        assert_eq!(t, "открытые порты: TCP 22 SSH, 7700 панель, 31116 приложение · UDP 51830 VPN");
    }
}

#[cfg(test)]
mod power_tests {
    #[test]
    fn powers_off() {
        assert!(super::powers_off("shutdown -t0") && super::powers_off("sudo poweroff") && super::powers_off("systemctl poweroff"));
        assert!(!super::powers_off("shutdown -r now") && !super::powers_off("shutdown -c") && !super::powers_off("reboot"));
    }
}
