# agycode

Visual OpenCode-style TUI wrapper for [`agy` CLI](https://antigravity.google/), built with Rust (`ratatui` + `tokio`).

## Features

- **Streaming Chat & Markdown**: Real-time NDJSON streaming with Markdown formatting, tables, and syntax-highlighted code blocks (`syntect`).
- **Tool Visibility & Interactive Permissions**: Compact one-line tool calls (`✓ read_file src/ui.rs`), toggleable tool output (`Ctrl+O`), collapsible thinking (`Ctrl+T`), and interactive permission prompts (`Allow once / Always allow / Deny`).
- **Session Management**: Resume or continue saved `agy` conversations (`/resume`, `/continue`, `/new`).
- **Direct Shell Execution**: Run local commands directly with `!<command>` (e.g. `!git status`).
- **File Mentions & Slash Commands**: Type `@` to autocomplete project files and `/` for commands & skills.
- **Context & Token Tracking**: Header & sidebar (`Ctrl+B`) show token usage, context window percentage bar, active MCP servers, rules, and skills.
- **Built-in Proxy Configuration**: Auto-detects `HTTPS_PROXY`/`ALL_PROXY` (or `127.0.0.1:40000`) and includes an interactive `/proxy` modal. Settings persist in `~/.config/agycode/config.json`.

## Build & Run

```bash
cargo build --release
cargo run
```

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

## Shortcuts

- `Ctrl+P` — Command palette
- `Ctrl+F` — Search in chat (`Enter`/`↓` next, `↑` prev, `Esc` close)
- `Ctrl+B` — Toggle sidebar
- `Ctrl+T` — Expand/collapse thinking blocks
- `Ctrl+O` — Expand/collapse tool outputs
- `Ctrl+L` — Clear chat
- `Ctrl+C` — Cancel active request and quit
- `Esc` — Cancel active request / close modal
- `Alt+Enter` — Insert newline in prompt
- `Tab` — Autocomplete `/commands` and `@files`
- `↑` / `↓` — Prompt history (or popup navigation)
- `PageUp` / `PageDown` — Scroll chat
