use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::ui::logo::{FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};

const CODE_KEYWORDS: [&str; 24] = [
    "fn", "pub", "let", "mut", "struct", "enum", "impl", "trait", "match", "if", "else", "for",
    "while", "return", "async", "await", "use", "mod", "const", "def", "class", "import", "from",
    "function",
];

const DIVIDER_COLOR: Color = Color::Rgb(58, 66, 78);

fn severity_badge(label: &str) -> Option<(&'static str, Style)> {
    let norm = label
        .trim()
        .trim_matches(|c| matches!(c, '[' | ']' | ':' | '*'))
        .to_ascii_lowercase();
    match norm.as_str() {
        "critical" | "kritis" => Some((
            " CRITICAL ",
            Style::default()
                .fg(Color::White)
                .bg(Color::Red)
                .add_modifier(Modifier::BOLD),
        )),
        "high" | "tinggi" => Some((
            " HIGH ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Rgb(249, 115, 22))
                .add_modifier(Modifier::BOLD),
        )),
        "medium" | "sedang" => Some((
            " MEDIUM ",
            Style::default()
                .fg(Color::Black)
                .bg(FLAME_GOLD)
                .add_modifier(Modifier::BOLD),
        )),
        "low" | "rendah" => Some((
            " LOW ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        "info" => Some((
            " INFO ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )),
        "ok" => Some((
            " OK ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )),
        "pass" => Some((
            " PASS ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )),
        _ => None,
    }
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() < 3 {
        return false;
    }
    let first = compact.chars().next().unwrap_or(' ');
    matches!(first, '-' | '*' | '_') && compact.chars().all(|c| c == first)
}

fn parse_numbered_item(trimmed: &str) -> Option<(&str, &str)> {
    let dot_pos = trimmed.find(". ")?;
    if dot_pos == 0 || dot_pos > 4 {
        return None;
    }
    let num = &trimmed[..dot_pos];
    if num.chars().all(|c| c.is_ascii_digit()) {
        Some((num, &trimmed[dot_pos + 2..]))
    } else {
        None
    }
}

fn is_table_row(trimmed: &str) -> bool {
    trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 2
}

fn split_table_cells(trimmed: &str) -> Vec<String> {
    let inner = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or(trimmed);
    inner.split('|').map(|c| c.trim().to_string()).collect()
}

fn is_table_separator(trimmed: &str) -> bool {
    if !is_table_row(trimmed) {
        return false;
    }
    let cells = split_table_cells(trimmed);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let t = c.trim();
            !t.is_empty() && t.contains('-') && t.chars().all(|ch| ch == '-' || ch == ':')
        })
}

fn strip_trailing_line_ref(s: &str) -> (&str, Option<String>) {
    if let Some((base, frag)) = s.rsplit_once("#L") {
        if !frag.is_empty()
            && frag
                .chars()
                .all(|c| c.is_ascii_digit() || c == '-' || c == 'L')
        {
            let norm = frag.replace("-L", "-");
            return (base, Some(format!(":{norm}")));
        }
    }
    if let Some((base, line_part)) = s.rsplit_once(':') {
        if !base.is_empty()
            && !line_part.is_empty()
            && line_part.chars().all(|c| c.is_ascii_digit() || c == '-')
        {
            return (base, Some(format!(":{line_part}")));
        }
    }
    (s, None)
}

fn is_windows_drive_path(target: &str) -> bool {
    let t = target.strip_prefix('/').unwrap_or(target);
    let bytes = t.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

fn is_local_file_target(target: &str) -> bool {
    let t = target.trim();
    t.starts_with('/')
        || t.starts_with("file://")
        || is_windows_drive_path(t)
        || (!t.contains("://") && (t.contains('/') || t.contains('\\') || t.contains('.')))
}

fn format_compact_file_link(label: &str, target: &str) -> String {
    let clean_label = label.trim();
    let (_, label_line) = strip_trailing_line_ref(clean_label);
    let (_, target_line) = strip_trailing_line_ref(target.trim());
    if label_line.is_none() {
        if let Some(line_ref) = target_line {
            return format!("{clean_label}{line_ref}");
        }
    }
    clean_label.to_string()
}

fn push_heading_content(content: &str, default_style: Style, spans: &mut Vec<Span<'static>>) {
    let trimmed = content.trim();
    if let Some(badge_rest) = trimmed.strip_prefix('[') {
        if let Some(close) = badge_rest.find(']') {
            let tag = &badge_rest[..close];
            if let Some((badge_txt, badge_style)) = severity_badge(tag) {
                spans.push(Span::styled(badge_txt.to_string(), badge_style));
                let rest = badge_rest[close + 1..].trim_start();
                if !rest.is_empty() {
                    spans.push(Span::raw(" "));
                    spans.extend(parse_inline_spans_styled(rest, default_style));
                }
                return;
            }
        }
    }

    let first_sep = trimmed
        .find(|c: char| c.is_whitespace() || c == ':' || c == '—' || c == '-')
        .unwrap_or(trimmed.len());
    let first_word = &trimmed[..first_sep];
    if let Some((badge_txt, badge_style)) = severity_badge(first_word) {
        spans.push(Span::styled(badge_txt.to_string(), badge_style));
        let rest = trimmed[first_sep..].trim_start_matches([':', ' ']);
        if !rest.is_empty() {
            spans.push(Span::raw(" "));
            spans.extend(parse_inline_spans_styled(rest, default_style));
        }
        return;
    }

    spans.extend(parse_inline_spans_styled(trimmed, default_style));
}

fn parse_inline_with_leading_severity(text: &str, base_style: Style) -> Vec<Span<'static>> {
    let trimmed = text.trim_start();
    if let Some((word, rest)) = trimmed.split_once(':') {
        if !word.contains(' ') {
            if let Some((badge_txt, badge_style)) = severity_badge(word) {
                let mut spans = vec![Span::styled(badge_txt.to_string(), badge_style)];
                let after = rest.trim_start();
                if !after.is_empty() {
                    spans.push(Span::raw(" "));
                    spans.extend(parse_inline_spans_styled(after, base_style));
                }
                return spans;
            }
        }
    }
    parse_inline_spans_styled(text, base_style)
}

fn spans_display_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| s.content.chars().count()).sum()
}

fn truncate_spans(spans: Vec<Span<'static>>, max_width: usize) -> Vec<Span<'static>> {
    if spans_display_width(&spans) <= max_width {
        return spans;
    }
    if max_width == 0 {
        return Vec::new();
    }
    let keep = max_width.saturating_sub(1);
    let mut out = Vec::new();
    let mut remaining = keep;
    let mut last_style = Style::default();
    for span in spans {
        if remaining == 0 {
            break;
        }
        last_style = span.style;
        let count = span.content.chars().count();
        if count <= remaining {
            remaining -= count;
            out.push(span);
        } else {
            let truncated: String = span.content.chars().take(remaining).collect();
            out.push(Span::styled(truncated, span.style));
            break;
        }
    }
    out.push(Span::styled("…", last_style));
    out
}

fn render_table_block(rows: &[&str], out: &mut Vec<Line<'static>>) {
    let header = split_table_cells(rows[0]);
    let data_rows: Vec<Vec<String>> = rows[2..].iter().map(|r| split_table_cells(r)).collect();
    let col_count = header
        .len()
        .max(data_rows.iter().map(|r| r.len()).max().unwrap_or(0));
    if col_count == 0 {
        return;
    }

    let mut widths = vec![3usize; col_count];
    for (c, cell) in header.iter().enumerate() {
        let w = spans_display_width(&parse_inline_spans(cell));
        widths[c] = widths[c].max(w);
    }
    for row in &data_rows {
        for (c, cell) in row.iter().enumerate() {
            let w = spans_display_width(&parse_inline_spans(cell));
            widths[c] = widths[c].max(w);
        }
    }
    for w in &mut widths {
        *w = (*w).min(48);
    }

    let border_line = |left: &str, mid: &str, right: &str| -> Line<'static> {
        let mut s = String::from("  ");
        s.push_str(left);
        for (idx, w) in widths.iter().enumerate() {
            s.push_str(&"─".repeat(*w + 2));
            if idx + 1 < widths.len() {
                s.push_str(mid);
            }
        }
        s.push_str(right);
        Line::from(Span::styled(s, Style::default().fg(TERRACOTTA)))
    };

    let render_row = |cells: &[String], cell_style: Style| -> Line<'static> {
        let mut spans = vec![
            Span::raw("  "),
            Span::styled("│ ", Style::default().fg(TERRACOTTA)),
        ];
        for (idx, w) in widths.iter().enumerate() {
            let raw = cells.get(idx).map(String::as_str).unwrap_or("");
            let cell_spans = truncate_spans(parse_inline_spans_styled(raw, cell_style), *w);
            let used = spans_display_width(&cell_spans);
            spans.extend(cell_spans);
            if *w > used {
                spans.push(Span::raw(" ".repeat(*w - used)));
            }
            if idx + 1 < widths.len() {
                spans.push(Span::styled(" │ ", Style::default().fg(TERRACOTTA)));
            } else {
                spans.push(Span::styled(" │", Style::default().fg(TERRACOTTA)));
            }
        }
        Line::from(spans)
    };

    out.push(border_line("╭", "┬", "╮"));
    out.push(render_row(
        &header,
        Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
    ));
    out.push(border_line("├", "┼", "┤"));
    for row in &data_rows {
        out.push(render_row(row, Style::default()));
    }
    out.push(border_line("╰", "┴", "╯"));
}

fn is_proposal_fence(kind: &str) -> bool {
    kind == "harness-proposal" || kind == "dalang-proposal"
}

fn is_mcp_fence(kind: &str) -> bool {
    kind == "harness-mcp" || kind == "dalang-mcp"
}

fn is_structured_fence(kind: &str) -> bool {
    is_proposal_fence(kind) || is_mcp_fence(kind)
}

/// Renders assistant Markdown into styled Ratatui lines:
/// - Headings with dividers, severity badges (`CRITICAL`/`HIGH`/`MEDIUM`/`LOW`), and blockquotes
/// - Compact file links (`[label](/abs/path:15)` -> ` label:15 `), inline `` `code` ``, `**bold**`, `*italic*`
/// - Pipe tables, numbered & nested bullet lists, horizontal rules, and fenced code blocks
/// - Collapses raw `harness-proposal`/`harness-mcp` (legacy `dalang-*`) JSON blocks into compact badges
pub fn render_markdown_lines(text: &str) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut in_fence = false;
    let mut fence_kind = String::new();
    let mut special_buf = String::new();

    // Strip terminal control/escape sequences so untrusted model output or file excerpts
    // can never inject ANSI/OSC sequences into the TUI.
    let cleaned = crate::sanitize_terminal_text(text);
    let raw_lines: Vec<&str> = cleaned.lines().collect();
    let mut idx = 0usize;
    while idx < raw_lines.len() {
        let raw_line = raw_lines[idx];
        let trimmed = raw_line.trim();
        if let Some(after_ticks) = trimmed.strip_prefix("```") {
            if !in_fence {
                in_fence = true;
                fence_kind = after_ticks.trim().to_ascii_lowercase();
                special_buf.clear();
                if !is_structured_fence(&fence_kind) {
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
                idx += 1;
                continue;
            } else if trimmed == "```" {
                if is_proposal_fence(&fence_kind) {
                    let path = serde_json::from_str::<serde_json::Value>(special_buf.trim())
                        .ok()
                        .and_then(|v| {
                            if let Some(arr) = v.as_array() {
                                Some(format!("{} file", arr.len()))
                            } else {
                                v.get("relative_path")
                                    .and_then(|p| p.as_str())
                                    .map(str::to_string)
                            }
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
                } else if is_mcp_fence(&fence_kind) {
                    let label = serde_json::from_str::<serde_json::Value>(special_buf.trim())
                        .ok()
                        .map(|v| {
                            if let Some(arr) = v.as_array() {
                                format!("{} panggilan tool", arr.len())
                            } else {
                                let s =
                                    v.get("server_id").and_then(|x| x.as_str()).unwrap_or("mcp");
                                let t = v
                                    .get("tool_name")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("tool");
                                format!("{s}.{t}")
                            }
                        })
                        .unwrap_or_else(|| "mcp.tool".into());
                    out.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            format!("▸ [Permintaan Tool MCP: {label} — menunggu persetujuan]"),
                            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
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
                idx += 1;
                continue;
            }
        }

        if in_fence {
            if is_structured_fence(&fence_kind) {
                special_buf.push_str(raw_line);
                special_buf.push('\n');
            } else {
                out.push(render_code_line(raw_line));
            }
            idx += 1;
            continue;
        }

        if idx + 1 < raw_lines.len()
            && is_table_row(trimmed)
            && is_table_separator(raw_lines[idx + 1].trim())
        {
            let start = idx;
            idx += 2;
            while idx < raw_lines.len() && is_table_row(raw_lines[idx].trim()) {
                idx += 1;
            }
            render_table_block(&raw_lines[start..idx], &mut out);
            continue;
        }

        if is_horizontal_rule(trimmed) {
            out.push(Line::from(Span::styled(
                "  ────────────────────────────────────────",
                Style::default().fg(DIVIDER_COLOR),
            )));
            idx += 1;
            continue;
        }

        if let Some(h) = trimmed
            .strip_prefix("#### ")
            .or_else(|| trimmed.strip_prefix("### "))
        {
            let mut spans = vec![
                Span::raw("  "),
                Span::styled("▸ ", Style::default().fg(FLAME_GOLD)),
            ];
            push_heading_content(
                h,
                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                &mut spans,
            );
            out.push(Line::from(spans));
        } else if let Some(h) = trimmed
            .strip_prefix("## ")
            .or_else(|| trimmed.strip_prefix("# "))
        {
            if out
                .last()
                .is_some_and(|l| l.spans.iter().any(|s| !s.content.trim().is_empty()))
            {
                out.push(Line::from(""));
            }
            let mut spans = vec![
                Span::raw("  "),
                Span::styled("▎ ", Style::default().fg(TERRACOTTA)),
            ];
            push_heading_content(
                h,
                Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                &mut spans,
            );
            out.push(Line::from(spans));
            out.push(Line::from(Span::styled(
                "  ────────────────────────────────────",
                Style::default().fg(DIVIDER_COLOR),
            )));
        } else if let Some(quote) = trimmed
            .strip_prefix("> ")
            .or_else(|| (trimmed == ">").then_some(""))
        {
            let mut spans = vec![
                Span::raw("  "),
                Span::styled("▎ ", Style::default().fg(Color::Cyan)),
            ];
            spans.extend(parse_inline_with_leading_severity(
                quote,
                Style::default().fg(SLATE_LIGHT),
            ));
            out.push(Line::from(spans));
        } else if let Some(bullet) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            let leading_spaces = raw_line.len() - raw_line.trim_start().len();
            let extra_indent = " ".repeat((leading_spaces / 2).min(4) * 2);
            let (glyph, glyph_color) = if leading_spaces >= 2 {
                ("◦ ", SLATE_BASE)
            } else {
                ("• ", TERRACOTTA)
            };
            let mut spans = vec![
                Span::raw(format!("  {extra_indent}")),
                Span::styled(glyph, Style::default().fg(glyph_color)),
            ];
            spans.extend(parse_inline_with_leading_severity(bullet, Style::default()));
            out.push(Line::from(spans));
        } else if let Some((num, rest)) = parse_numbered_item(trimmed) {
            let leading_spaces = raw_line.len() - raw_line.trim_start().len();
            let extra_indent = " ".repeat((leading_spaces / 2).min(4) * 2);
            let mut spans = vec![
                Span::raw(format!("  {extra_indent}")),
                Span::styled(
                    format!("{num}. "),
                    Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                ),
            ];
            spans.extend(parse_inline_with_leading_severity(rest, Style::default()));
            out.push(Line::from(spans));
        } else {
            let mut spans = vec![Span::raw("  ")];
            spans.extend(parse_inline_with_leading_severity(
                raw_line,
                Style::default(),
            ));
            out.push(Line::from(spans));
        }

        idx += 1;
    }

    if in_fence && is_structured_fence(&fence_kind) {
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
    if trimmed.starts_with("//") || trimmed == "#" || trimmed.starts_with("# ") {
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
    let mut escaped = false;
    for ch in line.chars() {
        if in_str {
            buf.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                spans.push(Span::styled(
                    std::mem::take(&mut buf),
                    Style::default().fg(Color::Green),
                ));
                in_str = false;
            }
        } else if ch == '"' {
            flush_code_tokens(&mut buf, &mut spans);
            buf.push(ch);
            in_str = true;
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
    parse_inline_spans_styled(line, Style::default())
}

fn parse_inline_spans_styled(line: &str, base_style: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut plain = String::new();

    let flush_plain = |plain: &mut String, spans: &mut Vec<Span<'static>>| {
        if !plain.is_empty() {
            spans.push(Span::styled(std::mem::take(plain), base_style));
        }
    };

    while i < chars.len() {
        if chars[i] == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '`') {
                flush_plain(&mut plain, &mut spans);
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                spans.push(Span::styled(
                    format!(" {code} "),
                    Style::default().fg(FLAME_GOLD).bg(Color::Rgb(36, 40, 48)),
                ));
                i += end + 2;
                continue;
            }
        }

        if chars[i] == '[' {
            if let Some(rel_close) = chars[i + 1..].iter().position(|&c| c == ']') {
                let close_idx = i + 1 + rel_close;
                let label: String = chars[i + 1..close_idx].iter().collect();
                if close_idx + 1 < chars.len() && chars[close_idx + 1] == '(' {
                    if let Some(rel_paren) = chars[close_idx + 2..].iter().position(|&c| c == ')') {
                        let paren_idx = close_idx + 2 + rel_paren;
                        let target: String = chars[close_idx + 2..paren_idx].iter().collect();
                        flush_plain(&mut plain, &mut spans);
                        let t_trim = target.trim();
                        if t_trim.starts_with("http://") || t_trim.starts_with("https://") {
                            spans.push(Span::styled(
                                label.clone(),
                                Style::default()
                                    .fg(Color::Cyan)
                                    .add_modifier(Modifier::UNDERLINED),
                            ));
                            if label.trim() != t_trim {
                                spans.push(Span::styled(
                                    format!(" ({t_trim})"),
                                    Style::default().fg(SLATE_BASE),
                                ));
                            }
                        } else if is_local_file_target(t_trim) {
                            let compact = format_compact_file_link(&label, t_trim);
                            spans.push(Span::styled(
                                format!(" {compact} "),
                                Style::default().fg(Color::Cyan).bg(Color::Rgb(26, 36, 46)),
                            ));
                        } else {
                            spans.push(Span::styled(
                                label,
                                Style::default()
                                    .fg(Color::Cyan)
                                    .add_modifier(Modifier::UNDERLINED),
                            ));
                        }
                        i = paren_idx + 1;
                        continue;
                    }
                } else if let Some((badge_txt, badge_style)) = severity_badge(&label) {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(Span::styled(badge_txt.to_string(), badge_style));
                    i = close_idx + 1;
                    continue;
                }
            }
        }

        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(end) = chars[i + 2..]
                .windows(2)
                .position(|w| w[0] == '*' && w[1] == '*')
            {
                flush_plain(&mut plain, &mut spans);
                let bold: String = chars[i + 2..i + 2 + end].iter().collect();
                let trimmed_bold = bold.trim();
                let has_colon = trimmed_bold.ends_with(':');
                let bare = trimmed_bold.trim_end_matches(':');
                if let Some((badge_txt, badge_style)) = severity_badge(bare) {
                    spans.push(Span::styled(badge_txt.to_string(), badge_style));
                    if has_colon {
                        spans.push(Span::styled(":", base_style));
                    }
                } else {
                    spans.push(Span::styled(
                        bold,
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD),
                    ));
                }
                i += end + 4;
                continue;
            }
        }

        if chars[i] == '*' && (i + 1 >= chars.len() || chars[i + 1] != '*') {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '*') {
                if end > 0 {
                    flush_plain(&mut plain, &mut spans);
                    let italic: String = chars[i + 1..i + 1 + end].iter().collect();
                    spans.push(Span::styled(
                        italic,
                        Style::default()
                            .fg(SLATE_LIGHT)
                            .add_modifier(Modifier::ITALIC),
                    ));
                    i += end + 2;
                    continue;
                }
            }
        }

        plain.push(chars[i]);
        i += 1;
    }

    flush_plain(&mut plain, &mut spans);
    if spans.is_empty() {
        spans.push(Span::styled("", base_style));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flatten_lines(lines: &[Line<'_>]) -> String {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn renders_markdown_code_inline_and_collapses_proposal_block() {
        let md = "## Ringkasan\n- Cek `src/lib.rs` dengan **teliti**\n```rust\nfn ok() {}\n```\n```dalang-proposal\n{\"relative_path\":\"src/lib.rs\",\"proposed_content\":\"x\"}\n```";
        let lines = render_markdown_lines(md);
        let flattened = flatten_lines(&lines);
        assert!(flattened.contains("Ringkasan"));
        assert!(flattened.contains("src/lib.rs"));
        assert!(flattened.contains("│ fn ok() {}"));
        assert!(flattened.contains("[Usulan Diff: src/lib.rs"));
    }

    #[test]
    fn collapses_absolute_file_links_and_preserves_line_numbers() {
        let md = "- Cek [.mc-test/server.properties](/C:/Users/Nuel/Desktop/CHATBIASA/.mc-test/server.properties:15) dan [out.log](/C:/Users/Nuel/Desktop/CHATBIASA/out.log:58).";
        let flattened = flatten_lines(&render_markdown_lines(md));
        assert!(flattened.contains(".mc-test/server.properties:15"));
        assert!(flattened.contains("out.log:58"));
        assert!(!flattened.contains("/C:/Users/Nuel"));
    }

    #[test]
    fn renders_severity_badges_tables_quotes_and_numbered_lists() {
        let md = "## Critical\n1. [HIGH] Port terbuka di `0.0.0.0:25699`\n> Catatan keamanan\n---\n| Level | File |\n| --- | --- |\n| **Medium** | `out.log` |";
        let lines = render_markdown_lines(md);
        let flattened = flatten_lines(&lines);
        assert!(flattened.contains(" CRITICAL "));
        assert!(flattened.contains(" HIGH "));
        assert!(flattened.contains(" MEDIUM "));
        assert!(flattened.contains("1. "));
        assert!(flattened.contains("▎ Catatan keamanan"));
        assert!(flattened.contains("╭─"));
        assert!(flattened.contains("╰─"));
    }

    #[test]
    fn truncates_wide_table_cells_and_summarizes_array_special_blocks() {
        let long_cell = "a".repeat(70);
        let md = format!(
            "| Col |\n| --- |\n| {long_cell} |\n\
             ```dalang-proposal\n[{{\"relative_path\":\"a.rs\"}},{{\"relative_path\":\"b.rs\"}}]\n```\n\
             ```dalang-mcp\n[{{\"server_id\":\"s\",\"tool_name\":\"t1\"}},{{\"server_id\":\"s\",\"tool_name\":\"t2\"}}]\n```"
        );
        let lines = render_markdown_lines(&md);
        let top_width = lines[0]
            .spans
            .iter()
            .map(|s| s.content.chars().count())
            .sum::<usize>();
        let data_width = lines[3]
            .spans
            .iter()
            .map(|s| s.content.chars().count())
            .sum::<usize>();
        assert_eq!(top_width, data_width);
        let flattened = flatten_lines(&lines);
        assert!(flattened.contains("…"));
        assert!(flattened.contains("[Usulan Diff: 2 file"));
        assert!(flattened.contains("[Permintaan Tool MCP: 2 panggilan tool"));
    }
}
