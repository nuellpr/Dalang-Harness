use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::ui::logo::{FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};

const CODE_KEYWORDS: [&str; 24] = [
    "fn", "pub", "let", "mut", "struct", "enum", "impl", "trait", "match", "if", "else", "for",
    "while", "return", "async", "await", "use", "mod", "const", "def", "class", "import", "from",
    "function",
];

/// Renders assistant Markdown into styled Ratatui lines:
/// - Headings, lists, inline `` `code` ``, and `**bold**`
/// - Fenced code blocks with a terracotta gutter and lightweight syntax tinting
/// - Collapses raw `dalang-proposal` and `dalang-mcp` JSON blocks into compact readable badges
pub fn render_markdown_lines(text: &str) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let mut in_fence = false;
    let mut fence_kind = String::new();
    let mut special_buf = String::new();

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if let Some(after_ticks) = trimmed.strip_prefix("```") {
            if !in_fence {
                in_fence = true;
                fence_kind = after_ticks.trim().to_ascii_lowercase();
                special_buf.clear();
                if fence_kind != "dalang-proposal" && fence_kind != "dalang-mcp" {
                    let label = if fence_kind.is_empty() {
                        "code"
                    } else {
                        fence_kind.as_str()
                    };
                    out.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled("╭─ ", Style::default().fg(TERRACOTTA)),
                        Span::styled(
                            label.to_string(),
                            Style::default().fg(SLATE_BASE).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                }
                continue;
            } else if trimmed == "```" {
                if fence_kind == "dalang-proposal" {
                    let path = serde_json::from_str::<serde_json::Value>(special_buf.trim())
                        .ok()
                        .and_then(|v| {
                            v.get("relative_path")
                                .and_then(|p| p.as_str())
                                .map(str::to_string)
                        })
                        .unwrap_or_else(|| "file".into());
                    out.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            format!("▸ [Usulan Diff: {path} — tinjau di /review (F3)]"),
                            Style::default()
                                .fg(Color::Green)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]));
                } else if fence_kind == "dalang-mcp" {
                    let label = serde_json::from_str::<serde_json::Value>(special_buf.trim())
                        .ok()
                        .map(|v| {
                            let s = v.get("server_id").and_then(|x| x.as_str()).unwrap_or("mcp");
                            let t = v.get("tool_name").and_then(|x| x.as_str()).unwrap_or("tool");
                            format!("{s}.{t}")
                        })
                        .unwrap_or_else(|| "mcp.tool".into());
                    out.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            format!("▸ [Permintaan Tool MCP: {label} — menunggu persetujuan]"),
                            Style::default()
                                .fg(FLAME_GOLD)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]));
                } else {
                    out.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled("╰────", Style::default().fg(TERRACOTTA)),
                    ]));
                }
                in_fence = false;
                fence_kind.clear();
                special_buf.clear();
            }
            continue;
        }

        if in_fence {
            if fence_kind == "dalang-proposal" || fence_kind == "dalang-mcp" {
                special_buf.push_str(raw_line);
                special_buf.push('\n');
            } else {
                out.push(render_code_line(raw_line));
            }
            continue;
        }

        if let Some(h) = trimmed.strip_prefix("### ") {
            out.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    h.to_string(),
                    Style::default()
                        .fg(FLAME_GOLD)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        } else if let Some(h) = trimmed
            .strip_prefix("## ")
            .or_else(|| trimmed.strip_prefix("# "))
        {
            out.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    h.to_string(),
                    Style::default()
                        .fg(TERRACOTTA)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        } else if let Some(bullet) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let mut spans = vec![
                Span::raw("  "),
                Span::styled("• ", Style::default().fg(TERRACOTTA)),
            ];
            spans.extend(parse_inline_spans(bullet));
            out.push(Line::from(spans));
        } else {
            let mut spans = vec![Span::raw("  ")];
            spans.extend(parse_inline_spans(raw_line));
            out.push(Line::from(spans));
        }
    }

    if in_fence && (fence_kind == "dalang-proposal" || fence_kind == "dalang-mcp") {
        out.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(
                format!("▸ [Menyusun blok {fence_kind}...]"),
                Style::default().fg(SLATE_BASE),
            ),
        ]));
    }

    out
}

fn render_code_line(line: &str) -> Line<'static> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") || trimmed.starts_with('#') {
        return Line::from(vec![
            Span::raw("  "),
            Span::styled("│ ", Style::default().fg(TERRACOTTA)),
            Span::styled(line.to_string(), Style::default().fg(SLATE_BASE)),
        ]);
    }

    let mut spans = vec![
        Span::raw("  "),
        Span::styled("│ ", Style::default().fg(TERRACOTTA)),
    ];
    let mut buf = String::new();
    let mut in_str = false;
    for ch in line.chars() {
        if ch == '"' {
            if in_str {
                buf.push(ch);
                spans.push(Span::styled(
                    std::mem::take(&mut buf),
                    Style::default().fg(Color::Green),
                ));
                in_str = false;
            } else {
                flush_code_tokens(&mut buf, &mut spans);
                buf.push(ch);
                in_str = true;
            }
        } else {
            buf.push(ch);
        }
    }
    if in_str {
        spans.push(Span::styled(buf, Style::default().fg(Color::Green)));
    } else {
        flush_code_tokens(&mut buf, &mut spans);
    }
    Line::from(spans)
}

fn flush_code_tokens(buf: &mut String, spans: &mut Vec<Span<'static>>) {
    if buf.is_empty() {
        return;
    }
    let text = std::mem::take(buf);
    let mut token = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            token.push(ch);
        } else {
            if !token.is_empty() {
                let tok = std::mem::take(&mut token);
                let style = if CODE_KEYWORDS.contains(&tok.as_str()) {
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::White)
                };
                spans.push(Span::styled(tok, style));
            }
            spans.push(Span::styled(
                ch.to_string(),
                Style::default().fg(SLATE_LIGHT),
            ));
        }
    }
    if !token.is_empty() {
        let style = if CODE_KEYWORDS.contains(&token.as_str()) {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        spans.push(Span::styled(token, style));
    }
}

fn parse_inline_spans(line: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut plain = String::new();

    while i < chars.len() {
        if chars[i] == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '`') {
                if !plain.is_empty() {
                    spans.push(Span::raw(std::mem::take(&mut plain)));
                }
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                spans.push(Span::styled(
                    format!(" {code} "),
                    Style::default()
                        .fg(FLAME_GOLD)
                        .bg(Color::Rgb(36, 40, 48)),
                ));
                i += end + 2;
                continue;
            }
        }
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(end) = chars[i + 2..]
                .windows(2)
                .position(|w| w[0] == '*' && w[1] == '*')
            {
                if !plain.is_empty() {
                    spans.push(Span::raw(std::mem::take(&mut plain)));
                }
                let bold: String = chars[i + 2..i + 2 + end].iter().collect();
                spans.push(Span::styled(
                    bold,
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ));
                i += end + 4;
                continue;
            }
        }
        plain.push(chars[i]);
        i += 1;
    }

    if !plain.is_empty() {
        spans.push(Span::raw(plain));
    }
    if spans.is_empty() {
        spans.push(Span::raw(""));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_markdown_code_inline_and_collapses_proposal_block() {
        let md = "## Ringkasan\n- Cek `src/lib.rs` dengan **teliti**\n```rust\nfn ok() {}\n```\n```dalang-proposal\n{\"relative_path\":\"src/lib.rs\",\"proposed_content\":\"x\"}\n```";
        let lines = render_markdown_lines(md);
        let flattened: String = lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(flattened.contains("Ringkasan"));
        assert!(flattened.contains("src/lib.rs"));
        assert!(flattened.contains("│ fn ok() {}"));
        assert!(flattened.contains("[Usulan Diff: src/lib.rs"));
    }
}
