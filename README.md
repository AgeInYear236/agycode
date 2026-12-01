# agycode

An OpenCode-style terminal UI wrapper for [`agy` CLI](https://antigravity.google/), built in Rust with `ratatui` and `tokio`.

Due to Google's new rules, using third-party applications with OAuth is no longer possible. To solve this, `agycode` combines the best ideas from **OpenCode** and **agmanager** for working with Gemini into a single tool — a fast, keyboard-driven TUI wrapper on top of `agy`.

It gives you real-time streaming Markdown, syntax-highlighted diffs and code blocks, inline tool-call visibility, interactive permission prompts, session management, and context tracking without leaving your terminal.

---

## Screenshots

![agycode screenshot 1](assets/Screenshot_2026-12-01_20-24-27.jpg)

![agycode screenshot 2](assets/Screenshot_2026-12-01_20-24-34.jpg)

## Why `agycode`?

- **Focused terminal workflow**: Chat, inspect tool calls, review diffs, and run shell commands (`!git status`) in one place.
- **Full visibility & control**: See every tool invocation, toggle thinking blocks (`Ctrl+T`) or tool outputs (`Ctrl+O`), and approve or deny sensitive actions interactively.
- **Fast & lightweight**: Native Rust binary with zero runtime overhead and smooth scrolling/search.
- **Drop-in `agy` companion**: Works with your existing `agy` sessions, models, MCP servers, rules, and skills.

## Prerequisites

- [Rust](https://www.rust-lang.org/tools/install) (edition 2024 / recent stable toolchain)
- [`agy` CLI](https://antigravity.google/) installed and available in your `PATH`

## Installation & Quick Start

Clone the repository and install or run directly with Cargo:

```bash
git clone https://github.com/your-username/agycode.git
cd agycode

# Install globally to ~/.cargo/bin
cargo install --path .

# Or build and run without installing
cargo run --release
```

Once installed, launch `agycode` inside any project directory:

```bash
agycode
```

## Key Features

- **Streaming Chat & Rich Markdown**: Real-time NDJSON streaming with formatted tables, lists, and syntax-highlighted code blocks (`syntect`).
- **Tool Visibility & Interactive Permissions**: Compact one-line tool status (`✓ read_file src/ui.rs`), expandable outputs (`Ctrl+O`), collapsible thinking blocks (`Ctrl+T`), and `Allow once / Always allow / Deny` prompts.
- **Session Management**: Start fresh (`/new`), continue your latest session (`/continue`), or resume any saved `agy` conversation (`/resume`).
- **@File Mentions & /Slash Commands**: Type `@` to autocomplete project files and `/` for built-in commands and skills.
- **Direct Shell Execution**: Prefix any command with `!` (e.g., `!cargo test`) to run it locally without leaving the TUI.
- **Context & Token Tracking**: Live header and collapsible sidebar (`Ctrl+B`) displaying token usage, context window usage, active MCP servers, rules, and skills.
- **Built-in Proxy Support**: Auto-detects `HTTPS_PROXY` / `ALL_PROXY` (or `127.0.0.1:40000`) and includes an interactive `/proxy` modal.

## Commands

| Command | Description |
| :--- | :--- |
| `/new` | Start a new conversation |
| `/resume [id]` | Resume a saved conversation |
| `/continue` | Continue the most recent conversation |
| `/clear` | Clear the chat screen |
| `/copy` | Copy the last assistant response (`wl-copy` / `xclip` / `xsel`) |
| `/model [name]` | Switch AI model |
| `/mode [mode]` | Switch execution mode (`default`, `auto`, `accept-edits`, `plan`) |
| `/effort [level]` | Set reasoning effort (`low`, `medium`, `high`, `xhigh`, `max`) |
| `/agent [name]` | Set or clear custom `--agent` |
| `/permissions` | Toggle `--dangerously-skip-permissions` |
| `/proxy [url\|off]` | Open interactive proxy settings or set proxy URL |
| `/status` | Show current session, model, proxy, and token stats |
| `/cost`, `/context` | Show token usage and duration |
| `/diff` | Show `git diff` with syntax coloring |
| `/sidebar` | Toggle the info sidebar |
| `/mouse` | Toggle mouse wheel scroll capture |
| `/help` | Show commands and shortcuts |
| `/exit`, `/quit` | Exit `agycode` |

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+P` | Open command palette |
| `Ctrl+F` | Search in chat (`Enter`/`↓` next, `↑` prev, `Esc` close) |
| `Ctrl+B` | Toggle info sidebar |
| `Ctrl+T` | Expand/collapse thinking blocks |
| `Ctrl+O` | Expand/collapse tool outputs |
| `Ctrl+L` | Clear chat |
| `Ctrl+C` | Cancel active request and quit |
| `Esc` | Cancel active request / close modal |
| `Shift+Enter` / `Alt+Enter` | Insert newline in prompt |
| `Tab` | Autocomplete `/commands` and `@files` |
| `↑` / `↓` | Prompt history or popup navigation |
| `PageUp` / `PageDown` | Scroll chat |

## Configuration

User preferences (such as proxy settings) are persisted automatically in:

```text
~/.config/agycode/config.json
```

## Contributing

Contributions, issues, and feature requests are welcome! Feel free to open an issue or submit a pull request.
