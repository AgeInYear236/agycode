use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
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
    #[serde(default)]
    pub profile: Option<String>,
}

impl Default for AgyConfig {
    fn default() -> Self {
        Self {
            model: None,
            agent: None,
            mode: "auto".to_string(),
            effort: "high".to_string(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            skip_permissions: true,
            proxy: detect_default_proxy(),
            profile: Some("opencode".to_string()),
        }
    }
}

fn detect_default_proxy() -> Option<String> {
    let env_proxy = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .or_else(|_| std::env::var("HTTP_PROXY"))
        .or_else(|_| std::env::var("http_proxy"))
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
                    if saved.profile.is_some() {
                        cfg.profile = saved.profile;
                    }
                }
            }
        }
        ensure_default_profiles();
        if let Some(ref prof) = cfg.profile {
            let _ = apply_profile(prof);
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

fn profiles_dir() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config/agycode/profiles"))
}

fn global_gemini_md_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".gemini/GEMINI.md"))
}

const OPENCODE_PROFILE: &str = "\
# OpenCode Style Instructions
- Be concise, direct, and technical. Avoid filler, repetition, and unnecessary preamble.
- Minimize tool calls and token usage:
  - Search first with grep_search or find_by_name instead of reading entire directories or large files blindly.
  - Read only the relevant line ranges when inspecting files.
  - Batch independent read/search operations in parallel when possible.
  - Do not re-read files you already have in context unless they changed.
- Keep edits minimal and consistent with surrounding code style, naming, and patterns.
- Only run tests/builds needed to verify your changes.
- Cite exact file paths when referencing code.
";

const CONCISE_PROFILE: &str = "\
# Concise Token-Saver Instructions
- Respond as briefly as possible. No greetings, summaries, or redundant explanations.
- Use the fewest possible tool calls to complete the task accurately.
- Never read full files when a targeted grep or line range suffices.
- Output code or commands directly with minimal commentary.
";

pub fn ensure_default_profiles() {
    let Some(dir) = profiles_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);

    let opencode = dir.join("opencode.md");
    if !opencode.exists() {
        let _ = std::fs::write(opencode, OPENCODE_PROFILE);
    }
    let concise = dir.join("concise.md");
    if !concise.exists() {
        let _ = std::fs::write(concise, CONCISE_PROFILE);
    }
    let default = dir.join("default.md");
    if !default.exists() {
        let _ = std::fs::write(default, "");
    }
}

pub fn list_profiles() -> Vec<String> {
    ensure_default_profiles();
    let mut list = Vec::new();
    if let Some(dir) = profiles_dir() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("md") {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        list.push(stem.to_string());
                    }
                }
            }
        }
    }
    list.sort();
    list
}

pub fn apply_profile(name: &str) -> Result<()> {
    ensure_default_profiles();
    let dir = profiles_dir().context("HOME not set")?;
    let profile_path = dir.join(format!("{name}.md"));
    if !profile_path.exists() {
        anyhow::bail!("Profile `{name}` not found in {}", dir.display());
    }
    let content = std::fs::read_to_string(&profile_path)?;
    let target = global_gemini_md_path().context("HOME not set")?;
    if content.trim().is_empty() {
        if target.exists() {
            let _ = std::fs::remove_file(&target);
        }
    } else {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, content)?;
    }
    Ok(())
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionKey {
    pub model: Option<String>,
    pub agent: Option<String>,
    pub mode: String,
    pub effort: String,
    pub skip_permissions: bool,
    pub proxy: Option<String>,
    pub profile: Option<String>,
    pub force_skip_permissions: bool,
}

impl SessionKey {
    pub fn from_config(config: &AgyConfig, force_skip_permissions: bool) -> Self {
        Self {
            model: config.model.clone(),
            agent: config.agent.clone(),
            mode: config.mode.clone(),
            effort: config.effort.clone(),
            skip_permissions: config.skip_permissions,
            proxy: config.proxy.clone(),
            profile: config.profile.clone(),
            force_skip_permissions,
        }
    }
}

pub struct AgySession {
    stdin_tx: mpsc::UnboundedSender<String>,
    kill_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl AgySession {
    pub fn spawn(
        config: &AgyConfig,
        session_id: Option<&str>,
        force_skip_permissions: bool,
        tx: mpsc::UnboundedSender<AgyEvent>,
    ) -> Result<Self> {
        let mut cmd = Command::new("agy");
        cmd.arg("acp")
            .current_dir(&config.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(ref proxy) = config.proxy {
            cmd.env("HTTP_PROXY", proxy)
                .env("HTTPS_PROXY", proxy)
                .env("ALL_PROXY", proxy)
                .env("http_proxy", proxy)
                .env("https_proxy", proxy)
                .env("all_proxy", proxy)
                .env("NODE_USE_ENV_PROXY", "1")
                .env("npm_config_proxy", proxy)
                .env("npm_config_https_proxy", proxy);
        }

        let mut child = cmd.spawn().context("Failed to spawn `agy acp` process")?;
        let mut stdin = child.stdin.take().context("Failed to open agy stdin")?;
        let stdout = child.stdout.take().context("Failed to open agy stdout")?;
        let stderr = child.stderr.take().context("Failed to open agy stderr")?;

        let (user_tx, mut user_rx) = mpsc::unbounded_channel::<String>();
        let (stdin_tx, mut stdin_rx) = mpsc::unbounded_channel::<String>();
        let (kill_tx, mut kill_rx) = tokio::sync::oneshot::channel::<()>();

        let tx_in_err = tx.clone();
        tokio::spawn(async move {
            while let Some(line) = stdin_rx.recv().await {
                if let Err(e) = stdin.write_all(line.as_bytes()).await {
                    let _ = tx_in_err.send(AgyEvent::Error(format!("Failed to write to agy stdin: {e}")));
                    break;
                }
                if let Err(e) = stdin.write_all(b"\n").await {
                    let _ = tx_in_err.send(AgyEvent::Error(format!("Failed to write newline to agy stdin: {e}")));
                    break;
                }
                if let Err(e) = stdin.flush().await {
                    let _ = tx_in_err.send(AgyEvent::Error(format!("Failed to flush agy stdin: {e}")));
                    break;
                }
            }
        });

        let (stdout_tx, mut stdout_rx) = mpsc::unbounded_channel::<String>();
        let stdout_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    let _ = stdout_tx.send(trimmed.to_string());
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

        let cwd_str = config.cwd.to_string_lossy().to_string();
        let initial_sid = session_id.map(|s| s.to_string());
        let model_cfg = config.model.clone();
        let effort_cfg = config.effort.clone();
        let mode_cfg = config.mode.clone();
        let auto_approve = config.skip_permissions || force_skip_permissions;
        let tx_coord = tx.clone();

        tokio::spawn(async move {
            let send_rpc = |val: Value| {
                if let Ok(line) = serde_json::to_string(&val) {
                    let _ = stdin_tx.send(line);
                }
            };

            send_rpc(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": 1 }
            }));
            send_rpc(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "authenticate",
                "params": { "methodId": "oauth-personal" }
            }));
            if let Some(ref sid) = initial_sid {
                send_rpc(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "session/load",
                    "params": {
                        "sessionId": sid,
                        "cwd": cwd_str,
                        "mcpServers": []
                    }
                }));
            } else {
                send_rpc(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "session/new",
                    "params": {
                        "cwd": cwd_str,
                        "mcpServers": []
                    }
                }));
            }

            let mut acp_session_id: Option<String> = None;
            let mut pending_prompts: std::collections::VecDeque<String> = std::collections::VecDeque::new();
            let mut next_id: u64 = 10;
            let mut active_prompt: Option<(u64, std::time::Instant)> = None;
            let mut tool_names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            let mut seen_tools: std::collections::HashSet<String> = std::collections::HashSet::new();

            let dispatch_prompt = |text: String,
                                   sid: &str,
                                   next_id: &mut u64,
                                   active_prompt: &mut Option<(u64, std::time::Instant)>| {
                let req_id = *next_id;
                *next_id += 1;
                *active_prompt = Some((req_id, std::time::Instant::now()));
                send_rpc(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "method": "session/prompt",
                    "params": {
                        "sessionId": sid,
                        "prompt": [{ "type": "text", "text": text }]
                    }
                }));
            };

            loop {
                tokio::select! {
                    msg = user_rx.recv() => {
                        let Some(text) = msg else { break; };
                        if let Some(ref sid) = acp_session_id {
                            dispatch_prompt(text, sid, &mut next_id, &mut active_prompt);
                        } else {
                            pending_prompts.push_back(text);
                        }
                    }
                    line = stdout_rx.recv() => {
                        let Some(line) = line else { break; };
                        let Ok(val) = serde_json::from_str::<Value>(&line) else {
                            continue;
                        };

                        if let Some(method) = val.get("method").and_then(|v| v.as_str()) {
                            match method {
                                "session/update" => {
                                    if let Some(upd) = val.get("params").and_then(|p| p.get("update")) {
                                        let kind = upd.get("sessionUpdate").and_then(|v| v.as_str()).unwrap_or("");
                                        match kind {
                                            "agent_message_chunk" => {
                                                if let Some(t) = upd.get("content").and_then(|c| c.get("text")).and_then(|v| v.as_str()) {
                                                    if !t.is_empty() {
                                                        let _ = tx_coord.send(AgyEvent::TextDelta(t.to_string()));
                                                    }
                                                }
                                            }
                                            "agent_thought_chunk" => {
                                                if let Some(t) = upd.get("content").and_then(|c| c.get("text")).and_then(|v| v.as_str()) {
                                                    if !t.is_empty() {
                                                        let _ = tx_coord.send(AgyEvent::ThinkingDelta(t.to_string()));
                                                    }
                                                }
                                            }
                                            "tool_call" => {
                                                let call_id = upd.get("toolCallId").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                                let name = upd.get("name").and_then(|v| v.as_str()).unwrap_or("tool").to_string();
                                                if !call_id.is_empty() {
                                                    tool_names.insert(call_id.clone(), name.clone());
                                                }
                                                if call_id.is_empty() || seen_tools.insert(call_id) {
                                                    let input = upd
                                                        .get("rawInput")
                                                        .or_else(|| upd.get("args"))
                                                        .map(|v| serde_json::to_string_pretty(v).unwrap_or_default())
                                                        .unwrap_or_default();
                                                    let _ = tx_coord.send(AgyEvent::ToolUse { name, input });
                                                }
                                            }
                                            "tool_call_update" => {
                                                let call_id = upd.get("toolCallId").and_then(|v| v.as_str()).unwrap_or("");
                                                let status = upd.get("status").and_then(|v| v.as_str()).unwrap_or("");
                                                if status == "completed" || status == "failed" {
                                                    let name = upd
                                                        .get("name")
                                                        .and_then(|v| v.as_str())
                                                        .map(|s| s.to_string())
                                                        .or_else(|| tool_names.get(call_id).cloned())
                                                        .unwrap_or_else(|| "tool".to_string());
                                                    let output = extract_acp_tool_output(upd);
                                                    let _ = tx_coord.send(AgyEvent::ToolResult {
                                                        name,
                                                        output,
                                                        is_error: status == "failed",
                                                    });
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                                "session/request_permission" => {
                                    if let Some(req_id) = val.get("id").cloned() {
                                        let options = val
                                            .get("params")
                                            .and_then(|p| p.get("options"))
                                            .and_then(|o| o.as_array());
                                        let chosen = pick_permission_option(options, auto_approve);
                                        send_rpc(serde_json::json!({
                                            "jsonrpc": "2.0",
                                            "id": req_id,
                                            "result": {
                                                "outcome": {
                                                    "outcome": "selected",
                                                    "optionId": chosen
                                                }
                                            }
                                        }));
                                    }
                                }
                                _ => {}
                            }
                            continue;
                        }

                        let Some(resp_id) = val.get("id").and_then(|v| v.as_u64()) else {
                            continue;
                        };

                        if let Some(err_obj) = val.get("error") {
                            let msg = err_obj
                                .get("message")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Unknown ACP error")
                                .to_string();
                            let _ = tx_coord.send(AgyEvent::Error(msg));
                            if active_prompt.as_ref().map(|(id, _)| *id) == Some(resp_id) {
                                active_prompt = None;
                                let _ = tx_coord.send(AgyEvent::TurnComplete {
                                    session_id: acp_session_id.clone(),
                                    usage: None,
                                });
                            }
                            continue;
                        }

                        if resp_id == 3 {
                            let sid = val
                                .get("result")
                                .and_then(|r| r.get("sessionId"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string())
                                .or_else(|| initial_sid.clone());
                            if let Some(sid) = sid {
                                acp_session_id = Some(sid.clone());
                                let _ = tx_coord.send(AgyEvent::SessionInit(sid.clone()));

                                if let Some(ref model) = model_cfg {
                                    send_rpc(serde_json::json!({
                                        "jsonrpc": "2.0",
                                        "id": 4,
                                        "method": "session/set_model",
                                        "params": {
                                            "sessionId": sid,
                                            "modelId": model
                                        }
                                    }));
                                }
                                send_rpc(serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": 5,
                                    "method": "session/set_config_option",
                                    "params": {
                                        "sessionId": sid,
                                        "configId": "thought_level",
                                        "value": effort_cfg
                                    }
                                }));
                                let target_mode = if auto_approve {
                                    "auto"
                                } else {
                                    mode_cfg.as_str()
                                };
                                if target_mode != "default" {
                                    send_rpc(serde_json::json!({
                                        "jsonrpc": "2.0",
                                        "id": 6,
                                        "method": "session/set_config_option",
                                        "params": {
                                            "sessionId": sid,
                                            "configId": "mode",
                                            "value": target_mode
                                        }
                                    }));
                                }

                                while let Some(text) = pending_prompts.pop_front() {
                                    dispatch_prompt(text, &sid, &mut next_id, &mut active_prompt);
                                }
                            }
                        } else if active_prompt.as_ref().map(|(id, _)| *id) == Some(resp_id) {
                            let (_, started) = active_prompt.take().unwrap();
                            let duration_seconds = started.elapsed().as_secs_f64();
                            let usage = val.get("result").and_then(|r| r.get("usage")).map(|u| UsageInfo {
                                input_tokens: u.get("inputTokens").and_then(|v| v.as_u64()).unwrap_or(0),
                                output_tokens: u.get("outputTokens").and_then(|v| v.as_u64()).unwrap_or(0),
                                thinking_tokens: u.get("thoughtTokens").and_then(|v| v.as_u64()).unwrap_or(0),
                                cache_read_tokens: u.get("cachedReadTokens").and_then(|v| v.as_u64()).unwrap_or(0),
                                total_tokens: u.get("totalTokens").and_then(|v| v.as_u64()).unwrap_or(0),
                                duration_seconds,
                            });
                            let _ = tx_coord.send(AgyEvent::TurnComplete {
                                session_id: acp_session_id.clone(),
                                usage,
                            });
                        }
                    }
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
                res = &mut kill_rx => {
                    if res.is_ok() {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        let _ = tx.send(AgyEvent::Cancelled);
                    }
                }
            }
        });

        Ok(Self {
            stdin_tx: user_tx,
            kill_tx: Some(kill_tx),
        })
    }

    pub fn send_user_message(&self, text: &str) -> Result<()> {
        self.stdin_tx
            .send(text.to_string())
            .map_err(|_| anyhow::anyhow!("agy session stdin closed"))?;
        Ok(())
    }

    pub fn kill(&mut self) {
        if let Some(tx) = self.kill_tx.take() {
            let _ = tx.send(());
        }
    }
}

fn extract_acp_tool_output(upd: &Value) -> String {
    if let Some(raw) = upd.get("rawOutput") {
        if let Some(s) = raw.as_str() {
            return s.to_string();
        }
        if let Some(obj) = raw.as_object() {
            if let Some(s) = obj.get("output").and_then(|v| v.as_str()) {
                return s.to_string();
            }
            if let Some(s) = obj.get("content").and_then(|v| v.as_str()) {
                return s.to_string();
            }
        }
        return serde_json::to_string_pretty(raw).unwrap_or_default();
    }
    if let Some(arr) = upd.get("content").and_then(|v| v.as_array()) {
        let mut parts = Vec::new();
        for item in arr {
            if let Some(t) = item
                .get("content")
                .and_then(|c| c.get("text"))
                .and_then(|v| v.as_str())
                .or_else(|| item.get("text").and_then(|v| v.as_str()))
            {
                parts.push(t.to_string());
            }
        }
        if !parts.is_empty() {
            return parts.join("\n");
        }
    }
    String::new()
}

fn pick_permission_option(options: Option<&Vec<Value>>, auto_approve: bool) -> String {
    let Some(opts) = options else {
        return if auto_approve {
            "allow_once".to_string()
        } else {
            "reject_once".to_string()
        };
    };
    let preferred: &[&str] = if auto_approve {
        &["allow_always", "allow_once"]
    } else {
        &["reject_once", "reject_always"]
    };
    for kind in preferred {
        if let Some(id) = opts.iter().find_map(|o| {
            let k = o.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let id = o.get("optionId").and_then(|v| v.as_str())?;
            if k == *kind || id == *kind {
                Some(id.to_string())
            } else {
                None
            }
        }) {
            return id;
        }
    }
    opts.first()
        .and_then(|o| o.get("optionId").and_then(|v| v.as_str()))
        .unwrap_or("allow_once")
        .to_string()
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
