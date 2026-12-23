//! TUI panel for inspecting active MCP servers: transport, env/OAuth readiness,
//! discovered tools, usage counters and the exact context injected into prompts.

use std::collections::HashMap;
use std::time::Instant;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::extensions::McpInspectionReport;
use crate::ui::icons::{batik_progress_bar, WorkStage};
use crate::ui::logo::{FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};

#[derive(Debug, Clone, Default)]
pub struct McpUsageStat {
    pub calls: usize,
    pub errors: usize,
    pub last_used: Option<Instant>,
}

impl McpUsageStat {
    pub fn record(&mut self, ok: bool) {
        self.calls += 1;
        if !ok {
            self.errors += 1;
        }
        self.last_used = Some(Instant::now());
    }

    pub fn last_used_label(&self) -> String {
        match self.last_used {
            Some(t) => format!("{:.0}s lalu", t.elapsed().as_secs_f32()),
            None => "-".to_string(),
        }
    }
}

pub fn usage_key(server_id: &str, tool_name: &str) -> String {
    format!("{server_id}.{tool_name}")
}

/// Renders the MCP inspector view. Content scrolls with `scroll`.
pub fn render_mcp_inspect_panel(
    frame: &mut Frame,
    area: Rect,
    report: &McpInspectionReport,
    usage: &HashMap<String, McpUsageStat>,
    active_call: Option<(String, String)>,
    scroll: u16,
    tick: usize,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(4), Constraint::Min(5)])
        .split(area);

    let spin = WorkStage::Mcp.animated(tick);
    let summary = Line::from(vec![
        Span::styled(format!(" {spin} "), Style::default().fg(TERRACOTTA)),
        Span::styled(
            "MCP Inspector",
            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                " · {}/{} server aktif · {} tool aktif ({} total) · konteks MCP {} char",
                report.active_servers,
                report.total_servers,
                report.active_tools,
                report.total_tools,
                report.context_chars
            ),
            Style::default().fg(SLATE_LIGHT),
        ),
    ]);
    let mut head_lines = vec![summary];
    if let Some((srv, tool)) = &active_call {
        head_lines.push(Line::from(Span::styled(
            format!(
                "  {} Menjalankan {srv}.{tool}…",
                WorkStage::Mcp.animated(tick)
            ),
            Style::default().fg(FLAME_GOLD),
        )));
    } else {
        head_lines.push(Line::from(Span::styled(
            format!(
                "  {} {}",
                batik_progress_bar(
                    if report.active_servers == 0 {
                        0.0
                    } else {
                        report.active_servers as f32 / report.total_servers.max(1) as f32
                    },
                    16,
                    tick
                ),
                "↑/↓ gulir · PgUp/PgDn · Esc kembali"
            ),
            Style::default().fg(SLATE_BASE),
        )));
    }
    let head = Paragraph::new(head_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(TERRACOTTA))
            .title("Inspeksi MCP Aktif — /mcp-inspect"),
    );
    frame.render_widget(head, chunks[0]);

    let mut lines: Vec<Line<'static>> = Vec::new();
    if report.servers.is_empty() {
        lines.push(Line::from(Span::styled(
            "  Belum ada server MCP terpasang. Buka F7 /market atau /mcp untuk menambahkannya.",
            Style::default().fg(SLATE_LIGHT),
        )));
    }

    for srv in &report.servers {
        let stage = if srv.enabled {
            WorkStage::Mcp
        } else {
            WorkStage::Read
        };
        let state_color = if srv.enabled {
            Color::Green
        } else {
            SLATE_BASE
        };
        let server_calls: usize = srv
            .tools
            .iter()
            .map(|t| {
                usage
                    .get(&usage_key(&srv.id, &t.name))
                    .map(|u| u.calls)
                    .unwrap_or(0)
            })
            .sum();
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {} ", stage.glyph()),
                Style::default()
                    .fg(state_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("[{}] {}", srv.id, srv.name),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                if srv.enabled {
                    "  ● AKTIF"
                } else {
                    "  ○ nonaktif"
                },
                Style::default().fg(state_color),
            ),
            Span::styled(
                format!("  · {} · sumber: {}", srv.transport_kind, srv.source),
                Style::default().fg(SLATE_BASE),
            ),
            Span::styled(
                format!("  · dipakai {}×", server_calls),
                Style::default().fg(if server_calls > 0 {
                    FLAME_GOLD
                } else {
                    SLATE_BASE
                }),
            ),
        ]));
        if !srv.description.trim().is_empty() {
            lines.push(Line::from(Span::styled(
                format!(
                    "    {}",
                    srv.description.chars().take(150).collect::<String>()
                ),
                Style::default().fg(SLATE_BASE),
            )));
        }
        lines.push(Line::from(vec![
            Span::styled("    Endpoint : ", Style::default().fg(SLATE_BASE)),
            Span::styled(srv.endpoint.clone(), Style::default().fg(SLATE_LIGHT)),
        ]));
        if !srv.required_env.is_empty() {
            let env_parts: Vec<String> = srv
                .required_env
                .iter()
                .map(|k| {
                    if srv.missing_env.contains(k) {
                        format!("{k} (belum diatur)")
                    } else {
                        format!("{k} ✓")
                    }
                })
                .collect();
            lines.push(Line::from(vec![
                Span::styled("    Env      : ", Style::default().fg(SLATE_BASE)),
                Span::styled(
                    env_parts.join(" · "),
                    Style::default().fg(if srv.missing_env.is_empty() {
                        SLATE_LIGHT
                    } else {
                        Color::Yellow
                    }),
                ),
            ]));
        }
        if let Some(provider) = &srv.oauth_provider {
            let connected = srv.oauth_connected.unwrap_or(false);
            lines.push(Line::from(vec![
                Span::styled("    OAuth    : ", Style::default().fg(SLATE_BASE)),
                Span::styled(
                    format!(
                        "{} — {}",
                        provider,
                        if connected {
                            "terhubung ✓"
                        } else {
                            "belum login"
                        }
                    ),
                    Style::default().fg(if connected {
                        Color::Green
                    } else {
                        Color::Yellow
                    }),
                ),
            ]));
        }
        lines.push(Line::from(Span::styled(
            format!(
                "    Konteks  : {} char disuntikkan ke system prompt{}",
                srv.context_chars,
                if srv.enabled { "" } else { " (nonaktif → 0)" }
            ),
            Style::default().fg(SLATE_BASE),
        )));
        if srv.tools.is_empty() {
            lines.push(Line::from(Span::styled(
                "    Tools    : belum di-probe — buka F7 /mcp, pilih server lalu Enter untuk memuat daftar tool",
                Style::default().fg(SLATE_BASE),
            )));
        } else {
            lines.push(Line::from(Span::styled(
                format!("    Tools    : {} tool terdeteksi", srv.tools.len()),
                Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
            )));
            for tool in &srv.tools {
                let stat = usage.get(&usage_key(&srv.id, &tool.name));
                let (calls, errors, last) = stat
                    .map(|u| (u.calls, u.errors, u.last_used_label()))
                    .unwrap_or((0, 0, "-".into()));
                let status_span = if calls == 0 {
                    Span::styled("belum dipakai", Style::default().fg(SLATE_BASE))
                } else if errors > 0 {
                    Span::styled(
                        format!("{calls}× · {errors} gagal · terakhir {last}"),
                        Style::default().fg(Color::Yellow),
                    )
                } else {
                    Span::styled(
                        format!("{calls}× ✓ · terakhir {last}"),
                        Style::default().fg(Color::Green),
                    )
                };
                let desc: String = tool.description.chars().take(90).collect();
                lines.push(Line::from(vec![
                    Span::styled("      • ", Style::default().fg(TERRACOTTA)),
                    Span::styled(tool.name.clone(), Style::default().fg(Color::Cyan)),
                    Span::styled(
                        format!(" → {}", tool.native_name),
                        Style::default().fg(SLATE_LIGHT),
                    ),
                    Span::styled(
                        format!("  ({} param)", tool.parameter_count),
                        Style::default().fg(SLATE_BASE),
                    ),
                    Span::styled(format!("  [{desc}]"), Style::default().fg(SLATE_BASE)),
                ]));
                lines.push(Line::from(vec![Span::raw("        "), status_span]));
            }
        }
        lines.push(Line::from(""));
    }

    if !report.preamble.trim().is_empty() {
        lines.push(Line::from(Span::styled(
            "── Konteks yang disuntikkan ke system prompt (MCP) ──",
            Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
        )));
        for l in report.preamble.lines() {
            lines.push(Line::from(Span::styled(
                format!("  {l}"),
                Style::default().fg(SLATE_LIGHT),
            )));
        }
    }

    let body = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll, 0))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(SLATE_BASE))
                .title("Server MCP, Tools, Pemakaian & Konteks"),
        );
    frame.render_widget(body, chunks[1]);
}
