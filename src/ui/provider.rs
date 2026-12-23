use std::collections::HashSet;

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use crate::provider::catalog;
use crate::provider::registry::{normalize_provider_name, DiscoveredModel, ProviderRegistry};
use crate::provider::{ModelRef, ReasoningEffort};
use crate::ui::logo::{FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};
use crate::ui::SPINNER_FRAMES;

pub const ADD_CUSTOM_PROVIDER_ID: &str = "__add_custom__";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderWizardStage {
    /// Opencode-style provider list (catalog + configured custom providers).
    Picker,
    /// Single API key prompt for a chosen catalog provider.
    KeyInput {
        provider_name: String,
        base_url: String,
    },
    /// Legacy 3-field form for custom OpenAI-compatible providers.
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
        /// `true` if the user typed a fresh API key; `false` if reusing a saved/env key.
        typed_new_key: bool,
    },
    /// Save the pasted API key for a catalog provider and open its models immediately.
    ConnectProvider {
        provider_name: String,
        base_url: String,
        api_key: String,
    },
    SelectModel {
        model: ModelRef,
        effort: Option<ReasoningEffort>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderPickerEntry {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub protocol: &'static str,
    pub models: usize,
    pub configured: bool,
    pub is_custom: bool,
    pub is_add_custom: bool,
}

/// Builds the provider picker list: a "custom provider" action, then the embedded
/// catalog in curated priority order, then user-registered custom providers.
pub fn picker_entries(registry: &ProviderRegistry) -> Vec<ProviderPickerEntry> {
    let mut entries = vec![ProviderPickerEntry {
        id: ADD_CUSTOM_PROVIDER_ID.to_string(),
        name: "+ Tambah provider kustom (OpenAI-compatible)".to_string(),
        base_url: "nama, base URL, API key".to_string(),
        protocol: "openai",
        models: 0,
        configured: false,
        is_custom: false,
        is_add_custom: true,
    }];
    let mut seen = HashSet::new();
    for p in catalog::index().providers() {
        let custom = registry.get(&p.id);
        entries.push(ProviderPickerEntry {
            id: p.id.clone(),
            name: p.name.clone(),
            base_url: custom
                .map(|c| c.base_url.clone())
                .unwrap_or_else(|| p.api.clone()),
            protocol: match p.protocol {
                catalog::ProviderProtocol::Openai => "openai",
                catalog::ProviderProtocol::Anthropic => "anthropic",
            },
            models: custom
                .map(|c| c.models.len())
                .filter(|n| *n > 0)
                .unwrap_or(p.models),
            configured: registry.has_api_key(&p.id),
            is_custom: custom.is_some(),
            is_add_custom: false,
        });
        seen.insert(p.id.clone());
    }
    for entry in registry.entries() {
        if seen.contains(&entry.name) {
            continue;
        }
        entries.push(ProviderPickerEntry {
            id: entry.name.clone(),
            name: format!("{} (kustom)", entry.name),
            base_url: entry.base_url.clone(),
            protocol: if entry.name == "anthropic" {
                "anthropic"
            } else {
                "openai"
            },
            models: entry.models.len(),
            configured: registry.has_api_key(&entry.name),
            is_custom: true,
            is_add_custom: false,
        });
    }
    entries
}

/// Interactive state for `/connect` (provider picker + API key), `/provider`
/// (custom 3-field form) and `/models` (model + effort picker).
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
    /// Cheap initial state used before the provider view is opened (avoids parsing
    /// the catalog during TUI startup).
    pub fn idle() -> Self {
        Self {
            stage: ProviderWizardStage::Form,
            field_idx: 0,
            name_input: String::new(),
            base_url_input: String::new(),
            api_key_input: String::new(),
            error_message: None,
            active_provider_name: String::new(),
            active_base_url: String::new(),
            models: Vec::new(),
            filter: String::new(),
            cursor: 0,
            selected_effort: None,
        }
    }

    pub fn open_picker(registry: &ProviderRegistry, current_provider: &str) -> Self {
        let entries = picker_entries(registry);
        let cursor = entries
            .iter()
            .position(|e| e.id.eq_ignore_ascii_case(current_provider))
            .unwrap_or(0);
        Self {
            stage: ProviderWizardStage::Picker,
            field_idx: 0,
            name_input: String::new(),
            base_url_input: String::new(),
            api_key_input: String::new(),
            error_message: None,
            active_provider_name: current_provider.to_string(),
            active_base_url: String::new(),
            models: Vec::new(),
            filter: String::new(),
            cursor,
            selected_effort: None,
        }
    }

    /// Custom provider 3-field form.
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
            ProviderWizardStage::Picker => {
                self.filter.push_str(&sanitized);
                self.cursor = 0;
            }
            ProviderWizardStage::KeyInput { .. } => {
                self.api_key_input.push_str(&sanitized);
            }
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
            ProviderWizardStage::Picker => self.handle_picker_key(code, modifiers, registry),
            ProviderWizardStage::KeyInput { .. } => {
                self.handle_key_input_key(code, modifiers, registry)
            }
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

    fn filtered_picker_entries(&self, registry: &ProviderRegistry) -> Vec<ProviderPickerEntry> {
        let entries = picker_entries(registry);
        let q = self.filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return entries;
        }
        entries
            .into_iter()
            .filter(|e| {
                !e.is_add_custom
                    && (e.id.to_ascii_lowercase().contains(&q)
                        || e.name.to_ascii_lowercase().contains(&q)
                        || e.base_url.to_ascii_lowercase().contains(&q))
            })
            .collect()
    }

    fn handle_picker_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        registry: &ProviderRegistry,
    ) -> ProviderAction {
        let filtered_len = self.filtered_picker_entries(registry).len();
        match code {
            KeyCode::Esc => return ProviderAction::Close,
            KeyCode::Up => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                }
            }
            KeyCode::Down => {
                if self.cursor + 1 < filtered_len {
                    self.cursor += 1;
                }
            }
            KeyCode::PageUp => self.cursor = self.cursor.saturating_sub(10),
            KeyCode::PageDown => {
                if filtered_len > 0 {
                    self.cursor = (self.cursor + 10).min(filtered_len - 1);
                }
            }
            KeyCode::Backspace => {
                self.filter.pop();
                self.cursor = 0;
            }
            KeyCode::Char('u') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.filter.clear();
                self.cursor = 0;
            }
            KeyCode::Char('n') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.begin_custom_form(registry);
            }
            KeyCode::Enter => {
                let entry = {
                    let entries = self.filtered_picker_entries(registry);
                    entries.get(self.cursor).cloned()
                };
                let Some(entry) = entry else {
                    return ProviderAction::None;
                };
                if entry.is_add_custom {
                    self.begin_custom_form(registry);
                    return ProviderAction::None;
                }
                self.active_provider_name = entry.id.clone();
                self.active_base_url = entry.base_url.clone();
                self.error_message = None;
                let models = registry.known_models(&entry.id);
                if entry.configured {
                    if !models.is_empty() {
                        self.stage = ProviderWizardStage::ModelSelect;
                        self.models = models;
                        self.filter.clear();
                        self.cursor = 0;
                        self.selected_effort =
                            self.current_model().and_then(|m| m.effort.default_level);
                        return ProviderAction::None;
                    }
                    if let Some(api_key) = registry.resolve_api_key(&entry.id) {
                        return ProviderAction::StartDiscovery {
                            provider_name: entry.id.clone(),
                            base_url: entry.base_url.clone(),
                            api_key,
                            typed_new_key: false,
                        };
                    }
                }
                self.api_key_input.clear();
                self.stage = ProviderWizardStage::KeyInput {
                    provider_name: entry.id,
                    base_url: entry.base_url,
                };
            }
            KeyCode::Char(c)
                if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.filter.push(c);
                self.cursor = 0;
            }
            _ => {}
        }
        ProviderAction::None
    }

    fn begin_custom_form(&mut self, registry: &ProviderRegistry) {
        let mut form = ProviderWizardState::open_form(registry, "");
        form.name_input.clear();
        form.base_url_input.clear();
        form.error_message = None;
        *self = form;
    }

    fn handle_key_input_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        registry: &ProviderRegistry,
    ) -> ProviderAction {
        let (provider_name, base_url) = match &self.stage {
            ProviderWizardStage::KeyInput {
                provider_name,
                base_url,
            } => (provider_name.clone(), base_url.clone()),
            _ => return ProviderAction::None,
        };
        if code == KeyCode::Esc {
            self.stage = ProviderWizardStage::Picker;
            self.api_key_input.clear();
            self.error_message = None;
            self.filter.clear();
            let entries = picker_entries(registry);
            self.cursor = entries
                .iter()
                .position(|e| e.id == provider_name)
                .unwrap_or(0);
            return ProviderAction::None;
        }
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('u') {
            self.api_key_input.clear();
            return ProviderAction::None;
        }
        match code {
            KeyCode::Backspace => {
                self.api_key_input.pop();
            }
            KeyCode::Enter => {
                let typed = self.api_key_input.trim().to_string();
                if typed.is_empty() {
                    if let Some(saved) = registry.resolve_api_key(&provider_name) {
                        let models = registry.known_models(&provider_name);
                        if !models.is_empty() {
                            self.active_provider_name = provider_name;
                            self.active_base_url = base_url;
                            self.stage = ProviderWizardStage::ModelSelect;
                            self.models = models;
                            self.filter.clear();
                            self.cursor = 0;
                            self.selected_effort =
                                self.current_model().and_then(|m| m.effort.default_level);
                            self.error_message = None;
                            return ProviderAction::None;
                        }
                        return ProviderAction::StartDiscovery {
                            provider_name,
                            base_url,
                            api_key: saved,
                            typed_new_key: false,
                        };
                    }
                    self.error_message =
                        Some("API key masih kosong. Tempel API key provider lalu Enter.".into());
                    return ProviderAction::None;
                }
                self.error_message = None;
                return ProviderAction::ConnectProvider {
                    provider_name,
                    base_url,
                    api_key: typed,
                };
            }
            KeyCode::Char(c)
                if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.api_key_input.push(c);
            }
            _ => {}
        }
        ProviderAction::None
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
                    } else if let Some(base) = registry.provider_base_url(self.name_input.trim()) {
                        self.base_url_input = base;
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
                    } else if let Some(base) = registry.provider_base_url(self.name_input.trim()) {
                        self.base_url_input = base;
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
                        "Masukkan API key terlebih dahulu (tersimpan aman di ~/.harness/.env)."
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
        ProviderWizardStage::Picker => render_picker(frame, area, state, registry),
        ProviderWizardStage::KeyInput {
            provider_name,
            base_url,
        } => render_key_input(frame, area, state, registry, provider_name, base_url),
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

fn render_picker(
    frame: &mut Frame,
    area: Rect,
    state: &ProviderWizardState,
    registry: &ProviderRegistry,
) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(5), Constraint::Length(3)])
        .split(area);
    let entries = state.filtered_picker_entries(registry);
    let total_entries = picker_entries(registry).len();
    let visible_rows = rows[0].height.saturating_sub(2) as usize;
    let start = if visible_rows == 0 || state.cursor < visible_rows {
        0
    } else {
        state.cursor + 1 - visible_rows
    };

    let items: Vec<ListItem> = entries
        .iter()
        .enumerate()
        .skip(start)
        .take(visible_rows.max(1))
        .map(|(vis_idx, e)| {
            let selected = vis_idx == state.cursor;
            let prefix = if selected { "▸ " } else { "  " };
            let name_style = if selected {
                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };
            if e.is_add_custom {
                return ListItem::new(Line::from(vec![
                    Span::styled(prefix, Style::default().fg(FLAME_GOLD)),
                    Span::styled(
                        e.name.clone(),
                        Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("  (Ctrl+N)", Style::default().fg(SLATE_BASE)),
                ]));
            }
            let status = if e.configured {
                Span::styled(
                    "  ✓ key",
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                Span::styled("  · belum", Style::default().fg(SLATE_BASE))
            };
            let kind = if e.is_custom {
                Span::styled(" [kustom]", Style::default().fg(TERRACOTTA))
            } else {
                Span::raw("")
            };
            let models = if e.models > 0 {
                format!("  {}m", e.models)
            } else {
                String::new()
            };
            ListItem::new(Line::from(vec![
                Span::styled(prefix, Style::default().fg(FLAME_GOLD)),
                Span::styled(format!("{:<20}", e.id), name_style),
                Span::styled(format!(" {:<24}", e.name), Style::default().fg(SLATE_LIGHT)),
                Span::styled(e.base_url.clone(), Style::default().fg(SLATE_BASE)),
                kind,
                Span::styled(models, Style::default().fg(SLATE_BASE)),
                status,
            ]))
        })
        .collect();

    let title = if state.filter.is_empty() {
        format!(
            "Hubungkan Provider (/connect) · {} provider · ketik untuk cari",
            entries.len()
        )
    } else {
        format!(
            "Hubungkan Provider · filter '{}' · {}/{}",
            state.filter,
            entries.len(),
            total_entries
        )
    };
    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(TERRACOTTA))
            .title(title),
    );
    frame.render_widget(list, rows[0]);

    let help = if let Some(err) = &state.error_message {
        vec![Line::from(Span::styled(
            format!("  ! {err}"),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ))]
    } else {
        vec![
            Line::from(Span::styled(
                "  ↑/↓ pilih · Enter hubungkan / pilih model · ketik cari · Ctrl+N provider kustom · Esc tutup",
                Style::default().fg(SLATE_BASE),
            )),
            Line::from(Span::styled(
                "  API key disimpan lokal di ~/.harness/.env; model langsung dari katalog bawaan (tanpa /models).",
                Style::default().fg(SLATE_BASE),
            )),
        ]
    };
    frame.render_widget(Paragraph::new(help).wrap(Wrap { trim: false }), rows[1]);
}

fn render_key_input(
    frame: &mut Frame,
    area: Rect,
    state: &ProviderWizardState,
    registry: &ProviderRegistry,
    provider_name: &str,
    base_url: &str,
) {
    let display_name = registry.provider_display_name(provider_name);
    let has_saved = registry.has_api_key(provider_name);
    let masked_key = if !state.api_key_input.is_empty() {
        "•".repeat(state.api_key_input.chars().count().min(64))
    } else if has_saved {
        "(API key tersimpan — kosongkan lalu Enter untuk memakai ulang)".to_string()
    } else {
        "(tempel API key di sini)".to_string()
    };
    let env_hint = crate::provider::registry::api_key_env_candidates(provider_name).join(" / ");
    let model_count = registry
        .get(provider_name)
        .map(|e| e.models.len())
        .filter(|n| *n > 0)
        .or_else(|| catalog::find_provider(provider_name).map(|p| p.models))
        .unwrap_or(0);

    let mut lines = vec![
        Line::from(vec![
            Span::styled("  Provider : ", Style::default().fg(SLATE_BASE)),
            Span::styled(
                format!("{display_name} ({provider_name})"),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("  Base URL : ", Style::default().fg(SLATE_BASE)),
            Span::styled(base_url.to_string(), Style::default().fg(SLATE_LIGHT)),
        ]),
        Line::from(vec![
            Span::styled("  Model    : ", Style::default().fg(SLATE_BASE)),
            Span::styled(
                format!("{model_count} model chat siap pakai dari katalog"),
                Style::default().fg(SLATE_LIGHT),
            ),
        ]),
        Line::from(vec![
            Span::styled("  Env      : ", Style::default().fg(SLATE_BASE)),
            Span::styled(env_hint, Style::default().fg(SLATE_BASE)),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  API Key  : ",
                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                masked_key,
                if state.api_key_input.is_empty() {
                    Style::default().fg(SLATE_BASE)
                } else {
                    Style::default().fg(Color::Green)
                },
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  Tempel API key dari provider lalu tekan Enter. Tersimpan aman di ~/.harness/.env (0600).",
            Style::default().fg(SLATE_LIGHT),
        )),
        Line::from(Span::styled(
            "  Backspace hapus · Ctrl+U bersihkan · Esc kembali ke daftar provider",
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

    let widget = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(TERRACOTTA))
            .title("Pasang API Key — gaya opencode auth login"),
    );
    frame.render_widget(widget, area);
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
            "  Tambahkan provider OpenAI-compatible kustom. Setelah mengisi dan tekan Enter di API Key,",
            Style::default().fg(SLATE_LIGHT),
        )),
        Line::from(Span::styled(
            "  Harness memuat daftar model aktif beserta profil effort dari /models provider.",
            Style::default().fg(SLATE_LIGHT),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(format!("{}Nama Provider : ", marker(0)), field_style(0)),
            Span::styled(
                if state.name_input.is_empty() {
                    "(mis. gateway, openrouter, 9router)"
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
                    "(mis. https://gateway.example/v1)"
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
                    "(disimpan aman di ~/.harness/.env, bukan DB proyek)"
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
            "  Provider kustom tersimpan:",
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
            .title("Tambah Provider Kustom OpenAI-Compatible"),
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
                "Enter pakai model · ←/→ ubah effort · Ctrl+P provider kustom · Esc tutup",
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
    fn picker_connects_catalog_provider_with_pasted_key_and_lists_catalog_models() {
        let dir = tempfile::tempdir().unwrap();
        let mut reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        let mut wiz = ProviderWizardState::open_picker(&reg, "openai");
        // Filter to deepseek and press Enter -> KeyInput.
        for c in "deepseek".chars() {
            wiz.handle_key(KeyCode::Char(c), KeyModifiers::NONE, &reg);
        }
        let act = wiz.handle_key(KeyCode::Enter, KeyModifiers::NONE, &reg);
        assert_eq!(act, ProviderAction::None);
        assert!(matches!(
            wiz.stage,
            ProviderWizardStage::KeyInput { ref provider_name, .. } if provider_name == "deepseek"
        ));
        wiz.handle_paste("sk-deepseek-test");
        let act = wiz.handle_key(KeyCode::Enter, KeyModifiers::NONE, &reg);
        assert_eq!(
            act,
            ProviderAction::ConnectProvider {
                provider_name: "deepseek".into(),
                base_url: "https://api.deepseek.com".into(),
                api_key: "sk-deepseek-test".into(),
            }
        );

        // Simulate AppState saving the key then opening models from the catalog.
        reg.save_api_key("deepseek", "sk-deepseek-test").unwrap();
        let models = reg.known_models("deepseek");
        assert!(!models.is_empty());
        let mut select = ProviderWizardState::open_models(
            "deepseek".into(),
            "https://api.deepseek.com".into(),
            models,
            None,
            None,
        );
        let act = select.handle_key(KeyCode::Enter, KeyModifiers::NONE, &reg);
        assert!(matches!(
            act,
            ProviderAction::SelectModel { ref model, .. } if model.provider == "deepseek"
        ));
    }

    #[test]
    fn configured_provider_enter_opens_catalog_models_without_discovery() {
        let dir = tempfile::tempdir().unwrap();
        let mut reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        reg.save_api_key("openai", "sk-test-openai").unwrap();
        let mut wiz = ProviderWizardState::open_picker(&reg, "openai");
        let act = wiz.handle_key(KeyCode::Enter, KeyModifiers::NONE, &reg);
        assert_eq!(act, ProviderAction::None);
        assert_eq!(wiz.stage, ProviderWizardStage::ModelSelect);
        assert_eq!(wiz.active_provider_name, "openai");
        assert!(!wiz.models.is_empty());
    }

    #[test]
    fn picker_custom_entry_opens_three_field_form() {
        let dir = tempfile::tempdir().unwrap();
        let reg = ProviderRegistry::load_from(dir.path().to_path_buf());
        let mut wiz = ProviderWizardState::open_picker(&reg, ADD_CUSTOM_PROVIDER_ID);
        let act = wiz.handle_key(KeyCode::Enter, KeyModifiers::NONE, &reg);
        assert_eq!(act, ProviderAction::None);
        assert_eq!(wiz.stage, ProviderWizardStage::Form);
    }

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
