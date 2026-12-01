use crate::account::{
    AccountState, UsageStats, list_saved_accounts, read_active_email, read_auth_method,
    save_current_account,
};
use crate::agy::{
    AgyConfig, AgyEvent, AgySession, ConversationSummary, SessionKey, UsageInfo, WorkspaceInfo,
    list_profiles, load_workspace_info,
};
use crate::commands::{SlashCommand, load_all_commands};
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Done,
    Error,
}

#[derive(Debug, Clone)]
pub enum ChatItem {
    User(String),
    Assistant(String),
    Thinking(String),
    ToolCall {
        name: String,
        preview: String,
        output: String,
        status: ToolStatus,
    },
    Diff(String),
    System(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub struct PendingPermission {
    pub tool_name: String,
    pub rule: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalKind {
    None,
    CommandPalette,
    ModelPicker,
    ProfilePicker,
    ModePicker,
    EffortPicker,
    SessionPicker,
    ProxyEditor,
    PermissionPrompt,
    Account,
}

pub struct App {
    pub config: AgyConfig,
    pub messages: Vec<ChatItem>,
    pub input: String,
    pub cursor_pos: usize,
    pub scroll_offset: u16,
    pub max_scroll: u16,
    pub auto_scroll: bool,
    pub is_streaming: bool,
    pub show_sidebar: bool,
    pub show_thinking: bool,
    pub show_tool_outputs: bool,
    pub modal: ModalKind,
    pub modal_index: usize,
    pub slash_index: usize,
    pub mention_index: usize,
    pub available_models: Vec<String>,
    pub available_profiles: Vec<String>,
    pub conversations: Vec<ConversationSummary>,
    pub project_files: Vec<String>,
    pub commands: Vec<SlashCommand>,
    pub workspace_info: WorkspaceInfo,
    pub session_id: Option<String>,
    pub last_usage: Option<UsageInfo>,
    pub total_tokens: u64,
    pub context_tokens: u64,
    pub status_text: String,
    pub spinner_tick: usize,
    pub should_quit: bool,
    pub agy_session: Option<AgySession>,
    pub agy_session_key: Option<SessionKey>,
    pub prompt_history: Vec<String>,
    pub history_index: Option<usize>,
    pub history_draft: String,
    pub last_prompt: Option<String>,
    pub pending_permission: Option<PendingPermission>,
    pub proxy_input: String,
    pub proxy_preset_idx: usize,
    pub search_mode: bool,
    pub search_query: String,
    pub search_match_idx: usize,
    pub search_scroll_to_match: bool,
    pub account: AccountState,
    pub usage_stats: UsageStats,
    pub trigger_account_login: bool,
}

impl App {
    pub fn new(config: AgyConfig) -> Self {
        let project_files = collect_project_files(&config.cwd);
        let commands = load_all_commands();
        let skills_count = commands
            .iter()
            .filter(|c| c.description == "Skill / workflow command")
            .count();
        let workspace_info = load_workspace_info(&config.cwd, skills_count);
        let proxy_input = config.proxy.clone().unwrap_or_default();
        let _ = save_current_account();
        let account = AccountState {
            active_email: read_active_email(),
            auth_method: read_auth_method(),
            saved_accounts: list_saved_accounts(),
            quotas: Vec::new(),
            quota_error: None,
            loading_quota: false,
        };
        let usage_stats = UsageStats::load();
        let available_profiles = list_profiles();
        Self {
            config,
            messages: Vec::new(),
            input: String::new(),
            cursor_pos: 0,
            scroll_offset: 0,
            max_scroll: 0,
            auto_scroll: true,
            is_streaming: false,
            show_sidebar: false,
            show_thinking: false,
            show_tool_outputs: false,
            modal: ModalKind::None,
            modal_index: 0,
            slash_index: 0,
            mention_index: 0,
            available_models: vec![
                "gemini-4-hydrogen-high".to_string(),
                "gemini-4-hydrogen-xhigh".to_string(),
                "claude-sonnet-4-6".to_string(),
                "claude-opus-4-6-thinking".to_string(),
            ],
            available_profiles,
            conversations: Vec::new(),
            project_files,
            commands,
            workspace_info,
            session_id: None,
            last_usage: None,
            total_tokens: 0,
            context_tokens: 0,
            status_text: "Ready".to_string(),
            spinner_tick: 0,
            should_quit: false,
            agy_session: None,
            agy_session_key: None,
            prompt_history: Vec::new(),
            history_index: None,
            history_draft: String::new(),
            last_prompt: None,
            pending_permission: None,
            proxy_input,
            proxy_preset_idx: 0,
            search_mode: false,
            search_query: String::new(),
            search_match_idx: 0,
            search_scroll_to_match: false,
            account,
            usage_stats,
            trigger_account_login: false,
        }
    }

    pub fn reset_agy_session(&mut self) {
        if let Some(mut sess) = self.agy_session.take() {
            sess.kill();
        }
        self.agy_session_key = None;
    }

    pub fn cancel_active(&mut self) {
        self.reset_agy_session();
        self.is_streaming = false;
    }

    pub fn insert_char(&mut self, c: char) {
        self.input.insert(self.cursor_pos, c);
        self.cursor_pos += c.len_utf8();
        self.slash_index = 0;
        self.mention_index = 0;
        self.history_index = None;
    }

    pub fn backspace(&mut self) {
        if self.cursor_pos > 0 {
            let prev = self.input[..self.cursor_pos]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.input.remove(prev);
            self.cursor_pos = prev;
            self.slash_index = 0;
            self.mention_index = 0;
            self.history_index = None;
        }
    }

    pub fn delete_char(&mut self) {
        if self.cursor_pos < self.input.len() {
            self.input.remove(self.cursor_pos);
            self.slash_index = 0;
            self.mention_index = 0;
            self.history_index = None;
        }
    }

    pub fn move_cursor_left(&mut self) {
        if self.cursor_pos > 0 {
            self.cursor_pos = self.input[..self.cursor_pos]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
        }
    }

    pub fn move_cursor_right(&mut self) {
        if self.cursor_pos < self.input.len() {
            let next = self.input[self.cursor_pos..]
                .char_indices()
                .nth(1)
                .map(|(i, _)| self.cursor_pos + i)
                .unwrap_or(self.input.len());
            self.cursor_pos = next;
        }
    }

    pub fn move_cursor_home(&mut self) {
        self.cursor_pos = 0;
    }

    pub fn move_cursor_end(&mut self) {
        self.cursor_pos = self.input.len();
    }

    pub fn take_input(&mut self) -> String {
        let text = self.input.trim().to_string();
        if !text.is_empty() && self.prompt_history.last().map(|s| s.as_str()) != Some(&text) {
            self.prompt_history.push(text.clone());
        }
        self.input.clear();
        self.cursor_pos = 0;
        self.slash_index = 0;
        self.mention_index = 0;
        self.history_index = None;
        self.history_draft.clear();
        text
    }

    pub fn history_prev(&mut self) {
        if self.prompt_history.is_empty() {
            return;
        }
        let new_idx = match self.history_index {
            None => {
                self.history_draft = self.input.clone();
                self.prompt_history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_index = Some(new_idx);
        self.input = self.prompt_history[new_idx].clone();
        self.cursor_pos = self.input.len();
    }

    pub fn history_next(&mut self) {
        let Some(idx) = self.history_index else {
            return;
        };
        if idx + 1 < self.prompt_history.len() {
            let new_idx = idx + 1;
            self.history_index = Some(new_idx);
            self.input = self.prompt_history[new_idx].clone();
        } else {
            self.history_index = None;
            self.input = std::mem::take(&mut self.history_draft);
        }
        self.cursor_pos = self.input.len();
    }

    pub fn active_mention_query(&self) -> Option<(usize, &str)> {
        let before = &self.input[..self.cursor_pos];
        let at_pos = before.rfind('@')?;
        if at_pos > 0 {
            let prev = before[..at_pos].chars().next_back()?;
            if !prev.is_whitespace() {
                return None;
            }
        }
        let query = &before[at_pos + 1..];
        if query.contains(char::is_whitespace) {
            return None;
        }
        Some((at_pos, query))
    }

    pub fn filter_mentions(&self) -> Vec<&str> {
        let Some((_, query)) = self.active_mention_query() else {
            return Vec::new();
        };
        let q = query.to_lowercase();
        self.project_files
            .iter()
            .filter(|f| q.is_empty() || f.to_lowercase().contains(&q))
            .take(15)
            .map(String::as_str)
            .collect()
    }

    pub fn apply_mention(&mut self, path: &str) {
        let Some((at_pos, _)) = self.active_mention_query() else {
            return;
        };
        let replacement = format!("@{path} ");
        self.input
            .replace_range(at_pos..self.cursor_pos, &replacement);
        self.cursor_pos = at_pos + replacement.len();
        self.mention_index = 0;
    }

    pub fn handle_agy_event(&mut self, ev: AgyEvent) {
        match ev {
            AgyEvent::SessionInit(sid) => {
                self.session_id = Some(sid);
            }
            AgyEvent::TextDelta(delta) => {
                self.is_streaming = true;
                self.status_text = "Streaming...".to_string();
                if let Some(ChatItem::Assistant(last)) = self.messages.last_mut() {
                    last.push_str(&delta);
                } else {
                    self.messages.push(ChatItem::Assistant(delta));
                }
                self.auto_scroll = true;
            }
            AgyEvent::ThinkingDelta(delta) => {
                self.is_streaming = true;
                self.status_text = "Thinking...".to_string();
                if let Some(ChatItem::Thinking(last)) = self.messages.last_mut() {
                    last.push_str(&delta);
                } else {
                    self.messages.push(ChatItem::Thinking(delta));
                }
                self.auto_scroll = true;
            }
            AgyEvent::ToolUse { name, input } => {
                self.status_text = format!("Running tool: {name}");
                let preview = extract_tool_preview(&input);
                self.messages.push(ChatItem::ToolCall {
                    name,
                    preview,
                    output: String::new(),
                    status: ToolStatus::Running,
                });
                self.auto_scroll = true;
            }
            AgyEvent::ToolResult {
                name,
                output,
                is_error,
            } => {
                if is_error && output.contains("headless mode cannot prompt for") {
                    let rule = extract_permission_rule(&output, &name);
                    self.pending_permission = Some(PendingPermission {
                        tool_name: name.clone(),
                        rule,
                    });
                    self.modal = ModalKind::PermissionPrompt;
                    self.modal_index = 0;
                }
                let status = if is_error {
                    ToolStatus::Error
                } else {
                    ToolStatus::Done
                };
                if let Some(ChatItem::ToolCall {
                    status: st,
                    output: out,
                    ..
                }) = self.messages.iter_mut().rev().find(|item| {
                    matches!(
                        item,
                        ChatItem::ToolCall {
                            name: n,
                            status: ToolStatus::Running,
                            ..
                        } if n == &name
                    )
                }) {
                    *st = status;
                    *out = output;
                } else if let Some(ChatItem::ToolCall {
                    status: st,
                    output: out,
                    ..
                }) = self.messages.iter_mut().rev().find(|item| {
                    matches!(
                        item,
                        ChatItem::ToolCall {
                            status: ToolStatus::Running,
                            ..
                        }
                    )
                }) {
                    *st = status;
                    *out = output;
                } else {
                    self.messages.push(ChatItem::ToolCall {
                        name,
                        preview: String::new(),
                        output,
                        status,
                    });
                }
                self.auto_scroll = true;
            }
            AgyEvent::TurnComplete { session_id, usage } => {
                self.is_streaming = false;
                self.status_text = "Ready".to_string();
                if let Some(sid) = session_id {
                    self.session_id = Some(sid);
                }
                if let Some(u) = usage {
                    self.total_tokens = self.total_tokens.saturating_add(u.total_tokens);
                    self.context_tokens = u.input_tokens.saturating_add(u.cache_read_tokens);
                    self.usage_stats.record(u.total_tokens);
                    self.last_usage = Some(u);
                }
            }
            AgyEvent::Error(err) => {
                self.is_streaming = false;
                self.status_text = "Error".to_string();
                self.messages.push(ChatItem::Error(err));
                self.auto_scroll = true;
            }
            AgyEvent::ProcessExited { success, code } => {
                self.agy_session = None;
                self.agy_session_key = None;
                if self.is_streaming {
                    self.is_streaming = false;
                    if success {
                        self.status_text = "Ready".to_string();
                    } else {
                        self.status_text = match code {
                            Some(c) => format!("Exited ({c})"),
                            None => "Exited".to_string(),
                        };
                    }
                }
            }
            AgyEvent::Cancelled => {
                self.is_streaming = false;
                self.agy_session = None;
                self.agy_session_key = None;
                self.status_text = "Cancelled".to_string();
                self.messages
                    .push(ChatItem::System("Request cancelled.".to_string()));
                self.auto_scroll = true;
            }
        }
    }
}

fn extract_permission_rule(output: &str, tool_name: &str) -> String {
    if let Some(idx) = output.find("required the \"") {
        let rest = &output[idx + "required the \"".len()..];
        if let Some(end) = rest.find('"') {
            let perm = &rest[..end];
            if perm == "mcp" {
                return "mcp(*)".to_string();
            }
            return format!("{perm}(*)");
        }
    }
    if tool_name == "call_mcp_tool" {
        "mcp(*)".to_string()
    } else {
        format!("{tool_name}(*)")
    }
}

fn extract_tool_preview(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
        if let (Some(Value::String(srv)), Some(Value::String(tool))) =
            (map.get("ServerName"), map.get("ToolName"))
        {
            return format!("{srv}/{tool}");
        }
        for key in [
            "file_path",
            "path",
            "TargetFile",
            "AbsolutePath",
            "DirectoryPath",
            "command",
            "CommandLine",
            "query",
            "Query",
            "pattern",
            "Pattern",
            "url",
            "Url",
            "ToolName",
            "ServerName",
        ] {
            if let Some(Value::String(s)) = map.get(key) {
                return truncate_str(s.lines().next().unwrap_or(""), 70);
            }
        }
        if let Some((k, v)) = map.iter().next() {
            let val_str = match v {
                Value::String(s) => s.lines().next().unwrap_or("").to_string(),
                other => other.to_string(),
            };
            return truncate_str(&format!("{k}: {val_str}"), 70);
        }
    }
    truncate_str(trimmed.lines().next().unwrap_or(""), 70)
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

pub fn collect_project_files(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with('.')
                || name_str == "target"
                || name_str == "node_modules"
                || name_str == "Library"
            {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(root) {
                files.push(rel.display().to_string());
                if files.len() >= 600 {
                    files.sort();
                    return files;
                }
            }
        }
    }
    files.sort();
    files
}
