use crate::app::{App, ChatItem, ModalKind, ToolStatus};
use crate::commands::filter_commands;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
};
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use unicode_width::UnicodeWidthStr;

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();

fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn theme_set() -> &'static ThemeSet {
    THEME_SET.get_or_init(ThemeSet::load_defaults)
}

const BG_DARK: Color = Color::Rgb(18, 19, 23);
const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

fn spinner(tick: usize) -> &'static str {
    SPINNER_FRAMES[tick % SPINNER_FRAMES.len()]
}
const BG_SURFACE: Color = Color::Rgb(26, 27, 33);
const BORDER_SUBTLE: Color = Color::Rgb(52, 55, 68);
const ACCENT: Color = Color::Rgb(110, 168, 254);
const CYAN: Color = Color::Rgb(115, 218, 255);
const PURPLE: Color = Color::Rgb(187, 154, 247);
const GREEN: Color = Color::Rgb(115, 218, 155);
const YELLOW: Color = Color::Rgb(245, 194, 107);
const RED: Color = Color::Rgb(243, 139, 168);
const MUTED: Color = Color::Rgb(120, 125, 145);
const TEXT_MAIN: Color = Color::Rgb(225, 228, 240);

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    frame.render_widget(Block::default().style(Style::default().bg(BG_DARK)), area);

    if app.messages.is_empty() {
        draw_start_screen(frame, app, area);
    } else {
        draw_chat_screen(frame, app, area);
    }

    if app.modal != ModalKind::None {
        draw_modal(frame, app, area);
    }
}

fn prompt_box_height(app: &App) -> u16 {
    let line_count = app.input.split('\n').count().clamp(1, 6) as u16;
    line_count + 2
}

fn draw_start_screen(frame: &mut Frame, app: &App, area: Rect) {
    let prompt_h = prompt_box_height(app);
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(2),
            Constraint::Length(8),        // Colorful Antigravity emblem + single-color agy
            Constraint::Length(2),        // /help hint
            Constraint::Length(prompt_h), // Centered prompt box
            Constraint::Min(2),
        ])
        .split(area);

    // Colorful Antigravity ASCII emblem + single-color "agy" text
    let logo = vec![
        Line::from(vec![
            Span::styled("      /\\      ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled("     /  \\     ", Style::default().fg(CYAN).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled("    / ", Style::default().fg(GREEN).add_modifier(Modifier::BOLD)),
            Span::styled("▲", Style::default().fg(YELLOW).add_modifier(Modifier::BOLD)),
            Span::styled("  \\    ", Style::default().fg(GREEN).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled("   / /  \\ \\   ", Style::default().fg(RED).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled("  /_/    \\_\\  ", Style::default().fg(PURPLE).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "a g y",
            Style::default().fg(TEXT_MAIN).add_modifier(Modifier::BOLD),
        )),
    ];

    frame.render_widget(
        Paragraph::new(logo).alignment(Alignment::Center),
        vert[1],
    );

    let hint = Line::from(vec![
        Span::styled("(", Style::default().fg(MUTED)),
        Span::styled("/help", Style::default().fg(ACCENT)),
        Span::styled(" чтобы посмотреть список команд)", Style::default().fg(MUTED)),
    ]);
    frame.render_widget(
        Paragraph::new(hint).alignment(Alignment::Center),
        vert[2],
    );

    let prompt_area = centered_horizontal(76, vert[3]);
    draw_prompt_box(frame, app, prompt_area);

    if app.modal == ModalKind::None {
        draw_slash_popup(frame, app, prompt_area);
        draw_mention_popup(frame, app, prompt_area);
    }
}

fn draw_chat_screen(frame: &mut Frame, app: &mut App, area: Rect) {
    let prompt_h = prompt_box_height(app);
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),        // Minimal header
            Constraint::Min(5),           // Chat + optional sidebar
            Constraint::Length(prompt_h), // Bottom prompt
            Constraint::Length(1),        // Footer
        ])
        .split(area);

    draw_header(frame, app, root[0]);

    if app.show_sidebar {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(40), Constraint::Length(28)])
            .split(root[1]);
        draw_chat(frame, app, cols[0]);
        draw_sidebar(frame, app, cols[1]);
    } else {
        draw_chat(frame, app, root[1]);
    }

    draw_prompt_box(frame, app, root[2]);
    draw_footer(frame, app, root[3]);

    if app.modal == ModalKind::None {
        draw_slash_popup(frame, app, root[2]);
        draw_mention_popup(frame, app, root[2]);
    }
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let model = app.config.model.as_deref().unwrap_or("default");
    let cwd = app.config.cwd.display().to_string();
    let status_color = if app.is_streaming { YELLOW } else { GREEN };
    let status_icon = if app.is_streaming {
        spinner(app.spinner_tick)
    } else {
        "●"
    };

    let mut spans = vec![
        Span::styled(
            " agy ",
            Style::default()
                .bg(ACCENT)
                .fg(BG_DARK)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(cwd, Style::default().fg(MUTED)),
        Span::styled("  •  ", Style::default().fg(BORDER_SUBTLE)),
        Span::styled(model, Style::default().fg(CYAN)),
        Span::styled("  •  ", Style::default().fg(BORDER_SUBTLE)),
        Span::styled(&app.config.mode, Style::default().fg(PURPLE)),
        Span::styled("  •  ", Style::default().fg(BORDER_SUBTLE)),
        Span::styled(format!("{status_icon} {}", app.status_text), Style::default().fg(status_color)),
    ];
    if app.total_tokens > 0 {
        let limit = context_limit(&app.config.model);
        let pct = ((app.context_tokens as f64 / limit as f64) * 100.0).min(100.0);
        spans.push(Span::styled("  •  ", Style::default().fg(BORDER_SUBTLE)));
        spans.push(Span::styled(
            format!("{} ({pct:.0}%)", format_tokens(app.total_tokens)),
            Style::default().fg(MUTED),
        ));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(BG_SURFACE)),
        area,
    );
}

fn context_limit(model: &Option<String>) -> u64 {
    match model.as_deref() {
        Some(m) if m.contains("claude") => 200_000,
        _ => 1_000_000,
    }
}

fn format_tokens(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k tok", n as f64 / 1000.0)
    } else {
        format!("{n} tok")
    }
}

fn draw_chat(frame: &mut Frame, app: &mut App, area: Rect) {
    let mut lines: Vec<Line<'static>> = Vec::new();

    for item in &app.messages {
        match item {
            ChatItem::User(text) => {
                lines.push(Line::from(vec![
                    Span::styled("  ┃ ", Style::default().fg(ACCENT)),
                    Span::styled("you", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
                ]));
                for l in text.lines() {
                    lines.push(Line::from(vec![
                        Span::styled("  ┃ ", Style::default().fg(ACCENT)),
                        Span::styled(l.to_string(), Style::default().fg(TEXT_MAIN)),
                    ]));
                }
                lines.push(Line::from(""));
            }
            ChatItem::Assistant(text) => {
                lines.push(Line::from(vec![
                    Span::styled("  ◆ ", Style::default().fg(GREEN)),
                    Span::styled("agy", Style::default().fg(GREEN).add_modifier(Modifier::BOLD)),
                ]));
                lines.extend(render_markdown_lines(text));
                lines.push(Line::from(""));
            }
            ChatItem::Thinking(text) => {
                if app.show_thinking {
                    for (i, l) in text.lines().enumerate() {
                        let prefix = if i == 0 { "    ◌ " } else { "      " };
                        lines.push(Line::from(vec![
                            Span::styled(prefix, Style::default().fg(MUTED)),
                            Span::styled(
                                l.to_string(),
                                Style::default().fg(MUTED).add_modifier(Modifier::ITALIC),
                            ),
                        ]));
                    }
                } else {
                    let count = text.lines().count();
                    let first = text.lines().next().unwrap_or("");
                    let mut spans = vec![
                        Span::styled("    ◌ ", Style::default().fg(MUTED)),
                        Span::styled(
                            first.to_string(),
                            Style::default().fg(MUTED).add_modifier(Modifier::ITALIC),
                        ),
                    ];
                    if count > 1 {
                        spans.push(Span::styled(
                            format!("  (+{} lines, ctrl+t)", count - 1),
                            Style::default().fg(BORDER_SUBTLE),
                        ));
                    }
                    lines.push(Line::from(spans));
                }
            }
            ChatItem::ToolCall {
                name,
                preview,
                output,
                status,
            } => {
                let (icon, color) = match status {
                    ToolStatus::Running => ("⚙", YELLOW),
                    ToolStatus::Done => ("✓", GREEN),
                    ToolStatus::Error => ("✗", RED),
                };
                let mut spans = vec![
                    Span::styled(format!("    {icon} "), Style::default().fg(color)),
                    Span::styled(name.clone(), Style::default().fg(color)),
                ];
                if !preview.is_empty() {
                    spans.push(Span::styled(
                        format!("  {preview}"),
                        Style::default().fg(MUTED),
                    ));
                }
                if !output.trim().is_empty() && !app.show_tool_outputs && *status != ToolStatus::Error {
                    spans.push(Span::styled("  (ctrl+o)", Style::default().fg(BORDER_SUBTLE)));
                }
                lines.push(Line::from(spans));
                if (*status == ToolStatus::Error || app.show_tool_outputs) && !output.trim().is_empty() {
                    let color_out = if *status == ToolStatus::Error { RED } else { MUTED };
                    let out_lines: Vec<&str> = output.lines().collect();
                    let max_show = 20;
                    for l in out_lines.iter().take(max_show) {
                        lines.push(Line::from(Span::styled(
                            format!("      {l}"),
                            Style::default().fg(color_out),
                        )));
                    }
                    if out_lines.len() > max_show {
                        lines.push(Line::from(Span::styled(
                            format!("      ... (+{} more lines)", out_lines.len() - max_show),
                            Style::default().fg(BORDER_SUBTLE),
                        )));
                    }
                }
            }
            ChatItem::Diff(diff) => {
                for l in diff.lines() {
                    let style = if l.starts_with("+++") || l.starts_with("---") || l.starts_with("diff ") {
                        Style::default().fg(TEXT_MAIN).add_modifier(Modifier::BOLD)
                    } else if l.starts_with("@@") {
                        Style::default().fg(CYAN)
                    } else if l.starts_with('+') {
                        Style::default().fg(GREEN)
                    } else if l.starts_with('-') {
                        Style::default().fg(RED)
                    } else {
                        Style::default().fg(MUTED)
                    };
                    lines.push(Line::from(Span::styled(format!("    {l}"), style)));
                }
                lines.push(Line::from(""));
            }
            ChatItem::System(text) => {
                for l in text.lines() {
                    lines.push(Line::from(Span::styled(
                        format!("    {l}"),
                        Style::default().fg(MUTED),
                    )));
                }
                lines.push(Line::from(""));
            }
            ChatItem::Error(err) => {
                lines.push(Line::from(vec![
                    Span::styled("    ✗ ", Style::default().fg(RED)),
                    Span::styled(err.clone(), Style::default().fg(RED)),
                ]));
                lines.push(Line::from(""));
            }
        }
    }

    if app.is_streaming {
        let icon = spinner(app.spinner_tick);
        lines.push(Line::from(vec![
            Span::styled(format!("  {icon} "), Style::default().fg(YELLOW)),
            Span::styled(app.status_text.clone(), Style::default().fg(YELLOW)),
        ]));
        lines.push(Line::from(""));
    }

    let mut match_lines: Vec<u16> = Vec::new();
    if !app.search_query.is_empty() {
        let q_lower = app.search_query.to_lowercase();
        let mut cur_y: u16 = 0;
        let w = area.width.max(1);
        for line in &mut lines {
            let plain: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            let line_h = Paragraph::new(Text::from(vec![line.clone()]))
                .wrap(Wrap { trim: false })
                .line_count(w)
                .min(u16::MAX as usize) as u16;
            if plain.to_lowercase().contains(&q_lower) {
                match_lines.push(cur_y);
                *line = highlight_line_matches(line, &q_lower);
            }
            cur_y = cur_y.saturating_add(line_h);
        }
    }

    let paragraph = Paragraph::new(Text::from(lines))
        .style(Style::default().bg(BG_DARK))
        .wrap(Wrap { trim: false });
    let total_lines = paragraph.line_count(area.width).min(u16::MAX as usize) as u16;
    app.max_scroll = total_lines.saturating_sub(area.height);
    if app.search_scroll_to_match && !match_lines.is_empty() {
        app.search_match_idx %= match_lines.len();
        let target_y = match_lines[app.search_match_idx];
        app.scroll_offset = target_y.saturating_sub(area.height / 3).min(app.max_scroll);
        app.search_scroll_to_match = false;
    } else if app.auto_scroll {
        app.scroll_offset = app.max_scroll;
    } else {
        app.scroll_offset = app.scroll_offset.min(app.max_scroll);
    }

    frame.render_widget(paragraph.scroll((app.scroll_offset, 0)), area);
}

fn render_markdown_lines(text: &str) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let mut in_code_block = false;
    let mut highlighter: Option<HighlightLines<'static>> = None;
    let base = Style::default().fg(TEXT_MAIN);
    let raw_lines: Vec<&str> = text.lines().collect();
    let mut idx = 0;

    while idx < raw_lines.len() {
        let raw = raw_lines[idx];
        let trimmed = raw.trim_start();

        if trimmed.starts_with("```") {
            if !in_code_block {
                in_code_block = true;
                let lang = trimmed.trim_start_matches('`').trim();
                let ss = syntax_set();
                let ts = theme_set();
                let syntax = if lang.is_empty() {
                    ss.find_syntax_plain_text()
                } else {
                    ss.find_syntax_by_token(lang)
                        .unwrap_or_else(|| ss.find_syntax_plain_text())
                };
                let theme = &ts.themes["base16-ocean.dark"];
                highlighter = Some(HighlightLines::new(syntax, theme));
                let label = if lang.is_empty() {
                    "    ┌─ code".to_string()
                } else {
                    format!("    ┌─ {lang}")
                };
                out.push(Line::from(Span::styled(
                    label,
                    Style::default().fg(MUTED),
                )));
            } else {
                in_code_block = false;
                highlighter = None;
                out.push(Line::from(Span::styled(
                    "    └─".to_string(),
                    Style::default().fg(MUTED),
                )));
            }
            idx += 1;
            continue;
        }

        if in_code_block {
            let mut spans = vec![Span::styled("    │ ", Style::default().fg(MUTED))];
            if let Some(ref mut hl) = highlighter {
                let line_with_nl = format!("{raw}\n");
                if let Ok(ranges) = hl.highlight_line(&line_with_nl, syntax_set()) {
                    for (style, text_part) in ranges {
                        let clean = text_part.trim_end_matches('\n');
                        if !clean.is_empty() {
                            spans.push(Span::styled(
                                clean.to_string(),
                                Style::default().fg(Color::Rgb(
                                    style.foreground.r,
                                    style.foreground.g,
                                    style.foreground.b,
                                )),
                            ));
                        }
                    }
                } else {
                    spans.push(Span::styled(raw.to_string(), Style::default().fg(CYAN)));
                }
            } else {
                spans.push(Span::styled(raw.to_string(), Style::default().fg(CYAN)));
            }
            out.push(Line::from(spans));
            idx += 1;
            continue;
        }

        if trimmed.starts_with('|')
            && idx + 1 < raw_lines.len()
            && is_table_separator(raw_lines[idx + 1])
        {
            let mut table_rows = Vec::new();
            while idx < raw_lines.len() && raw_lines[idx].trim_start().starts_with('|') {
                table_rows.push(raw_lines[idx]);
                idx += 1;
            }
            out.extend(render_markdown_table(&table_rows));
            continue;
        }

        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            out.push(Line::from(Span::styled(
                "    ────────────────────────",
                Style::default().fg(BORDER_SUBTLE),
            )));
            idx += 1;
            continue;
        }

        if let Some(rest) = trimmed
            .strip_prefix("#### ")
            .or_else(|| trimmed.strip_prefix("### "))
        {
            let mut spans = vec![Span::raw("    ")];
            spans.extend(parse_inline_markdown(
                rest,
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
            ));
            out.push(Line::from(spans));
            idx += 1;
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("## ")
            .or_else(|| trimmed.strip_prefix("# "))
        {
            let mut spans = vec![Span::raw("    ")];
            spans.extend(parse_inline_markdown(
                rest,
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ));
            out.push(Line::from(spans));
            idx += 1;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("> ") {
            let mut spans = vec![Span::styled("    ┃ ", Style::default().fg(MUTED))];
            spans.extend(parse_inline_markdown(
                rest,
                Style::default().fg(MUTED).add_modifier(Modifier::ITALIC),
            ));
            out.push(Line::from(spans));
            idx += 1;
            continue;
        }

        let indent_len = raw.len() - trimmed.len();
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let indent = " ".repeat(4 + indent_len);
            let mut spans = vec![
                Span::raw(indent),
                Span::styled("• ", Style::default().fg(ACCENT)),
            ];
            spans.extend(parse_inline_markdown(rest, base));
            out.push(Line::from(spans));
            idx += 1;
            continue;
        }

        let mut spans = vec![Span::raw("    ")];
        spans.extend(parse_inline_markdown(raw, base));
        out.push(Line::from(spans));
        idx += 1;
    }

    out
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|')
        && t.contains("---")
        && t.chars()
            .all(|c| c == '|' || c == '-' || c == ':' || c.is_whitespace())
}

fn split_table_row(line: &str) -> Vec<String> {
    let t = line.trim().trim_matches('|');
    t.split('|').map(|c| c.trim().to_string()).collect()
}

fn render_markdown_table(rows: &[&str]) -> Vec<Line<'static>> {
    let parsed: Vec<Vec<String>> = rows
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 1)
        .map(|(_, r)| split_table_row(r))
        .collect();
    if parsed.is_empty() {
        return Vec::new();
    }
    let col_count = parsed.iter().map(|r| r.len()).max().unwrap_or(0);
    if col_count == 0 {
        return Vec::new();
    }

    let mut widths = vec![0usize; col_count];
    for row in &parsed {
        for (c, cell) in row.iter().enumerate() {
            widths[c] = widths[c].max(cell.width()).min(38);
        }
    }

    let mut out = Vec::new();
    for (r_idx, row) in parsed.iter().enumerate() {
        let mut spans = vec![Span::raw("    ")];
        let cell_style = if r_idx == 0 {
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(TEXT_MAIN)
        };
        for c in 0..col_count {
            if c > 0 {
                spans.push(Span::styled(" │ ", Style::default().fg(BORDER_SUBTLE)));
            }
            let cell = row.get(c).map(String::as_str).unwrap_or("");
            let w = cell.width();
            let pad = widths[c].saturating_sub(w);
            spans.extend(parse_inline_markdown(cell, cell_style));
            if pad > 0 {
                spans.push(Span::raw(" ".repeat(pad)));
            }
        }
        out.push(Line::from(spans));

        if r_idx == 0 {
            let mut sep = String::from("    ");
            for (c, &w) in widths.iter().enumerate() {
                if c > 0 {
                    sep.push_str("─┼─");
                }
                sep.push_str(&"─".repeat(w.max(1)));
            }
            out.push(Line::from(Span::styled(
                sep,
                Style::default().fg(BORDER_SUBTLE),
            )));
        }
    }
    out
}

fn parse_inline_markdown(input: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut buf = String::new();
    let mut i = 0;

    let flush = |buf: &mut String, spans: &mut Vec<Span<'static>>, style: Style| {
        if !buf.is_empty() {
            spans.push(Span::styled(std::mem::take(buf), style));
        }
    };

    while i < input.len() {
        let rest = &input[i..];

        if rest.starts_with('`') {
            if let Some(end) = rest[1..].find('`') {
                flush(&mut buf, &mut spans, base);
                let code = &rest[1..1 + end];
                spans.push(Span::styled(
                    code.to_string(),
                    Style::default().fg(CYAN).bg(BG_SURFACE),
                ));
                i += 1 + end + 1;
                continue;
            }
        }

        if rest.starts_with("**") {
            if let Some(end) = rest[2..].find("**") {
                if end > 0 {
                    flush(&mut buf, &mut spans, base);
                    let inner = &rest[2..2 + end];
                    spans.extend(parse_inline_markdown(
                        inner,
                        base.add_modifier(Modifier::BOLD),
                    ));
                    i += 2 + end + 2;
                    continue;
                }
            }
        }

        if rest.starts_with('*') && !rest.starts_with("**") {
            if let Some(end) = rest[1..].find('*') {
                if end > 0 && !rest[1..].starts_with(' ') {
                    flush(&mut buf, &mut spans, base);
                    let inner = &rest[1..1 + end];
                    spans.extend(parse_inline_markdown(
                        inner,
                        base.add_modifier(Modifier::ITALIC),
                    ));
                    i += 1 + end + 1;
                    continue;
                }
            }
        }

        if rest.starts_with('[') {
            if let Some(close_bracket) = rest[1..].find("](") {
                let after_open = &rest[1 + close_bracket + 2..];
                if let Some(close_paren) = after_open.find(')') {
                    flush(&mut buf, &mut spans, base);
                    let label = &rest[1..1 + close_bracket];
                    spans.push(Span::styled(
                        label.to_string(),
                        Style::default()
                            .fg(ACCENT)
                            .add_modifier(Modifier::UNDERLINED),
                    ));
                    i += 1 + close_bracket + 2 + close_paren + 1;
                    continue;
                }
            }
        }

        let ch = rest.chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }

    flush(&mut buf, &mut spans, base);
    spans
}

fn highlight_line_matches(line: &Line<'static>, q_lower: &str) -> Line<'static> {
    let hl_style = Style::default()
        .bg(YELLOW)
        .fg(BG_DARK)
        .add_modifier(Modifier::BOLD);
    let mut new_spans = Vec::new();
    for span in &line.spans {
        let text = span.content.as_ref();
        let lower = text.to_lowercase();
        if !lower.contains(q_lower) {
            new_spans.push(span.clone());
            continue;
        }
        let mut last = 0;
        for (idx, part) in lower.match_indices(q_lower) {
            if idx > last && text.is_char_boundary(idx) && text.is_char_boundary(last) {
                new_spans.push(Span::styled(text[last..idx].to_string(), span.style));
            }
            let end = idx + part.len();
            if text.is_char_boundary(idx) && text.is_char_boundary(end) {
                new_spans.push(Span::styled(text[idx..end].to_string(), hl_style));
                last = end;
            }
        }
        if last < text.len() && text.is_char_boundary(last) {
            new_spans.push(Span::styled(text[last..].to_string(), span.style));
        }
    }
    Line::from(new_spans)
}

fn draw_sidebar(frame: &mut Frame, app: &App, area: Rect) {
    let sid = app.session_id.as_deref().unwrap_or("new");
    let model = app.config.model.as_deref().unwrap_or("default");
    let profile = app.config.profile.as_deref().unwrap_or("default");
    let agent = app.config.agent.as_deref().unwrap_or("default");
    let perms = if app.config.skip_permissions {
        "skip-all"
    } else {
        "normal"
    };

    let limit = context_limit(&app.config.model);
    let pct = ((app.context_tokens as f64 / limit as f64) * 100.0).min(100.0);
    let filled = ((pct / 10.0).round() as usize).min(10);
    let bar = format!("[{}{}]", "█".repeat(filled), "░".repeat(10 - filled));

    let mut text = vec![
        Line::from(Span::styled(
            "SESSION",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("id:     ", Style::default().fg(MUTED)),
            Span::styled(sid, Style::default().fg(TEXT_MAIN)),
        ]),
        Line::from(vec![
            Span::styled("model:  ", Style::default().fg(MUTED)),
            Span::styled(model, Style::default().fg(CYAN)),
        ]),
        Line::from(vec![
            Span::styled("profile:", Style::default().fg(MUTED)),
            Span::styled(format!(" {profile}"), Style::default().fg(GREEN)),
        ]),
        Line::from(vec![
            Span::styled("agent:  ", Style::default().fg(MUTED)),
            Span::styled(agent, Style::default().fg(TEXT_MAIN)),
        ]),
        Line::from(vec![
            Span::styled("mode:   ", Style::default().fg(MUTED)),
            Span::styled(&app.config.mode, Style::default().fg(PURPLE)),
        ]),
        Line::from(vec![
            Span::styled("effort: ", Style::default().fg(MUTED)),
            Span::styled(&app.config.effort, Style::default().fg(TEXT_MAIN)),
        ]),
        Line::from(vec![
            Span::styled("perms:  ", Style::default().fg(MUTED)),
            Span::styled(
                perms,
                Style::default().fg(if app.config.skip_permissions { YELLOW } else { TEXT_MAIN }),
            ),
        ]),
        Line::from(vec![
            Span::styled("proxy:  ", Style::default().fg(MUTED)),
            Span::styled(
                app.config.proxy.as_deref().unwrap_or("none"),
                Style::default().fg(MUTED),
            ),
        ]),
        Line::from(vec![
            Span::styled("tokens: ", Style::default().fg(MUTED)),
            Span::styled(format_tokens(app.total_tokens), Style::default().fg(TEXT_MAIN)),
        ]),
        Line::from(vec![
            Span::styled("ctx:    ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{pct:.0}% {bar}"),
                Style::default().fg(if pct > 80.0 { RED } else { GREEN }),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "WORKSPACE",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("skills: ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{}", app.workspace_info.skills_count),
                Style::default().fg(TEXT_MAIN),
            ),
        ]),
        Line::from(vec![
            Span::styled("mcp:    ", Style::default().fg(MUTED)),
            Span::styled(
                if app.workspace_info.mcp_servers.is_empty() {
                    "none".to_string()
                } else {
                    app.workspace_info.mcp_servers.join(", ")
                },
                Style::default().fg(CYAN),
            ),
        ]),
    ];

    if !app.workspace_info.rules.is_empty() {
        text.push(Line::from(Span::styled("rules:", Style::default().fg(MUTED))));
        for r in &app.workspace_info.rules {
            text.push(Line::from(Span::styled(
                format!("  • {r}"),
                Style::default().fg(TEXT_MAIN),
            )));
        }
    }

    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(BORDER_SUBTLE))
        .style(Style::default().bg(BG_SURFACE));

    frame.render_widget(Paragraph::new(text).block(block).wrap(Wrap { trim: false }), area);
}

fn draw_prompt_box(frame: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_SUBTLE))
        .style(Style::default().bg(BG_SURFACE));

    let inner_height = area.height.saturating_sub(2) as usize;
    let lines: Vec<Line<'static>> = if app.input.is_empty() {
        vec![Line::from(vec![
            Span::styled("> ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::styled(
                "Ask anything or type / for commands...",
                Style::default().fg(MUTED),
            ),
        ])]
    } else {
        app.input
            .split('\n')
            .enumerate()
            .map(|(i, l)| {
                let prefix = if i == 0 {
                    Span::styled("> ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))
                } else {
                    Span::raw("  ")
                };
                Line::from(vec![
                    prefix,
                    Span::styled(l.to_string(), Style::default().fg(TEXT_MAIN)),
                ])
            })
            .collect()
    };

    let before_cursor = &app.input[..app.cursor_pos];
    let cursor_line_idx = before_cursor.bytes().filter(|&b| b == b'\n').count();
    let current_line_slice = before_cursor.rsplit('\n').next().unwrap_or("");
    let scroll_y = cursor_line_idx.saturating_sub(inner_height.saturating_sub(1)) as u16;

    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block)
            .scroll((scroll_y, 0)),
        area,
    );

    let display_width = current_line_slice.width() as u16;
    let cursor_x = area.x + 3 + display_width.min(area.width.saturating_sub(5));
    let cursor_y = area.y + 1 + (cursor_line_idx as u16).saturating_sub(scroll_y);
    frame.set_cursor_position((cursor_x, cursor_y));
}

fn draw_slash_popup(frame: &mut Frame, app: &App, prompt_area: Rect) {
    if !app.input.starts_with('/') || app.input.contains(' ') || app.input.contains('\n') {
        return;
    }
    let matches = filter_commands(&app.commands, &app.input);
    if matches.is_empty() {
        return;
    }

    let height = (matches.len() as u16 + 2).min(10);
    let popup_y = prompt_area.y.saturating_sub(height);
    let popup_area = Rect::new(prompt_area.x, popup_y, prompt_area.width, height);

    frame.render_widget(Clear, popup_area);

    let items: Vec<ListItem> = matches
        .iter()
        .enumerate()
        .map(|(i, cmd)| {
            let selected = i == app.slash_index;
            let bg = if selected { ACCENT } else { BG_SURFACE };
            let fg_name = if selected { BG_DARK } else { CYAN };
            let fg_desc = if selected { BG_DARK } else { MUTED };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!(" {:<12}", cmd.name),
                    Style::default().fg(fg_name).add_modifier(Modifier::BOLD),
                ),
                Span::styled(cmd.description.clone(), Style::default().fg(fg_desc)),
            ]))
            .style(Style::default().bg(bg))
        })
        .collect();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_SUBTLE))
        .style(Style::default().bg(BG_SURFACE));

    let mut state = ListState::default();
    state.select(Some(app.slash_index));
    frame.render_stateful_widget(List::new(items).block(block), popup_area, &mut state);
}

fn draw_mention_popup(frame: &mut Frame, app: &App, prompt_area: Rect) {
    if app.input.starts_with('/') && !app.input.contains(' ') && !app.input.contains('\n') {
        return;
    }
    let matches = app.filter_mentions();
    if matches.is_empty() {
        return;
    }

    let height = (matches.len() as u16 + 2).min(10);
    let popup_y = prompt_area.y.saturating_sub(height);
    let popup_area = Rect::new(prompt_area.x, popup_y, prompt_area.width, height);

    frame.render_widget(Clear, popup_area);

    let selected_idx = app.mention_index.min(matches.len().saturating_sub(1));
    let items: Vec<ListItem> = matches
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let selected = i == selected_idx;
            let bg = if selected { ACCENT } else { BG_SURFACE };
            let fg = if selected { BG_DARK } else { CYAN };
            ListItem::new(Line::from(Span::styled(
                format!(" @{path}"),
                Style::default().fg(fg),
            )))
            .style(Style::default().bg(bg))
        })
        .collect();

    let block = Block::default()
        .title(" Files ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER_SUBTLE))
        .style(Style::default().bg(BG_SURFACE));

    let mut state = ListState::default();
    state.select(Some(selected_idx));
    frame.render_stateful_widget(List::new(items).block(block), popup_area, &mut state);
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    if app.search_mode {
        let line = Line::from(vec![
            Span::styled(
                " FIND ",
                Style::default()
                    .bg(YELLOW)
                    .fg(BG_DARK)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(app.search_query.as_str(), Style::default().fg(TEXT_MAIN)),
            Span::styled("_", Style::default().fg(ACCENT)),
            Span::styled(
                "   (Enter/↓ next • ↑ prev • Esc close)",
                Style::default().fg(MUTED),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(line).style(Style::default().bg(BG_SURFACE)),
            area,
        );
        return;
    }

    let mut spans = vec![
        Span::styled(" /", Style::default().fg(ACCENT)),
        Span::styled(" cmd  ", Style::default().fg(MUTED)),
        Span::styled("@", Style::default().fg(ACCENT)),
        Span::styled(" file  ", Style::default().fg(MUTED)),
        Span::styled("ctrl+p", Style::default().fg(ACCENT)),
        Span::styled(" palette  ", Style::default().fg(MUTED)),
        Span::styled("ctrl+f", Style::default().fg(ACCENT)),
        Span::styled(" find  ", Style::default().fg(MUTED)),
        Span::styled("ctrl+b", Style::default().fg(ACCENT)),
        Span::styled(" sidebar  ", Style::default().fg(MUTED)),
        Span::styled("ctrl+t", Style::default().fg(ACCENT)),
        Span::styled(" think  ", Style::default().fg(MUTED)),
        Span::styled("ctrl+o", Style::default().fg(ACCENT)),
        Span::styled(" tools  ", Style::default().fg(MUTED)),
        Span::styled("f2", Style::default().fg(ACCENT)),
        Span::styled(" account  ", Style::default().fg(MUTED)),
    ];
    if app.is_streaming {
        spans.push(Span::styled("esc", Style::default().fg(YELLOW)));
        spans.push(Span::styled(" cancel  ", Style::default().fg(MUTED)));
    }
    spans.push(Span::styled("ctrl+c", Style::default().fg(ACCENT)));
    spans.push(Span::styled(" quit", Style::default().fg(MUTED)));

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(BG_DARK)),
        area,
    );
}

fn draw_modal(frame: &mut Frame, app: &App, area: Rect) {
    if app.modal == ModalKind::Account {
        draw_account_modal(frame, app, area);
        return;
    }

    if app.modal == ModalKind::ProxyEditor {
        let popup = centered_rect(60, 35, area);
        frame.render_widget(Clear, popup);
        let block = Block::default()
            .title(" Proxy Settings ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(ACCENT))
            .style(Style::default().bg(BG_SURFACE));

        let display_val = if app.proxy_input.is_empty() {
            "(disabled — direct connection)".to_string()
        } else {
            app.proxy_input.clone()
        };
        let lines = vec![
            Line::from(""),
            Line::from(Span::styled(
                "  Enter HTTP/SOCKS5 proxy URL (e.g. http://127.0.0.1:40000):",
                Style::default().fg(MUTED),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled("  > ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
                Span::styled(
                    display_val,
                    Style::default().fg(if app.proxy_input.is_empty() { MUTED } else { CYAN }),
                ),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "  Tab: cycle presets  •  Enter: save  •  Esc: cancel",
                Style::default().fg(MUTED),
            )),
        ];
        frame.render_widget(Paragraph::new(lines).block(block), popup);
        return;
    }

    let popup = centered_rect(55, 50, area);
    frame.render_widget(Clear, popup);

    let (title, items): (&str, Vec<String>) = match app.modal {
        ModalKind::CommandPalette => (
            " Commands ",
            vec![
                "Switch Model".to_string(),
                "Switch Profile (opencode / concise / default)".to_string(),
                "Switch Mode (default / auto / accept-edits / plan)".to_string(),
                "Switch Effort (low / medium / high / xhigh / max)".to_string(),
                "Resume Session".to_string(),
                "Account & Limits (F2)".to_string(),
                "Configure Proxy".to_string(),
                "Toggle Skip Permissions".to_string(),
                "Toggle Sidebar".to_string(),
                "Clear Chat".to_string(),
            ],
        ),
        ModalKind::ModelPicker => (" Select Model ", app.available_models.clone()),
        ModalKind::ProfilePicker => (" Select Profile ", app.available_profiles.clone()),
        ModalKind::ModePicker => (
            " Select Mode ",
            vec![
                "default".to_string(),
                "auto".to_string(),
                "accept-edits".to_string(),
                "plan".to_string(),
            ],
        ),
        ModalKind::EffortPicker => (
            " Select Effort ",
            vec![
                "low".to_string(),
                "medium".to_string(),
                "high".to_string(),
                "xhigh".to_string(),
                "max".to_string(),
            ],
        ),
        ModalKind::SessionPicker => (
            " Resume Session ",
            if app.conversations.is_empty() {
                vec!["(no saved conversations)".to_string()]
            } else {
                app.conversations.iter().map(|c| c.label.clone()).collect()
            },
        ),
        ModalKind::PermissionPrompt => {
            let title_str = match &app.pending_permission {
                Some(p) => format!(" Permission Required: {} ({}) ", p.tool_name, p.rule),
                None => " Permission Required ".to_string(),
            };
            let items = vec![
                "Allow once (re-run this turn)".to_string(),
                "Always allow (add to settings.json & re-run)".to_string(),
                "Deny".to_string(),
            ];
            let list_items: Vec<ListItem> = items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let style = if i == app.modal_index {
                        Style::default()
                            .bg(ACCENT)
                            .fg(BG_DARK)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(TEXT_MAIN)
                    };
                    ListItem::new(format!("  {item}")).style(style)
                })
                .collect();
            let block = Block::default()
                .title(title_str)
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(YELLOW))
                .style(Style::default().bg(BG_SURFACE));
            let mut state = ListState::default();
            state.select(Some(app.modal_index.min(2)));
            frame.render_stateful_widget(List::new(list_items).block(block), popup, &mut state);
            return;
        }
        ModalKind::Account | ModalKind::ProxyEditor | ModalKind::None => return,
    };

    let list_items: Vec<ListItem> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let style = if i == app.modal_index {
                Style::default()
                    .bg(ACCENT)
                    .fg(BG_DARK)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(TEXT_MAIN)
            };
            ListItem::new(format!("  {item}")).style(style)
        })
        .collect();

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().bg(BG_SURFACE));

    let mut state = ListState::default();
    state.select(Some(app.modal_index.min(items.len().saturating_sub(1))));
    frame.render_stateful_widget(List::new(list_items).block(block), popup, &mut state);
}

fn draw_account_modal(frame: &mut Frame, app: &App, area: Rect) {
    let popup = centered_rect(72, 72, area);
    frame.render_widget(Clear, popup);

    let outer = Block::default()
        .title(" Account & Limits ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().bg(BG_SURFACE));
    let inner = outer.inner(popup);
    frame.render_widget(outer, popup);

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5), // Active account + token stats
            Constraint::Min(6),    // Model quotas
            Constraint::Length(7), // Saved accounts list
            Constraint::Length(1), // Key hints
        ])
        .split(inner);

    let email = app
        .account
        .active_email
        .as_deref()
        .unwrap_or("(not logged in)");
    let auth = app.account.auth_method.as_deref().unwrap_or("-");
    let info_lines = vec![
        Line::from(vec![
            Span::styled("  Active:   ", Style::default().fg(MUTED)),
            Span::styled(email, Style::default().fg(CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  ({auth})"), Style::default().fg(MUTED)),
        ]),
        Line::from(vec![
            Span::styled("  Session:  ", Style::default().fg(MUTED)),
            Span::styled(format_tokens(app.total_tokens), Style::default().fg(TEXT_MAIN)),
            Span::styled("   Today: ", Style::default().fg(MUTED)),
            Span::styled(
                format_tokens(app.usage_stats.today_tokens),
                Style::default().fg(GREEN),
            ),
            Span::styled("   All-time: ", Style::default().fg(MUTED)),
            Span::styled(
                format_tokens(app.usage_stats.all_time_tokens),
                Style::default().fg(TEXT_MAIN),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  MODEL QUOTAS",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
    ];
    frame.render_widget(Paragraph::new(info_lines), sections[0]);

    let mut quota_lines = Vec::new();
    if app.account.loading_quota {
        quota_lines.push(Line::from(Span::styled(
            "  Fetching quotas...",
            Style::default().fg(YELLOW),
        )));
    } else if let Some(ref err) = app.account.quota_error {
        quota_lines.push(Line::from(Span::styled(
            format!("  {err}"),
            Style::default().fg(MUTED),
        )));
    } else if app.account.quotas.is_empty() {
        quota_lines.push(Line::from(Span::styled(
            "  No quota data (press r to refresh)",
            Style::default().fg(MUTED),
        )));
    } else {
        for q in &app.account.quotas {
            let filled = ((q.remaining_pct / 10.0).round() as usize).min(10);
            let bar = format!("[{}{}]", "█".repeat(filled), "░".repeat(10 - filled));
            let color = if q.remaining_pct <= 15.0 {
                RED
            } else if q.remaining_pct <= 40.0 {
                YELLOW
            } else {
                GREEN
            };
            quota_lines.push(Line::from(vec![
                Span::styled(format!("  {:<28} ", q.name), Style::default().fg(TEXT_MAIN)),
                Span::styled(format!("{bar} {:>3.0}%", q.remaining_pct), Style::default().fg(color)),
                Span::styled(format!("  reset {}", q.reset_in), Style::default().fg(MUTED)),
            ]));
        }
    }
    frame.render_widget(
        Paragraph::new(quota_lines).wrap(Wrap { trim: false }),
        sections[1],
    );

    let accounts_block = Block::default()
        .title(" Saved Accounts (Enter to switch) ")
        .borders(Borders::TOP)
        .border_style(Style::default().fg(BORDER_SUBTLE));
    let acc_items: Vec<ListItem> = if app.account.saved_accounts.is_empty() {
        vec![ListItem::new("  (no saved accounts — press s to save current)").style(Style::default().fg(MUTED))]
    } else {
        app.account
            .saved_accounts
            .iter()
            .enumerate()
            .map(|(i, acc)| {
                let is_active = app.account.active_email.as_deref() == Some(acc.as_str());
                let marker = if is_active { "●" } else { "○" };
                let selected = i == app.modal_index;
                let style = if selected {
                    Style::default()
                        .bg(ACCENT)
                        .fg(BG_DARK)
                        .add_modifier(Modifier::BOLD)
                } else if is_active {
                    Style::default().fg(GREEN)
                } else {
                    Style::default().fg(TEXT_MAIN)
                };
                ListItem::new(format!("  {marker} {acc}")).style(style)
            })
            .collect()
    };
    let mut state = ListState::default();
    if !app.account.saved_accounts.is_empty() {
        state.select(Some(
            app.modal_index
                .min(app.account.saved_accounts.len().saturating_sub(1)),
        ));
    }
    frame.render_stateful_widget(
        List::new(acc_items).block(accounts_block),
        sections[2],
        &mut state,
    );

    let hints = Line::from(vec![
        Span::styled("  Enter", Style::default().fg(ACCENT)),
        Span::styled(" switch  ", Style::default().fg(MUTED)),
        Span::styled("r", Style::default().fg(ACCENT)),
        Span::styled(" refresh  ", Style::default().fg(MUTED)),
        Span::styled("s", Style::default().fg(ACCENT)),
        Span::styled(" save  ", Style::default().fg(MUTED)),
        Span::styled("n", Style::default().fg(ACCENT)),
        Span::styled(" add new  ", Style::default().fg(MUTED)),
        Span::styled("Esc", Style::default().fg(ACCENT)),
        Span::styled(" close", Style::default().fg(MUTED)),
    ]);
    frame.render_widget(Paragraph::new(hints), sections[3]);
}

fn centered_horizontal(max_width: u16, r: Rect) -> Rect {
    let w = max_width.min(r.width.saturating_sub(4));
    let x = r.x + (r.width.saturating_sub(w)) / 2;
    Rect::new(x, r.y, w, r.height)
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}
