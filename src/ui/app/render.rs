use super::*;
use ratatui::layout::Rect;

use crate::ui::icons::{
    live_status, stage_for_shell_command, stage_for_tool, stage_for_tool_result, WorkStage,
};
use crate::ui::mcp_inspect::render_mcp_inspect_panel;

pub(super) fn cached_markdown_lines(
    cache: &mut HashMap<u64, (String, Vec<Line<'static>>)>,
    text: &str,
) -> Vec<Line<'static>> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let key = hasher.finish();
    if let Some((cached_text, hit)) = cache.get(&key) {
        if cached_text == text {
            return hit.clone();
        }
    }
    let rendered = render_markdown_lines(text);
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(key, (text.to_string(), rendered.clone()));
    rendered
}

/// Single-entry cache for the in-progress streaming reply: avoids re-parsing markdown on
/// frames where no new token arrived while keeping memory bounded to one copy of the text.
fn cached_streaming_markdown(
    cache: &mut Option<(String, Vec<Line<'static>>)>,
    text: &str,
) -> Vec<Line<'static>> {
    if let Some((cached_text, hit)) = cache {
        if cached_text == text {
            return hit.clone();
        }
    }
    let rendered = render_markdown_lines(text);
    *cache = Some((text.to_string(), rendered.clone()));
    rendered
}

/// Fingerprint of the conversation history used to reuse rendered lines across frames.
/// History is append-only between resets/compactions (which change its length), so
/// `(len, hash of last message)` is sufficient to detect every rendered change.
fn history_fingerprint(history: &crate::provider::ConversationHistory) -> (usize, u64) {
    let msgs = history.messages();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if let Some(last) = msgs.last() {
        last.role.as_str().hash(&mut hasher);
        last.text.hash(&mut hasher);
        last.context_paths.hash(&mut hasher);
        last.model_ref.hash(&mut hasher);
        last.tool_call_id.hash(&mut hasher);
        last.tool_name.hash(&mut hasher);
        for tc in &last.tool_calls {
            tc.id.hash(&mut hasher);
            tc.name.hash(&mut hasher);
            tc.arguments.to_string().hash(&mut hasher);
        }
        for p in &last.proposals {
            p.relative_path.hash(&mut hasher);
            p.proposed_content.hash(&mut hasher);
        }
    }
    (msgs.len(), hasher.finish())
}

fn push_history_message_lines(
    lines: &mut Vec<Line<'static>>,
    md_cache: &mut HashMap<u64, (String, Vec<Line<'static>>)>,
    msg: &crate::provider::Message,
) {
    if msg.role == Role::Tool {
        let tname = msg.tool_name.as_deref().unwrap_or("tool");
        let is_err = msg.text.trim_start().starts_with("Error:");
        let stage = stage_for_tool_result(tname, is_err);
        let total_lines = msg.text.lines().count();
        let first_line: String = msg
            .text
            .lines()
            .next()
            .unwrap_or("selesai")
            .chars()
            .take(86)
            .collect();
        let suffix = if total_lines > 1 {
            format!(" (+{} baris)", total_lines - 1)
        } else {
            String::new()
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {} ", stage.glyph()),
                Style::default()
                    .fg(stage.color())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} ", stage.label()),
                Style::default()
                    .fg(stage.color())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(tname.to_string(), Style::default().fg(Color::Cyan)),
            Span::styled(
                format!(" — {first_line}{suffix}"),
                Style::default().fg(SLATE_BASE),
            ),
        ]));
        return;
    }
    if msg.role == Role::Assistant && !msg.tool_calls.is_empty() {
        if !msg.text.trim().is_empty() {
            let label = msg.model_ref.as_deref().unwrap_or("Harness");
            lines.push(Line::from(Span::styled(
                format!("● {label}"),
                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
            )));
            lines.extend(cached_markdown_lines(md_cache, &msg.text));
        }
        for tc in &msg.tool_calls {
            let stage = stage_for_tool(&tc.name);
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {} ", stage.glyph()),
                    Style::default()
                        .fg(stage.color())
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:<9} ", stage.label()),
                    Style::default().fg(stage.color()),
                ),
                Span::styled(
                    format_tool_call_summary(tc),
                    Style::default().fg(SLATE_LIGHT),
                ),
            ]));
        }
        if !msg.text.trim().is_empty() {
            lines.push(Line::from(""));
        }
        return;
    }
    let (label, color) = match msg.role {
        Role::User => ("Kamu", TERRACOTTA),
        Role::Assistant => (msg.model_ref.as_deref().unwrap_or("Harness"), FLAME_GOLD),
        Role::System => ("Sistem", SLATE_BASE),
        Role::Tool => ("Tool", Color::Cyan),
    };
    lines.push(Line::from(Span::styled(
        format!("● {label}"),
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    )));
    if msg.role == Role::Assistant {
        lines.extend(cached_markdown_lines(md_cache, &msg.text));
    } else {
        for l in msg.text.lines() {
            lines.push(Line::from(format!("  {l}")));
        }
    }
    lines.push(Line::from(""));
}

pub(super) fn render_ui(frame: &mut Frame, state: &mut AppState) {
    let slash_matches = if state.view == ActiveView::Chat
        && state.pending_switch.is_none()
        && state.pending_mcp_call.is_none()
        && state.pending_tool_approval.is_none()
        && !state.pending_continue_steps
    {
        state.matching_slash_commands()
    } else {
        Vec::new()
    };
    let popup_height = if slash_matches.is_empty() {
        0
    } else {
        (slash_matches.len() as u16).min(9) + 2
    };
    let input_line_count = state.input.split('\n').count().clamp(1, 4) as u16;
    let input_box_height = input_line_count + 2;

    let granted_count = state.runner.policy.granted_paths().len();
    let effort_label = state.active_effort_label();
    let est_chars = state.runner.history.estimated_chars();
    let max_chars = state
        .registry
        .find_model(&state.runner.active_model)
        .map(|m| m.max_context_chars())
        .unwrap_or(120_000)
        .max(1);
    let ctx_pct = est_chars.saturating_mul(100) / max_chars;
    let ctx_color = if ctx_pct >= 80 {
        Color::Red
    } else if ctx_pct >= 55 {
        FLAME_GOLD
    } else {
        Color::Green
    };

    let is_welcome = state.view == ActiveView::Chat
        && state.runner.history.is_empty()
        && state.in_flight.is_none()
        && state.streaming_text.is_empty()
        && !state.show_callout;
    let header_height = 2;

    let root_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_height), // Welcome logo or compact 2-row status header
            Constraint::Min(5),                // Main pane
            Constraint::Length(popup_height),  // Optional slash-command popup
            Constraint::Length(1),             // Pinned 1-row live activity bar
            Constraint::Length(input_box_height), // Multiline prompt input `> `
            Constraint::Length(1),             // Split footer bar
        ])
        .split(frame.area());

    let mut model_spans = vec![
        Span::styled(
            state.runner.active_model.as_id(),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  ·  effort: {effort_label}"),
            Style::default().fg(FLAME_GOLD),
        ),
        Span::styled(
            format!("  ·  {} file workspace", state.workspace_file_count),
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            format!("  ·  ctx:{ctx_pct}%"),
            Style::default().fg(ctx_color),
        ),
    ];
    if granted_count > 0 {
        model_spans.push(Span::styled(
            format!("  ·  {granted_count} pinned"),
            Style::default().fg(SLATE_BASE),
        ));
    }
    model_spans.push(Span::raw("  "));
    match state.agent_mode {
        AgentMode::Build => {
            model_spans.push(Span::styled(
                " BUILD ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        AgentMode::Plan => {
            model_spans.push(Span::styled(
                " PLAN · READ-ONLY ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    }
    if state.auto_approve_all {
        model_spans.push(Span::styled(
            "  ·  YOLO",
            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
        ));
    } else if state.auto_approve_edits {
        model_spans.push(Span::styled(
            "  ·  auto-edit",
            Style::default().fg(Color::Green),
        ));
    }

    let mut row1 = vec![
        Span::styled(
            " ◆ Harness ",
            Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            concat!(env!("CARGO_PKG_VERSION"), "  ·  "),
            Style::default().fg(FLAME_GOLD),
        ),
    ];
    row1.extend(model_spans);
    let branch_part = state
        .git_branch
        .as_deref()
        .map(|b| format!("  ·  ⎇ {b}"))
        .unwrap_or_default();
    let row2 = Line::from(vec![
        Span::styled(
            format!("   {}  ·  ", display_root(state.runner.policy.root())),
            Style::default().fg(SLATE_BASE),
        ),
        Span::styled(
            format!(
                "Biaya: {} / {}{branch_part}",
                state.budget_view.spent_label, state.budget_view.budget_label
            ),
            Style::default().fg(if state.budget_view.warning_banner.is_some() {
                Color::Red
            } else {
                SLATE_LIGHT
            }),
        ),
    ]);
    frame.render_widget(Paragraph::new(vec![Line::from(row1), row2]), root_layout[0]);

    // Main content (priority: overlay > tool approval modal > MCP approval modal > model switch modal > active view)
    let overlay_snapshot = state.overlay.clone();
    if let Some(overlay) = overlay_snapshot {
        render_overlay(frame, root_layout[1], state, &overlay);
    } else if let Some(pending) = &state.pending_tool_approval {
        match pending {
            PendingToolApproval::Write(action) => {
                let mut modal_lines = vec![Line::from(Span::styled(
                    format!(
                        "File: {} ({})",
                        action.proposal.relative_path,
                        if action.proposal.is_new_file {
                            "FILE BARU"
                        } else {
                            "EDIT"
                        }
                    ),
                    Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                ))];
                if let Some(reason) = &action.proposal.rationale {
                    modal_lines.push(Line::from(Span::styled(
                        format!("Alasan: {reason}"),
                        Style::default().fg(SLATE_LIGHT),
                    )));
                }
                modal_lines.push(Line::from(""));
                for dline in action.proposal.unified_diff.lines() {
                    let style = if dline.starts_with('+') && !dline.starts_with("+++") {
                        Style::default().fg(Color::Green)
                    } else if dline.starts_with('-') && !dline.starts_with("---") {
                        Style::default().fg(Color::Red)
                    } else if dline.starts_with("@@") {
                        Style::default().fg(Color::Cyan)
                    } else {
                        Style::default().fg(SLATE_LIGHT)
                    };
                    modal_lines.push(Line::from(Span::styled(dline.to_string(), style)));
                }
                modal_lines.push(Line::from(""));
                modal_lines.push(Line::from(Span::styled(
                    "[y] Terapkan   [a] Auto-edit sesi ini   [n/Esc] Tolak   [↑/↓/PgUp/PgDn] Scroll",
                    Style::default()
                        .fg(FLAME_GOLD)
                        .add_modifier(Modifier::BOLD),
                )));
                let modal = Paragraph::new(modal_lines)
                    .wrap(Wrap { trim: false })
                    .scroll((state.tool_approval_scroll, 0))
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(TERRACOTTA))
                            .title("Persetujuan Perubahan File (Diff)"),
                    );
                frame.render_widget(modal, root_layout[1]);
            }
            PendingToolApproval::Shell {
                command, job_id, ..
            } => {
                let auto_bg_note = if job_id.is_some()
                    || crate::tools::background::is_long_running_server_command(command)
                {
                    "\n  Mode     : LATAR BELAKANG (server/dev command tidak memblokir sesi; cek dengan /jobs)"
                } else {
                    ""
                };
                let risk_badge = match assess_shell_command(command) {
                    CommandSafetyVerdict::Block(reason) => {
                        format!("\n  [DIBLOKIR] : {reason}")
                    }
                    CommandSafetyVerdict::Warn(reason) => {
                        format!("\n  [PERINGATAN]: {reason}")
                    }
                    CommandSafetyVerdict::Allow => String::new(),
                };
                let modal = Paragraph::new(format!(
                    "Model meminta menjalankan perintah shell:\n\n  Root     : {}\n  Perintah : {}{}{}\n\nTekan [y] untuk menjalankan, atau [n] / [Esc] untuk menolak.",
                    display_root(state.runner.policy.root()),
                    command,
                    auto_bg_note,
                    risk_badge
                ))
                .style(Style::default().fg(FLAME_GOLD))
                .wrap(Wrap { trim: false })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(TERRACOTTA))
                        .title("Persetujuan Perintah Shell"),
                );
                frame.render_widget(modal, root_layout[1]);
            }
        }
    } else if let Some((srv, req)) = &state.pending_mcp_call {
        let pretty_args =
            serde_json::to_string_pretty(&req.arguments).unwrap_or_else(|_| "{}".into());
        let modal = Paragraph::new(format!(
            "Model meminta eksekusi tool MCP:\n\n  Server   : {} ({})\n  Tool     : {}\n  Argumen  :\n{}\n\nTekan [y] untuk mengizinkan eksekusi, atau [n] / [Esc] untuk menolak.",
            srv.name, srv.id, req.tool_name, pretty_args
        ))
        .style(Style::default().fg(FLAME_GOLD))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(TERRACOTTA))
                .title("Persetujuan Eksekusi Tool MCP"),
        );
        frame.render_widget(modal, root_layout[1]);
    } else if let Some((conf, _)) = &state.pending_switch {
        let modal = Paragraph::new(format!(
            "{}\n\nTekan [y] untuk mengonfirmasi dan melanjutkan, atau [n] / [Esc] untuk membatalkan.",
            conf.warning_text()
        ))
        .style(Style::default().fg(FLAME_GOLD))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(TERRACOTTA))
                .title("Konfirmasi Perpindahan Model"),
        );
        frame.render_widget(modal, root_layout[1]);
    } else if state.pending_continue_steps {
        let step_limit = agent_step_limit().unwrap_or(0);
        let modal = Paragraph::new(format!(
            "Agent telah menyelesaikan {step_limit} langkah tool berturut-turut.\n\nTekan [y] untuk melanjutkan {step_limit} langkah lagi, atau [n] / [Esc] untuk berhenti."
        ))
        .style(Style::default().fg(FLAME_GOLD))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(TERRACOTTA))
                .title("Batas Langkah Agent"),
        );
        frame.render_widget(modal, root_layout[1]);
    } else {
        match state.view {
            ActiveView::Chat => {
                if is_welcome {
                    render_welcome(frame, root_layout[1], state, ctx_pct, ctx_color);
                } else {
                    let mut lines: Vec<Line> = Vec::new();
                    if let Some(banner) = &state.budget_view.warning_banner {
                        lines.push(Line::from(vec![
                            Span::styled("▎ ", Style::default().fg(Color::Red)),
                            Span::styled(
                                banner.clone(),
                                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                            ),
                        ]));
                        lines.push(Line::from(""));
                    }
                    if state.show_callout {
                        lines.push(Line::from(vec![
                            Span::styled("▎ ", Style::default().fg(TERRACOTTA)),
                            Span::styled(
                                "Harness siap digunakan",
                                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                            ),
                        ]));
                        lines.push(Line::from(vec![
                            Span::styled("▎ ", Style::default().fg(TERRACOTTA)),
                            Span::styled(
                                state.callout_text.clone(),
                                Style::default().fg(SLATE_LIGHT),
                            ),
                        ]));
                        lines.push(Line::from(vec![
                            Span::styled("▎ ", Style::default().fg(TERRACOTTA)),
                            Span::styled("esc to dismiss", Style::default().fg(SLATE_BASE)),
                        ]));
                        lines.push(Line::from(""));
                    }
                    let fp = history_fingerprint(&state.runner.history);
                    let history_lines: Vec<Line<'static>> = match &state.chat_history_cache {
                        Some((len, hash, cached)) if *len == fp.0 && *hash == fp.1 => {
                            cached.clone()
                        }
                        _ => {
                            let mut built: Vec<Line<'static>> = Vec::new();
                            for msg in state.runner.history.messages() {
                                push_history_message_lines(&mut built, &mut state.md_cache, msg);
                            }
                            state.chat_history_cache = Some((fp.0, fp.1, built.clone()));
                            built
                        }
                    };
                    lines.extend(history_lines);

                    if state.shell_call_running {
                        let cmd = state.activity_detail.clone().unwrap_or_default();
                        let stage = stage_for_shell_command(&cmd);
                        let secs = state
                            .activity_started
                            .map(|t| t.elapsed().as_secs_f32())
                            .unwrap_or(0.0);
                        let detail = format!("{cmd} ({secs:.1}s · /jobs lihat output)");
                        lines.push(Line::from(Span::styled(
                            live_status(stage, state.tick, &detail),
                            Style::default().fg(stage.color()),
                        )));
                    } else if let Some(ref tool_name) = state.readonly_tool_running {
                        let stage = stage_for_tool(tool_name);
                        let what = state
                            .activity_detail
                            .clone()
                            .unwrap_or_else(|| tool_name.clone());
                        let secs = state
                            .activity_started
                            .map(|t| t.elapsed().as_secs_f32())
                            .unwrap_or(0.0);
                        lines.push(Line::from(Span::styled(
                            live_status(stage, state.tick, &format!("{what} ({secs:.1}s)")),
                            Style::default().fg(stage.color()),
                        )));
                    } else if state.mcp_call_running {
                        let stage = WorkStage::Mcp;
                        let what = state
                            .activity_detail
                            .clone()
                            .unwrap_or_else(|| "tools/call JSON-RPC".into());
                        let secs = state
                            .activity_started
                            .map(|t| t.elapsed().as_secs_f32())
                            .unwrap_or(0.0);
                        lines.push(Line::from(Span::styled(
                            live_status(stage, state.tick, &format!("{what} ({secs:.1}s)")),
                            Style::default().fg(stage.color()),
                        )));
                    } else if let Some((_, started)) = &state.in_flight {
                        let secs = started.elapsed().as_secs_f32();
                        if !state.streaming_text.is_empty() {
                            let chars = state.streaming_text.chars().count();
                            let anim = WorkStage::Writing.animated(state.tick);
                            lines.push(Line::from(Span::styled(
                                format!(
                                    "{anim} Menulis respons · {} · {chars} karakter ({secs:.1}s)",
                                    state.runner.active_model
                                ),
                                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                            )));
                            lines.extend(cached_streaming_markdown(
                                &mut state.streaming_md_cache,
                                &state.streaming_text,
                            ));
                            lines.push(Line::from(Span::styled(
                                "  ▍",
                                Style::default().fg(TERRACOTTA),
                            )));
                        } else {
                            let detail = format!(
                                "mengirim ke {} ({effort_label}, {secs:.1}s · Esc untuk batal)",
                                state.runner.active_model
                            );
                            lines.push(Line::from(Span::styled(
                                live_status(WorkStage::Thinking, state.tick, &detail),
                                Style::default().fg(FLAME_GOLD),
                            )));
                        }
                    }

                    let chat = Paragraph::new(lines).wrap(Wrap { trim: false });
                    let content_rows =
                        u16::try_from(chat.line_count(root_layout[1].width)).unwrap_or(u16::MAX);
                    let max_scroll = content_rows.saturating_sub(root_layout[1].height);
                    state.last_content_rows = content_rows;
                    state.last_max_scroll = max_scroll;
                    if state.auto_scroll {
                        state.scroll = max_scroll;
                    } else {
                        // Never yank the viewport while the user reads earlier output: clamp to the
                        // new bottom and resume follow mode only when they scroll back to it.
                        state.scroll = state.scroll.min(max_scroll);
                        if state.scroll >= max_scroll {
                            state.auto_scroll = true;
                        }
                    }

                    frame.render_widget(chat.scroll((state.scroll, 0)), root_layout[1]);
                    if !state.auto_scroll {
                        let unseen = max_scroll.saturating_sub(state.scroll);
                        let visible_end = state
                            .scroll
                            .saturating_add(root_layout[1].height)
                            .min(content_rows)
                            .max(state.scroll.saturating_add(1));
                        let badge = format!(
                            " ▲ baris {}-{}/{} · {} baris baru di bawah · PgDn/End ikuti ",
                            state.scroll.saturating_add(1),
                            visible_end,
                            content_rows,
                            unseen
                        );
                        let badge_area = Rect {
                            x: root_layout[1].x,
                            y: root_layout[1].y + root_layout[1].height.saturating_sub(1),
                            width: root_layout[1].width,
                            height: 1,
                        };
                        let badge_widget = Paragraph::new(Line::from(Span::styled(
                            badge,
                            Style::default()
                                .fg(Color::Black)
                                .bg(FLAME_GOLD)
                                .add_modifier(Modifier::BOLD),
                        )))
                        .alignment(ratatui::layout::Alignment::Right);
                        frame.render_widget(badge_widget, badge_area);
                    }
                }
            }
            ActiveView::Files => {
                let fallback = PayloadPreview {
                    project_root: display_root(state.runner.policy.root()),
                    target_model: state.runner.active_model.as_id(),
                    files: vec![],
                    total_bytes: 0,
                };
                let preview = state.cached_payload_preview.as_ref().unwrap_or(&fallback);
                render_context_panel(
                    frame,
                    root_layout[1],
                    &state.picker,
                    &state.runner.policy,
                    preview,
                );
            }
            ActiveView::Review => {
                if let Some(panel) = &state.review {
                    render_review_panel(frame, root_layout[1], panel);
                } else {
                    let empty = Paragraph::new(
                        "Belum ada usulan diff pada sesi ini. Tekan Esc untuk kembali.",
                    )
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .title("Tinjauan Diff"),
                    );
                    frame.render_widget(empty, root_layout[1]);
                }
            }
            ActiveView::Budget => {
                render_budget_panel(frame, root_layout[1], &state.budget_view);
            }
            ActiveView::Monitor => {
                let workers = collect_worker_statuses(state);
                let summary = build_monitor_summary(state, &workers);
                render_monitor_panel(
                    frame,
                    root_layout[1],
                    &state.monitor,
                    &workers,
                    &summary,
                    state.tick,
                );
            }
            ActiveView::McpInspect => {
                let report = state.extensions.inspect_mcp();
                let active_call = if state.mcp_call_running {
                    state.active_tool_calls.last().map(|(_, name)| {
                        let rest = name.strip_prefix("mcp__").unwrap_or(name);
                        match rest.split_once("__") {
                            Some((srv, tool)) => (srv.to_string(), tool.to_string()),
                            None => ("mcp".to_string(), rest.to_string()),
                        }
                    })
                } else {
                    None
                };
                render_mcp_inspect_panel(
                    frame,
                    root_layout[1],
                    &report,
                    &state.mcp_usage,
                    active_call,
                    state.mcp_inspect_scroll,
                    state.tick,
                );
            }
            ActiveView::Jobs => {
                render_jobs_panel(frame, root_layout[1], state.jobs_scroll, state.tick);
            }
            ActiveView::Provider => {
                render_provider_panel(
                    frame,
                    root_layout[1],
                    &state.provider_wizard,
                    &state.registry,
                    state.tick,
                );
            }
            ActiveView::Extensions => {
                render_extensions_panel(
                    frame,
                    root_layout[1],
                    &state.ext_view,
                    &state.extensions,
                    state.tick,
                );
            }
            ActiveView::Sessions => {
                let items: Vec<ListItem> = state
                    .sessions_list
                    .iter()
                    .enumerate()
                    .map(|(idx, s)| {
                        let active_mark = if state.session_id == Some(s.id) {
                            " [AKTIF]"
                        } else {
                            ""
                        };
                        let prefix = if idx == state.sessions_cursor {
                            "▸ "
                        } else {
                            "  "
                        };
                        let style = if idx == state.sessions_cursor {
                            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::White)
                        };
                        ListItem::new(Line::from(vec![
                            Span::styled(format!("{prefix}#{:<3}", s.id), style),
                            Span::styled(
                                format!(
                                    " {} ({} pesan){} — ",
                                    s.updated_at, s.message_count, active_mark
                                ),
                                Style::default().fg(SLATE_BASE),
                            ),
                            Span::styled(s.preview.clone(), style),
                        ]))
                    })
                    .collect();
                let list = if items.is_empty() {
                    List::new(vec![ListItem::new(
                        "  Belum ada sesi tersimpan untuk proyek ini.",
                    )])
                } else {
                    List::new(items)
                };
                let mut list_state = ListState::default();
                if !state.sessions_list.is_empty() {
                    list_state.select(Some(
                        state.sessions_cursor.min(state.sessions_list.len() - 1),
                    ));
                }
                let sessions_title = if let Some(armed_id) = state.pending_session_delete {
                    format!(
                        "Riwayat Sesi Proyek — Ctrl+D lagi = hapus permanen sesi #{armed_id} (tombol lain batal)"
                    )
                } else {
                    "Riwayat Sesi Proyek (Enter muat · Ctrl+D 2x hapus · Esc kembali)".to_string()
                };
                frame.render_stateful_widget(
                    list.block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(TERRACOTTA))
                            .title(sessions_title),
                    ),
                    root_layout[1],
                    &mut list_state,
                );
            }
        }
    }

    // Slash-command autocomplete popup
    if !slash_matches.is_empty() {
        let popup_lines: Vec<Line> = slash_matches
            .iter()
            .take(9)
            .map(|(cmd, desc)| {
                Line::from(vec![
                    Span::styled(
                        format!("  {:<14}", cmd.trim()),
                        Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(desc.clone(), Style::default().fg(SLATE_LIGHT)),
                ])
            })
            .collect();
        let popup = Paragraph::new(popup_lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(SLATE_BASE))
                .title("Perintah (Tab lengkapi · Enter jalankan)"),
        );
        frame.render_widget(popup, root_layout[2]);
    }

    // Pinned 1-row live activity bar directly above the input box
    let spin = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
    let step_badge = if state.agent_step_count > 0 {
        match agent_step_limit() {
            Some(max_steps) => format!(" · langkah {}/{max_steps}", state.agent_step_count + 1),
            None => format!(" · langkah {}", state.agent_step_count + 1),
        }
    } else {
        String::new()
    };
    let queue_badge = if state.queued_prompts.is_empty() {
        String::new()
    } else {
        format!(" · {} antrean", state.queued_prompts.len())
    };
    let activity_line = if state.shell_call_running {
        let cmd = state.activity_detail.clone().unwrap_or_default();
        let stage = stage_for_shell_command(&cmd);
        let secs = state
            .activity_started
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);
        Line::from(Span::styled(
            format!(
                " {}{step_badge}{queue_badge} · /jobs",
                live_status(stage, state.tick, &format!("{cmd} ({secs:.1}s)"))
            ),
            Style::default().fg(stage.color()),
        ))
    } else if let Some(ref tool_name) = state.readonly_tool_running {
        let stage = stage_for_tool(tool_name);
        let what = state
            .activity_detail
            .clone()
            .unwrap_or_else(|| tool_name.clone());
        let secs = state
            .activity_started
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);
        Line::from(Span::styled(
            format!(
                " {}{step_badge}{queue_badge}",
                live_status(stage, state.tick, &format!("{what} ({secs:.1}s)"))
            ),
            Style::default().fg(stage.color()),
        ))
    } else if state.mcp_call_running {
        let stage = WorkStage::Mcp;
        let what = state
            .activity_detail
            .clone()
            .unwrap_or_else(|| "tool MCP".into());
        let secs = state
            .activity_started
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);
        Line::from(Span::styled(
            format!(
                " {}{step_badge}{queue_badge}",
                live_status(stage, state.tick, &format!("{what} ({secs:.1}s)"))
            ),
            Style::default().fg(stage.color()),
        ))
    } else if let Some((_, started)) = &state.in_flight {
        let secs = started.elapsed().as_secs_f32();
        if !state.streaming_text.is_empty() {
            let chars = state.streaming_text.chars().count();
            Line::from(Span::styled(
                format!(
                    " {} Menulis respons · {} · {chars} karakter ({secs:.1}s){step_badge}{queue_badge} · Esc batal",
                    WorkStage::Writing.animated(state.tick),
                    state.runner.active_model
                ),
                Style::default().fg(FLAME_GOLD),
            ))
        } else {
            Line::from(Span::styled(
                format!(
                    " {} Berpikir · mengirim ke {} ({effort_label}, {secs:.1}s){step_badge}{queue_badge} · Esc untuk batal",
                    WorkStage::Thinking.animated(state.tick),
                    state.runner.active_model
                ),
                Style::default().fg(FLAME_GOLD),
            ))
        }
    } else if let Some(ref label) = state.ext_view.loading_label {
        Line::from(Span::styled(
            format!(" {spin} {label}"),
            Style::default().fg(Color::Cyan),
        ))
    } else if !state.queued_prompts.is_empty() {
        Line::from(Span::styled(
            format!(
                " {} prompt dalam antrean menunggu...",
                state.queued_prompts.len()
            ),
            Style::default().fg(FLAME_GOLD),
        ))
    } else {
        Line::from(vec![
            Span::styled(
                " Enter kirim · Alt+Enter baris baru · ↑/↓ riwayat · @file · Esc batal  ·  konteks ",
                Style::default().fg(SLATE_BASE),
            ),
            Span::styled(format!("{ctx_pct}%"), Style::default().fg(ctx_color)),
        ])
    };
    frame.render_widget(Paragraph::new(activity_line), root_layout[3]);

    // Multiline cursor-editable input box `> `
    let input_lines: Vec<Line> = state
        .input
        .split('\n')
        .enumerate()
        .map(|(i, l)| {
            let prefix = if i == 0 { "> " } else { "· " };
            Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                ),
                Span::raw(l.to_string()),
            ])
        })
        .collect();
    let before_byte = char_to_byte_idx(&state.input, state.input_cursor);
    let before = &state.input[..before_byte];
    let row_offset = before.matches('\n').count() as u16;
    let input_scroll_y = row_offset.saturating_sub(input_line_count.saturating_sub(1));
    let input_box = Paragraph::new(input_lines)
        .scroll((input_scroll_y, 0))
        .block(
            Block::default()
                .borders(Borders::TOP | Borders::BOTTOM)
                .border_style(Style::default().fg(TERRACOTTA)),
        );
    frame.render_widget(input_box, root_layout[4]);

    if state.view == ActiveView::Chat
        && state.pending_switch.is_none()
        && state.pending_mcp_call.is_none()
        && state.pending_tool_approval.is_none()
        && !state.pending_continue_steps
    {
        let col_offset = before
            .rsplit('\n')
            .next()
            .map(|s| s.chars().count())
            .unwrap_or(0) as u16;
        let cursor_x = root_layout[4]
            .x
            .saturating_add(2)
            .saturating_add(col_offset);
        let cursor_y = root_layout[4]
            .y
            .saturating_add(1)
            .saturating_add(row_offset.saturating_sub(input_scroll_y));
        let area = frame.area();
        if cursor_x < root_layout[4].x.saturating_add(root_layout[4].width)
            && cursor_y < root_layout[4].y.saturating_add(root_layout[4].height)
            && cursor_x < area.width
            && cursor_y < area.height
        {
            frame.set_cursor_position((cursor_x, cursor_y));
        }
    }

    // Split footer bar
    let footer_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(root_layout[5]);

    let (mcp_cnt, plug_cnt, skill_cnt) = state.extensions.active_counts();
    let left_text = if state.status_notice.is_empty() {
        " F1/? bantuan · Ctrl+P perintah · /undo".to_string()
    } else {
        format!(" {}", state.status_notice)
    };
    let auto_badge = if state.auto_approve_all {
        " · YOLO"
    } else if state.auto_approve_edits {
        " · AUTO"
    } else {
        ""
    };
    let bg_running = crate::tools::background::background_jobs_snapshot()
        .iter()
        .filter(|j| j.running)
        .count();
    let bg_badge = if bg_running > 0 {
        format!(" · bg:{bg_running}")
    } else {
        String::new()
    };
    let right_text = format!(
        "{} · {} · {} · {}f{auto_badge} · mcp:{}/p:{}/s:{}{} ",
        state.runner.active_model.provider,
        state.runner.active_model.model,
        effort_label,
        granted_count,
        mcp_cnt,
        plug_cnt,
        skill_cnt,
        bg_badge
    );

    frame.render_widget(
        Paragraph::new(Span::styled(left_text, Style::default().fg(SLATE_BASE))),
        footer_cols[0],
    );
    frame.render_widget(
        Paragraph::new(Span::styled(right_text, Style::default().fg(SLATE_LIGHT)))
            .alignment(ratatui::layout::Alignment::Right),
        footer_cols[1],
    );
}

fn collect_worker_statuses(state: &AppState) -> Vec<WorkerStatus> {
    let mut workers = Vec::new();
    if let Some(tool) = &state.readonly_tool_running {
        workers.push(WorkerStatus {
            name: "Worker · tool".into(),
            detail: format!(
                "read-only: {}",
                state.activity_detail.as_deref().unwrap_or(tool)
            ),
        });
    }
    if state.shell_call_running {
        workers.push(WorkerStatus {
            name: "Worker · shell".into(),
            detail: state
                .activity_detail
                .clone()
                .unwrap_or_else(|| "run_command berjalan di root proyek".into()),
        });
    }
    if state.mcp_call_running {
        workers.push(WorkerStatus {
            name: "Worker · MCP".into(),
            detail: state
                .activity_detail
                .clone()
                .unwrap_or_else(|| "tools/call JSON-RPC".into()),
        });
    }
    if state.web_sync_running {
        workers.push(WorkerStatus {
            name: "Worker · web sync".into(),
            detail: "sinkronisasi plugin & MCP dari akun web".into(),
        });
    }
    if state.discovery_in_flight.is_some() {
        workers.push(WorkerStatus {
            name: "Worker · provider".into(),
            detail: "memuat daftar model dari /models".into(),
        });
    }
    if state.oauth_in_flight.is_some() {
        workers.push(WorkerStatus {
            name: "Worker · OAuth".into(),
            detail: "menunggu callback login di browser (127.0.0.1)".into(),
        });
    }
    if let Some(label) = &state.ext_view.loading_label {
        workers.push(WorkerStatus {
            name: "Worker · ekstensi".into(),
            detail: label.clone(),
        });
    }
    for job in crate::tools::background::background_jobs_snapshot() {
        if job.running {
            workers.push(WorkerStatus {
                name: format!("{} Worker · bg {}", WorkStage::Running.glyph(), job.id),
                detail: format!(
                    "{:.1}s · {}",
                    job.elapsed_secs,
                    job.command.chars().take(90).collect::<String>()
                ),
            });
        }
    }
    workers
}

fn render_jobs_panel(frame: &mut Frame, area: Rect, scroll: u16, tick: usize) {
    let jobs = crate::tools::background::background_jobs_snapshot();
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(
            format!(" {} Background Jobs", WorkStage::Running.animated(tick)),
            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                " · {} job · /bg <cmd> untuk memulai · /jobs kill <id> · Esc kembali",
                jobs.len()
            ),
            Style::default().fg(SLATE_LIGHT),
        ),
    ]));
    lines.push(Line::from(""));
    if jobs.is_empty() {
        lines.push(Line::from(Span::styled(
            "  Belum ada job latar belakang. Contoh: /bg npm run dev",
            Style::default().fg(SLATE_LIGHT),
        )));
    }
    for job in jobs {
        let stage = if job.running {
            WorkStage::Running
        } else if job.status.starts_with("EXITED (0)") {
            WorkStage::Done
        } else {
            WorkStage::Failed
        };
        let glyph = if job.running {
            stage.animated(tick)
        } else {
            stage.glyph().to_string()
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {glyph} "),
                Style::default()
                    .fg(stage.color())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{:<7}", job.id),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("[{}] ", job.status),
                Style::default().fg(stage.color()),
            ),
            Span::styled(
                format!(
                    "{:.1}s · pid {} · {} byte  ",
                    job.elapsed_secs,
                    job.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                    job.total_bytes
                ),
                Style::default().fg(SLATE_BASE),
            ),
            Span::styled(
                job.command.chars().take(90).collect::<String>(),
                Style::default().fg(SLATE_LIGHT),
            ),
        ]));
        let tail = job.output_tail.trim();
        if !tail.is_empty() {
            if let Some(last) = tail.lines().last() {
                let clipped: String = crate::sanitize_terminal_text(last)
                    .chars()
                    .take(100)
                    .collect();
                lines.push(Line::from(Span::styled(
                    format!("         ↳ {clipped}"),
                    Style::default().fg(SLATE_BASE),
                )));
            }
        }
    }
    let widget = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll, 0))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(TERRACOTTA))
                .title("Background Jobs — /jobs"),
        );
    frame.render_widget(widget, area);
}

fn build_monitor_summary(state: &AppState, workers: &[WorkerStatus]) -> MonitorSummary {
    MonitorSummary {
        active_agents: state.monitor.active_agents(),
        active_workers: workers.len(),
        queued_prompts: state.queued_prompts.len(),
        session_label: state
            .session_id
            .map(|id| format!("#{id}"))
            .unwrap_or_else(|| "belum tersimpan".into()),
        mode_label: match state.agent_mode {
            AgentMode::Plan => "PLAN · read-only".into(),
            AgentMode::Build if state.auto_approve_all => "BUILD · YOLO".into(),
            AgentMode::Build => "BUILD".into(),
        },
    }
}

fn render_welcome(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    ctx_pct: usize,
    ctx_color: Color,
) {
    let logo = gunungan_logo_lines();
    let effort = state.active_effort_label();
    let branch = state
        .git_branch
        .as_deref()
        .map(|b| format!("  ·  ⎇ {b}"))
        .unwrap_or_default();
    let mode_span = match state.agent_mode {
        AgentMode::Build => Span::styled(
            " BUILD ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        AgentMode::Plan => Span::styled(
            " PLAN · READ-ONLY ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    };
    let right: Vec<Vec<Span<'static>>> = vec![
        vec![],
        vec![
            Span::styled(
                "HARNESS ",
                Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
            ),
            Span::styled(env!("CARGO_PKG_VERSION"), Style::default().fg(FLAME_GOLD)),
            Span::styled(
                "  ·  CLI & TUI multi-provider",
                Style::default().fg(SLATE_LIGHT),
            ),
        ],
        vec![Span::styled(
            "Satu Harness, semua model",
            Style::default().fg(SLATE_LIGHT),
        )],
        vec![
            Span::styled(
                state.runner.active_model.as_id(),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ·  effort: {effort}  "),
                Style::default().fg(FLAME_GOLD),
            ),
            mode_span,
        ],
        vec![Span::styled(
            format!("{}{branch}", display_root(state.runner.policy.root())),
            Style::default().fg(SLATE_BASE),
        )],
        vec![Span::styled(
            format!(
                "Biaya: {} / {}",
                state.budget_view.spent_label, state.budget_view.budget_label
            ),
            Style::default().fg(if state.budget_view.warning_banner.is_some() {
                Color::Red
            } else {
                SLATE_BASE
            }),
        )],
        vec![
            Span::styled("Konteks: ", Style::default().fg(SLATE_BASE)),
            Span::styled(format!("{ctx_pct}%"), Style::default().fg(ctx_color)),
        ],
        vec![],
    ];

    let mut lines: Vec<Line> = Vec::new();
    for (i, logo_line) in logo.iter().enumerate() {
        let mut spans = logo_line.spans.clone();
        spans.push(Span::raw("   "));
        if let Some(extra) = right.get(i) {
            spans.extend(extra.clone());
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " Mulai cepat",
        Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
    )));
    for (prompt, hint) in [
        (
            "Jelaskan arsitektur & alur utama proyek ini",
            "ketik lalu Enter",
        ),
        ("/plan audit keamanan endpoint auth", "mode read-only"),
        ("/init", "buat HARNESS.md panduan proyek"),
        (
            "/mcp-inspect",
            "lihat MCP aktif, tools, konteks & pemakaian (F12)",
        ),
        (
            "/bg npm run dev",
            "jalankan project di latar belakang, cek dengan /jobs",
        ),
        ("/help", "semua pintasan & perintah"),
    ] {
        lines.push(Line::from(vec![
            Span::styled("  ▸ ", Style::default().fg(TERRACOTTA)),
            Span::styled(prompt.to_string(), Style::default().fg(SLATE_LIGHT)),
            Span::styled(format!("   {hint}"), Style::default().fg(SLATE_BASE)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("  F1", Style::default().fg(FLAME_GOLD)),
        Span::styled(" bantuan  ·  ", Style::default().fg(SLATE_BASE)),
        Span::styled("Ctrl+P", Style::default().fg(FLAME_GOLD)),
        Span::styled(" palette  ·  ", Style::default().fg(SLATE_BASE)),
        Span::styled("Tab", Style::default().fg(FLAME_GOLD)),
        Span::styled(" PLAN/BUILD  ·  ", Style::default().fg(SLATE_BASE)),
        Span::styled("F2", Style::default().fg(FLAME_GOLD)),
        Span::styled(" files  ·  ", Style::default().fg(SLATE_BASE)),
        Span::styled("F3", Style::default().fg(FLAME_GOLD)),
        Span::styled(" review  ·  ", Style::default().fg(SLATE_BASE)),
        Span::styled("F10", Style::default().fg(FLAME_GOLD)),
        Span::styled(" sessions  ·  ", Style::default().fg(SLATE_BASE)),
        Span::styled("F12", Style::default().fg(FLAME_GOLD)),
        Span::styled(" mcp  ·  ", Style::default().fg(SLATE_BASE)),
        Span::styled("/jobs", Style::default().fg(FLAME_GOLD)),
        Span::styled(" background", Style::default().fg(SLATE_BASE)),
    ]));
    let welcome = Paragraph::new(lines).wrap(Wrap { trim: false });
    frame.render_widget(welcome, area);
}

fn render_overlay(frame: &mut Frame, area: Rect, state: &AppState, overlay: &Overlay) {
    match overlay {
        Overlay::Help { scroll } => {
            let lines = help_lines(&state.custom_commands);
            let para = Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .scroll((*scroll, 0))
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(TERRACOTTA))
                        .title("Bantuan & Pintasan · F1/? (↑/↓/PgUp/PgDn gulir · Esc tutup)"),
                );
            frame.render_widget(para, area);
        }
        Overlay::Palette { query, cursor } => {
            let items = state.palette_items();
            let filtered = filter_palette(&items, query);
            let mut lines: Vec<Line> = vec![
                Line::from(vec![
                    Span::styled(" Cari: ", Style::default().fg(SLATE_BASE)),
                    Span::styled(
                        query.clone(),
                        Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("▌", Style::default().fg(TERRACOTTA)),
                ]),
                Line::from(""),
            ];
            if filtered.is_empty() {
                lines.push(Line::from(Span::styled(
                    "  Tidak ada perintah yang cocok. Coba kata lain atau Esc.",
                    Style::default().fg(SLATE_BASE),
                )));
            } else {
                let visible_rows = area.height.saturating_sub(5).max(1) as usize;
                let start = if *cursor >= visible_rows {
                    cursor + 1 - visible_rows
                } else {
                    0
                };
                for (pos, &idx) in filtered.iter().enumerate().skip(start).take(visible_rows) {
                    let item = &items[idx];
                    let selected = pos == *cursor;
                    let title_style = if selected {
                        Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(SLATE_LIGHT)
                    };
                    let marker = if selected { "▸ " } else { "  " };
                    lines.push(Line::from(vec![
                        Span::styled(format!("  {marker}"), Style::default().fg(TERRACOTTA)),
                        Span::styled(format!("{:<18}", item.title), title_style),
                        Span::styled(
                            item.hint.clone(),
                            Style::default().fg(if selected { SLATE_LIGHT } else { SLATE_BASE }),
                        ),
                    ]));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    format!(
                        "  {} perintah · ↑/↓ pilih · Enter jalankan · Esc tutup",
                        filtered.len()
                    ),
                    Style::default().fg(SLATE_BASE),
                )));
            }
            let para = Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(TERRACOTTA))
                    .title("Command Palette · Ctrl+P"),
            );
            frame.render_widget(para, area);
        }
    }
}
