use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use crate::provider::registry::{normalize_provider_name, DiscoveredModel, ProviderRegistry};
use crate::provider::{ModelRef, ReasoningEffort};
use crate::ui::logo::{FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};
use crate::ui::SPINNER_FRAMES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderWizardStage {
    Form,
    Loading {
        provider_name: String,
        base_url: String,
    },
    ModelSelect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderAction {
    None,
    Close,
    CancelLoading,
    StartDiscovery {
        provider_name: String,
        base_url: String,
        api_key: String,
        /// `Some(key)` if the user typed a fresh API key; `None` if reusing saved env key.
        typed_new_key: bool,
    },
    SelectModel {
        model: ModelRef,
        effort: Option<ReasoningEffort>,
    },
}

/// Interactive state for `/provider` (3-field OpenAI-compatible setup) and `/models` (live model + effort picker).
#[derive(Clone)]
pub struct ProviderWizardState {
    pub stage: ProviderWizardStage,
    pub field_idx: usize,
    pub name_input: String,
    pub base_url_input: String,
    pub api_key_input: String,
    pub error_message: Option<String>,
    pub active_provider_name: String,
    pub active_base_url: String,
    pub models: Vec<DiscoveredModel>,
    pub filter: String,
    pub cursor: usize,
    /// `None` = auto/default (or fixed when model doesn't support reasoning_effort).
    pub selected_effort: Option<ReasoningEffort>,
}

impl std::fmt::Debug for ProviderWizardState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderWizardState")
            .field("stage", &self.stage)
            .field("field_idx", &self.field_idx)
            .field("name_input", &self.name_input)
            .field("base_url_input", &self.base_url_input)
            .field("api_key_input", &"[REDACTED]")
            .field("error_message", &self.error_message)
            .field("active_provider_name", &self.active_provider_name)
            .field("active_base_url", &self.active_base_url)
            .field("models", &self.models)
            .field("filter", &self.filter)
            .field("cursor", &self.cursor)
            .field("selected_effort", &self.selected_effort)
            .finish()
    }
}

impl ProviderWizardState {
    pub fn open_form(registry: &ProviderRegistry, current_provider: &str) -> Self {
        let mut name_input = String::new();
        let mut base_url_input = String::new();
        if let Some(entry) = registry.get(current_provider) {
            name_input = entry.name.clone();
            base_url_input = entry.base_url.clone();
        } else if current_provider == "openai" {
            name_input = "openai".to_string();
            base_url_input = registry
                .provider_base_url("openai")
                .unwrap_or_else(|| "https://api.openai.com/v1".to_string());
        }
        Self {
            stage: ProviderWizardStage::Form,
            field_idx: 0,
            name_input,
            base_url_input,
            api_key_input: String::new(),
            error_message: None,
            active_provider_name: current_provider.to_string(),
            active_base_url: String::new(),
            models: Vec::new(),
            filter: String::new(),
            cursor: 0,
            selected_effort: None,
        }
    }

    pub fn open_models(
        provider_name: String,
        base_url: String,
        models: Vec<DiscoveredModel>,
        current_model_id: Option<&str>,
        current_effort: Option<ReasoningEffort>,
    ) -> Self {
        let mut state = Self {
            stage: ProviderWizardStage::ModelSelect,
            field_idx: 0,
            name_input: provider_name.clone(),
            base_url_input: base_url.clone(),
            api_key_input: String::new(),
            error_message: None,
            active_provider_name: provider_name,
            active_base_url: base_url,
            models,
            filter: String::new(),
            cursor: 0,
            selected_effort: current_effort,
        };
        if let Some(mid) = current_model_id {
            if let Some(pos) = state.models.iter().position(|m| m.id == mid) {
                state.cursor = pos;
            }
        }
        state.clamp_effort_for_current();
        state
    }

    pub fn set_loaded_models(
        &mut self,
        provider_name: String,
        effective_base_url: String,
        models: Vec<DiscoveredModel>,
    ) {
        self.active_provider_name = provider_name.clone();
        self.active_base_url = effective_base_url.clone();
        self.name_input = provider_name;
        self.base_url_input = effective_base_url;
        self.api_key_input.clear();
        self.models = models;
        self.filter.clear();
        self.cursor = 0;
        self.error_message = None;
        self.stage = ProviderWizardStage::ModelSelect;
        self.selected_effort = self.current_model().and_then(|m| m.effort.default_level);
    }

    pub fn set_error(&mut self, msg: String) {
        self.error_message = Some(msg);
        self.stage = ProviderWizardStage::Form;
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        let q = self.filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return (0..self.models.len()).collect();
        }
        self.models
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                m.id.to_ascii_lowercase().contains(&q)
                    || m.display_name.to_ascii_lowercase().contains(&q)
                    || m.family
                        .as_deref()
                        .is_some_and(|f| f.to_ascii_lowercase().contains(&q))
                    || m.effort.intrinsic_label.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn current_model(&self) -> Option<&DiscoveredModel> {
        let indices = self.filtered_indices();
        let idx = *indices.get(self.cursor)?;
        self.models.get(idx)
    }

    fn clamp_effort_for_current(&mut self) {
        let Some(model) = self.current_model() else {
            self.selected_effort = None;
            return;
        };
        if !model.effort.supports_selectable_effort() {
            self.selected_effort = None;
            return;
        }
        if let Some(cur) = self.selected_effort {
            if !model.effort.supports_level(cur) {
                self.selected_effort = model.effort.default_level;
            }
        }
    }

    fn cycle_effort(&mut self, forward: bool) {
        let Some(model) = self.current_model() else {
            return;
        };
        let levels = &model.effort.supported_levels;
        if levels.is_empty() {
            self.selected_effort = None;
            return;
        }
        // Options are: [None (auto/default), Some(levels[0]), Some(levels[1]), ...]
        let mut options: Vec<Option<ReasoningEffort>> = Vec::with_capacity(levels.len() + 1);
        options.push(None);
        for &lvl in levels {
            options.push(Some(lvl));
        }
        let pos = options
            .iter()
            .position(|o| *o == self.selected_effort)
            .unwrap_or(0);
        let next = if forward {
            (pos + 1) % options.len()
        } else if pos == 0 {
            options.len() - 1
        } else {
            pos - 1
        };
        self.selected_effort = options[next];
    }

    pub fn handle_paste(&mut self, text: &str) {
        let sanitized: String = text
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
            .collect();
        if sanitized.is_empty() {
            return;
        }
        match self.stage {
            ProviderWizardStage::Form => match self.field_idx {
                0 => self.name_input.push_str(&sanitized),
                1 => self.base_url_input.push_str(&sanitized),
                _ => self.api_key_input.push_str(&sanitized),
            },
            ProviderWizardStage::ModelSelect => {
                self.filter.push_str(&sanitized);
                self.cursor = 0;
                self.clamp_effort_for_current();
            }
            ProviderWizardStage::Loading { .. } => {}
        }
    }

    pub fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        registry: &ProviderRegistry,
    ) -> ProviderAction {
        match &self.stage {
            ProviderWizardStage::Loading { .. } => {
                if code == KeyCode::Esc {
                    self.stage = ProviderWizardStage::Form;
                    self.error_message = Some("Pemuatan daftar model dibatalkan.".into());
                    return ProviderAction::CancelLoading;
                }
                ProviderAction::None
            }
            ProviderWizardStage::Form => self.handle_form_key(code, modifiers, registry),
            ProviderWizardStage::ModelSelect => self.handle_model_key(code, modifiers),
        }
    }

    fn handle_form_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        registry: &ProviderRegistry,
    ) -> ProviderAction {
        if code == KeyCode::Esc {
            return ProviderAction::Close;
        }
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('u') {
            match self.field_idx {
                0 => self.name_input.clear(),
                1 => self.base_url_input.clear(),
                _ => self.api_key_input.clear(),
            }
            return ProviderAction::None;
        }
        match code {
            KeyCode::Tab | KeyCode::Down => {
                self.field_idx = (self.field_idx + 1) % 3;
                if self.field_idx == 1 && self.base_url_input.is_empty() {
                    if let Some(entry) = registry.get(self.name_input.trim()) {
                        self.base_url_input = entry.base_url.clone();
                    }
                }
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.field_idx = if self.field_idx == 0 {
                    2
                } else {
                    self.field_idx - 1
                };
            }
            KeyCode::Backspace => match self.field_idx {
                0 => {
                    self.name_input.pop();
                }
                1 => {
                    self.base_url_input.pop();
                }
                _ => {
                    self.api_key_input.pop();
                }
            },
            KeyCode::Enter => {
                if self.field_idx == 0 && self.base_url_input.trim().is_empty() {
                    if let Some(entry) = registry.get(self.name_input.trim()) {
                        self.base_url_input = entry.base_url.clone();
                    }
                    self.field_idx = 1;
                    return ProviderAction::None;
                }
                if self.field_idx == 1
                    && self.api_key_input.trim().is_empty()
                    && !registry.has_api_key(self.name_input.trim())
                {
                    self.field_idx = 2;
                    return ProviderAction::None;
                }
                if self.field_idx < 2 {
                    self.field_idx += 1;
                    return ProviderAction::None;
                }
                // Field 2 (API Key): validate & fire live /models discovery!
                let name = match normalize_provider_name(&self.name_input) {
                    Ok(n) => n,
                    Err(e) => {
                        self.error_message = Some(e.to_string());
                        self.field_idx = 0;
                        return ProviderAction::None;
                    }
                };
                let base_url = self.base_url_input.trim().trim_end_matches('/').to_string();
                if base_url.is_empty() || !crate::provider::is_allowed_provider_base_url(&base_url)
                {
                    self.error_message = Some(
                        "Base URL wajib https:// (http:// hanya diizinkan untuk localhost/127.0.0.1)"
                            .into(),
                    );
                    self.field_idx = 1;
                    return ProviderAction::None;
                }
                let typed = self.api_key_input.trim();
                let (api_key, typed_new_key) = if !typed.is_empty() {
                    (typed.to_string(), true)
                } else if let Some(saved) = registry.resolve_api_key(&name) {
                    (saved, false)
                } else {
                    self.error_message = Some(
                        "Masukkan API key terlebih dahulu (tersimpan aman di ~/.dalang/.env)."
                            .into(),
                    );
                    self.field_idx = 2;
                    return ProviderAction::None;
                };

                self.error_message = None;
                self.stage = ProviderWizardStage::Loading {
                    provider_name: name.clone(),
                    base_url: base_url.clone(),
                };
                return ProviderAction::StartDiscovery {
                    provider_name: name,
                    base_url,
                    api_key,
                    typed_new_key,
                };
            }
            KeyCode::Char(c)
                if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                match self.field_idx {
                    0 => self.name_input.push(c),
                    1 => self.base_url_input.push(c),
                    _ => self.api_key_input.push(c),
                }
            }
            _ => {}
        }
        ProviderAction::None
    }

    fn handle_model_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> ProviderAction {
        if code == KeyCode::Esc {
            return ProviderAction::Close;
        }
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('p') {
            self.stage = ProviderWizardStage::Form;
            self.field_idx = 0;
            return ProviderAction::None;
        }
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('u') {
            self.filter.clear();
            self.cursor = 0;
            self.clamp_effort_for_current();
            return ProviderAction::None;
        }
        let filtered_len = self.filtered_indices().len();
        match code {
            KeyCode::Up => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.clamp_effort_for_current();
                }
            }
            KeyCode::Down => {
                if self.cursor + 1 < filtered_len {
                    self.cursor += 1;
                    self.clamp_effort_for_current();
                }
            }
            KeyCode::PageUp => {
                self.cursor = self.cursor.saturating_sub(10);
                self.clamp_effort_for_current();
            }
            KeyCode::PageDown => {
                if filtered_len > 0 {
                    self.cursor = (self.cursor + 10).min(filtered_len - 1);
                    self.clamp_effort_for_current();
                }
            }
            KeyCode::Right | KeyCode::Tab => self.cycle_effort(true),
            KeyCode::Left | KeyCode::BackTab => self.cycle_effort(false),
            KeyCode::Backspace => {
                self.filter.pop();
                self.cursor = 0;
                self.clamp_effort_for_current();
            }
            KeyCode::Enter => {
                if let Some(model) = self.current_model() {
                    let chosen_model =
                        ModelRef::new(self.active_provider_name.clone(), model.id.clone());
                    let chosen_effort = if model.effort.supports_selectable_effort() {
                        self.selected_effort
                    } else {
                        None
                    };
                    return ProviderAction::SelectModel {
                        model: chosen_model,
                        effort: chosen_effort,
                    };
                }
            }
            KeyCode::Char(c)
                if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.filter.push(c);
                self.cursor = 0;
                self.clamp_effort_for_current();
            }
            _ => {}
        }
        ProviderAction::None
    }
}

pub fn render_provider_panel(
    frame: &mut Frame,
    area: Rect,
    state: &ProviderWizardState,
    registry: &ProviderRegistry,
    tick: usize,
) {
    match &state.stage {
        ProviderWizardStage::Form => render_form(frame, area, state, registry),
        ProviderWizardStage::Loading {
            provider_name,
            base_url,
        } => {
            let spin = SPINNER_FRAMES[tick % SPINNER_FRAMES.len()];
            let p = Paragraph::new(vec![
                Line::from(""),
                Line::from(Span::styled(
                    format!(
                        "  {spin} Memuat daftar model & effort asli untuk '{provider_name}'..."
                    ),
                    Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    format!("    GET {base_url}/models"),
                    Style::default().fg(SLATE_BASE),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  Tekan Esc untuk membatalkan.",
                    Style::default().fg(SLATE_LIGHT),
                )),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(TERRACOTTA))
                    .title("Menghubungkan Provider OpenAI-Compatible"),
            );
            frame.render_widget(p, area);
        }
        ProviderWizardStage::ModelSelect => render_model_select(frame, area, state),
    }
}

fn render_form(
    frame: &mut Frame,
    area: Rect,
    state: &ProviderWizardState,
    registry: &ProviderRegistry,
) {
    let has_saved_key = registry.has_api_key(state.name_input.trim());
    let masked_key = if !state.api_key_input.is_empty() {
        "•".repeat(state.api_key_input.chars().count().min(48))
    } else if has_saved_key {
        "(tersimpan di env — kosongkan untuk pakai ulang atau ketik key baru)".to_string()
    } else {
        String::new()
    };

    let field_style = |idx: usize| {
        if state.field_idx == idx {
            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(SLATE_LIGHT)
        }
    };
    let marker = |idx: usize| if state.field_idx == idx { "▸ " } else { "  " };

    let mut lines = vec![
        Line::from(Span::styled(
            "  Tambahkan atau ganti provider OpenAI-compatible. Setelah mengisi dan tekan Enter di API Key,",
            Style::default().fg(SLATE_LIGHT),
        )),
        Line::from(Span::styled(
            "  Dalang otomatis memuat daftar model aktif beserta profil effort sesungguhnya dari /models.",
            Style::default().fg(SLATE_LIGHT),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(format!("{}Nama Provider : ", marker(0)), field_style(0)),
            Span::styled(
                if state.name_input.is_empty() {
                    "(mis. bangunweb, openrouter, groq)"
                } else {
                    &state.name_input
                },
                if state.name_input.is_empty() {
                    Style::default().fg(SLATE_BASE)
                } else {
                    Style::default().fg(Color::White)
                },
            ),
        ]),
        Line::from(vec![
            Span::styled(format!("{}Base URL      : ", marker(1)), field_style(1)),
            Span::styled(
                if state.base_url_input.is_empty() {
                    "(mis. https://router.bangunweb.com/v1)"
                } else {
                    &state.base_url_input
                },
                if state.base_url_input.is_empty() {
                    Style::default().fg(SLATE_BASE)
                } else {
                    Style::default().fg(Color::White)
                },
            ),
        ]),
        Line::from(vec![
            Span::styled(format!("{}API Key       : ", marker(2)), field_style(2)),
            Span::styled(
                if masked_key.is_empty() {
                    "(disimpan aman di ~/.dalang/.env, bukan DB proyek)"
                } else {
                    &masked_key
                },
                if state.api_key_input.is_empty() {
                    Style::default().fg(SLATE_BASE)
                } else {
                    Style::default().fg(Color::Green)
                },
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  Tab/↑/↓ pindah kolom · Enter lanjut/muat model · Ctrl+U bersihkan kolom · Esc kembali",
            Style::default().fg(SLATE_BASE),
        )),
    ];

    if let Some(err) = &state.error_message {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("  ! {err}"),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
    }

    if !registry.entries().is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  Provider tersimpan:",
            Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
        )));
        for entry in registry.entries() {
            let key_tag = if registry.has_api_key(&entry.name) {
                "key OK"
            } else {
                "key belum ada"
            };
            lines.push(Line::from(Span::styled(
                format!(
                    "    • {} ({}) — {} model · {}",
                    entry.name,
                    entry.base_url,
                    entry.models.len(),
                    key_tag
                ),
                Style::default().fg(SLATE_LIGHT),
            )));
        }
    }

    let widget = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(TERRACOTTA))
            .title("Pengaturan Provider OpenAI-Compatible (/provider)"),
    );
    frame.render_widget(widget, area);
}

fn render_model_select(frame: &mut Frame, area: Rect, state: &ProviderWizardState) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(56), Constraint::Percentage(44)])
        .split(area);

    let filtered = state.filtered_indices();
    let visible_rows = cols[0].height.saturating_sub(2) as usize;
    let start = if visible_rows == 0 || state.cursor < visible_rows {
        0
    } else {
        state.cursor + 1 - visible_rows
    };

    let items: Vec<ListItem> = filtered
        .iter()
        .enumerate()
        .skip(start)
        .take(visible_rows.max(1))
        .map(|(vis_idx, &model_idx)| {
            let m = &state.models[model_idx];
            let badge = m.effort.compact_badge();
            let ctx = m.context_summary();
            let prefix = if vis_idx == state.cursor {
                "▸ "
            } else {
                "  "
            };
            let id_style = if vis_idx == state.cursor {
                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };
            let badge_color = if m.effort.supports_selectable_effort() {
                TERRACOTTA
            } else {
                SLATE_BASE
            };
            ListItem::new(Line::from(vec![
                Span::styled(format!("{prefix}{:<28}", m.id), id_style),
                Span::styled(format!(" [{badge}]"), Style::default().fg(badge_color)),
                Span::styled(format!(" ({ctx})"), Style::default().fg(SLATE_BASE)),
            ]))
        })
        .collect();

    let title = if state.filter.is_empty() {
        format!(
            "Model '{}' ({}/{}) · ketik untuk cari",
            state.active_provider_name,
            filtered.len(),
            state.models.len()
        )
    } else {
        format!(
            "Model '{}' · filter: '{}' ({}/{})",
            state.active_provider_name,
            state.filter,
            filtered.len(),
            state.models.len()
        )
    };

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(TERRACOTTA))
            .title(title),
    );
    frame.render_widget(list, cols[0]);

    // Right pane: Model detail & interactive true-effort selector
    let detail_lines: Vec<Line> = match state.current_model() {
        Some(m) => {
            let effort_selector = if m.effort.supports_selectable_effort() {
                let mut pills = Vec::new();
                let auto_active = state.selected_effort.is_none();
                pills.push(Span::styled(
                    if auto_active { "[auto]" } else { " auto " },
                    if auto_active {
                        Style::default()
                            .fg(Color::Black)
                            .bg(FLAME_GOLD)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(SLATE_BASE)
                    },
                ));
                for &lvl in &m.effort.supported_levels {
                    let active = state.selected_effort == Some(lvl);
                    pills.push(Span::raw(" "));
                    pills.push(Span::styled(
                        if active {
                            format!("[{}]", lvl.as_str())
                        } else {
                            format!(" {} ", lvl.as_str())
                        },
                        if active {
                            Style::default()
                                .fg(Color::Black)
                                .bg(TERRACOTTA)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(SLATE_LIGHT)
                        },
                    ));
                }
                Line::from(pills)
            } else {
                Line::from(Span::styled(
                    "fixed — model ini tidak menerima parameter reasoning_effort",
                    Style::default().fg(SLATE_BASE),
                ))
            };

            let mut lines = vec![
                Line::from(vec![
                    Span::styled("ID      : ", Style::default().fg(SLATE_BASE)),
                    Span::styled(
                        format!("{}:{}", state.active_provider_name, m.id),
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Nama    : ", Style::default().fg(SLATE_BASE)),
                    Span::raw(m.display_name.clone()),
                ]),
                Line::from(vec![
                    Span::styled("Konteks : ", Style::default().fg(SLATE_BASE)),
                    Span::raw(
                        m.context_length
                            .map(|c| format!("{c} token"))
                            .unwrap_or_else(|| "tidak dilaporkan".into()),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Tarif   : ", Style::default().fg(SLATE_BASE)),
                    Span::styled(m.pricing_summary(), Style::default().fg(Color::Green)),
                ]),
                Line::from(""),
                Line::from(Span::styled(
                    "Effort Sesungguhnya:",
                    Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    format!("  {}", m.effort.intrinsic_label),
                    Style::default().fg(FLAME_GOLD),
                )),
                Line::from(Span::styled(
                    format!("  Sumber: {}", m.effort.source),
                    Style::default().fg(SLATE_BASE),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "Pilih Effort (←/→ atau Tab):",
                    Style::default().fg(SLATE_LIGHT),
                )),
                effort_selector,
            ];

            if let Some(desc) = &m.description {
                if !desc.trim().is_empty() {
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        desc.clone(),
                        Style::default().fg(SLATE_BASE),
                    )));
                }
            }

            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Enter pakai model · ←/→ ubah effort · Ctrl+P ubah provider · Esc tutup",
                Style::default().fg(SLATE_BASE),
            )));
            lines
        }
        None => vec![Line::from(
            "Tidak ada model yang cocok dengan filter. Tekan Backspace atau Ctrl+U.",
        )],
    };

    let detail = Paragraph::new(detail_lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(SLATE_BASE))
                .title("Detail Model & Effort"),
        );
    frame.render_widget(detail, cols[1]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::registry::EffortCapability;

    #[test]
    fn form_submits_discovery_and_model_picker_enforces_real_efforts() {
        let dir = tempfile::tempdir().unwrap();
        let reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        let mut wiz = ProviderWizardState::open_form(&reg, "openai");
        wiz.name_input = "bangunweb".into();
        wiz.base_url_input = "https://router.bangunweb.com/v1".into();
        wiz.api_key_input = "key-123".into();
        wiz.field_idx = 2;

        let act = wiz.handle_key(KeyCode::Enter, KeyModifiers::NONE, &reg);
        assert!(matches!(
            act,
            ProviderAction::StartDiscovery {
                ref provider_name,
                typed_new_key: true,
                ..
            } if provider_name == "bangunweb"
        ));

        wiz.set_loaded_models(
            "bangunweb".into(),
            "https://router.bangunweb.com/v1".into(),
            vec![
                DiscoveredModel {
                    id: "gpt-6.2-sol".into(),
                    display_name: "GPT 6.2 Sol".into(),
                    family: Some("GPT".into()),
                    tier: Some("hemat".into()),
                    description: None,
                    context_length: Some(128_000),
                    input_micro_usd_per_million: Some(8_776),
                    output_micro_usd_per_million: Some(13_165),
                    effort: EffortCapability {
                        supported_levels: vec![
                            ReasoningEffort::Low,
                            ReasoningEffort::Medium,
                            ReasoningEffort::High,
                        ],
                        default_level: Some(ReasoningEffort::Medium),
                        intrinsic_label: "low | medium | high (default: medium)".into(),
                        source: "model-architecture".into(),
                    },
                },
                DiscoveredModel {
                    id: "venice-uncensored".into(),
                    display_name: "Venice".into(),
                    family: Some("Creative".into()),
                    tier: None,
                    description: None,
                    context_length: Some(128_000),
                    input_micro_usd_per_million: None,
                    output_micro_usd_per_million: None,
                    effort: EffortCapability {
                        supported_levels: vec![],
                        default_level: None,
                        intrinsic_label: "fixed (kreatif/non-reasoning)".into(),
                        source: "model-architecture".into(),
                    },
                },
            ],
        );

        assert_eq!(wiz.stage, ProviderWizardStage::ModelSelect);
        assert_eq!(wiz.selected_effort, Some(ReasoningEffort::Medium));
        // Cycle right from Medium -> High
        wiz.handle_key(KeyCode::Right, KeyModifiers::NONE, &reg);
        assert_eq!(wiz.selected_effort, Some(ReasoningEffort::High));

        // Move down to fixed model -> effort must clamp to None and ignore Right key!
        wiz.handle_key(KeyCode::Down, KeyModifiers::NONE, &reg);
        assert_eq!(wiz.selected_effort, None);
        wiz.handle_key(KeyCode::Right, KeyModifiers::NONE, &reg);
        assert_eq!(wiz.selected_effort, None);

        // Move back up and select gpt-6.2-sol
        wiz.handle_key(KeyCode::Up, KeyModifiers::NONE, &reg);
        wiz.handle_key(KeyCode::Right, KeyModifiers::NONE, &reg); // auto -> Low
        let sel = wiz.handle_key(KeyCode::Enter, KeyModifiers::NONE, &reg);
        assert_eq!(
            sel,
            ProviderAction::SelectModel {
                model: ModelRef::new("bangunweb", "gpt-6.2-sol"),
                effort: Some(ReasoningEffort::Low),
            }
        );
    }

    #[test]
    fn provider_wizard_redacts_api_key_in_debug_and_accepts_paste() {
        let dir = tempfile::tempdir().unwrap();
        let reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        let mut wiz = ProviderWizardState::open_form(&reg, "custom");
        wiz.field_idx = 2;
        wiz.handle_paste("sk-super-secret-value\r\n");
        assert_eq!(wiz.api_key_input, "sk-super-secret-value");

        let dbg = format!("{wiz:?}");
        assert!(!dbg.contains("sk-super-secret-value"));
        assert!(dbg.contains("[REDACTED]"));
    }
}
