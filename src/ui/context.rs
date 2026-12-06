use std::path::Path;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::context::policy::{ContextPolicy, PolicyError};
use crate::display_root;
use crate::provider::ModelRef;

/// Interactive state for selecting project files inside the root directory.
#[derive(Debug, Clone)]
pub struct ContextPickerState {
    pub candidates: Vec<String>,
    pub cursor: usize,
}

impl ContextPickerState {
    pub fn from_policy(policy: &ContextPolicy) -> Self {
        Self {
            candidates: policy.discover_project_files(),
            cursor: 0,
        }
    }

    pub fn move_up(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
        }
    }

    pub fn move_down(&mut self) {
        if self.cursor + 1 < self.candidates.len() {
            self.cursor += 1;
        }
    }

    /// Toggles read grant for the currently highlighted file. Returns `true` if now granted.
    pub fn toggle_current(&mut self, policy: &mut ContextPolicy) -> Result<bool, PolicyError> {
        let Some(rel) = self.candidates.get(self.cursor) else {
            return Ok(false);
        };
        if policy.is_granted(rel) {
            policy.revoke_file(rel);
            Ok(false)
        } else {
            policy.grant_file(Path::new(rel))?;
            Ok(true)
        }
    }

    /// Grants all discovered candidate files in the project workspace.
    pub fn select_all(&self, policy: &mut ContextPolicy) -> usize {
        let mut count = 0usize;
        for rel in &self.candidates {
            if policy.grant_file(Path::new(rel)).is_ok() {
                count += 1;
            }
        }
        count
    }

    /// Revokes all currently granted files.
    pub fn clear_all(&self, policy: &mut ContextPolicy) -> usize {
        let granted = policy.granted_paths();
        let count = granted.len();
        for rel in granted {
            policy.revoke_file(&rel);
        }
        count
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadFilePreview {
    pub relative_path: String,
    pub bytes: usize,
    pub sha256_short: String,
}

/// Transparent pre-send preview of what will be transmitted and to which model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadPreview {
    pub project_root: String,
    pub target_model: String,
    pub files: Vec<PayloadFilePreview>,
    pub total_bytes: usize,
}

impl PayloadPreview {
    pub fn summary_text(&self) -> String {
        let mut out = format!(
            "Root proyek : {}\nTujuan model: {}\nFile terpilih ({} file, {} byte):\n",
            self.project_root,
            self.target_model,
            self.files.len(),
            self.total_bytes
        );
        if self.files.is_empty() {
            out.push_str("  (tidak ada file konteks dipilih)\n");
        } else {
            for f in &self.files {
                out.push_str(&format!(
                    "  - {} ({} B, sha256:{})\n",
                    f.relative_path, f.bytes, f.sha256_short
                ));
            }
        }
        out.push_str("Catatan: Izin baca file bukan izin menulis atau mengirim ke penyedia lain.");
        out
    }
}

pub fn build_payload_preview(
    policy: &ContextPolicy,
    target_model: &ModelRef,
) -> Result<PayloadPreview, PolicyError> {
    let snapshots = policy.read_all_granted()?;
    let mut files = Vec::with_capacity(snapshots.len());
    let mut total_bytes = 0usize;
    for snap in snapshots {
        let bytes = snap.content.len();
        total_bytes += bytes;
        let sha256_short = snap.sha256.chars().take(12).collect();
        files.push(PayloadFilePreview {
            relative_path: snap.relative_path,
            bytes,
            sha256_short,
        });
    }
    Ok(PayloadPreview {
        project_root: display_root(policy.root()),
        target_model: target_model.as_id(),
        files,
        total_bytes,
    })
}

/// Renders the file picker on the left and the payload preview on the right.
pub fn render_context_panel(
    frame: &mut Frame,
    area: Rect,
    picker: &ContextPickerState,
    policy: &ContextPolicy,
    preview: &PayloadPreview,
) {
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(area);

    let items: Vec<ListItem> = picker
        .candidates
        .iter()
        .enumerate()
        .map(|(idx, rel)| {
            let mark = if policy.is_granted(rel) { "[x]" } else { "[ ]" };
            let style = if idx == picker.cursor {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            ListItem::new(Line::from(Span::styled(format!("{mark} {rel}"), style)))
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Konteks File (Space: pilih · a: semua · c: bersihkan · Esc: kembali)"),
    );
    let mut list_state = ListState::default();
    if !picker.candidates.is_empty() {
        list_state.select(Some(picker.cursor.min(picker.candidates.len() - 1)));
    }
    frame.render_stateful_widget(list, panes[0], &mut list_state);

    let preview_widget = Paragraph::new(preview.summary_text())
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Pratinjau Payload & Tujuan"),
        );
    frame.render_widget(preview_widget, panes[1]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn picker_toggles_file_and_updates_preview() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.rs"), "fn a() {}\n").unwrap();
        fs::write(dir.path().join("b.rs"), "fn b() {}\n").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        let mut picker = ContextPickerState::from_policy(&policy);
        assert_eq!(picker.candidates, vec!["a.rs", "b.rs"]);

        let granted = picker.toggle_current(&mut policy).unwrap();
        assert!(granted);

        let model = ModelRef::new("openai", "gpt-4o-mini");
        let preview = build_payload_preview(&policy, &model).unwrap();
        assert_eq!(preview.files.len(), 1);
        assert_eq!(preview.files[0].relative_path, "a.rs");
        assert!(preview.summary_text().contains("openai:gpt-4o-mini"));
        assert!(preview.summary_text().contains("a.rs"));
        assert!(!preview.summary_text().contains("b.rs"));
    }
}
