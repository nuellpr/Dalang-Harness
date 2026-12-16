use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::change::proposal::{ProposalError, ValidatedProposal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewDecision {
    Pending,
    Accepted,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewItem {
    pub proposal: ValidatedProposal,
    pub decision: ReviewDecision,
}

/// Interactive review state holding per-file Accept/Reject decisions.
#[derive(Debug, Clone)]
pub struct ReviewPanelState {
    pub items: Vec<ReviewItem>,
    pub blocked_targets: Vec<(String, String)>,
    pub cursor: usize,
    pub diff_scroll: u16,
}

impl ReviewPanelState {
    pub fn new(valid: Vec<ValidatedProposal>, blocked: Vec<(String, ProposalError)>) -> Self {
        let items = valid
            .into_iter()
            .map(|proposal| ReviewItem {
                proposal,
                decision: ReviewDecision::Pending,
            })
            .collect();
        let blocked_targets = blocked
            .into_iter()
            .map(|(p, err)| (p, err.to_string()))
            .collect();
        Self {
            items,
            blocked_targets,
            cursor: 0,
            diff_scroll: 0,
        }
    }

    pub fn move_up(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.diff_scroll = 0;
        }
    }

    pub fn move_down(&mut self) {
        if self.cursor + 1 < self.items.len() {
            self.cursor += 1;
            self.diff_scroll = 0;
        }
    }

    pub fn scroll_diff_up(&mut self) {
        self.diff_scroll = self.diff_scroll.saturating_sub(5);
    }

    pub fn scroll_diff_down(&mut self) {
        let base_lines = self
            .items
            .get(self.cursor)
            .map(|it| it.proposal.unified_diff.lines().count())
            .unwrap_or(1);
        let blocked_lines = if self.blocked_targets.is_empty() {
            0
        } else {
            2 + self.blocked_targets.len()
        };
        let max_lines = base_lines + blocked_lines;
        let max_scroll = u16::try_from(max_lines.saturating_sub(1)).unwrap_or(u16::MAX);
        self.diff_scroll = self.diff_scroll.saturating_add(5).min(max_scroll);
    }

    pub fn accept_current(&mut self) {
        if let Some(item) = self.items.get_mut(self.cursor) {
            item.decision = ReviewDecision::Accepted;
        }
    }

    pub fn reject_current(&mut self) {
        if let Some(item) = self.items.get_mut(self.cursor) {
            item.decision = ReviewDecision::Rejected;
        }
    }

    pub fn set_decision(&mut self, relative_path: &str, decision: ReviewDecision) -> bool {
        if let Some(item) = self
            .items
            .iter_mut()
            .find(|i| i.proposal.relative_path == relative_path)
        {
            item.decision = decision;
            true
        } else {
            false
        }
    }

    pub fn accepted_proposals(&self) -> Vec<&ValidatedProposal> {
        self.items
            .iter()
            .filter(|i| i.decision == ReviewDecision::Accepted)
            .map(|i| &i.proposal)
            .collect()
    }

    pub fn summary_counts(&self) -> (usize, usize, usize) {
        let mut accepted = 0;
        let mut rejected = 0;
        let mut pending = 0;
        for item in &self.items {
            match item.decision {
                ReviewDecision::Accepted => accepted += 1,
                ReviewDecision::Rejected => rejected += 1,
                ReviewDecision::Pending => pending += 1,
            }
        }
        (accepted, rejected, pending)
    }
}

/// Renders the per-file decision list on the left and the unified diff on the right.
pub fn render_review_panel(frame: &mut Frame, area: Rect, state: &ReviewPanelState) {
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(35), Constraint::Percentage(65)])
        .split(area);

    let list_items: Vec<ListItem> = state
        .items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let (tag, color) = match item.decision {
                ReviewDecision::Accepted => ("[TERIMA]", Color::Green),
                ReviewDecision::Rejected => ("[TOLAK] ", Color::Red),
                ReviewDecision::Pending => ("[TUNDA] ", Color::Yellow),
            };
            let mut style = Style::default().fg(color);
            if idx == state.cursor {
                style = style.add_modifier(Modifier::BOLD | Modifier::REVERSED);
            }
            ListItem::new(Line::from(Span::styled(
                format!("{tag} {}", item.proposal.relative_path),
                style,
            )))
        })
        .collect();

    let (acc, rej, pend) = state.summary_counts();
    let title = format!("Tinjauan Diff (A:{acc} R:{rej} ?:{pend})");
    let list = List::new(list_items).block(Block::default().borders(Borders::ALL).title(title));
    let mut list_state = ListState::default();
    if !state.items.is_empty() {
        list_state.select(Some(state.cursor.min(state.items.len() - 1)));
    }
    frame.render_stateful_widget(list, panes[0], &mut list_state);

    let mut diff_lines: Vec<Line> = match state.items.get(state.cursor) {
        Some(item) => {
            let cleaned_diff = crate::sanitize_terminal_text(&item.proposal.unified_diff);
            cleaned_diff
                .lines()
                .map(|line| {
                    let style = if line.starts_with('+') && !line.starts_with("+++") {
                        Style::default().fg(Color::Green)
                    } else if line.starts_with('-') && !line.starts_with("---") {
                        Style::default().fg(Color::Red)
                    } else if line.starts_with("@@") {
                        Style::default().fg(Color::Cyan)
                    } else {
                        Style::default()
                    };
                    Line::from(Span::styled(line.to_string(), style))
                })
                .collect()
        }
        None => vec![Line::from("Tidak ada usulan perubahan untuk ditinjau.")],
    };

    if !state.blocked_targets.is_empty() {
        diff_lines.push(Line::from(""));
        diff_lines.push(Line::from(Span::styled(
            "--- Target Ditolak Kebijakan ---",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
        for (path, reason) in &state.blocked_targets {
            diff_lines.push(Line::from(Span::styled(
                format!("• {path}: {reason}"),
                Style::default().fg(Color::Red),
            )));
        }
    }

    let diff_view = Paragraph::new(diff_lines)
        .scroll((state.diff_scroll, 0))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Diff File Terpilih (a: terima · r: tolak · PgUp/PgDn: gulir)"),
        );
    frame.render_widget(diff_view, panes[1]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample_proposal(path: &str) -> ValidatedProposal {
        ValidatedProposal {
            relative_path: path.into(),
            canonical_path: PathBuf::from(path),
            snapshot_sha256: "abc".into(),
            original_content: "old\n".into(),
            proposed_content: "new\n".into(),
            unified_diff: "--- a\n+++ b\n-old\n+new\n".into(),
            rationale: None,
            is_new_file: false,
        }
    }

    #[test]
    fn tracks_per_file_accept_and_reject_decisions() {
        let mut panel = ReviewPanelState::new(
            vec![sample_proposal("a.rs"), sample_proposal("b.rs")],
            vec![],
        );
        panel.accept_current();
        panel.move_down();
        panel.reject_current();

        assert_eq!(panel.summary_counts(), (1, 1, 0));
        let accepted = panel.accepted_proposals();
        assert_eq!(accepted.len(), 1);
        assert_eq!(accepted[0].relative_path, "a.rs");
    }

    #[test]
    fn scroll_diff_down_scrolls_blocked_targets_when_items_empty() {
        let blocked = (0..10)
            .map(|i| {
                (
                    format!(".env.{i}"),
                    ProposalError::MissingSnapshot(format!(".env.{i}")),
                )
            })
            .collect();
        let mut panel = ReviewPanelState::new(vec![], blocked);
        panel.scroll_diff_down();
        assert!(panel.diff_scroll > 0);
    }
}
