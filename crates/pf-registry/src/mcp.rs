//! Minimal MCP client (stdio transport) for the farm brain: lists and calls
//! the tools of external MCP servers such as HexStrike. One short-lived
//! process per request: start, initialize, one request, stop.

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
#[derive(Debug, Clone, Deserialize)]
pub struct McpServer {
    pub name: String,
    pub command: Vec<String>,
    #[serde(default = "yes")]
    pub approve: bool,
}

fn yes() -> bool {
    true
}

struct Session {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    next_id: u64,
}

impl Session {
    async fn start(s: &McpServer) -> Result<Self> {
        let (cmd, args) = s.command.split_first().context("MCP command is empty")?;
        let mut child = tokio::process::Command::new(cmd)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting MCP server {}", s.name))?;
        let stdin = child.stdin.take().context("no stdin")?;
        let lines = BufReader::new(child.stdout.take().context("no stdout")?).lines();
        let mut me = Self { child, stdin, lines, next_id: 1 };
        me.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "pentaframe-brain", "version": env!("CARGO_PKG_VERSION")}}),
            Duration::from_secs(60),
        )
        .await?;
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
                if let Some(e) = v.get("error") {
                    bail!("MCP error: {}", e["message"].as_str().unwrap_or(&e.to_string()));
                }
                return Ok(v["result"].clone());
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
