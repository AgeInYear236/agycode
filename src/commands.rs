use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
}

const BUILTIN_COMMANDS: &[(&str, &str)] = &[
    ("/plan", "Step-by-step planning before execution"),
    ("/goal", "Run a long-running task until fully achieved"),
    ("/boost", "Deep thinking, strategic planning & verification"),
    ("/teamwork", "Coordinate a team of autonomous agents"),
    ("/swarm", "Start or manage a multi-agent swarm"),
    ("/grill-me", "Interactive interview to resolve design decisions"),
    ("/browser", "Web browsing, searching & interacting with apps"),
    ("/compact", "Compact or summarize conversation context"),
    ("/schedule", "Run an instruction on a schedule or timer"),
    ("/learn", "Persist learned behavior for future tasks"),
    ("/model", "Switch the active AI model"),
    ("/profile", "Switch system instruction profile (opencode / concise / default)"),
    ("/mode", "Switch execution mode (auto / accept-edits / plan)"),
    ("/effort", "Set reasoning effort (low / medium / high / xhigh / max)"),
    ("/clear", "Clear the current chat history"),
    ("/new", "Start a new conversation"),
    ("/resume", "Resume a previous conversation"),
    ("/continue", "Continue the most recent conversation"),
    ("/help", "Show available commands and shortcuts"),
    ("/status", "Show current session status"),
    ("/account", "Manage account, token limits & switch accounts"),
    ("/cost", "Show token usage and cost"),
    ("/context", "Show current context window usage"),
    ("/mcp", "Manage MCP servers"),
    ("/agents", "List available agents"),
    ("/skills", "List available skills"),
    ("/plugins", "Manage plugins"),
    ("/settings", "Open or view settings"),
    ("/sidebar", "Toggle the info sidebar"),
    ("/permissions", "Manage tool permissions"),
    ("/proxy", "Set or clear proxy URL (e.g. http://127.0.0.1:40000)"),
    ("/sandbox", "Toggle sandbox mode"),
    ("/diff", "Show git diff of workspace changes"),
    ("/review", "Review current code changes"),
    ("/commit", "Generate a git commit"),
    ("/test", "Run project tests"),
    ("/fix", "Find and fix errors"),
    ("/explain", "Explain selected code or file"),
    ("/refactor", "Refactor code"),
    ("/docs", "Generate or update documentation"),
    ("/init", "Initialize project configuration"),
    ("/export", "Export conversation"),
    ("/copy", "Copy last response"),
    ("/undo", "Undo last change"),
    ("/redo", "Redo last change"),
    ("/doctor", "Run diagnostics on agy"),
    ("/version", "Show agy version"),
    ("/changelog", "Show changelog and release notes"),
    ("/update", "Update agy CLI"),
    ("/remote", "Manage remote control"),
    ("/exit", "Exit agycode"),
    ("/quit", "Exit agycode"),
];

pub fn load_all_commands() -> Vec<SlashCommand> {
    let mut cmds: Vec<SlashCommand> = BUILTIN_COMMANDS
        .iter()
        .map(|(n, d)| SlashCommand {
            name: (*n).to_string(),
            description: (*d).to_string(),
        })
        .collect();

    let home = std::env::var("HOME").unwrap_or_default();
    let skill_dirs = [
        PathBuf::from(&home).join(".gemini/antigravity-cli/builtin/skills"),
        PathBuf::from(&home).join(".agents/skills"),
    ];

    for dir in skill_dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    let name = format!("/{}", entry.file_name().to_string_lossy());
                    if !cmds.iter().any(|c| c.name == name) {
                        cmds.push(SlashCommand {
                            name,
                            description: "Skill / workflow command".to_string(),
                        });
                    }
                }
            }
        }
    }

    cmds
}

pub fn filter_commands<'a>(commands: &'a [SlashCommand], prefix: &str) -> Vec<&'a SlashCommand> {
    let q = prefix.trim().to_lowercase();
    if !q.starts_with('/') {
        return Vec::new();
    }
    commands
        .iter()
        .filter(|cmd| cmd.name.starts_with(&q))
        .collect()
}
