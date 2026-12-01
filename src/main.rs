mod account;
mod agy;
mod app;
mod commands;
mod ui;

use account::{
    ModelQuota, fetch_account_quota, list_saved_accounts, read_active_email, read_auth_method,
    save_current_account, switch_account,
};

use agy::{
    AgyConfig, AgyEvent, AgySession, ConversationSummary, SessionKey, add_permission_rule,
    apply_profile, fetch_conversations, fetch_models, list_profiles,
};
use anyhow::Result;
use app::{App, ChatItem, ModalKind, ToolStatus};
use crossterm::{
    event::{Event, EventStream, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use futures::StreamExt;
use ratatui::{Terminal, backend::CrosstermBackend};
use std::io;
use std::io::Write;
use std::process::{Command as StdCommand, Stdio};
use tokio::sync::mpsc;

#[tokio::main]
async fn main() -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = run_app(&mut terminal).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    if let Err(err) = res {
        eprintln!("Error: {err:?}");
    }
    Ok(())
}

async fn run_app(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    let config = AgyConfig::load();
    let mut app = App::new(config.clone());

    let (agy_tx, mut agy_rx) = mpsc::unbounded_channel::<AgyEvent>();

    let (models_tx, mut models_rx) = mpsc::unbounded_channel::<Vec<String>>();
    tokio::spawn(async move {
        let models = fetch_models().await;
        let _ = models_tx.send(models);
    });

    let (conv_tx, mut conv_rx) = mpsc::unbounded_channel::<Vec<ConversationSummary>>();
    let conv_tx_init = conv_tx.clone();
    tokio::spawn(async move {
        let convs = fetch_conversations().await;
        let _ = conv_tx_init.send(convs);
    });

    let (quota_tx, mut quota_rx) =
        mpsc::unbounded_channel::<Result<Vec<ModelQuota>, String>>();

    let mut reader = EventStream::new();
    let mut tick_interval = tokio::time::interval(std::time::Duration::from_millis(80));

    loop {
        terminal.draw(|f| ui::draw(f, &mut app))?;

        if app.should_quit {
            break;
        }

        if app.trigger_account_login {
            app.trigger_account_login = false;
            run_interactive_agy_login(terminal, &mut app, &quota_tx)?;
            continue;
        }

        tokio::select! {
            _ = tick_interval.tick() => {
                if app.is_streaming {
                    app.spinner_tick = app.spinner_tick.wrapping_add(1);
                }
            }
            Some(Ok(event)) = reader.next() => {
                if let Event::Key(key) = event {
                    handle_key(&mut app, key, &agy_tx, &conv_tx, &quota_tx).await;
                }
            }
            Some(ev) = agy_rx.recv() => {
                app.handle_agy_event(ev);
            }
            Some(models) = models_rx.recv() => {
                if !models.is_empty() {
                    app.available_models = models;
                }
            }
            Some(convs) = conv_rx.recv() => {
                app.conversations = convs;
            }
            Some(res) = quota_rx.recv() => {
                app.account.loading_quota = false;
                match res {
                    Ok(quotas) => {
                        app.account.quotas = quotas;
                        app.account.quota_error = None;
                    }
                    Err(e) => {
                        app.account.quota_error = Some(e);
                    }
                }
            }
        }
    }

    Ok(())
}

fn spawn_quota_refresh(
    app: &mut App,
    quota_tx: &mpsc::UnboundedSender<Result<Vec<ModelQuota>, String>>,
) {
    app.account.loading_quota = true;
    app.account.quota_error = None;
    let proxy = app.config.proxy.clone();
    let tx = quota_tx.clone();
    tokio::spawn(async move {
        let res = fetch_account_quota(proxy).await;
        let _ = tx.send(res);
    });
}

fn run_interactive_agy_login(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    quota_tx: &mpsc::UnboundedSender<Result<Vec<ModelQuota>, String>>,
) -> Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    println!("Launching `agy` — use /logout and log in with another account, then /exit to return to agycode.");

    let mut cmd = StdCommand::new("agy");
    cmd.current_dir(&app.config.cwd);
    if let Some(ref p) = app.config.proxy {
        cmd.env("HTTP_PROXY", p)
            .env("HTTPS_PROXY", p)
            .env("ALL_PROXY", p)
            .env("http_proxy", p)
            .env("https_proxy", p)
            .env("all_proxy", p)
            .env("NODE_USE_ENV_PROXY", "1")
            .env("npm_config_proxy", p)
            .env("npm_config_https_proxy", p);
    }
    let _ = cmd.status();

    enable_raw_mode()?;
    execute!(terminal.backend_mut(), EnterAlternateScreen)?;
    terminal.clear()?;

    let _ = save_current_account();
    app.account.active_email = read_active_email();
    app.account.auth_method = read_auth_method();
    app.account.saved_accounts = list_saved_accounts();
    spawn_quota_refresh(app, quota_tx);
    Ok(())
}

async fn handle_key(
    app: &mut App,
    key: KeyEvent,
    agy_tx: &mpsc::UnboundedSender<AgyEvent>,
    conv_tx: &mpsc::UnboundedSender<Vec<ConversationSummary>>,
    quota_tx: &mpsc::UnboundedSender<Result<Vec<ModelQuota>, String>>,
) {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.cancel_active();
        app.should_quit = true;
        return;
    }

    if app.modal != ModalKind::None {
        handle_modal_key(app, key, agy_tx, quota_tx);
        return;
    }

    if app.search_mode {
        match (key.modifiers, key.code) {
            (_, KeyCode::Esc) => {
                app.search_mode = false;
                app.search_query.clear();
                app.search_match_idx = 0;
                app.search_scroll_to_match = false;
            }
            (_, KeyCode::Enter) | (_, KeyCode::Down) => {
                app.search_match_idx = app.search_match_idx.saturating_add(1);
                app.search_scroll_to_match = true;
            }
            (_, KeyCode::Up) => {
                app.search_match_idx = app.search_match_idx.saturating_sub(1);
                app.search_scroll_to_match = true;
            }
            (_, KeyCode::Backspace) => {
                app.search_query.pop();
                app.search_match_idx = 0;
                app.search_scroll_to_match = true;
            }
            (_, KeyCode::Char(c)) => {
                app.search_query.push(c);
                app.search_match_idx = 0;
                app.search_scroll_to_match = true;
            }
            _ => {}
        }
        return;
    }

    let slash_active = app.input.starts_with('/') && !app.input.contains(' ') && !app.input.contains('\n');
    let mention_active = !slash_active && !app.filter_mentions().is_empty();

    match (key.modifiers, key.code) {
        (_, KeyCode::Esc) if app.is_streaming => {
            app.cancel_active();
        }
        (KeyModifiers::CONTROL, KeyCode::Char('f')) => {
            app.search_mode = true;
            app.search_match_idx = 0;
            app.search_scroll_to_match = true;
            app.auto_scroll = false;
        }
        (KeyModifiers::CONTROL, KeyCode::Char('p')) => {
            app.modal = ModalKind::CommandPalette;
            app.modal_index = 0;
        }
        (KeyModifiers::CONTROL, KeyCode::Char('b')) => {
            app.show_sidebar = !app.show_sidebar;
        }
        (KeyModifiers::CONTROL, KeyCode::Char('t')) => {
            app.show_thinking = !app.show_thinking;
        }
        (KeyModifiers::CONTROL, KeyCode::Char('o')) => {
            app.show_tool_outputs = !app.show_tool_outputs;
        }
        (_, KeyCode::F(2)) => {
            app.account.active_email = read_active_email();
            app.account.auth_method = read_auth_method();
            app.account.saved_accounts = list_saved_accounts();
            app.modal = ModalKind::Account;
            app.modal_index = 0;
            spawn_quota_refresh(app, quota_tx);
        }
        (KeyModifiers::CONTROL, KeyCode::Char('l')) => {
            app.messages.clear();
            app.scroll_offset = 0;
            app.max_scroll = 0;
        }
        (KeyModifiers::ALT, KeyCode::Enter) | (KeyModifiers::SHIFT, KeyCode::Enter) => {
            app.insert_char('\n');
        }
        (_, KeyCode::Up) if slash_active => {
            app.slash_index = app.slash_index.saturating_sub(1);
        }
        (_, KeyCode::Down) if slash_active => {
            let count = commands::filter_commands(&app.commands, &app.input).len();
            if app.slash_index + 1 < count {
                app.slash_index += 1;
            }
        }
        (_, KeyCode::Tab) if slash_active => {
            let matches = commands::filter_commands(&app.commands, &app.input);
            if let Some(cmd) = matches.get(app.slash_index) {
                app.input = format!("{} ", cmd.name);
                app.cursor_pos = app.input.len();
                app.slash_index = 0;
            }
        }
        (_, KeyCode::Up) if mention_active => {
            app.mention_index = app.mention_index.saturating_sub(1);
        }
        (_, KeyCode::Down) if mention_active => {
            let count = app.filter_mentions().len();
            if app.mention_index + 1 < count {
                app.mention_index += 1;
            }
        }
        (_, KeyCode::Tab) if mention_active => {
            let matches: Vec<String> = app
                .filter_mentions()
                .into_iter()
                .map(str::to_string)
                .collect();
            if let Some(path) = matches.get(app.mention_index) {
                app.apply_mention(path);
            }
        }
        (KeyModifiers::CONTROL, KeyCode::Char('u')) => {
            app.auto_scroll = false;
            app.scroll_offset = app.scroll_offset.saturating_sub(12);
        }
        (KeyModifiers::CONTROL, KeyCode::Char('d')) => {
            app.scroll_offset = app.scroll_offset.saturating_add(12).min(app.max_scroll);
            if app.scroll_offset >= app.max_scroll {
                app.auto_scroll = true;
            }
        }
        (KeyModifiers::CONTROL | KeyModifiers::SHIFT | KeyModifiers::ALT, KeyCode::Up) => {
            app.auto_scroll = false;
            app.scroll_offset = app.scroll_offset.saturating_sub(3);
        }
        (KeyModifiers::CONTROL | KeyModifiers::SHIFT | KeyModifiers::ALT, KeyCode::Down) => {
            app.scroll_offset = app.scroll_offset.saturating_add(3).min(app.max_scroll);
            if app.scroll_offset >= app.max_scroll {
                app.auto_scroll = true;
            }
        }
        (KeyModifiers::CONTROL, KeyCode::Home) => {
            app.auto_scroll = false;
            app.scroll_offset = 0;
        }
        (KeyModifiers::CONTROL, KeyCode::End) => {
            app.scroll_offset = app.max_scroll;
            app.auto_scroll = true;
        }
        (_, KeyCode::Up) => {
            if app.prompt_history.is_empty() {
                app.auto_scroll = false;
                app.scroll_offset = app.scroll_offset.saturating_sub(3);
            } else {
                app.history_prev();
            }
        }
        (_, KeyCode::Down) => {
            if app.prompt_history.is_empty() {
                app.scroll_offset = app.scroll_offset.saturating_add(3).min(app.max_scroll);
                if app.scroll_offset >= app.max_scroll {
                    app.auto_scroll = true;
                }
            } else {
                app.history_next();
            }
        }
        (_, KeyCode::Enter) => {
            let text = app.take_input();
            if text.is_empty() {
                return;
            }
            if let Some(shell_cmd) = text.strip_prefix('!') {
                let cmd_str = shell_cmd.trim();
                if !cmd_str.is_empty() {
                    run_direct_shell(app, cmd_str);
                }
                return;
            }
            if handle_local_command(app, &text, conv_tx, quota_tx) {
                return;
            }
            if app.is_streaming {
                app.messages.push(ChatItem::System(
                    "Already streaming a response. Press Esc to cancel first.".to_string(),
                ));
                app.auto_scroll = true;
                return;
            }
            app.messages.push(ChatItem::User(text.clone()));
            app.last_prompt = Some(text.clone());
            start_agy_turn(app, &text, false, agy_tx);
        }
        (_, KeyCode::Backspace) => app.backspace(),
        (_, KeyCode::Delete) => app.delete_char(),
        (_, KeyCode::Left) => app.move_cursor_left(),
        (_, KeyCode::Right) => app.move_cursor_right(),
        (_, KeyCode::Home) => app.move_cursor_home(),
        (_, KeyCode::End) => app.move_cursor_end(),
        (_, KeyCode::PageUp) => {
            app.auto_scroll = false;
            app.scroll_offset = app.scroll_offset.saturating_sub(8);
        }
        (_, KeyCode::PageDown) => {
            app.scroll_offset = app.scroll_offset.saturating_add(8).min(app.max_scroll);
            if app.scroll_offset >= app.max_scroll {
                app.auto_scroll = true;
            }
        }
        (_, KeyCode::Char(c)) => app.insert_char(c),
        _ => {}
    }
}

fn start_agy_turn(
    app: &mut App,
    text: &str,
    force_skip_permissions: bool,
    agy_tx: &mpsc::UnboundedSender<AgyEvent>,
) {
    app.auto_scroll = true;
    app.is_streaming = true;
    app.status_text = "Thinking...".to_string();

    let desired_key = SessionKey::from_config(&app.config, force_skip_permissions);
    if app.agy_session.is_none() || app.agy_session_key.as_ref() != Some(&desired_key) {
        app.reset_agy_session();
        match AgySession::spawn(
            &app.config,
            app.session_id.as_deref(),
            force_skip_permissions,
            agy_tx.clone(),
        ) {
            Ok(sess) => {
                app.agy_session = Some(sess);
                app.agy_session_key = Some(desired_key.clone());
            }
            Err(e) => {
                app.messages.push(ChatItem::Error(format!("Send failed: {e}")));
                app.is_streaming = false;
                app.status_text = "Error".to_string();
                return;
            }
        }
    }

    if let Some(ref sess) = app.agy_session {
        if let Err(e) = sess.send_user_message(text) {
            // Process may have exited; respawn once
            app.reset_agy_session();
            match AgySession::spawn(
                &app.config,
                app.session_id.as_deref(),
                force_skip_permissions,
                agy_tx.clone(),
            ) {
                Ok(new_sess) => {
                    if let Err(e2) = new_sess.send_user_message(text) {
                        app.messages.push(ChatItem::Error(format!("Send failed: {e2}")));
                        app.is_streaming = false;
                        app.status_text = "Error".to_string();
                        return;
                    }
                    app.agy_session = Some(new_sess);
                    app.agy_session_key = Some(desired_key);
                }
                Err(_) => {
                    app.messages.push(ChatItem::Error(format!("Send failed: {e}")));
                    app.is_streaming = false;
                    app.status_text = "Error".to_string();
                }
            }
        }
    }
}

fn run_direct_shell(app: &mut App, cmd_str: &str) {
    app.messages.push(ChatItem::User(format!("!{cmd_str}")));
    let mut cmd = StdCommand::new("bash");
    cmd.args(["-lc", cmd_str]).current_dir(&app.config.cwd);
    if let Some(ref p) = app.config.proxy {
        cmd.env("HTTP_PROXY", p)
            .env("HTTPS_PROXY", p)
            .env("ALL_PROXY", p)
            .env("http_proxy", p)
            .env("https_proxy", p)
            .env("all_proxy", p)
            .env("NODE_USE_ENV_PROXY", "1")
            .env("npm_config_proxy", p)
            .env("npm_config_https_proxy", p);
    }
    match cmd.output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let combined = match (stdout.trim().is_empty(), stderr.trim().is_empty()) {
                (false, false) => format!("{}\n{}", stdout.trim_end(), stderr.trim_end()),
                (false, true) => stdout.trim_end().to_string(),
                (true, false) => stderr.trim_end().to_string(),
                (true, true) => "(no output)".to_string(),
            };
            let status = if out.status.success() {
                ToolStatus::Done
            } else {
                ToolStatus::Error
            };
            app.messages.push(ChatItem::ToolCall {
                name: "shell".to_string(),
                preview: cmd_str.to_string(),
                output: combined,
                status,
            });
            app.show_tool_outputs = true;
        }
        Err(e) => {
            app.messages
                .push(ChatItem::Error(format!("Shell failed: {e}")));
        }
    }
    app.auto_scroll = true;
}

fn handle_local_command(
    app: &mut App,
    text: &str,
    conv_tx: &mpsc::UnboundedSender<Vec<ConversationSummary>>,
    quota_tx: &mpsc::UnboundedSender<Result<Vec<ModelQuota>, String>>,
) -> bool {
    let mut parts = text.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("");
    let arg = parts.next().map(str::trim).filter(|s| !s.is_empty());

    match cmd {
        "/exit" | "/quit" => {
            app.cancel_active();
            app.should_quit = true;
            true
        }
        "/clear" => {
            app.messages.clear();
            app.scroll_offset = 0;
            app.max_scroll = 0;
            true
        }
        "/new" => {
            app.cancel_active();
            app.messages.clear();
            app.session_id = None;
            app.last_usage = None;
            app.total_tokens = 0;
            app.scroll_offset = 0;
            app.max_scroll = 0;
            app.project_files = app::collect_project_files(&app.config.cwd);
            app.status_text = "Ready".to_string();
            app.messages
                .push(ChatItem::System("Started new session.".to_string()));
            true
        }
        "/resume" => {
            if let Some(id) = arg {
                app.reset_agy_session();
                app.session_id = Some(id.to_string());
                app.messages
                    .push(ChatItem::System(format!("Resumed session {id}")));
            } else {
                let tx = conv_tx.clone();
                tokio::spawn(async move {
                    let convs = fetch_conversations().await;
                    let _ = tx.send(convs);
                });
                app.modal = ModalKind::SessionPicker;
                app.modal_index = 0;
            }
            true
        }
        "/continue" => {
            if let Some(first) = app.conversations.first().cloned() {
                app.reset_agy_session();
                app.session_id = Some(first.id);
                app.messages.push(ChatItem::System(format!(
                    "Continuing session: {}",
                    first.label
                )));
            } else {
                app.messages.push(ChatItem::System(
                    "No saved conversations found yet. Try /resume.".to_string(),
                ));
            }
            true
        }
        "/sidebar" => {
            app.show_sidebar = !app.show_sidebar;
            true
        }
        "/profile" => {
            app.available_profiles = list_profiles();
            if let Some(name) = arg {
                match apply_profile(name) {
                    Ok(()) => {
                        app.config.profile = Some(name.to_string());
                        app.config.save();
                        app.reset_agy_session();
                        app.messages
                            .push(ChatItem::System(format!("Switched profile to `{name}`")));
                    }
                    Err(e) => {
                        app.messages.push(ChatItem::Error(format!("{e}")));
                    }
                }
            } else {
                app.modal = ModalKind::ProfilePicker;
                app.modal_index = app
                    .config
                    .profile
                    .as_deref()
                    .and_then(|cur| app.available_profiles.iter().position(|p| p == cur))
                    .unwrap_or(0);
            }
            true
        }
        "/model" => {
            if let Some(m) = arg {
                app.config.model = Some(m.to_string());
                app.config.save();
                app.reset_agy_session();
                app.messages
                    .push(ChatItem::System(format!("Switched model to {m}")));
            } else {
                app.modal = ModalKind::ModelPicker;
                app.modal_index = 0;
            }
            true
        }
        "/mode" => {
            if let Some(m) = arg {
                if ["default", "auto", "accept-edits", "plan"].contains(&m) {
                    app.config.mode = m.to_string();
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System(format!("Switched mode to {m}")));
                } else {
                    app.messages.push(ChatItem::Error(format!(
                        "Unknown mode `{m}`. Expected: default, auto, accept-edits, plan"
                    )));
                }
            } else {
                app.modal = ModalKind::ModePicker;
                app.modal_index = 0;
            }
            true
        }
        "/effort" => {
            if let Some(e) = arg {
                if ["low", "medium", "high", "xhigh", "max"].contains(&e) {
                    app.config.effort = e.to_string();
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System(format!("Switched effort to {e}")));
                } else {
                    app.messages.push(ChatItem::Error(format!(
                        "Unknown effort `{e}`. Expected: low, medium, high, xhigh, max"
                    )));
                }
            } else {
                app.modal = ModalKind::EffortPicker;
                app.modal_index = 0;
            }
            true
        }
        "/agent" => {
            if let Some(a) = arg {
                if a == "default" || a == "none" {
                    app.config.agent = None;
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System("Cleared custom agent.".to_string()));
                } else {
                    app.config.agent = Some(a.to_string());
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System(format!("Switched agent to {a}")));
                }
            } else {
                let current = app.config.agent.as_deref().unwrap_or("default");
                app.messages.push(ChatItem::System(format!(
                    "Current agent: {current}. Usage: /agent <name> or /agent default"
                )));
            }
            true
        }
        "/permissions" => {
            app.config.skip_permissions = !app.config.skip_permissions;
            app.config.save();
            app.reset_agy_session();
            let state = if app.config.skip_permissions {
                "skip-permissions (auto-approve all tools)"
            } else {
                "normal (respect mode permissions)"
            };
            app.messages
                .push(ChatItem::System(format!("Permissions: {state}")));
            true
        }
        "/proxy" => {
            if let Some(p) = arg {
                if p == "off" || p == "none" || p == "clear" {
                    app.config.proxy = None;
                    app.proxy_input.clear();
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System("Proxy cleared.".to_string()));
                } else {
                    app.config.proxy = Some(p.to_string());
                    app.proxy_input = p.to_string();
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System(format!("Proxy set to {p}")));
                }
            } else {
                app.proxy_input = app.config.proxy.clone().unwrap_or_default();
                app.modal = ModalKind::ProxyEditor;
                app.modal_index = 0;
            }
            true
        }
        "/account" => {
            app.account.active_email = read_active_email();
            app.account.auth_method = read_auth_method();
            app.account.saved_accounts = list_saved_accounts();
            app.modal = ModalKind::Account;
            app.modal_index = 0;
            spawn_quota_refresh(app, quota_tx);
            true
        }
        "/cost" | "/context" => {
            if let Some(ref u) = app.last_usage {
                let msg = format!(
                    "Last turn: {} in / {} out / {} thinking / {} cached (total: {}, {:.1}s)\nSession total: {} tokens",
                    u.input_tokens,
                    u.output_tokens,
                    u.thinking_tokens,
                    u.cache_read_tokens,
                    u.total_tokens,
                    u.duration_seconds,
                    app.total_tokens
                );
                app.messages.push(ChatItem::System(msg));
            } else {
                app.messages.push(ChatItem::System(format!(
                    "Session total: {} tokens (no completed turns yet)",
                    app.total_tokens
                )));
            }
            app.auto_scroll = true;
            true
        }
        "/copy" => {
            let last_assistant = app.messages.iter().rev().find_map(|m| {
                if let ChatItem::Assistant(t) = m {
                    Some(t.as_str())
                } else {
                    None
                }
            });
            match last_assistant {
                Some(content) => {
                    if copy_to_clipboard(content) {
                        app.messages.push(ChatItem::System(
                            "Copied last response to clipboard.".to_string(),
                        ));
                    } else {
                        app.messages.push(ChatItem::Error(
                            "Clipboard copy failed (install wl-copy or xclip).".to_string(),
                        ));
                    }
                }
                None => {
                    app.messages
                        .push(ChatItem::System("No assistant response to copy.".to_string()));
                }
            }
            app.auto_scroll = true;
            true
        }
        "/diff" => {
            match StdCommand::new("git")
                .args(["diff"])
                .current_dir(&app.config.cwd)
                .output()
            {
                Ok(out) if out.status.success() => {
                    let diff = String::from_utf8_lossy(&out.stdout).to_string();
                    if diff.trim().is_empty() {
                        app.messages
                            .push(ChatItem::System("Working tree clean (no unstaged diff).".to_string()));
                    } else {
                        app.messages.push(ChatItem::Diff(diff));
                    }
                }
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr).to_string();
                    app.messages
                        .push(ChatItem::Error(format!("git diff failed: {}", err.trim())));
                }
                Err(e) => {
                    app.messages
                        .push(ChatItem::Error(format!("Failed to run git: {e}")));
                }
            }
            app.auto_scroll = true;
            true
        }
        "/status" => {
            let sid = app.session_id.as_deref().unwrap_or("new");
            let model = app.config.model.as_deref().unwrap_or("default");
            let profile = app.config.profile.as_deref().unwrap_or("default");
            let agent = app.config.agent.as_deref().unwrap_or("default");
            let perms = if app.config.skip_permissions {
                "skip-all"
            } else {
                "normal"
            };
            let proxy = app.config.proxy.as_deref().unwrap_or("none");
            let info = format!(
                "session: {sid}\nmodel:   {model}\nprofile: {profile}\nagent:   {agent}\nmode:    {}\neffort:  {}\nperms:   {perms}\nproxy:   {proxy}\ntokens:  {}\ncwd:     {}",
                app.config.mode,
                app.config.effort,
                app.total_tokens,
                app.config.cwd.display()
            );
            app.messages.push(ChatItem::System(info));
            app.auto_scroll = true;
            true
        }
        "/help" => {
            let list = app
                .commands
                .iter()
                .map(|c| format!("{} — {}", c.name, c.description))
                .collect::<Vec<_>>()
                .join("\n");
            let keys = "\nShortcuts: !cmd shell | Ctrl+P palette | Ctrl+B sidebar | Ctrl+T thinking | Ctrl+O tool output | Ctrl+L clear | @ file | Alt+Enter newline | Esc cancel | PageUp/Down, Ctrl+U/D, Shift+↑/↓ scroll | Ctrl+C quit";
            app.messages.push(ChatItem::System(format!("{list}{keys}")));
            app.auto_scroll = true;
            true
        }
        _ => false,
    }
}

fn copy_to_clipboard(text: &str) -> bool {
    for (cmd, args) in [
        ("wl-copy", vec![]),
        ("xclip", vec!["-selection", "clipboard"]),
        ("xsel", vec!["--clipboard", "--input"]),
    ] {
        if let Ok(mut child) = StdCommand::new(cmd)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if let Ok(status) = child.wait() {
                if status.success() {
                    return true;
                }
            }
        }
    }
    false
}

fn handle_modal_key(
    app: &mut App,
    key: KeyEvent,
    agy_tx: &mpsc::UnboundedSender<AgyEvent>,
    quota_tx: &mpsc::UnboundedSender<Result<Vec<ModelQuota>, String>>,
) {
    if app.modal == ModalKind::Account {
        let max_len = app.account.saved_accounts.len().max(1);
        match key.code {
            KeyCode::Esc => app.modal = ModalKind::None,
            KeyCode::Up | KeyCode::Char('k') => {
                app.modal_index = app.modal_index.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if app.modal_index + 1 < max_len {
                    app.modal_index += 1;
                }
            }
            KeyCode::Char('r') => {
                spawn_quota_refresh(app, quota_tx);
            }
            KeyCode::Char('s') => {
                if let Ok(Some(email)) = save_current_account() {
                    app.account.saved_accounts = list_saved_accounts();
                    app.messages.push(ChatItem::System(format!(
                        "Saved account profile: {email}"
                    )));
                }
            }
            KeyCode::Char('n') => {
                app.modal = ModalKind::None;
                app.trigger_account_login = true;
            }
            KeyCode::Enter => {
                if let Some(email) = app.account.saved_accounts.get(app.modal_index).cloned() {
                    match switch_account(&email) {
                        Ok(()) => {
                            app.account.active_email = read_active_email();
                            app.account.auth_method = read_auth_method();
                            app.account.saved_accounts = list_saved_accounts();
                            app.reset_agy_session();
                            app.session_id = None;
                            app.messages.push(ChatItem::System(format!(
                                "Switched account to {email} (started fresh session)"
                            )));
                            spawn_quota_refresh(app, quota_tx);
                        }
                        Err(e) => {
                            app.messages.push(ChatItem::Error(format!(
                                "Failed to switch account: {e}"
                            )));
                        }
                    }
                }
            }
            _ => {}
        }
        return;
    }

    if app.modal == ModalKind::ProxyEditor {
        let presets = [
            "http://127.0.0.1:40000",
            "socks5://127.0.0.1:1080",
            "http://127.0.0.1:7890",
            "",
        ];
        match key.code {
            KeyCode::Esc => app.modal = ModalKind::None,
            KeyCode::Tab => {
                app.proxy_preset_idx = (app.proxy_preset_idx + 1) % presets.len();
                app.proxy_input = presets[app.proxy_preset_idx].to_string();
            }
            KeyCode::Backspace => {
                app.proxy_input.pop();
            }
            KeyCode::Enter => {
                let val = app.proxy_input.trim().to_string();
                if val.is_empty() {
                    app.config.proxy = None;
                    app.messages
                        .push(ChatItem::System("Proxy disabled.".to_string()));
                } else {
                    app.config.proxy = Some(val.clone());
                    app.messages
                        .push(ChatItem::System(format!("Proxy set to {val}")));
                }
                app.config.save();
                app.reset_agy_session();
                app.modal = ModalKind::None;
            }
            KeyCode::Char(c) => {
                app.proxy_input.push(c);
            }
            _ => {}
        }
        return;
    }

    let max_len = match app.modal {
        ModalKind::CommandPalette => 10,
        ModalKind::ModelPicker => app.available_models.len().max(1),
        ModalKind::ProfilePicker => app.available_profiles.len().max(1),
        ModalKind::ModePicker => 4,
        ModalKind::EffortPicker => 5,
        ModalKind::SessionPicker => app.conversations.len().max(1),
        ModalKind::PermissionPrompt => 3,
        ModalKind::Account | ModalKind::ProxyEditor | ModalKind::None => 0,
    };

    match key.code {
        KeyCode::Esc => {
            app.pending_permission = None;
            app.modal = ModalKind::None;
        }
        KeyCode::Up | KeyCode::Char('k') => {
            app.modal_index = app.modal_index.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if app.modal_index + 1 < max_len {
                app.modal_index += 1;
            }
        }
        KeyCode::Enter => match app.modal {
            ModalKind::CommandPalette => match app.modal_index {
                0 => {
                    app.modal = ModalKind::ModelPicker;
                    app.modal_index = 0;
                }
                1 => {
                    app.available_profiles = list_profiles();
                    app.modal = ModalKind::ProfilePicker;
                    app.modal_index = app
                        .config
                        .profile
                        .as_deref()
                        .and_then(|cur| app.available_profiles.iter().position(|p| p == cur))
                        .unwrap_or(0);
                }
                2 => {
                    app.modal = ModalKind::ModePicker;
                    app.modal_index = 0;
                }
                3 => {
                    app.modal = ModalKind::EffortPicker;
                    app.modal_index = 0;
                }
                4 => {
                    app.modal = ModalKind::SessionPicker;
                    app.modal_index = 0;
                }
                5 => {
                    app.account.active_email = read_active_email();
                    app.account.auth_method = read_auth_method();
                    app.account.saved_accounts = list_saved_accounts();
                    app.modal = ModalKind::Account;
                    app.modal_index = 0;
                    spawn_quota_refresh(app, quota_tx);
                }
                6 => {
                    app.proxy_input = app.config.proxy.clone().unwrap_or_default();
                    app.modal = ModalKind::ProxyEditor;
                    app.modal_index = 0;
                }
                7 => {
                    app.config.skip_permissions = !app.config.skip_permissions;
                    app.config.save();
                    app.reset_agy_session();
                    let state = if app.config.skip_permissions {
                        "enabled"
                    } else {
                        "disabled"
                    };
                    app.messages.push(ChatItem::System(format!(
                        "Skip permissions {state}"
                    )));
                    app.modal = ModalKind::None;
                }
                8 => {
                    app.show_sidebar = !app.show_sidebar;
                    app.modal = ModalKind::None;
                }
                9 => {
                    app.messages.clear();
                    app.scroll_offset = 0;
                    app.max_scroll = 0;
                    app.modal = ModalKind::None;
                }
                _ => app.modal = ModalKind::None,
            },
            ModalKind::ModelPicker => {
                if let Some(m) = app.available_models.get(app.modal_index).cloned() {
                    app.config.model = Some(m.clone());
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System(format!("Switched model to {m}")));
                }
                app.modal = ModalKind::None;
            }
            ModalKind::ProfilePicker => {
                if let Some(name) = app.available_profiles.get(app.modal_index).cloned() {
                    match apply_profile(&name) {
                        Ok(()) => {
                            app.config.profile = Some(name.clone());
                            app.config.save();
                            app.reset_agy_session();
                            app.messages
                                .push(ChatItem::System(format!("Switched profile to `{name}`")));
                        }
                        Err(e) => {
                            app.messages.push(ChatItem::Error(format!("{e}")));
                        }
                    }
                }
                app.modal = ModalKind::None;
            }
            ModalKind::ModePicker => {
                let modes = ["default", "auto", "accept-edits", "plan"];
                if let Some(&mode) = modes.get(app.modal_index) {
                    app.config.mode = mode.to_string();
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System(format!("Switched mode to {mode}")));
                }
                app.modal = ModalKind::None;
            }
            ModalKind::EffortPicker => {
                let efforts = ["low", "medium", "high", "xhigh", "max"];
                if let Some(&effort) = efforts.get(app.modal_index) {
                    app.config.effort = effort.to_string();
                    app.config.save();
                    app.reset_agy_session();
                    app.messages
                        .push(ChatItem::System(format!("Switched effort to {effort}")));
                }
                app.modal = ModalKind::None;
            }
            ModalKind::SessionPicker => {
                if let Some(conv) = app.conversations.get(app.modal_index).cloned() {
                    app.reset_agy_session();
                    app.session_id = Some(conv.id);
                    app.messages.push(ChatItem::System(format!(
                        "Resumed session: {}",
                        conv.label
                    )));
                }
                app.modal = ModalKind::None;
            }
            ModalKind::PermissionPrompt => {
                let perm = app.pending_permission.take();
                app.modal = ModalKind::None;
                match app.modal_index {
                    0 => {
                        if let Some(prompt) = app.last_prompt.clone() {
                            app.messages.push(ChatItem::System(
                                "Retrying turn with one-time permission...".to_string(),
                            ));
                            start_agy_turn(app, &prompt, true, agy_tx);
                        }
                    }
                    1 => {
                        if let Some(p) = perm {
                            match add_permission_rule(&p.rule) {
                                Ok(()) => {
                                    app.messages.push(ChatItem::System(format!(
                                        "Added `{}` to settings.json",
                                        p.rule
                                    )));
                                    if let Some(prompt) = app.last_prompt.clone() {
                                        start_agy_turn(app, &prompt, false, agy_tx);
                                    }
                                }
                                Err(e) => {
                                    app.messages.push(ChatItem::Error(format!(
                                        "Failed to update settings.json: {e}"
                                    )));
                                }
                            }
                        }
                    }
                    _ => {
                        app.messages
                            .push(ChatItem::System("Permission denied.".to_string()));
                    }
                }
            }
            ModalKind::Account | ModalKind::ProxyEditor | ModalKind::None => {}
        },
        _ => {}
    }
}
