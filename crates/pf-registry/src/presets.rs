//! Ready settings: AI services and MCP tools the panel and the Telegram bot offer
//! in lists, so connecting one means picking it and pasting a key.
//! Addresses and packages are from each service's own documentation (December 2026);
//! anything else goes through "Other".

use serde::Serialize;

#[derive(Serialize, Clone, Copy)]
pub struct AiPreset {
    pub id: &'static str,
    pub title: &'static str,
    /// OpenAI-compatible API address; "ADDRESS" is the computer it runs on (local servers).
    pub url: &'static str,
    /// Needs an API key.
    pub key: bool,
    /// Runs on a computer at home (Ollama, LM Studio...): the address is asked for.
    pub local: bool,
    /// Where the key is made (empty: no key).
    pub key_page: &'static str,
    /// A model name to start with (empty: see the service's list).
    pub model: &'static str,
}

const fn cloud(id: &'static str, title: &'static str, url: &'static str, key_page: &'static str, model: &'static str) -> AiPreset {
    AiPreset { id, title, url, key: true, local: false, key_page, model }
}
const fn home(id: &'static str, title: &'static str, url: &'static str, model: &'static str) -> AiPreset {
    AiPreset { id, title, url, key: false, local: true, key_page: "", model }
}

pub const AI: &[AiPreset] = &[
    cloud("deepseek", "DeepSeek", "https://api.deepseek.com", "platform.deepseek.com/api_keys", "deepseek-flash"),
    cloud("openai", "OpenAI", "https://api.openai.com/v1", "platform.openai.com/api-keys", ""),
    cloud("openrouter", "OpenRouter", "https://openrouter.ai/api/v1", "openrouter.ai/keys", ""),
    cloud("anthropic", "Anthropic (Claude)", "https://api.anthropic.com/v1", "console.anthropic.com/settings/keys", ""),
    cloud("gemini", "Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "aistudio.google.com/apikey", ""),
    cloud("groq", "Groq", "https://api.groq.com/openai/v1", "console.groq.com/keys", ""),
    cloud("mistral", "Mistral", "https://api.mistral.ai/v1", "console.mistral.ai/api-keys", ""),
    cloud("xai", "xAI (Grok)", "https://api.x.ai/v1", "console.x.ai", ""),
    cloud("together", "Together AI", "https://api.together.xyz/v1", "api.together.ai/settings/api-keys", ""),
    cloud("perplexity", "Perplexity", "https://api.perplexity.ai", "perplexity.ai/settings/api", ""),
    cloud("qwen", "Qwen (Alibaba)", "https://dashscope-intl.aliyuncs.com/compatible-mode/v1", "modelstudio.console.alibabacloud.com", ""),
    cloud("kimi", "Kimi (Moonshot)", "https://api.moonshot.ai/v1", "platform.moonshot.ai/console/api-keys", ""),
    home("ollama", "Ollama", "http://ADDRESS:11434/v1", "qwen3:4b"),
    home("lmstudio", "LM Studio", "http://ADDRESS:1234/v1", ""),
    home("llamacpp", "llama.cpp server", "http://ADDRESS:8080/v1", ""),
    home("vllm", "vLLM", "http://ADDRESS:8000/v1", ""),
    home("localai", "LocalAI", "http://ADDRESS:8080/v1", ""),
    home("jan", "Jan", "http://ADDRESS:1337/v1", ""),
];

/// How an MCP tool takes its key.
#[derive(Serialize, Clone, Copy)]
#[serde(tag = "type", content = "name", rename_all = "snake_case")]
pub enum Auth {
    None,
    /// Authorization: Bearer <key>
    Bearer,
    /// A header of its own (x-api-key...); optional ones may be left empty.
    Header(&'static str),
    /// An environment variable for the program.
    Env(&'static str),
    /// In the address: ...?name=<key>
    Query(&'static str),
}

#[derive(Serialize, Clone, Copy)]
pub struct McpPreset {
    pub id: &'static str,
    pub title: &'static str,
    pub ru: &'static str,
    pub en: &'static str,
    /// HTTP tools: the address ("ADDRESS" or a whole URL the user pastes when url is "PASTE").
    pub url: &'static str,
    /// Program tools: the command (needs Node.js for npx, uv for uvx on the farm).
    pub command: &'static str,
    pub auth: Auth,
    /// The key may be left out.
    pub optional: bool,
    pub key_page: &'static str,
    /// Fixed environment for the program ("NAME=value").
    pub env: &'static str,
}

const fn http(id: &'static str, title: &'static str, ru: &'static str, en: &'static str, url: &'static str, auth: Auth, key_page: &'static str) -> McpPreset {
    McpPreset { id, title, ru, en, url, command: "", auth, optional: false, key_page, env: "" }
}
const fn prog(
    id: &'static str,
    title: &'static str,
    ru: &'static str,
    en: &'static str,
    command: &'static str,
    auth: Auth,
    key_page: &'static str,
) -> McpPreset {
    McpPreset { id, title, ru, en, url: "", command, auth, optional: false, key_page, env: "" }
}

pub const MCP: &[McpPreset] = &[
    http(
        "muapi",
        "MuAPI",
        "Картинки, видео и звук: 100+ генеративных моделей",
        "Images, video and audio: 100+ generative models",
        "https://api.muapi.ai/mcp",
        Auth::Bearer,
        "muapi.ai/access-keys",
    ),
    http(
        "github",
        "GitHub",
        "Репозитории, задачи, pull request'ы",
        "Repositories, issues, pull requests",
        "https://api.githubcopilot.com/mcp/",
        Auth::Bearer,
        "github.com/settings/tokens",
    ),
    http(
        "huggingface",
        "Hugging Face",
        "Поиск моделей, датасетов, Spaces",
        "Search models, datasets, Spaces",
        "https://huggingface.co/mcp",
        Auth::Bearer,
        "huggingface.co/settings/tokens",
    ),
    http(
        "stripe",
        "Stripe",
        "Платежи, клиенты, подписки",
        "Payments, customers, subscriptions",
        "https://mcp.stripe.com",
        Auth::Bearer,
        "dashboard.stripe.com/apikeys (restricted key)",
    ),
    http(
        "apify",
        "Apify",
        "Сбор данных с сайтов: тысячи готовых парсеров",
        "Web data: thousands of ready scrapers",
        "https://mcp.apify.com",
        Auth::Bearer,
        "console.apify.com/settings/integrations",
    ),
    McpPreset {
        optional: true,
        ..http(
            "context7",
            "Context7",
            "Свежая документация библиотек для кода",
            "Up-to-date library docs for coding",
            "https://mcp.context7.com/mcp",
            Auth::Header("CONTEXT7_API_KEY"),
            "context7.com/dashboard",
        )
    },
    http(
        "deepwiki",
        "DeepWiki",
        "Объяснения любого репозитория GitHub",
        "Explanations of any GitHub repository",
        "https://mcp.deepwiki.com/mcp",
        Auth::None,
        "",
    ),
    http(
        "mslearn",
        "Microsoft Learn",
        "Документация Microsoft: Windows, Azure, .NET",
        "Microsoft docs: Windows, Azure, .NET",
        "https://learn.microsoft.com/api/mcp",
        Auth::None,
        "",
    ),
    http("exa", "Exa", "Поиск по интернету для ИИ", "Web search for AI", "https://mcp.exa.ai/mcp", Auth::Query("exaApiKey"), "dashboard.exa.ai/api-keys"),
    http(
        "homeassistant",
        "Home Assistant",
        "Умный дом: свет, датчики, сценарии. Адрес: Настройки → Система → ИИ → скопировать",
        "Smart home: lights, sensors, scenes. Address: Settings → System → AI → copy",
        "PASTE",
        Auth::Bearer,
        "профиль → Безопасность → Долгосрочные токены",
    ),
    http(
        "zapier",
        "Zapier",
        "8000+ приложений через ваш Zapier. Адрес — из zapier.com/mcp",
        "8000+ apps through your Zapier. Address from zapier.com/mcp",
        "PASTE",
        Auth::None,
        "",
    ),
    McpPreset {
        optional: true,
        ..http(
            "n8n",
            "n8n",
            "Ваши сценарии n8n (узел MCP Server Trigger). Адрес — из этого узла",
            "Your n8n workflows (MCP Server Trigger node). Address from that node",
            "PASTE",
            Auth::Bearer,
            "",
        )
    },
    prog(
        "filesystem",
        "Файлы",
        "Читать и писать файлы в папке фермы /srv",
        "Read and write files in the farm's /srv",
        "npx -y @modelcontextprotocol/server-filesystem /srv",
        Auth::None,
        "",
    ),
    prog("fetch", "Веб-страницы", "Открыть страницу и прочитать её как текст", "Open a web page and read it as text", "uvx mcp-server-fetch", Auth::None, ""),
    prog("git", "Git", "Работа с git-репозиториями на ферме", "git repositories on the farm", "uvx mcp-server-git", Auth::None, ""),
    prog("time", "Время", "Время и часовые пояса", "Time and time zones", "uvx mcp-server-time", Auth::None, ""),
    prog(
        "memory",
        "Граф памяти",
        "Долгая память в виде графа знаний",
        "Long memory as a knowledge graph",
        "npx -y @modelcontextprotocol/server-memory",
        Auth::None,
        "",
    ),
    prog(
        "thinking",
        "Пошаговое мышление",
        "Помогает ИИ разбирать сложные задачи по шагам",
        "Helps the AI work through hard problems step by step",
        "npx -y @modelcontextprotocol/server-sequential-thinking",
        Auth::None,
        "",
    ),
    prog(
        "playwright",
        "Playwright",
        "Браузер: открыть сайт, нажать, заполнить форму",
        "A browser: open a site, click, fill in forms",
        "npx -y @playwright/mcp@latest --headless",
        Auth::None,
        "",
    ),
    prog(
        "elevenlabs",
        "ElevenLabs",
        "Озвучка текста, клонирование голоса, звуки",
        "Text to speech, voice cloning, sound effects",
        "uvx elevenlabs-mcp",
        Auth::Env("ELEVENLABS_API_KEY"),
        "elevenlabs.io/app/settings/api-keys",
    ),
    prog(
        "firecrawl",
        "Firecrawl",
        "Сайты целиком в текст: обход, извлечение",
        "Whole sites to text: crawl, extract",
        "npx -y firecrawl-mcp",
        Auth::Env("FIRECRAWL_API_KEY"),
        "firecrawl.dev/app/api-keys",
    ),
    prog("tavily", "Tavily", "Поиск по интернету с выжимкой", "Web search with summaries", "npx -y tavily-mcp", Auth::Env("TAVILY_API_KEY"), "app.tavily.com"),
    prog(
        "brave",
        "Brave Search",
        "Поиск по интернету",
        "Web search",
        "npx -y @brave/brave-search-mcp-server",
        Auth::Env("BRAVE_API_KEY"),
        "api-dashboard.search.brave.com",
    ),
    prog(
        "notion",
        "Notion",
        "Страницы и базы Notion",
        "Notion pages and databases",
        "npx -y @notionhq/notion-mcp-server",
        Auth::Env("NOTION_TOKEN"),
        "notion.so/profile/integrations",
    ),
    prog(
        "supabase",
        "Supabase",
        "Базы данных и проекты Supabase",
        "Supabase databases and projects",
        "npx -y @supabase/mcp-server-supabase@latest",
        Auth::Env("SUPABASE_ACCESS_TOKEN"),
        "supabase.com/dashboard/account/tokens",
    ),
    prog(
        "airtable",
        "Airtable",
        "Таблицы и базы Airtable",
        "Airtable bases and tables",
        "npx -y airtable-mcp-server",
        Auth::Env("AIRTABLE_API_KEY"),
        "airtable.com/create/tokens",
    ),
    prog(
        "replicate",
        "Replicate",
        "Тысячи моделей: картинки, видео, звук",
        "Thousands of models: images, video, audio",
        "npx -y replicate-mcp",
        Auth::Env("REPLICATE_API_TOKEN"),
        "replicate.com/account/api-tokens",
    ),
    prog(
        "perplexity",
        "Perplexity",
        "Поиск с ответом и ссылками",
        "Search with answers and sources",
        "npx -y @perplexity-ai/mcp-server",
        Auth::Env("PERPLEXITY_API_KEY"),
        "perplexity.ai/settings/api",
    ),
    prog(
        "hexstrike",
        "HexStrike",
        "150+ инструментов пентеста для ассистента (сначала поставьте приложение HexStrike)",
        "150+ pentest tools for the assistant (install the HexStrike app first)",
        "sh /opt/pentaframe/deploy/hexstrike-mcp.sh",
        Auth::None,
        "",
    ),
    McpPreset {
        env: "KUBECONFIG=/etc/rancher/k3s/k3s.yaml",
        ..prog(
            "kubernetes",
            "Kubernetes фермы",
            "Поды, сервисы, логи самой фермы (k3s)",
            "The farm's own pods, services, logs (k3s)",
            "npx -y kubernetes-mcp-server",
            Auth::None,
            "",
        )
    },
];

pub fn mcp(id: &str) -> Option<&'static McpPreset> {
    MCP.iter().find(|p| p.id == id)
}

pub fn ai(id: &str) -> Option<&'static AiPreset> {
    AI.iter().find(|p| p.id == id)
}

/// The one-line form (the same as the panel's MCP lines) of a preset with its address and key.
pub fn mcp_line(p: &McpPreset, address: &str, key: &str) -> String {
    let key = key.trim();
    let mut parts: Vec<String> = vec![p.id.to_string()];
    if !p.url.is_empty() {
        let mut url = if p.url == "PASTE" { address.trim().to_string() } else { p.url.to_string() };
        if let (Auth::Query(q), false) = (p.auth, key.is_empty()) {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&format!("{q}={key}"));
        }
        parts.push(url);
        match (p.auth, key.is_empty()) {
            (Auth::Bearer, false) => parts.push(format!("bearer={key}")),
            (Auth::Header(h), false) => parts.push(format!("{h}={key}")),
            _ => {}
        }
    } else {
        parts.extend(p.command.split_whitespace().map(String::from));
        if let (Auth::Env(e), false) = (p.auth, key.is_empty()) {
            parts.push(format!("{e}={key}"));
        }
        parts.extend(p.env.split_whitespace().map(String::from));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_makes_a_valid_tool() {
        for p in MCP {
            let addr = if p.url == "PASTE" { "https://example.org/mcp" } else { "" };
            let m = crate::mcp::parse_line(&mcp_line(p, addr, "k123")).unwrap();
            assert!(m.valid(), "{}", p.id);
        }
        let m = crate::mcp::parse_line(&mcp_line(mcp("muapi").unwrap(), "", "abc")).unwrap();
        assert_eq!(m.url, "https://api.muapi.ai/mcp");
        assert_eq!(m.headers["Authorization"], "Bearer abc");
        let m = crate::mcp::parse_line(&mcp_line(mcp("exa").unwrap(), "", "abc")).unwrap();
        assert_eq!(m.url, "https://mcp.exa.ai/mcp?exaApiKey=abc");
        let m = crate::mcp::parse_line(&mcp_line(mcp("kubernetes").unwrap(), "", "")).unwrap();
        assert_eq!(m.env["KUBECONFIG"], "/etc/rancher/k3s/k3s.yaml");
        assert!(AI.iter().all(|a| a.url.starts_with("http")));
    }
}
