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
    /// Models to pick from, with their kind: fast, smart, code, reason, search, small.
    /// The service's own full list is one button away ("load from the service").
    pub models: &'static [(&'static str, &'static str)],
}

const fn cloud(id: &'static str, title: &'static str, url: &'static str, key_page: &'static str, models: &'static [(&'static str, &'static str)]) -> AiPreset {
    AiPreset { id, title, url, key: true, local: false, key_page, model: models[0].0, models }
}
const fn home(id: &'static str, title: &'static str, url: &'static str, model: &'static str) -> AiPreset {
    AiPreset { id, title, url, key: false, local: true, key_page: "", model, models: LOCAL }
}

/// Models that run on the farm's own computers (Ollama names; "hf.co/..." pulls a GGUF
/// from Hugging Face). Kind: the memory a computer needs for it.
pub const LOCAL: &[(&str, &str)] = &[
    ("qwen3:1.7b", "2 GB"),
    ("qwen3:4b", "4 GB"),
    ("qwen3:8b", "8 GB"),
    ("qwen3:14b", "12 GB"),
    ("qwen3:30b", "24 GB"),
    ("gemma3:1b", "2 GB"),
    ("gemma3:4b", "4 GB"),
    ("gemma3:12b", "12 GB"),
    ("llama3.2:3b", "4 GB"),
    ("llama3.1:8b", "8 GB"),
    ("phi4-mini", "4 GB"),
    ("phi4", "12 GB"),
    ("mistral:7b", "8 GB"),
    ("deepseek-r1:7b", "8 GB"),
    ("deepseek-r1:14b", "12 GB"),
    ("qwen2.5-coder:7b", "8 GB"),
    ("qwen2.5-coder:14b", "12 GB"),
    ("granite3.3:8b", "8 GB"),
    ("gpt-oss:20b", "16 GB"),
    ("smollm2:1.7b", "2 GB"),
    ("hf.co/unsloth/Qwen3-4B-GGUF:Q4_K_M", "4 GB"),
    ("hf.co/bartowski/Llama-3.2-3B-Instruct-GGUF:Q4_K_M", "4 GB"),
    ("hf.co/unsloth/gemma-3-4b-it-GGUF:Q4_K_M", "4 GB"),
    ("hf.co/bartowski/Qwen2.5-Coder-7B-Instruct-GGUF:Q4_K_M", "8 GB"),
];

pub const AI: &[AiPreset] = &[
    cloud(
        "deepseek",
        "DeepSeek",
        "https://api.deepseek.com",
        "platform.deepseek.com/api_keys",
        &[("deepseek-flash", "fast"), ("deepseek-v4-pro", "smart"), ("deepseek-chat", "fast"), ("deepseek-reasoner", "reason")],
    ),
    cloud(
        "openai",
        "OpenAI",
        "https://api.openai.com/v1",
        "platform.openai.com/api-keys",
        &[("gpt-5-mini", "fast"), ("gpt-5", "smart"), ("gpt-5-nano", "small"), ("gpt-4.1", "code"), ("o4-mini", "reason")],
    ),
    cloud(
        "anthropic",
        "Anthropic (Claude)",
        "https://api.anthropic.com/v1",
        "console.anthropic.com/settings/keys",
        &[("claude-sonnet-5-5", "smart"), ("claude-haiku-5-5", "fast"), ("claude-opus-5-5", "reason")],
    ),
    cloud(
        "gemini",
        "Google Gemini",
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "aistudio.google.com/apikey",
        &[("gemini-2.5-flash", "fast"), ("gemini-2.5-pro", "smart"), ("gemini-2.5-flash-lite", "small"), ("gemini-3-pro-preview", "reason")],
    ),
    cloud(
        "openrouter",
        "OpenRouter (hundreds of models)",
        "https://openrouter.ai/api/v1",
        "openrouter.ai/keys",
        &[
            ("deepseek/deepseek-chat", "fast"),
            ("openai/gpt-5-mini", "smart"),
            ("google/gemini-2.5-flash", "fast"),
            ("qwen/qwen3-coder", "code"),
            ("meta-llama/llama-3.3-70b-instruct", "smart"),
        ],
    ),
    cloud(
        "groq",
        "Groq (very fast)",
        "https://api.groq.com/openai/v1",
        "console.groq.com/keys",
        &[
            ("llama-3.3-70b-versatile", "smart"),
            ("llama-3.1-8b-instant", "fast"),
            ("openai/gpt-oss-120b", "reason"),
            ("openai/gpt-oss-20b", "fast"),
            ("qwen/qwen3-32b", "code"),
        ],
    ),
    cloud(
        "mistral",
        "Mistral",
        "https://api.mistral.ai/v1",
        "console.mistral.ai/api-keys",
        &[
            ("mistral-medium-latest", "smart"),
            ("mistral-small-latest", "fast"),
            ("mistral-large-latest", "smart"),
            ("codestral-latest", "code"),
            ("magistral-medium-latest", "reason"),
        ],
    ),
    cloud("xai", "xAI (Grok)", "https://api.x.ai/v1", "console.x.ai", &[("grok-4", "smart"), ("grok-3-mini", "fast"), ("grok-code-fast-1", "code")]),
    cloud(
        "together",
        "Together AI",
        "https://api.together.xyz/v1",
        "api.together.ai/settings/api-keys",
        &[
            ("meta-llama/Llama-3.3-70B-Instruct-Turbo", "smart"),
            ("deepseek-ai/DeepSeek-V3", "smart"),
            ("Qwen/Qwen3-Coder-480B-A35B-Instruct-FP8", "code"),
            ("openai/gpt-oss-120b", "reason"),
        ],
    ),
    cloud(
        "perplexity",
        "Perplexity (web search)",
        "https://api.perplexity.ai",
        "perplexity.ai/settings/api",
        &[("sonar", "search"), ("sonar-pro", "search"), ("sonar-reasoning-pro", "reason"), ("sonar-deep-research", "search")],
    ),
    cloud(
        "qwen",
        "Qwen (Alibaba)",
        "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        "modelstudio.console.alibabacloud.com",
        &[("qwen-plus", "smart"), ("qwen-turbo", "fast"), ("qwen-max", "smart"), ("qwen3-coder-plus", "code")],
    ),
    cloud(
        "kimi",
        "Kimi (Moonshot)",
        "https://api.moonshot.ai/v1",
        "platform.moonshot.ai/console/api-keys",
        &[("kimi-k2-0905-preview", "smart"), ("kimi-k2-turbo-preview", "fast"), ("kimi-latest", "smart")],
    ),
    cloud(
        "zai",
        "Z.ai (GLM)",
        "https://api.z.ai/api/paas/v4",
        "z.ai/manage-apikey/apikey-list",
        &[("glm-4.6", "smart"), ("glm-4.5", "smart"), ("glm-4.5-air", "fast")],
    ),
    cloud(
        "fireworks",
        "Fireworks AI",
        "https://api.fireworks.ai/inference/v1",
        "fireworks.ai/account/api-keys",
        &[
            ("accounts/fireworks/models/deepseek-v3", "smart"),
            ("accounts/fireworks/models/llama-v3p3-70b-instruct", "smart"),
            ("accounts/fireworks/models/qwen3-coder-480b-a35b-instruct", "code"),
            ("accounts/fireworks/models/gpt-oss-120b", "reason"),
        ],
    ),
    cloud(
        "cerebras",
        "Cerebras (very fast)",
        "https://api.cerebras.ai/v1",
        "cloud.cerebras.ai",
        &[("llama-3.3-70b", "smart"), ("llama3.1-8b", "fast"), ("gpt-oss-120b", "reason"), ("qwen-3-32b", "code")],
    ),
    cloud(
        "sambanova",
        "SambaNova",
        "https://api.sambanova.ai/v1",
        "cloud.sambanova.ai/apis",
        &[("Meta-Llama-3.3-70B-Instruct", "smart"), ("DeepSeek-V3-0324", "smart"), ("Qwen3-32B", "code")],
    ),
    cloud(
        "deepinfra",
        "DeepInfra",
        "https://api.deepinfra.com/v1/openai",
        "deepinfra.com/dash/api_keys",
        &[("meta-llama/Llama-3.3-70B-Instruct", "smart"), ("deepseek-ai/DeepSeek-V3", "smart"), ("Qwen/Qwen3-Coder-480B-A35B-Instruct", "code")],
    ),
    cloud(
        "nvidia",
        "NVIDIA NIM",
        "https://integrate.api.nvidia.com/v1",
        "build.nvidia.com",
        &[
            ("meta/llama-3.3-70b-instruct", "smart"),
            ("deepseek-ai/deepseek-r1", "reason"),
            ("qwen/qwen3-coder-480b-a35b-instruct", "code"),
            ("nvidia/llama-3.3-nemotron-super-49b-v1", "smart"),
        ],
    ),
    cloud(
        "cohere",
        "Cohere",
        "https://api.cohere.ai/compatibility/v1",
        "dashboard.cohere.com/api-keys",
        &[("command-a-03-2025", "smart"), ("command-r-plus-08-2024", "smart"), ("command-r7b-12-2024", "fast")],
    ),
    cloud(
        "novita",
        "Novita AI",
        "https://api.novita.ai/v3/openai",
        "novita.ai/settings/key-management",
        &[("deepseek/deepseek-v3-0324", "smart"), ("meta-llama/llama-3.3-70b-instruct", "smart"), ("qwen/qwen3-coder-480b-a35b-instruct", "code")],
    ),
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

/// What a person types for a model ("Opus", "claude sonnet", "Haiku") → the service's real name,
/// when one of its listed models has every word of it. Anything else stays as typed.
pub fn model_name(service: &str, typed: &str) -> String {
    let t = typed.trim();
    let Some(p) = ai(service) else { return t.to_string() };
    if p.models.iter().any(|m| m.0 == t) {
        return t.to_string();
    }
    let words: Vec<String> = t.to_lowercase().split(|c: char| c.is_whitespace() || c == '-' || c == '_').filter(|w| !w.is_empty()).map(String::from).collect();
    if words.is_empty() {
        return t.to_string();
    }
    p.models.iter().find(|m| words.iter().all(|w| m.0.to_lowercase().contains(w.as_str()))).map(|m| m.0.to_string()).unwrap_or_else(|| t.to_string())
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

#[cfg(test)]
mod model_names {
    use super::*;

    #[test]
    fn typed_names_become_real_ones() {
        assert_eq!(model_name("anthropic", "Opus"), "claude-opus-5-5");
        assert_eq!(model_name("anthropic", "Claude sonnet"), "claude-sonnet-5-5");
        assert_eq!(model_name("anthropic", "haiku"), "claude-haiku-5-5");
        assert_eq!(model_name("anthropic", "claude-opus-5-5"), "claude-opus-5-5");
        assert_eq!(model_name("anthropic", "claude-3-opus-old"), "claude-3-opus-old");
        assert_eq!(model_name("nope", "Opus"), "Opus");
    }
}
