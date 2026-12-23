//! Real-time agent monitor: tracks the main agent, delegated subagents, and background
//! workers (tools, shell, MCP, discovery, OAuth, web sync) plus a rolling activity timeline.
//! Rendered as the `Monitor` view (F11 or `/monitor`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::ui::icons::WorkStage;
use crate::ui::logo::{FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};
use crate::ui::SPINNER_FRAMES;

pub const MAX_MONITOR_AGENTS: usize = 8;
pub const MAX_MONITOR_EVENTS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    Main,
    Subagent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    Idle,
    Working,
    Streaming,
    Tool,
    WaitingApproval,
    Done,
    Failed,
    Cancelled,
}

impl AgentState {
    pub fn label(self) -> &'static str {
        match self {
            AgentState::Idle => "SIAP",
            AgentState::Working => "BEKERJA",
            AgentState::Streaming => "MENULIS",
            AgentState::Tool => "TOOL",
            AgentState::WaitingApproval => "MENUNGGU PERSETUJUAN",
            AgentState::Done => "SELESAI",
            AgentState::Failed => "GAGAL",
            AgentState::Cancelled => "DIBATALKAN",
        }
    }

    pub fn color(self) -> Color {
        match self {
            AgentState::Idle => SLATE_BASE,
            AgentState::Working | AgentState::Streaming | AgentState::Tool => FLAME_GOLD,
            AgentState::WaitingApproval => Color::Yellow,
            AgentState::Done => Color::Green,
            AgentState::Failed => Color::Red,
            AgentState::Cancelled => Color::Magenta,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            AgentState::Working
                | AgentState::Streaming
                | AgentState::Tool
                | AgentState::WaitingApproval
        )
    }
}

#[derive(Debug, Clone)]
pub struct AgentCard {
    pub id: String,
    pub name: String,
    pub role: String,
    pub kind: AgentKind,
    pub state: AgentState,
    pub detail: String,
    pub model: String,
    pub step: usize,
    pub max_steps: usize,
    pub started_at: Instant,
    pub ended_at: Option<Instant>,
    pub chars: usize,
    pub tools: usize,
}

impl AgentCard {
    pub fn elapsed(&self) -> Duration {
        self.ended_at
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(self.started_at)
    }

    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventLevel {
    Info,
    Success,
    Warn,
    Error,
}

impl EventLevel {
    fn color(self) -> Color {
        match self {
            EventLevel::Info => SLATE_LIGHT,
            EventLevel::Success => Color::Green,
            EventLevel::Warn => Color::Yellow,
            EventLevel::Error => Color::Red,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MonitorEvent {
    pub at: Instant,
    pub agent: String,
    pub level: EventLevel,
    pub text: String,
}

/// A live background worker derived from AppState at render time (shell, read-only tool batch,
/// MCP call, model discovery, OAuth login, web sync, registry/probe).
#[derive(Debug, Clone)]
pub struct WorkerStatus {
    pub name: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct MonitorSummary {
    pub active_agents: usize,
    pub active_workers: usize,
    pub queued_prompts: usize,
    pub session_label: String,
    pub mode_label: String,
}

#[derive(Debug, Clone)]
pub struct MonitorState {
    pub agents: Vec<AgentCard>,
    pub events: VecDeque<MonitorEvent>,
    pub next_subagent_seq: usize,
    pub total_requests: usize,
    pub total_tools: usize,
    pub total_subagents: usize,
}

impl MonitorState {
    pub fn new(model: &str) -> Self {
        let main = AgentCard {
            id: "main".into(),
            name: "Harness".into(),
            role: "Main agent".into(),
            kind: AgentKind::Main,
            state: AgentState::Idle,
            detail: "Siap menerima tugas".into(),
            model: model.to_string(),
            step: 0,
            max_steps: 0,
            started_at: Instant::now(),
            ended_at: None,
            chars: 0,
            tools: 0,
        };
        Self {
            agents: vec![main],
            events: VecDeque::new(),
            next_subagent_seq: 0,
            total_requests: 0,
            total_tools: 0,
            total_subagents: 0,
        }
    }

    pub fn main_card(&self) -> &AgentCard {
        &self.agents[0]
    }

    pub fn main_mut(&mut self) -> &mut AgentCard {
        &mut self.agents[0]
    }

    pub fn active_agents(&self) -> usize {
        self.agents.iter().filter(|a| a.is_active()).count()
    }

    pub fn push_event(&mut self, agent: &str, level: EventLevel, text: impl Into<String>) {
        self.events.push_back(MonitorEvent {
            at: Instant::now(),
            agent: agent.to_string(),
            level,
            text: text.into(),
        });
        while self.events.len() > MAX_MONITOR_EVENTS {
            self.events.pop_front();
        }
    }

    /// Updates the main agent card. Resets `started_at` when transitioning from a non-active state.
    pub fn set_main(&mut self, state: AgentState, detail: impl Into<String>) {
        let card = self.main_mut();
        if state.is_active() && !card.state.is_active() {
            card.started_at = Instant::now();
            card.chars = 0;
            card.tools = 0;
        }
        if !state.is_active() {
            card.ended_at = Some(Instant::now());
        } else {
            card.ended_at = None;
        }
        card.state = state;
        card.detail = detail.into();
    }

    pub fn set_main_progress(&mut self, detail: impl Into<String>) {
        let card = self.main_mut();
        if !card.state.is_active() {
            card.state = AgentState::Working;
            card.started_at = Instant::now();
            card.ended_at = None;
            card.chars = 0;
            card.tools = 0;
        }
        card.detail = detail.into();
    }

    pub fn sync_main_model(&mut self, model: &str) {
        self.main_mut().model = model.to_string();
    }

    pub fn begin_subagent(
        &mut self,
        label: &str,
        task_preview: &str,
        model: &str,
        max_steps: usize,
    ) -> String {
        self.next_subagent_seq += 1;
        self.total_subagents += 1;
        let id = format!("agent-{}", self.next_subagent_seq);
        // Keep the list bounded: drop the oldest finished subagent when full.
        while self.agents.len() >= MAX_MONITOR_AGENTS {
            if let Some(pos) = self
                .agents
                .iter()
                .enumerate()
                .skip(1)
                .find(|(_, a)| !a.is_active())
                .map(|(i, _)| i)
            {
                self.agents.remove(pos);
            } else {
                break;
            }
        }
        let preview: String = task_preview.trim().chars().take(90).collect();
        self.agents.push(AgentCard {
            id: id.clone(),
            name: label.to_string(),
            role: "Subagent · read-only".into(),
            kind: AgentKind::Subagent,
            state: AgentState::Working,
            detail: format!("Menerima tugas: {preview}"),
            model: model.to_string(),
            step: 0,
            max_steps,
            started_at: Instant::now(),
            ended_at: None,
            chars: 0,
            tools: 0,
        });
        self.push_event(
            &id,
            EventLevel::Info,
            format!("Subagent '{label}' dimulai (maks {max_steps} langkah)"),
        );
        id
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_subagent(
        &mut self,
        id: &str,
        state: AgentState,
        detail: impl Into<String>,
        step: usize,
        max_steps: usize,
        chars: usize,
        tools: usize,
    ) {
        if let Some(card) = self.agents.iter_mut().find(|a| a.id == id) {
            if state.is_active() && !card.state.is_active() {
                card.started_at = Instant::now();
            }
            card.state = state;
            card.detail = detail.into();
            card.step = step;
            card.max_steps = max_steps;
            card.chars = chars;
            card.tools = tools;
        }
    }

    pub fn finish_subagent(&mut self, id: &str, state: AgentState, detail: impl Into<String>) {
        let detail = detail.into();
        if let Some(card) = self.agents.iter_mut().find(|a| a.id == id) {
            card.state = state;
            card.detail = detail.clone();
            card.ended_at = Some(Instant::now());
        }
        let level = match state {
            AgentState::Failed => EventLevel::Error,
            AgentState::Cancelled => EventLevel::Warn,
            _ => EventLevel::Success,
        };
        self.push_event(id, level, detail);
    }

    pub fn mark_all_inactive(&mut self) {
        for card in self.agents.iter_mut().skip(1) {
            if card.is_active() {
                card.state = AgentState::Cancelled;
                card.detail = "Dibatalkan".into();
                card.ended_at = Some(Instant::now());
            }
        }
    }

    pub fn record_tool_start(&mut self, brief: &str) {
        let card = self.main_mut();
        card.tools += 1;
        card.state = AgentState::Tool;
        card.detail = format!("Menjalankan {brief}");
        if card.ended_at.is_some() || card.started_at.elapsed() > Duration::from_secs(0) {
            // keep started_at as the beginning of the current turn
        }
        self.total_tools += 1;
    }

    pub fn record_tool_end(&mut self, brief: &str, ok: bool) {
        self.push_event(
            "main",
            if ok {
                EventLevel::Success
            } else {
                EventLevel::Warn
            },
            format!("{brief} {}", if ok { "selesai" } else { "gagal" }),
        );
    }
}

fn status_glyph(state: AgentState, tick: usize) -> &'static str {
    match state {
        AgentState::Idle => "○",
        AgentState::Working => match tick % 8 {
            0 => "✢",
            1 => "✳",
            2 => "✶",
            3 => "✻",
            4 => "✽",
            5 => "✻",
            6 => "✶",
            _ => "✳",
        },
        AgentState::Streaming => match tick % 8 {
            0 => "✢",
            1 => "✳",
            2 => "✶",
            3 => "✻",
            4 => "✽",
            5 => "✻",
            6 => "✶",
            _ => "✳",
        },
        AgentState::Tool => WorkStage::Running.glyph(),
        AgentState::WaitingApproval => "⏸",
        AgentState::Done => "✓",
        AgentState::Failed => "✗",
        AgentState::Cancelled => "⊘",
    }
}

fn format_age(d: Duration) -> String {
    let secs = d.as_secs();
    if secs < 60 {
        format!("{secs}d lalu")
    } else if secs < 3600 {
        format!("{}m lalu", secs / 60)
    } else {
        format!("{}j lalu", secs / 3600)
    }
}

/// Renders the Agent Monitor view.
pub fn render_monitor_panel(
    frame: &mut Frame,
    area: Rect,
    monitor: &MonitorState,
    workers: &[WorkerStatus],
    summary: &MonitorSummary,
    tick: usize,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(6), Constraint::Length(9)])
        .split(area);

    let spin = SPINNER_FRAMES[tick % SPINNER_FRAMES.len()];
    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(" Aktif: ", Style::default().fg(SLATE_BASE)),
        Span::styled(
            format!(
                "{} agen · {} worker",
                summary.active_agents, summary.active_workers
            ),
            Style::default().fg(if summary.active_agents + summary.active_workers > 0 {
                FLAME_GOLD
            } else {
                SLATE_LIGHT
            }),
        ),
        Span::styled("  ·  Antrean: ", Style::default().fg(SLATE_BASE)),
        Span::styled(
            summary.queued_prompts.to_string(),
            Style::default().fg(if summary.queued_prompts > 0 {
                FLAME_GOLD
            } else {
                SLATE_LIGHT
            }),
        ),
        Span::styled("  ·  Permintaan: ", Style::default().fg(SLATE_BASE)),
        Span::styled(
            monitor.total_requests.to_string(),
            Style::default().fg(SLATE_LIGHT),
        ),
        Span::styled("  ·  Tool: ", Style::default().fg(SLATE_BASE)),
        Span::styled(
            monitor.total_tools.to_string(),
            Style::default().fg(SLATE_LIGHT),
        ),
        Span::styled("  ·  Subagent: ", Style::default().fg(SLATE_BASE)),
        Span::styled(
            monitor.total_subagents.to_string(),
            Style::default().fg(SLATE_LIGHT),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled(" Sesi: ", Style::default().fg(SLATE_BASE)),
        Span::styled(
            summary.session_label.clone(),
            Style::default().fg(SLATE_LIGHT),
        ),
        Span::styled("  ·  Mode: ", Style::default().fg(SLATE_BASE)),
        Span::styled(summary.mode_label.clone(), Style::default().fg(FLAME_GOLD)),
        Span::styled("  ·  Model: ", Style::default().fg(SLATE_BASE)),
        Span::styled(
            monitor.main_card().model.clone(),
            Style::default().fg(SLATE_LIGHT),
        ),
    ]));
    lines.push(Line::from(""));

    for card in &monitor.agents {
        let glyph = status_glyph(card.state, tick);
        let state_color = card.state.color();
        let mut header = vec![
            Span::styled(
                format!(" {glyph} "),
                Style::default()
                    .fg(state_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                card.name.clone(),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {} ", card.role),
                Style::default().fg(SLATE_BASE),
            ),
            Span::styled(
                format!("[{}]", card.state.label()),
                Style::default()
                    .fg(state_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ⏱ {:.1}s", card.elapsed().as_secs_f32()),
                Style::default().fg(SLATE_LIGHT),
            ),
        ];
        if card.max_steps > 0 {
            header.push(Span::styled(
                format!("  langkah {}/{}", card.step, card.max_steps),
                Style::default().fg(SLATE_BASE),
            ));
        }
        if card.kind == AgentKind::Subagent || card.chars > 0 {
            header.push(Span::styled(
                format!("  {} char · {} tool", card.chars, card.tools),
                Style::default().fg(SLATE_BASE),
            ));
        }
        lines.push(Line::from(header));
        lines.push(Line::from(Span::styled(
            format!("     ↳ {}", card.detail),
            Style::default().fg(SLATE_LIGHT),
        )));
    }

    for worker in workers {
        lines.push(Line::from(vec![
            Span::styled(format!(" {spin} "), Style::default().fg(Color::Cyan)),
            Span::styled(
                format!("{} ", worker.name),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("· ", Style::default().fg(SLATE_BASE)),
            Span::styled(worker.detail.clone(), Style::default().fg(SLATE_LIGHT)),
        ]));
    }
    if monitor.agents.iter().all(|a| !a.is_active()) && workers.is_empty() {
        lines.push(Line::from(Span::styled(
            " Tidak ada agen atau proses latar yang sedang aktif.",
            Style::default().fg(SLATE_BASE),
        )));
    }

    let agents_block = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(TERRACOTTA))
            .title(" Pemantauan Agen — real-time (F11 · Esc kembali) "),
    );
    frame.render_widget(agents_block, chunks[0]);

    // Timeline: newest at the bottom, limited to what fits.
    let event_rows = chunks[1].height.saturating_sub(3).max(1) as usize;
    let mut event_lines: Vec<Line> = Vec::new();
    let now = Instant::now();
    let recent: Vec<&MonitorEvent> = monitor.events.iter().rev().take(event_rows).collect();
    for ev in recent.into_iter().rev() {
        event_lines.push(Line::from(vec![
            Span::styled(
                format!(" {:>7} ", format_age(now.saturating_duration_since(ev.at))),
                Style::default().fg(SLATE_BASE),
            ),
            Span::styled(
                format!("{:<9} ", ev.agent),
                Style::default().fg(Color::Cyan),
            ),
            Span::styled(ev.text.clone(), Style::default().fg(ev.level.color())),
        ]));
    }
    if event_lines.is_empty() {
        event_lines.push(Line::from(Span::styled(
            " Belum ada aktivitas tercatat.",
            Style::default().fg(SLATE_BASE),
        )));
    }
    let events_block = Paragraph::new(event_lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(SLATE_BASE))
                .title(" Linimasa Aktivitas (terbaru di bawah) "),
        );
    frame.render_widget(events_block, chunks[1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_main_subagent_lifecycle_and_bounds_agents() {
        let mut m = MonitorState::new("openai:gpt-4o-mini");
        assert_eq!(m.main_card().state, AgentState::Idle);
        m.set_main(AgentState::Streaming, "Menulis respons");
        assert_eq!(m.active_agents(), 1);
        assert_eq!(m.main_card().state, AgentState::Streaming);

        for i in 0..(MAX_MONITOR_AGENTS + 3) {
            let id = m.begin_subagent(
                &format!("label-{i}"),
                "tugas riset",
                "openai:gpt-4o-mini",
                6,
            );
            m.update_subagent(&id, AgentState::Tool, "read_file(a.rs)", 1, 6, 120, 1);
            m.finish_subagent(&id, AgentState::Done, "selesai");
        }
        assert!(m.agents.len() <= MAX_MONITOR_AGENTS);
        assert!(m.events.len() <= MAX_MONITOR_EVENTS);
        assert!(m.agents.iter().skip(1).all(|a| !a.is_active()));
        assert_eq!(m.total_subagents, MAX_MONITOR_AGENTS + 3);
    }

    #[test]
    fn main_progress_and_tool_events_update_card_and_timeline() {
        let mut m = MonitorState::new("openai:gpt-4o-mini");
        m.set_main_progress("Mengirim langkah 1");
        assert_eq!(m.main_card().state, AgentState::Working);
        m.record_tool_start("read_file(a.rs)");
        assert_eq!(m.main_card().state, AgentState::Tool);
        assert_eq!(m.total_tools, 1);
        m.record_tool_end("read_file(a.rs)", true);
        m.set_main(AgentState::Idle, "Siap");
        assert_eq!(m.active_agents(), 0);
        assert_eq!(m.events.len(), 1);
        assert_eq!(m.events.back().unwrap().level, EventLevel::Success);
    }
}
