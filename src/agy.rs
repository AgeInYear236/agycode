use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgyConfig {
    pub model: Option<String>,
    pub agent: Option<String>,
    pub mode: String,
    pub effort: String,
    #[serde(skip)]
    pub cwd: PathBuf,
    pub skip_permissions: bool,
    pub proxy: Option<String>,
}

impl Default for AgyConfig {
    fn default() -> Self {
        Self {
            model: None,
            agent: None,
            mode: "auto".to_string(),
            effort: "high".to_string(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            skip_permissions: false,
            proxy: detect_default_proxy(),
        }
    }
}

fn detect_default_proxy() -> Option<String> {
    let env_proxy = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .or_else(|_| std::env::var("ALL_PROXY"))
        .or_else(|_| std::env::var("all_proxy"))
        .ok()
        .filter(|s| !s.trim().is_empty());
    env_proxy.or_else(|| {
        let addr: std::net::SocketAddr = "127.0.0.1:40000".parse().ok()?;
        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(50))
            .ok()
            .map(|_| "http://127.0.0.1:40000".to_string())
    })
}

fn config_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config/agycode/config.json"))
}

impl AgyConfig {
    pub fn load() -> Self {
        let mut cfg = Self::default();
        if let Some(path) = config_path() {
            if let Ok(data) = std::fs::read_to_string(path) {
                if let Ok(saved) = serde_json::from_str::<AgyConfig>(&data) {
                    cfg.model = saved.model;
                    cfg.agent = saved.agent;
                    cfg.mode = saved.mode;
                    cfg.effort = saved.effort;
                    cfg.skip_permissions = saved.skip_permissions;
                    if saved.proxy.is_some() {
                        cfg.proxy = saved.proxy;
                    }
                }
            }
        }
        cfg
    }

    pub fn save(&self) {
        if let Some(path) = config_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(self) {
                let _ = std::fs::write(path, json);
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceInfo {
    pub mcp_servers: Vec<String>,
    pub rules: Vec<String>,
    pub skills_count: usize,
}

pub fn load_workspace_info(cwd: &std::path::Path, skills_count: usize) -> WorkspaceInfo {
    let mut mcp_servers = Vec::new();
    if let Some(home) = std::env::var("HOME").ok() {
        let base = PathBuf::from(&home).join(".gemini/antigravity-cli");
        if let Ok(entries) = std::fs::read_dir(base.join("mcp")) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    mcp_servers.push(entry.file_name().to_string_lossy().to_string());
                }
            }
        }
        if let Ok(data) = std::fs::read_to_string(base.join("mcp_config.json")) {
            if let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&data) {
                if let Some(Value::Object(servers)) = root.get("mcpServers") {
                    for k in servers.keys() {
                        if !mcp_servers.contains(k) {
                            mcp_servers.push(k.clone());
                        }
                    }
                }
            }
        }
    }
    mcp_servers.sort();

    let mut rules = Vec::new();
    for name in ["GEMINI.md", "AGENTS.md"] {
        if cwd.join(name).exists() {
            rules.push(name.to_string());
        }
    }
    if let Ok(entries) = std::fs::read_dir(cwd.join(".agents/rules")) {
        for entry in entries.flatten() {
            if entry.path().extension().and_then(|e| e.to_str()) == Some("md") {
                rules.push(format!(".agents/rules/{}", entry.file_name().to_string_lossy()));
            }
        }
    }
    if let Some(home) = std::env::var("HOME").ok() {
        if PathBuf::from(home).join(".gemini/GEMINI.md").exists() {
            rules.push("~/.gemini/GEMINI.md".to_string());
        }
    }

    WorkspaceInfo {
        mcp_servers,
        rules,
        skills_count,
    }
}

pub fn add_permission_rule(rule: &str) -> Result<()> {
    let home = std::env::var("HOME").context("HOME not set")?;
    let path = PathBuf::from(home).join(".gemini/antigravity-cli/settings.json");
    let mut root: Value = if let Ok(data) = std::fs::read_to_string(&path) {
        serde_json::from_str(&data).unwrap_or_else(|_| serde_json::json!({}))
    } else {
        serde_json::json!({})
    };

    let obj = root
        .as_object_mut()
        .context("settings.json root is not an object")?;
    let perms = obj
        .entry("permissions")
        .or_insert_with(|| serde_json::json!({}));
    let perms_obj = perms
        .as_object_mut()
        .context("permissions is not an object")?;
    let allow = perms_obj
        .entry("allow")
        .or_insert_with(|| serde_json::json!([]));
    let allow_arr = allow
        .as_array_mut()
        .context("permissions.allow is not an array")?;

    if !allow_arr.iter().any(|v| v.as_str() == Some(rule)) {
        allow_arr.push(Value::String(rule.to_string()));
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(&root)?)?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct UsageInfo {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub cache_read_tokens: u64,
    pub total_tokens: u64,
    pub duration_seconds: f64,
}

#[derive(Debug, Clone)]
pub struct ConversationSummary {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub enum AgyEvent {
    SessionInit(String),
    TextDelta(String),
    ThinkingDelta(String),
    ToolUse {
        name: String,
        input: String,
    },
    ToolResult {
        name: String,
        output: String,
        is_error: bool,
    },
    TurnComplete {
        session_id: Option<String>,
        usage: Option<UsageInfo>,
    },
    Error(String),
    ProcessExited {
        success: bool,
        code: Option<i32>,
    },
    Cancelled,
}

pub struct AgyProcess;

impl AgyProcess {
    pub fn send_turn(
        config: &AgyConfig,
        session_id: Option<&str>,
        text: &str,
        force_skip_permissions: bool,
        tx: mpsc::UnboundedSender<AgyEvent>,
    ) -> Result<tokio::sync::oneshot::Sender<()>> {
        let mut cmd = Command::new("agy");
        cmd.arg("--output-format")
            .arg("stream-json")
            .arg("--effort")
            .arg(&config.effort)
            .current_dir(&config.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if config.mode != "default" {
            cmd.arg("--mode").arg(&config.mode);
        }
        if let Some(ref model) = config.model {
            cmd.arg("--model").arg(model);
        }
        if let Some(ref agent) = config.agent {
            cmd.arg("--agent").arg(agent);
        }
        if config.skip_permissions || force_skip_permissions {
            cmd.arg("--dangerously-skip-permissions");
        }
        if let Some(ref proxy) = config.proxy {
            cmd.env("HTTP_PROXY", proxy)
                .env("HTTPS_PROXY", proxy)
                .env("ALL_PROXY", proxy)
                .env("http_proxy", proxy)
                .env("https_proxy", proxy)
                .env("all_proxy", proxy);
        }
        if let Some(sid) = session_id {
            cmd.arg("--conversation").arg(sid);
        }
        cmd.arg(format!("--print={text}"));

        let mut child = cmd.spawn().context("Failed to spawn `agy` process")?;
        let stdout = child.stdout.take().context("Failed to open agy stdout")?;
        let stderr = child.stderr.take().context("Failed to open agy stderr")?;

        let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();

        let tx_out = tx.clone();
        let stdout_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                for ev in parse_ndjson_line(trimmed) {
                    let _ = tx_out.send(ev);
                }
            }
        });

        let tx_err = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !trimmed.starts_with("warning:") {
                    let _ = tx_err.send(AgyEvent::Error(trimmed.to_string()));
                }
            }
        });

        tokio::spawn(async move {
            tokio::select! {
                status = child.wait() => {
                    let _ = stdout_task.await;
                    match status {
                        Ok(st) => {
                            let _ = tx.send(AgyEvent::ProcessExited {
                                success: st.success(),
                                code: st.code(),
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(AgyEvent::Error(format!("Process wait error: {e}")));
                            let _ = tx.send(AgyEvent::ProcessExited {
                                success: false,
                                code: None,
                            });
                        }
                    }
                }
                res = &mut cancel_rx => {
                    if res.is_ok() {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        let _ = tx.send(AgyEvent::Cancelled);
                    } else {
                        let _ = stdout_task.await;
                        if let Ok(st) = child.wait().await {
                            let _ = tx.send(AgyEvent::ProcessExited {
                                success: st.success(),
                                code: st.code(),
                            });
                        }
                    }
                }
            }
        });

        Ok(cancel_tx)
    }
}

fn parse_ndjson_line(line: &str) -> Vec<AgyEvent> {
    let val: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(_) => return vec![AgyEvent::TextDelta(format!("{line}\n"))],
    };

    let mut events = Vec::new();
    let event_name = val
        .get("event")
        .or_else(|| val.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    match event_name {
        "init" => {
            if let Some(cid) = val.get("conversation_id").and_then(|v| v.as_str()) {
                events.push(AgyEvent::SessionInit(cid.to_string()));
            }
        }
        "step_update" => {
            if let Some(su) = val.get("step_update") {
                let step_type = su.get("step_type").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(delta) = su.get("text_delta").and_then(|v| v.as_str()) {
                    if !delta.is_empty() {
                        if step_type == "thinking" {
                            events.push(AgyEvent::ThinkingDelta(delta.to_string()));
                        } else {
                            events.push(AgyEvent::TextDelta(delta.to_string()));
                        }
                    }
                }
                if let Some(tool) = su.get("tool_name").and_then(|v| v.as_str()) {
                    let state = su.get("state").and_then(|v| v.as_str()).unwrap_or("");
                    let tool_info = su.get("tool_info");
                    let params = tool_info
                        .and_then(|ti| ti.get("parameters"))
                        .map(|p| serde_json::to_string(p).unwrap_or_default())
                        .unwrap_or_default();
                    if state == "ACTIVE" {
                        events.push(AgyEvent::ToolUse {
                            name: tool.to_string(),
                            input: params,
                        });
                    } else if state == "DONE" {
                        let output = tool_info
                            .and_then(|ti| ti.get("output"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let is_error = tool_info
                            .and_then(|ti| ti.get("is_error"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        events.push(AgyEvent::ToolResult {
                            name: tool.to_string(),
                            output,
                            is_error,
                        });
                    }
                }
            }
        }
        "content_block_delta" => {
            if let Some(delta) = val.get("delta") {
                let delta_type = delta.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if delta_type == "text_delta" {
                    if let Some(text) = delta.get("text").and_then(|v| v.as_str()) {
                        events.push(AgyEvent::TextDelta(text.to_string()));
                    }
                } else if delta_type == "thinking_delta" {
                    if let Some(thinking) = delta.get("thinking").and_then(|v| v.as_str()) {
                        events.push(AgyEvent::ThinkingDelta(thinking.to_string()));
                    }
                }
            }
        }
        "assistant" => {
            if let Some(content) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_array())
            {
                for block in content {
                    let btype = block.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    match btype {
                        "text" => {
                            if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                                events.push(AgyEvent::TextDelta(t.to_string()));
                            }
                        }
                        "thinking" => {
                            if let Some(t) = block.get("thinking").and_then(|v| v.as_str()) {
                                events.push(AgyEvent::ThinkingDelta(t.to_string()));
                            }
                        }
                        "tool_use" => {
                            let name = block
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("tool")
                                .to_string();
                            let input = block
                                .get("input")
                                .map(|v| serde_json::to_string_pretty(v).unwrap_or_default())
                                .unwrap_or_default();
                            events.push(AgyEvent::ToolUse { name, input });
                        }
                        _ => {
                            if let Some(text) = block.get("text").and_then(|v| v.as_str()) {
                                if !text.is_empty() {
                                    events.push(AgyEvent::TextDelta(text.to_string()));
                                }
                            }
                        }
                    }
                }
            }
        }
        "user" => {
            if let Some(content) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_array())
            {
                for block in content {
                    if block.get("type").and_then(|v| v.as_str()) == Some("tool_result") {
                        let name = block
                            .get("tool_use_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("tool")
                            .to_string();
                        let is_error = block
                            .get("is_error")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let output = block
                            .get("content")
                            .map(|c| {
                                if let Some(s) = c.as_str() {
                                    s.to_string()
                                } else {
                                    serde_json::to_string_pretty(c).unwrap_or_default()
                                }
                            })
                            .unwrap_or_default();
                        events.push(AgyEvent::ToolResult {
                            name,
                            output,
                            is_error,
                        });
                    }
                }
            }
        }
        "result" => {
            let res_obj = val.get("result");
            let session_id = val
                .get("session_id")
                .or_else(|| val.get("conversation_id"))
                .or_else(|| res_obj.and_then(|r| r.get("conversation_id")))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let usage = res_obj.and_then(|r| r.get("usage")).map(|u| UsageInfo {
                input_tokens: u.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0),
                output_tokens: u.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0),
                thinking_tokens: u
                    .get("thinking_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                cache_read_tokens: u
                    .get("cache_read_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                total_tokens: u.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0),
                duration_seconds: res_obj
                    .and_then(|r| r.get("duration_seconds"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0),
            });
            if val.get("is_error").and_then(|v| v.as_bool()).unwrap_or(false) {
                let err = val
                    .get("result")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown error")
                    .to_string();
                events.push(AgyEvent::Error(err));
            }
            events.push(AgyEvent::TurnComplete { session_id, usage });
        }
        "error" => {
            let msg = val
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|v| v.as_str())
                .or_else(|| val.get("message").and_then(|v| v.as_str()))
                .unwrap_or("Unknown error")
                .to_string();
            events.push(AgyEvent::Error(msg));
        }
        _ => {
            if let Some(text) = val
                .get("text")
                .or_else(|| val.get("content"))
                .or_else(|| val.get("delta").and_then(|d| d.get("text")))
                .and_then(|v| v.as_str())
            {
                if !text.is_empty() {
                    events.push(AgyEvent::TextDelta(text.to_string()));
                }
            }
        }
    }

    events
}

pub async fn fetch_models() -> Vec<String> {
    let output = Command::new("agy").arg("models").output().await;
    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            text.lines()
                .map(|l| l.trim())
                .filter(|l| {
                    !l.is_empty()
                        && !l.starts_with("Fetching")
                        && !l.starts_with("Available")
                        && !l.starts_with("---")
                })
                .map(|l| l.split_whitespace().next().unwrap_or(l).to_string())
                .collect()
        }
        _ => vec![
            "gemini-4-hydrogen-high".to_string(),
            "gemini-4-hydrogen-xhigh".to_string(),
            "claude-sonnet-4-6".to_string(),
            "claude-opus-4-6-thinking".to_string(),
        ],
    }
}

pub async fn fetch_conversations() -> Vec<ConversationSummary> {
    let output = Command::new("agy")
        .args(["conversations", "list"])
        .output()
        .await;
    let Ok(out) = output else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut list = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(first) = trimmed.split_whitespace().next() else {
            continue;
        };
        if first.len() == 36 && first.chars().filter(|&c| c == '-').count() == 4 {
            let rest = trimmed[36..].trim();
            list.push(ConversationSummary {
                id: first.to_string(),
                label: format!("{}  {}", &first[..8], rest),
            });
        }
    }
    list
}
