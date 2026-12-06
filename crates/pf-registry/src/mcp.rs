//! Minimal MCP client for the farm brain: lists and calls the tools of
//! external MCP servers. Two transports:
//! - stdio: a local program (HexStrike, ElevenLabs via `uvx elevenlabs-mcp`,
//!   anything via `npx`), one short-lived process per request;
//! - Streamable HTTP: a remote server by URL (GitHub, Zapier, your own),
//!   with headers such as `Authorization: Bearer …`. Remote servers that only
//!   sign in with OAuth in a browser (Canva) run through `npx mcp-remote <url>`.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// registry.toml:
/// ```toml
/// [[brain.mcp]]
/// name = "hexstrike"
/// command = ["/opt/hexstrike-ai/venv/bin/python3", "/opt/hexstrike-ai/hexstrike_mcp.py", "--server", "http://127.0.0.1:30888"]
/// approve = true   # every call waits for "Allow"
/// ```
#[derive(Debug, Clone, Deserialize, serde::Serialize, PartialEq)]
pub struct McpServer {
    pub name: String,
    /// stdio: the program and its arguments.
    #[serde(default)]
    pub command: Vec<String>,
    /// Environment for the program (API keys).
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Streamable HTTP: the server's URL (instead of a command).
    #[serde(default)]
    pub url: String,
    /// HTTP headers (Authorization and the like).
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
    #[serde(default = "yes")]
    pub approve: bool,
}

/// One line as in the panel: "name https://url [bearer=t] [Header=v] [noask]"
/// or "name command args [KEY=value] [noask]". Forgiving: [brackets] and <angle
/// brackets> copied from the help are dropped, and a bare token after a URL
/// (or "Bearer token") is taken as the bearer token.
pub fn parse_line(line: &str) -> Result<McpServer, String> {
    let words: Vec<String> =
        line.split_whitespace().map(|w| w.trim_matches(|c| matches!(c, '[' | ']' | '<' | '>' | '"' | '\'')).to_string()).filter(|w| !w.is_empty()).collect();
    let mut w = words.iter();
    let name = w.next().ok_or("no name")?.to_string();
    let rest: Vec<&String> = w.collect();
    let first = rest.first().ok_or("no address or command")?;
    let mut m = McpServer { name, command: vec![], env: Default::default(), url: String::new(), headers: Default::default(), approve: true };
    if first.starts_with("http://") || first.starts_with("https://") {
        m.url = first.to_string();
        let mut i = 1;
        while i < rest.len() {
            let x = rest[i].as_str();
            i += 1;
            if x == "noask" {
                m.approve = false;
            } else if x.eq_ignore_ascii_case("bearer") {
                if let Some(t) = rest.get(i) {
                    m.headers.insert("Authorization".into(), format!("Bearer {t}"));
                    i += 1;
                }
            } else if let Some((k, v)) = x.split_once('=').filter(|(k, _)| !k.is_empty()) {
                if k.eq_ignore_ascii_case("bearer") || k.eq_ignore_ascii_case("token") {
                    m.headers.insert("Authorization".into(), format!("Bearer {v}"));
                } else {
                    m.headers.insert(k.into(), v.into());
                }
            } else if !m.headers.contains_key("Authorization") {
                m.headers.insert("Authorization".into(), format!("Bearer {x}"));
            } else {
                return Err(format!("not understood: {x}"));
            }
        }
    } else {
        for x in &rest {
            let env = x.split_once('=').filter(|(k, _)| {
                k.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            if x.as_str() == "noask" {
                m.approve = false;
            } else if let Some((k, v)) = env {
                m.env.insert(k.into(), v.into());
            } else {
                m.command.push(x.to_string());
            }
        }
    }
    Ok(m)
}

impl McpServer {
    pub fn valid(&self) -> bool {
        let name_ok = !self.name.is_empty() && self.name.len() <= 40 && self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let url_ok = (self.url.starts_with("https://") || self.url.starts_with("http://")) && !self.url.contains(char::is_whitespace);
        let kv_ok = |m: &std::collections::BTreeMap<String, String>| {
            m.len() <= 20
                && m.iter().all(|(k, v)| {
                    !k.is_empty()
                        && k.len() <= 100
                        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                        && v.len() <= 4000
                        && !v.contains(['\r', '\n'])
                })
        };
        name_ok && (url_ok != !self.command.is_empty()) && self.command.len() <= 50 && kv_ok(&self.env) && kv_ok(&self.headers)
    }
}

fn yes() -> bool {
    true
}

enum Session {
    Stdio(Box<Stdio>),
    Http(Http),
}

impl Session {
    async fn start(s: &McpServer) -> Result<Self> {
        if s.url.is_empty() {
            Ok(Session::Stdio(Box::new(Stdio::start(s).await?)))
        } else {
            Ok(Session::Http(Http::start(s).await?))
        }
    }
    async fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        match self {
            Session::Stdio(x) => x.request(method, params, timeout).await,
            Session::Http(x) => x.request(method, params, timeout).await,
        }
    }
    async fn stop(self) {
        match self {
            Session::Stdio(x) => (*x).stop().await,
            Session::Http(x) => x.stop().await,
        }
    }
}

fn init_params() -> Value {
    json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "pentaframe-brain", "version": env!("CARGO_PKG_VERSION")}})
}

/// The JSON-RPC answer with this id, from a JSON body or an SSE stream.
fn pick_answer(body: &str, id: u64) -> Option<Value> {
    let candidates: Vec<Value> = if body.trim_start().starts_with(['{', '[']) {
        match serde_json::from_str::<Value>(body).ok()? {
            Value::Array(a) => a,
            v => vec![v],
        }
    } else {
        // Server-sent events: "data: {...}" lines (an event may span several data lines).
        let mut out = vec![];
        let mut buf = String::new();
        for line in body.lines().chain(std::iter::once("")) {
            if let Some(d) = line.strip_prefix("data:") {
                buf.push_str(d.trim_start());
            } else if line.trim().is_empty() && !buf.is_empty() {
                if let Ok(v) = serde_json::from_str(&buf) {
                    out.push(v);
                }
                buf.clear();
            }
        }
        out
    };
    candidates.into_iter().find(|v| v["id"].as_u64() == Some(id))
}

fn answer(v: Value) -> Result<Value> {
    if let Some(e) = v.get("error") {
        bail!("MCP error: {}", e["message"].as_str().unwrap_or(&e.to_string()));
    }
    Ok(v["result"].clone())
}

struct Http {
    http: reqwest::Client,
    url: String,
    headers: reqwest::header::HeaderMap,
    session: Option<String>,
    next_id: u64,
}

impl Http {
    async fn start(s: &McpServer) -> Result<Self> {
        let mut headers = reqwest::header::HeaderMap::new();
        for (k, v) in &s.headers {
            headers.insert(reqwest::header::HeaderName::from_bytes(k.as_bytes())?, v.parse()?);
        }
        let mut me =
            Self { http: reqwest::Client::builder().timeout(Duration::from_secs(900)).build()?, url: s.url.clone(), headers, session: None, next_id: 1 };
        me.request("initialize", init_params(), Duration::from_secs(60)).await?;
        let _ = me.post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), Duration::from_secs(30)).await;
        Ok(me)
    }

    async fn post(&mut self, v: &Value, timeout: Duration) -> Result<String> {
        let mut req = self
            .http
            .post(&self.url)
            .headers(self.headers.clone())
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-06-18")
            .timeout(timeout)
            .json(v);
        if let Some(sid) = &self.session {
            req = req.header("mcp-session-id", sid);
        }
        let r = req.send().await.with_context(|| format!("MCP server {} unreachable", self.url))?;
        if let Some(sid) = r.headers().get("mcp-session-id").and_then(|h| h.to_str().ok()) {
            self.session = Some(sid.to_string());
        }
        let status = r.status();
        let body = r.text().await?;
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            bail!("MCP server refused access ({status}): set its key/token, or use `npx -y mcp-remote {}` for servers that sign in with OAuth", self.url);
        }
        if !status.is_success() {
            bail!("MCP server answered {status}: {}", body.chars().take(300).collect::<String>());
        }
        Ok(body)
    }

    async fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let body = self.post(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}), timeout).await?;
        answer(pick_answer(&body, id).context("no answer from the MCP server")?)
    }

    async fn stop(self) {
        if let Some(sid) = &self.session {
            let _ = self.http.delete(&self.url).headers(self.headers.clone()).header("mcp-session-id", sid).timeout(Duration::from_secs(5)).send().await;
        }
    }
}

struct Stdio {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    next_id: u64,
}

impl Stdio {
    async fn start(s: &McpServer) -> Result<Self> {
        let (cmd, args) = s.command.split_first().context("MCP command is empty")?;
        let mut child = tokio::process::Command::new(cmd)
            .args(args)
            .envs(&s.env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting MCP server {}", s.name))?;
        let stdin = child.stdin.take().context("no stdin")?;
        let lines = BufReader::new(child.stdout.take().context("no stdout")?).lines();
        let mut me = Self { child, stdin, lines, next_id: 1 };
        // First start of `npx`/`uvx` servers downloads them: allow time.
        me.request("initialize", init_params(), Duration::from_secs(180)).await?;
        me.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await?;
        Ok(me)
    }

    async fn send(&mut self, v: &Value) -> Result<()> {
        let mut line = serde_json::to_vec(v)?;
        line.push(b'\n');
        self.stdin.write_all(&line).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    async fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
        let wait = async {
            loop {
                let Some(line) = self.lines.next_line().await? else { bail!("MCP server closed the connection") };
                // Servers may print logs or send notifications: skip anything that is not our answer.
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if v["id"].as_u64() != Some(id) {
                    continue;
                }
                return answer(v);
            }
        };
        tokio::time::timeout(timeout, wait).await.context("MCP server did not answer in time")?
    }

    async fn stop(mut self) {
        let _ = self.child.kill().await;
    }
}

/// "name — description" lines, optionally filtered by a substring.
pub async fn list(s: &McpServer, filter: &str) -> Result<String> {
    let mut sess = Session::start(s).await?;
    let r = sess.request("tools/list", json!({}), Duration::from_secs(60)).await;
    sess.stop().await;
    let tools = r?["tools"].as_array().cloned().unwrap_or_default();
    let f = filter.to_lowercase();
    let mut out = String::new();
    let mut n = 0;
    for t in &tools {
        let name = t["name"].as_str().unwrap_or("");
        let desc = t["description"].as_str().unwrap_or("").lines().next().unwrap_or("");
        if !f.is_empty() && !name.to_lowercase().contains(&f) && !desc.to_lowercase().contains(&f) {
            continue;
        }
        let params: Vec<String> = t["inputSchema"]["properties"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
        let desc: String = desc.chars().take(160).collect();
        out.push_str(&format!("{name}({}) — {desc}\n", params.join(", ")));
        n += 1;
        if n >= 150 {
            out.push_str("… narrow it down with a filter\n");
            break;
        }
    }
    if out.is_empty() {
        out = format!("no tools match '{filter}' ({} in total)", tools.len());
    }
    Ok(out)
}

/// Calls one tool; returns its text output and whether it reported an error.
pub async fn call(s: &McpServer, tool: &str, args: &Value, timeout_secs: u64) -> Result<(bool, String)> {
    let mut sess = Session::start(s).await?;
    let r = sess.request("tools/call", json!({"name": tool, "arguments": args}), Duration::from_secs(timeout_secs)).await;
    sess.stop().await;
    let r = r?;
    let mut text = String::new();
    for c in r["content"].as_array().into_iter().flatten() {
        if let Some(t) = c["text"].as_str() {
            text.push_str(t);
            text.push('\n');
        }
    }
    if text.is_empty() {
        text = r.to_string();
    }
    Ok((r["isError"].as_bool().unwrap_or(false), text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_from_json_and_sse() {
        assert_eq!(pick_answer(r#"{"jsonrpc":"2.0","id":2,"result":{"ok":1}}"#, 2).unwrap()["result"]["ok"], 1);
        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"tools\":[]}}\n\n";
        assert!(pick_answer(sse, 3).unwrap()["result"]["tools"].is_array());
        assert!(pick_answer(sse, 4).is_none());
    }

    #[test]
    fn validation() {
        let mut m =
            McpServer { name: "gh".into(), command: vec![], env: Default::default(), url: "https://x/mcp".into(), headers: Default::default(), approve: true };
        assert!(m.valid());
        m.command = vec!["npx".into()];
        assert!(!m.valid(), "either a URL or a command");
        m.url.clear();
        m.env.insert("KEY".into(), "a\nb".into());
        assert!(!m.valid(), "no newlines in values");
    }
}

#[cfg(test)]
mod parse_tests {
    use super::parse_line;

    #[test]
    fn forgiving_lines() {
        let m = parse_line("muapi https://mcp.muapi.ai [bearer=f19f2b]").unwrap();
        assert_eq!(m.headers["Authorization"], "Bearer f19f2b");
        let m = parse_line("muapi https://mcp.muapi.ai f19f2b noask").unwrap();
        assert_eq!(m.headers["Authorization"], "Bearer f19f2b");
        assert!(!m.approve);
        let m = parse_line("x https://a.b/mcp Bearer abc x-api-key=k1").unwrap();
        assert_eq!(m.headers["Authorization"], "Bearer abc");
        assert_eq!(m.headers["x-api-key"], "k1");
        let m = parse_line("el uvx elevenlabs-mcp ELEVENLABS_API_KEY=sk_1").unwrap();
        assert_eq!(m.command, vec!["uvx", "elevenlabs-mcp"]);
        assert_eq!(m.env["ELEVENLABS_API_KEY"], "sk_1");
        assert!(parse_line("").is_err());
    }
}
