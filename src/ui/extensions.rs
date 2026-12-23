use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use crate::extensions::mcp::{McpMarketplaceEntry, McpServerConfig, McpTransport};
use crate::extensions::oauth::OAuthConfig;
use crate::extensions::skills::{sanitize_skill_slug, starter_skill_templates};
use crate::extensions::ExtensionManager;
use crate::ui::logo::{FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};
use crate::ui::SPINNER_FRAMES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionsTab {
    McpMarket,
    McpInstalled,
    Plugins,
    Skills,
}

impl ExtensionsTab {
    fn next(self) -> Self {
        match self {
            Self::McpMarket => Self::McpInstalled,
            Self::McpInstalled => Self::Plugins,
            Self::Plugins => Self::Skills,
            Self::Skills => Self::McpMarket,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::McpMarket => Self::Skills,
            Self::McpInstalled => Self::McpMarket,
            Self::Plugins => Self::McpInstalled,
            Self::Skills => Self::Plugins,
        }
    }
}

#[derive(Clone)]
pub enum ExtensionsModal {
    EnvSecretPrompt {
        entry: Box<McpMarketplaceEntry>,
        missing_vars: Vec<String>,
        idx: usize,
        collected: Vec<(String, String)>,
        current_input: String,
    },
    NewCustomMcp {
        field_idx: usize,
        name: String,
        transport_kind: String, // "http" or "stdio"
        target: String,
        env_var: String,
        env_val: String,
    },
    NewSkill {
        field_idx: usize,
        slug: String,
        description: String,
        instructions: String,
    },
}

impl std::fmt::Debug for ExtensionsModal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EnvSecretPrompt {
                entry,
                missing_vars,
                idx,
                collected,
                current_input: _,
            } => {
                let collected_keys: Vec<&str> = collected.iter().map(|(k, _)| k.as_str()).collect();
                f.debug_struct("EnvSecretPrompt")
                    .field("entry", entry)
                    .field("missing_vars", missing_vars)
                    .field("idx", idx)
                    .field("collected_keys", &collected_keys)
                    .field("current_input", &"[REDACTED]")
                    .finish()
            }
            Self::NewCustomMcp {
                field_idx,
                name,
                transport_kind,
                target,
                env_var,
                env_val: _,
            } => f
                .debug_struct("NewCustomMcp")
                .field("field_idx", field_idx)
                .field("name", name)
                .field("transport_kind", transport_kind)
                .field("target", target)
                .field("env_var", env_var)
                .field("env_val", &"[REDACTED]")
                .finish(),
            Self::NewSkill {
                field_idx,
                slug,
                description,
                instructions,
            } => f
                .debug_struct("NewSkill")
                .field("field_idx", field_idx)
                .field("slug", slug)
                .field("description", description)
                .field("instructions", instructions)
                .finish(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtensionsAction {
    None,
    Close,
    SyncPreamble(String),
    SearchOnlineRegistry {
        query: String,
    },
    ProbeMcpServer {
        server: McpServerConfig,
    },
    StartOAuthLogin {
        label: String,
        oauth: OAuthConfig,
        resource_url: Option<String>,
        install_mcp: Option<Box<McpMarketplaceEntry>>,
        install_plugin_id: Option<String>,
    },
    DisconnectOAuth {
        provider_id: String,
        label: String,
    },
}

struct PluginRow {
    id: String,
    name: String,
    category: String,
    description: String,
    installed: bool,
    enabled: bool,
    mcp_count: usize,
    skill_count: usize,
    oauth: Option<OAuthConfig>,
    oauth_resource_url: Option<String>,
}

fn plugin_oauth_resource_url(
    servers: &[McpServerConfig],
    oauth: Option<&OAuthConfig>,
) -> Option<String> {
    if let Some(pid) = oauth.map(|o| o.provider_id.as_str()) {
        if let Some(url) = servers.iter().find_map(|m| {
            let matches = m.id == pid || m.oauth.as_ref().is_some_and(|o| o.provider_id == pid);
            if matches {
                if let McpTransport::Http { url } = &m.transport {
                    return Some(url.clone());
                }
            }
            None
        }) {
            return Some(url);
        }
    }
    servers.iter().find_map(|m| match &m.transport {
        McpTransport::Http { url } => Some(url.clone()),
        _ => None,
    })
}

struct SkillRow {
    id: String,
    name: String,
    origin_label: String,
    description: String,
    installed: bool,
    enabled: bool,
    instructions: String,
    oauth: Option<OAuthConfig>,
}

/// Interactive state for the 4-tab MCP Marketplace, Installed MCPs, Plugins, and Skills hub.
#[derive(Debug, Clone)]
pub struct ExtensionsViewState {
    pub tab: ExtensionsTab,
    pub filter: String,
    pub cursor: usize,
    pub online_market_results: Vec<McpMarketplaceEntry>,
    pub loading_label: Option<String>,
    pub notice: Option<String>,
    pub modal: Option<ExtensionsModal>,
}

impl ExtensionsViewState {
    pub fn open(tab: ExtensionsTab) -> Self {
        Self {
            tab,
            filter: String::new(),
            cursor: 0,
            online_market_results: Vec::new(),
            loading_label: None,
            notice: None,
            modal: None,
        }
    }

    pub fn switch_tab(&mut self, tab: ExtensionsTab) {
        self.tab = tab;
        self.filter.clear();
        self.cursor = 0;
        self.loading_label = None;
        self.notice = None;
    }

    fn combined_market(&self, mgr: &ExtensionManager) -> Vec<McpMarketplaceEntry> {
        let mut all = mgr.featured_marketplace();
        for online in &self.online_market_results {
            if !all.iter().any(|x| x.id == online.id) {
                all.push(online.clone());
            }
        }
        let q = self.filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|e| {
                e.id.to_ascii_lowercase().contains(&q)
                    || e.name.to_ascii_lowercase().contains(&q)
                    || e.shelf.to_ascii_lowercase().contains(&q)
                    || e.description.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    fn filtered_installed_mcps(&self, mgr: &ExtensionManager) -> Vec<McpServerConfig> {
        let all = mgr.effective_mcp_servers();
        let q = self.filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|m| {
                m.id.to_ascii_lowercase().contains(&q)
                    || m.name.to_ascii_lowercase().contains(&q)
                    || m.description.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    fn combined_plugins(&self, mgr: &ExtensionManager) -> Vec<PluginRow> {
        let mut items = Vec::new();
        for p in &mgr.plugins {
            let oauth_resource_url =
                plugin_oauth_resource_url(&p.manifest.mcp_servers, p.manifest.oauth.as_ref());
            items.push(PluginRow {
                id: p.manifest.id.clone(),
                name: p.manifest.name.clone(),
                category: p.manifest.category.clone(),
                description: p.manifest.description.clone(),
                installed: true,
                enabled: p.enabled,
                mcp_count: p.manifest.mcp_servers.len(),
                skill_count: p.manifest.skills.len(),
                oauth: p.manifest.oauth.clone(),
                oauth_resource_url,
            });
        }
        for cat in mgr.plugin_catalog() {
            if !items.iter().any(|x| x.id == cat.id) {
                let oauth_resource_url =
                    plugin_oauth_resource_url(&cat.mcp_servers, cat.oauth.as_ref());
                items.push(PluginRow {
                    id: cat.id,
                    name: cat.name,
                    category: cat.category,
                    description: cat.description,
                    installed: false,
                    enabled: false,
                    mcp_count: cat.mcp_servers.len(),
                    skill_count: cat.skills.len(),
                    oauth: cat.oauth,
                    oauth_resource_url,
                });
            }
        }
        let q = self.filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return items;
        }
        items
            .into_iter()
            .filter(|x| {
                x.id.to_ascii_lowercase().contains(&q)
                    || x.name.to_ascii_lowercase().contains(&q)
                    || x.category.to_ascii_lowercase().contains(&q)
                    || x.description.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    fn combined_skills(&self, mgr: &ExtensionManager) -> Vec<SkillRow> {
        let mut items = Vec::new();
        for s in &mgr.skills {
            items.push(SkillRow {
                id: s.id.clone(),
                name: s.name.clone(),
                origin_label: s.origin.label(),
                description: s.description.clone(),
                installed: true,
                enabled: s.enabled,
                instructions: s.instructions.clone(),
                oauth: s.oauth.clone(),
            });
        }
        for (slug, desc, body) in starter_skill_templates() {
            if !items.iter().any(|x| x.id == slug) {
                items.push(SkillRow {
                    id: slug.to_string(),
                    name: slug.to_string(),
                    origin_label: "template".to_string(),
                    description: desc.to_string(),
                    installed: false,
                    enabled: false,
                    instructions: body.to_string(),
                    oauth: None,
                });
            }
        }
        let q = self.filter.trim().to_ascii_lowercase();
        if q.is_empty() {
            return items;
        }
        items
            .into_iter()
            .filter(|x| {
                x.id.to_ascii_lowercase().contains(&q)
                    || x.name.to_ascii_lowercase().contains(&q)
                    || x.origin_label.to_ascii_lowercase().contains(&q)
                    || x.description.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    fn current_list_len(&self, mgr: &ExtensionManager) -> usize {
        match self.tab {
            ExtensionsTab::McpMarket => self.combined_market(mgr).len(),
            ExtensionsTab::McpInstalled => self.filtered_installed_mcps(mgr).len(),
            ExtensionsTab::Plugins => self.combined_plugins(mgr).len(),
            ExtensionsTab::Skills => self.combined_skills(mgr).len(),
        }
    }

    pub fn handle_paste(&mut self, text: &str) {
        let single_line: String = text
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
            .collect();
        if let Some(modal) = &mut self.modal {
            match modal {
                ExtensionsModal::EnvSecretPrompt { current_input, .. } => {
                    current_input.push_str(&single_line);
                }
                ExtensionsModal::NewCustomMcp {
                    field_idx,
                    name,
                    target,
                    env_var,
                    env_val,
                    ..
                } => match *field_idx {
                    0 => name.push_str(&single_line),
                    1 => {}
                    2 => target.push_str(&single_line),
                    3 => env_var.push_str(&single_line),
                    _ => env_val.push_str(&single_line),
                },
                ExtensionsModal::NewSkill {
                    field_idx,
                    slug,
                    description,
                    instructions,
                } => match *field_idx {
                    0 => slug.push_str(&single_line),
                    1 => description.push_str(&single_line),
                    _ => {
                        let normalized = text
                            .replace("\r\n", "\n")
                            .replace('\r', "\n")
                            .replace('\0', "");
                        instructions.push_str(&normalized);
                    }
                },
            }
            return;
        }
        if self.loading_label.is_none() && !single_line.is_empty() {
            self.filter.push_str(&single_line);
            self.cursor = 0;
        }
    }

    pub fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        mgr: &mut ExtensionManager,
    ) -> ExtensionsAction {
        if self.modal.is_some() {
            return self.handle_modal_key(code, modifiers, mgr);
        }
        if self.loading_label.is_some() {
            return if code == KeyCode::Esc {
                self.loading_label = None;
                ExtensionsAction::Close
            } else {
                ExtensionsAction::None
            };
        }

        if code == KeyCode::Esc {
            if !self.filter.is_empty() {
                self.filter.clear();
                self.cursor = 0;
                return ExtensionsAction::None;
            }
            return ExtensionsAction::Close;
        }

        if modifiers.contains(KeyModifiers::CONTROL) {
            match code {
                KeyCode::Char('u') => {
                    self.filter.clear();
                    self.cursor = 0;
                    return ExtensionsAction::None;
                }
                KeyCode::Char('l') => {
                    if let Some((label, oauth, resource_url)) = self.selected_oauth_target(mgr) {
                        self.loading_label = Some(format!(
                            "Menunggu login OAuth '{}' di browser (127.0.0.1 callback)...",
                            label
                        ));
                        return ExtensionsAction::StartOAuthLogin {
                            label,
                            oauth,
                            resource_url,
                            install_mcp: None,
                            install_plugin_id: None,
                        };
                    }
                    self.notice = Some("Item terpilih tidak menggunakan OAuth.".into());
                    return ExtensionsAction::None;
                }
                KeyCode::Char('x') => {
                    if let Some((label, oauth, _)) = self.selected_oauth_target(mgr) {
                        return ExtensionsAction::DisconnectOAuth {
                            provider_id: oauth.provider_id,
                            label,
                        };
                    }
                    self.notice = Some("Item terpilih tidak menggunakan OAuth.".into());
                    return ExtensionsAction::None;
                }
                KeyCode::Char('o') if self.tab == ExtensionsTab::McpMarket => {
                    let query = self.filter.trim().to_string();
                    self.loading_label = Some(format!(
                        "Mencari di Official MCP Registry (query: '{}')...",
                        if query.is_empty() { "populer" } else { &query }
                    ));
                    return ExtensionsAction::SearchOnlineRegistry { query };
                }
                KeyCode::Char('t') if self.tab == ExtensionsTab::McpInstalled => {
                    let list = self.filtered_installed_mcps(mgr);
                    if let Some(srv) = list.get(self.cursor).cloned() {
                        self.loading_label = Some(format!(
                            "Menguji koneksi & membaca tools/list dari '{}'...",
                            srv.name
                        ));
                        return ExtensionsAction::ProbeMcpServer { server: srv };
                    }
                    return ExtensionsAction::None;
                }
                KeyCode::Char('n') if self.tab == ExtensionsTab::McpInstalled => {
                    self.modal = Some(ExtensionsModal::NewCustomMcp {
                        field_idx: 0,
                        name: String::new(),
                        transport_kind: "http".into(),
                        target: String::new(),
                        env_var: String::new(),
                        env_val: String::new(),
                    });
                    return ExtensionsAction::None;
                }
                KeyCode::Char('n') if self.tab == ExtensionsTab::Skills => {
                    self.modal = Some(ExtensionsModal::NewSkill {
                        field_idx: 0,
                        slug: String::new(),
                        description: String::new(),
                        instructions: String::new(),
                    });
                    return ExtensionsAction::None;
                }
                KeyCode::Char('d') if self.tab == ExtensionsTab::McpInstalled => {
                    let list = self.filtered_installed_mcps(mgr);
                    if let Some(srv) = list.get(self.cursor) {
                        if mgr.remove_mcp(&srv.id) {
                            let msg = format!("MCP '{}' dihapus.", srv.name);
                            self.notice = Some(msg.clone());
                            self.cursor = self.cursor.saturating_sub(1);
                            return ExtensionsAction::SyncPreamble(msg);
                        } else {
                            self.notice = Some(
                                "Server ini berasal dari Plugin aktif — nonaktifkan lewat tab Plugins."
                                    .into(),
                            );
                        }
                    }
                    return ExtensionsAction::None;
                }
                KeyCode::Char('d') if self.tab == ExtensionsTab::Plugins => {
                    let list = self.combined_plugins(mgr);
                    if let Some(item) = list.get(self.cursor) {
                        if item.installed {
                            if let Ok(()) = mgr.uninstall_plugin(&item.id) {
                                let new_len = self.combined_plugins(mgr).len();
                                if self.cursor >= new_len {
                                    self.cursor = new_len.saturating_sub(1);
                                }
                                let msg = format!("Plugin '{}' dihapus.", item.name);
                                self.notice = Some(msg.clone());
                                return ExtensionsAction::SyncPreamble(msg);
                            }
                        }
                    }
                    return ExtensionsAction::None;
                }
                _ => {}
            }
        }

        // Tab switching
        match code {
            KeyCode::Tab | KeyCode::Right => {
                self.switch_tab(self.tab.next());
                return ExtensionsAction::None;
            }
            KeyCode::BackTab | KeyCode::Left => {
                self.switch_tab(self.tab.prev());
                return ExtensionsAction::None;
            }
            KeyCode::Char('1') if self.filter.is_empty() => {
                self.switch_tab(ExtensionsTab::McpMarket);
                return ExtensionsAction::None;
            }
            KeyCode::Char('2') if self.filter.is_empty() => {
                self.switch_tab(ExtensionsTab::McpInstalled);
                return ExtensionsAction::None;
            }
            KeyCode::Char('3') if self.filter.is_empty() => {
                self.switch_tab(ExtensionsTab::Plugins);
                return ExtensionsAction::None;
            }
            KeyCode::Char('4') if self.filter.is_empty() => {
                self.switch_tab(ExtensionsTab::Skills);
                return ExtensionsAction::None;
            }
            _ => {}
        }

        let len = self.current_list_len(mgr);
        match code {
            KeyCode::Up => {
                self.cursor = self.cursor.saturating_sub(1);
            }
            KeyCode::Down => {
                if self.cursor + 1 < len {
                    self.cursor += 1;
                }
            }
            KeyCode::Backspace => {
                self.filter.pop();
                self.cursor = 0;
            }
            KeyCode::Char(' ') if self.filter.is_empty() => {
                return self.handle_primary_toggle(mgr, false)
            }
            KeyCode::Enter => return self.handle_primary_toggle(mgr, true),
            KeyCode::Char(c)
                if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.filter.push(c);
                self.cursor = 0;
            }
            _ => {}
        }
        ExtensionsAction::None
    }

    fn handle_primary_toggle(
        &mut self,
        mgr: &mut ExtensionManager,
        is_enter: bool,
    ) -> ExtensionsAction {
        match self.tab {
            ExtensionsTab::McpMarket => {
                let list = self.combined_market(mgr);
                let Some(entry) = list.get(self.cursor).cloned() else {
                    return ExtensionsAction::None;
                };
                if !is_enter && mgr.is_mcp_installed(&entry.id) {
                    if let Some(enabled) = mgr.toggle_mcp(&entry.id) {
                        let msg = format!(
                            "MCP '{}' {}.",
                            entry.name,
                            if enabled {
                                "diaktifkan"
                            } else {
                                "dinonaktifkan"
                            }
                        );
                        self.notice = Some(msg.clone());
                        return ExtensionsAction::SyncPreamble(msg);
                    }
                    return ExtensionsAction::None;
                }
                let oauth_connected = entry
                    .oauth
                    .as_ref()
                    .is_some_and(|o| mgr.is_oauth_connected(&o.provider_id));
                if let Some(oauth) = entry.oauth.clone() {
                    if !oauth_connected {
                        let has_env = !entry.required_env.is_empty()
                            && entry
                                .required_env
                                .iter()
                                .all(|v| crate::extensions::resolve_secret_env(v).is_some());
                        if !has_env {
                            let resource_url = match &entry.transport {
                                McpTransport::Http { url } => Some(url.clone()),
                                _ => None,
                            };
                            self.loading_label = Some(format!(
                                "Menunggu login OAuth '{}' di browser...",
                                entry.name
                            ));
                            return ExtensionsAction::StartOAuthLogin {
                                label: entry.name.clone(),
                                oauth,
                                resource_url,
                                install_mcp: Some(Box::new(entry)),
                                install_plugin_id: None,
                            };
                        }
                    }
                }
                let missing: Vec<String> = if oauth_connected {
                    Vec::new()
                } else {
                    entry
                        .required_env
                        .iter()
                        .filter(|var| crate::extensions::resolve_secret_env(var).is_none())
                        .cloned()
                        .collect()
                };
                if !missing.is_empty() {
                    self.modal = Some(ExtensionsModal::EnvSecretPrompt {
                        entry: Box::new(entry),
                        missing_vars: missing,
                        idx: 0,
                        collected: Vec::new(),
                        current_input: String::new(),
                    });
                    return ExtensionsAction::None;
                }
                let srv = mgr.install_mcp_from_market(&entry, &[]).clone();
                let msg = format!(
                    "MCP '{}' terpasang & aktif. Memindai daftar tool...",
                    entry.name
                );
                self.notice = Some(msg);
                ExtensionsAction::ProbeMcpServer { server: srv }
            }
            ExtensionsTab::McpInstalled => {
                let list = self.filtered_installed_mcps(mgr);
                let Some(srv) = list.get(self.cursor).cloned() else {
                    return ExtensionsAction::None;
                };
                if let Some(enabled) = mgr.toggle_mcp(&srv.id) {
                    let msg = format!(
                        "MCP '{}' {}.",
                        srv.name,
                        if enabled {
                            "diaktifkan"
                        } else {
                            "dinonaktifkan"
                        }
                    );
                    self.notice = Some(msg.clone());
                    return ExtensionsAction::SyncPreamble(msg);
                }
                self.notice = Some(
                    "MCP ini dikelola oleh Plugin — ubah statusnya melalui tab Plugins.".into(),
                );
                ExtensionsAction::None
            }
            ExtensionsTab::Plugins => {
                let list = self.combined_plugins(mgr);
                let Some(item) = list.get(self.cursor) else {
                    return ExtensionsAction::None;
                };
                if !item.installed {
                    if let Some(oauth) = item.oauth.clone() {
                        if !mgr.is_oauth_connected(&oauth.provider_id) {
                            let label = item.name.clone();
                            let plugin_id = item.id.clone();
                            let resource_url = if oauth.authorize_url.is_none() {
                                item.oauth_resource_url.clone()
                            } else {
                                None
                            };
                            self.loading_label =
                                Some(format!("Menunggu login OAuth '{}' di browser...", label));
                            return ExtensionsAction::StartOAuthLogin {
                                label,
                                oauth,
                                resource_url,
                                install_mcp: None,
                                install_plugin_id: Some(plugin_id),
                            };
                        }
                    }
                    match mgr.install_catalog_plugin(&item.id) {
                        Ok(()) => {
                            let msg = format!(
                                "Plugin '{}' terpasang & diaktifkan ({} MCP, {} Skill).",
                                item.name, item.mcp_count, item.skill_count
                            );
                            self.notice = Some(msg.clone());
                            return ExtensionsAction::SyncPreamble(msg);
                        }
                        Err(e) => {
                            self.notice = Some(format!("Gagal install plugin: {e}"));
                            return ExtensionsAction::None;
                        }
                    }
                }
                if let Some(now) = mgr.toggle_plugin(&item.id) {
                    let msg = format!(
                        "Plugin '{}' {}.",
                        item.name,
                        if now { "diaktifkan" } else { "dinonaktifkan" }
                    );
                    self.notice = Some(msg.clone());
                    return ExtensionsAction::SyncPreamble(msg);
                }
                ExtensionsAction::None
            }
            ExtensionsTab::Skills => {
                let list = self.combined_skills(mgr);
                let Some(item) = list.get(self.cursor) else {
                    return ExtensionsAction::None;
                };
                if !item.installed {
                    match mgr.install_starter_skill(&item.id) {
                        Ok(true) => {
                            let msg = format!(
                                "Starter skill '{}' terpasang ke ~/.harness/skills/ & aktif.",
                                item.name
                            );
                            self.notice = Some(msg.clone());
                            return ExtensionsAction::SyncPreamble(msg);
                        }
                        Ok(false) => return ExtensionsAction::None,
                        Err(e) => {
                            self.notice = Some(format!("Gagal memasang skill: {e}"));
                            return ExtensionsAction::None;
                        }
                    }
                }
                if let Some(now) = mgr.toggle_skill(&item.id) {
                    let msg = format!(
                        "Skill '{}' {}.",
                        item.name,
                        if now {
                            "aktif di sesi"
                        } else {
                            "dinonaktifkan"
                        }
                    );
                    self.notice = Some(msg.clone());
                    return ExtensionsAction::SyncPreamble(msg);
                }
                self.notice = Some(format!(
                    "Skill '{}' dikelola oleh plugin — ubah statusnya lewat tab Plugins.",
                    item.name
                ));
                ExtensionsAction::None
            }
        }
    }

    fn selected_oauth_target(
        &self,
        mgr: &ExtensionManager,
    ) -> Option<(String, OAuthConfig, Option<String>)> {
        match self.tab {
            ExtensionsTab::McpMarket => {
                let e = self.combined_market(mgr).get(self.cursor).cloned()?;
                let oauth = e.oauth?;
                let res_url = match e.transport {
                    McpTransport::Http { url } => Some(url),
                    _ => None,
                };
                Some((e.name, oauth, res_url))
            }
            ExtensionsTab::McpInstalled => {
                let m = self
                    .filtered_installed_mcps(mgr)
                    .get(self.cursor)
                    .cloned()?;
                let oauth = m.oauth?;
                let res_url = match m.transport {
                    McpTransport::Http { url } => Some(url),
                    _ => None,
                };
                Some((m.name, oauth, res_url))
            }
            ExtensionsTab::Plugins => {
                let plugins = self.combined_plugins(mgr);
                let p = plugins.get(self.cursor)?;
                let oauth = p.oauth.clone()?;
                let res_url = if oauth.authorize_url.is_none() {
                    p.oauth_resource_url.clone()
                } else {
                    None
                };
                Some((p.name.clone(), oauth, res_url))
            }
            ExtensionsTab::Skills => {
                let skills = self.combined_skills(mgr);
                let s = skills.get(self.cursor)?;
                let oauth = s.oauth.clone()?;
                Some((s.name.clone(), oauth, None))
            }
        }
    }

    fn handle_modal_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        mgr: &mut ExtensionManager,
    ) -> ExtensionsAction {
        if code == KeyCode::Esc {
            self.modal = None;
            return ExtensionsAction::None;
        }
        let Some(mut modal) = self.modal.take() else {
            return ExtensionsAction::None;
        };

        match &mut modal {
            ExtensionsModal::EnvSecretPrompt {
                entry,
                missing_vars,
                idx,
                collected,
                current_input,
            } => match code {
                KeyCode::Backspace => {
                    current_input.pop();
                    self.modal = Some(modal);
                }
                KeyCode::Enter => {
                    let var_name = missing_vars[*idx].clone();
                    let val = current_input.trim().to_string();
                    if !val.is_empty() {
                        collected.push((var_name, val));
                    }
                    current_input.clear();
                    *idx += 1;
                    if *idx >= missing_vars.len() {
                        let installed_name = entry.name.clone();
                        let srv = mgr.install_mcp_from_market(entry, collected).clone();
                        let msg = format!(
                            "MCP '{}' terpasang (kredensial disimpan di ~/.harness/.env). Memindai tool...",
                            installed_name
                        );
                        self.notice = Some(msg);
                        return ExtensionsAction::ProbeMcpServer { server: srv };
                    }
                    self.modal = Some(modal);
                }
                KeyCode::Char(c)
                    if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    current_input.push(c);
                    self.modal = Some(modal);
                }
                _ => {
                    self.modal = Some(modal);
                }
            },
            ExtensionsModal::NewCustomMcp {
                field_idx,
                name,
                transport_kind,
                target,
                env_var,
                env_val,
            } => match code {
                KeyCode::Tab | KeyCode::Down => {
                    *field_idx = (*field_idx + 1) % 5;
                    self.modal = Some(modal);
                }
                KeyCode::BackTab | KeyCode::Up => {
                    *field_idx = if *field_idx == 0 { 4 } else { *field_idx - 1 };
                    self.modal = Some(modal);
                }
                KeyCode::Backspace => {
                    match *field_idx {
                        0 => {
                            name.pop();
                        }
                        1 => {
                            *transport_kind = if transport_kind == "http" {
                                "stdio".into()
                            } else {
                                "http".into()
                            };
                        }
                        2 => {
                            target.pop();
                        }
                        3 => {
                            env_var.pop();
                        }
                        _ => {
                            env_val.pop();
                        }
                    }
                    self.modal = Some(modal);
                }
                KeyCode::Enter => {
                    if *field_idx < 4 {
                        *field_idx += 1;
                        self.modal = Some(modal);
                        return ExtensionsAction::None;
                    }
                    // Prefix with `custom-` so a user-named server ("GitHub", etc.) can never
                    // collide with or shadow a curated catalog id.
                    let slug = sanitize_skill_slug(name);
                    let id = if slug.is_empty() {
                        String::new()
                    } else {
                        format!("custom-{slug}")
                    };
                    if id.is_empty() || target.trim().is_empty() {
                        self.notice = Some("Nama dan URL/Command MCP wajib diisi.".into());
                        self.modal = Some(modal);
                        return ExtensionsAction::None;
                    }
                    let transport = if transport_kind == "http" {
                        let url = target.trim().to_string();
                        if !crate::extensions::mcp::is_safe_bearer_url(&url) {
                            self.notice = Some(
                                "URL MCP HTTP harus https:// (http:// hanya diizinkan untuk localhost/127.0.0.1)."
                                    .into(),
                            );
                            self.modal = Some(modal);
                            return ExtensionsAction::None;
                        }
                        McpTransport::Http { url }
                    } else {
                        let mut parts = target.split_whitespace();
                        let cmd = parts.next().unwrap_or("").to_string();
                        let args: Vec<String> = parts.map(str::to_string).collect();
                        McpTransport::Stdio { command: cmd, args }
                    };
                    let mut req_env = Vec::new();
                    let mut secret_pairs = Vec::new();
                    if !env_var.trim().is_empty() {
                        req_env.push(env_var.trim().to_string());
                        if !env_val.trim().is_empty() {
                            secret_pairs
                                .push((env_var.trim().to_string(), env_val.trim().to_string()));
                        }
                    }
                    let display_name = name.trim().to_string();
                    mgr.add_custom_mcp(
                        McpServerConfig {
                            id,
                            name: display_name.clone(),
                            description: "Server MCP kustom pengguna.".into(),
                            category: "Custom".into(),
                            transport,
                            required_env: req_env,
                            oauth: None,
                            enabled: true,
                            discovered_tools: vec![],
                        },
                        &secret_pairs,
                    );
                    let msg = format!("MCP kustom '{}' ditambahkan & aktif.", display_name);
                    self.notice = Some(msg.clone());
                    return ExtensionsAction::SyncPreamble(msg);
                }
                KeyCode::Char(' ') if *field_idx == 1 => {
                    *transport_kind = if transport_kind == "http" {
                        "stdio".into()
                    } else {
                        "http".into()
                    };
                    self.modal = Some(modal);
                }
                KeyCode::Char(c)
                    if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    match *field_idx {
                        0 => name.push(c),
                        1 => {
                            if c == 'h' || c == 'H' {
                                *transport_kind = "http".into();
                            } else if c == 's' || c == 'S' {
                                *transport_kind = "stdio".into();
                            }
                        }
                        2 => target.push(c),
                        3 => env_var.push(c),
                        _ => env_val.push(c),
                    }
                    self.modal = Some(modal);
                }
                _ => {
                    self.modal = Some(modal);
                }
            },
            ExtensionsModal::NewSkill {
                field_idx,
                slug,
                description,
                instructions,
            } => match code {
                KeyCode::Tab | KeyCode::Down => {
                    *field_idx = (*field_idx + 1) % 3;
                    self.modal = Some(modal);
                }
                KeyCode::BackTab | KeyCode::Up => {
                    *field_idx = if *field_idx == 0 { 2 } else { *field_idx - 1 };
                    self.modal = Some(modal);
                }
                KeyCode::Backspace => {
                    match *field_idx {
                        0 => {
                            slug.pop();
                        }
                        1 => {
                            description.pop();
                        }
                        _ => {
                            instructions.pop();
                        }
                    }
                    self.modal = Some(modal);
                }
                KeyCode::Enter => {
                    if *field_idx < 2 {
                        *field_idx += 1;
                        self.modal = Some(modal);
                        return ExtensionsAction::None;
                    }
                    if slug.trim().is_empty() || instructions.trim().is_empty() {
                        self.notice = Some("Slug dan instruksi skill wajib diisi.".into());
                        self.modal = Some(modal);
                        return ExtensionsAction::None;
                    }
                    match mgr.create_skill(slug, description, instructions) {
                        Ok(()) => {
                            let msg = format!(
                                "Skill '{}' dibuat di ~/.harness/skills/ & aktif.",
                                slug.trim()
                            );
                            self.notice = Some(msg.clone());
                            return ExtensionsAction::SyncPreamble(msg);
                        }
                        Err(e) => {
                            self.notice = Some(format!("Gagal membuat skill: {e}"));
                            self.modal = Some(modal);
                        }
                    }
                }
                KeyCode::Char(c)
                    if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    match *field_idx {
                        0 => slug.push(c),
                        1 => description.push(c),
                        _ => instructions.push(c),
                    }
                    self.modal = Some(modal);
                }
                _ => {
                    self.modal = Some(modal);
                }
            },
        }
        ExtensionsAction::None
    }
}

pub fn render_extensions_panel(
    frame: &mut Frame,
    area: Rect,
    state: &ExtensionsViewState,
    mgr: &ExtensionManager,
    tick: usize,
) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(area);

    // Top tab bar
    let (mcp_cnt, plug_cnt, skill_cnt) = mgr.active_counts();
    let market_cnt = state.combined_market(mgr).len();
    let tab_span = |tab: ExtensionsTab, label: String| {
        if state.tab == tab {
            Span::styled(
                format!(" {label} "),
                Style::default()
                    .fg(Color::Black)
                    .bg(TERRACOTTA)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(format!(" {label} "), Style::default().fg(SLATE_LIGHT))
        }
    };
    let tabs_line = Line::from(vec![
        tab_span(
            ExtensionsTab::McpMarket,
            format!("[1] MCP Market ({market_cnt})"),
        ),
        Span::raw("  "),
        tab_span(
            ExtensionsTab::McpInstalled,
            format!("[2] MCP Aktif ({mcp_cnt})"),
        ),
        Span::raw("  "),
        tab_span(ExtensionsTab::Plugins, format!("[3] Plugins ({plug_cnt})")),
        Span::raw("  "),
        tab_span(ExtensionsTab::Skills, format!("[4] Skills ({skill_cnt})")),
    ]);
    let tab_bar = Paragraph::new(tabs_line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(SLATE_BASE))
            .title("Ekstensi Harness (←/→ atau Tab ganti tab · Esc kembali)"),
    );
    frame.render_widget(tab_bar, rows[0]);

    if let Some(modal) = &state.modal {
        render_modal(frame, rows[1], modal, state.notice.as_deref());
        return;
    }

    if let Some(loading) = &state.loading_label {
        let spin = SPINNER_FRAMES[tick % SPINNER_FRAMES.len()];
        let p = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                format!("  {spin} {loading}"),
                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
            )),
        ])
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(TERRACOTTA)),
        );
        frame.render_widget(p, rows[1]);
        return;
    }

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(54), Constraint::Percentage(46)])
        .split(rows[1]);

    let visible_rows = cols[0].height.saturating_sub(2) as usize;
    let start = if visible_rows == 0 || state.cursor < visible_rows {
        0
    } else {
        state.cursor + 1 - visible_rows
    };

    match state.tab {
        ExtensionsTab::McpMarket => {
            let list = state.combined_market(mgr);
            let items: Vec<ListItem> = list
                .iter()
                .enumerate()
                .skip(start)
                .take(visible_rows.max(1))
                .map(|(idx, e)| {
                    let prefix = if idx == state.cursor { "▸ " } else { "  " };
                    let installed = mgr.is_mcp_installed(&e.id);
                    let badge = if installed {
                        "[TERPASANG]"
                    } else {
                        "[PASANG]   "
                    };
                    let bcolor = if installed { Color::Green } else { TERRACOTTA };
                    let oauth_tag = match &e.oauth {
                        Some(o) if mgr.is_oauth_connected(&o.provider_id) => " [OAuth ✓]",
                        Some(_) => " [OAuth]",
                        None => "",
                    };
                    let nstyle = if idx == state.cursor {
                        Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{prefix}{badge} "), Style::default().fg(bcolor)),
                        Span::styled(format!("{:<20}", e.name), nstyle),
                        Span::styled(
                            format!(" · {}{}", e.shelf, oauth_tag),
                            Style::default().fg(SLATE_BASE),
                        ),
                    ]))
                })
                .collect();
            let title = if state.filter.is_empty() {
                "MCP Marketplace (ketik cari · Ctrl+O cari Online Registry)".to_string()
            } else {
                format!(
                    "MCP Marketplace · filter: '{}' (Ctrl+O cari Online)",
                    state.filter
                )
            };
            frame.render_widget(
                List::new(items).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(TERRACOTTA))
                        .title(title),
                ),
                cols[0],
            );

            let detail = match list.get(state.cursor) {
                Some(e) => {
                    let mut lines = vec![
                        Line::from(vec![
                            Span::styled("Nama      : ", Style::default().fg(SLATE_BASE)),
                            Span::styled(
                                e.name.clone(),
                                Style::default()
                                    .fg(Color::White)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                if e.official { "  ★ Official" } else { "  Community" },
                                Style::default().fg(FLAME_GOLD),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("Rak/Shelf : ", Style::default().fg(SLATE_BASE)),
                            Span::styled(e.shelf.clone(), Style::default().fg(TERRACOTTA)),
                        ]),
                        Line::from(vec![
                            Span::styled("Transport : ", Style::default().fg(SLATE_BASE)),
                            Span::raw(e.transport.summary()),
                        ]),
                        Line::from(""),
                        Line::from(Span::raw(e.description.clone())),
                        Line::from(""),
                    ];
                    if let Some(o) = &e.oauth {
                        let connected = mgr.is_oauth_connected(&o.provider_id);
                        lines.push(Line::from(Span::styled(
                            if connected {
                                format!("OAuth     : Terhubung ({}) — Ctrl+L login ulang · Ctrl+X putuskan", o.provider_id)
                            } else {
                                format!("OAuth     : Belum terhubung ({}) — Enter / Ctrl+L untuk login browser", o.provider_id)
                            },
                            Style::default().fg(if connected { Color::Green } else { FLAME_GOLD }),
                        )));
                    }
                    if e.required_env.is_empty() {
                        lines.push(Line::from(Span::styled(
                            "Kredensial: Tidak membutuhkan API key.",
                            Style::default().fg(Color::Green),
                        )));
                    } else {
                        lines.push(Line::from(Span::styled(
                            "Env yang dibutuhkan (tersimpan di ~/.harness/.env):",
                            Style::default().fg(SLATE_LIGHT),
                        )));
                        for var in &e.required_env {
                            let ok = crate::extensions::resolve_secret_env(var).is_some();
                            lines.push(Line::from(Span::styled(
                                format!(
                                    "  • {var} [{}]",
                                    if ok { "OK" } else { "BELUM DIATUR" }
                                ),
                                Style::default().fg(if ok { Color::Green } else { FLAME_GOLD }),
                            )));
                        }
                    }
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        "Enter pasang MCP · Ctrl+O cari Official MCP Registry · Esc tutup",
                        Style::default().fg(SLATE_BASE),
                    )));
                    lines
                }
                None => vec![Line::from(
                    "Tidak ada hasil lokal. Tekan Ctrl+O untuk mencari di Official MCP Registry online.",
                )],
            };
            render_detail_box(frame, cols[1], "Detail Server MCP", detail, &state.notice);
        }
        ExtensionsTab::McpInstalled => {
            let list = state.filtered_installed_mcps(mgr);
            let items: Vec<ListItem> = list
                .iter()
                .enumerate()
                .skip(start)
                .take(visible_rows.max(1))
                .map(|(idx, m)| {
                    let prefix = if idx == state.cursor { "▸ " } else { "  " };
                    let tag = if m.enabled { "[AKTIF]" } else { "[OFF]  " };
                    let color = if m.enabled { Color::Green } else { SLATE_BASE };
                    let nstyle = if idx == state.cursor {
                        Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{prefix}{tag} "), Style::default().fg(color)),
                        Span::styled(format!("{:<22}", m.name), nstyle),
                        Span::styled(
                            format!(" ({} tools)", m.discovered_tools.len()),
                            Style::default().fg(SLATE_BASE),
                        ),
                    ]))
                })
                .collect();
            frame.render_widget(
                List::new(items).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(TERRACOTTA))
                        .title("MCP Terpasang (Space toggle · Ctrl+T probe tools · Ctrl+N tambah)"),
                ),
                cols[0],
            );

            let detail = match list.get(state.cursor) {
                Some(m) => {
                    let mut lines = vec![
                        Line::from(vec![
                            Span::styled("ID        : ", Style::default().fg(SLATE_BASE)),
                            Span::styled(
                                m.id.clone(),
                                Style::default()
                                    .fg(Color::White)
                                    .add_modifier(Modifier::BOLD),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("Transport : ", Style::default().fg(SLATE_BASE)),
                            Span::raw(m.transport.summary()),
                        ]),
                        Line::from(""),
                        Line::from(Span::raw(m.description.clone())),
                        Line::from(""),
                        Line::from(Span::styled(
                            format!("Tools Terdeteksi ({}):", m.discovered_tools.len()),
                            Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                        )),
                    ];
                    if m.discovered_tools.is_empty() {
                        lines.push(Line::from(Span::styled(
                            "  (Belum diuji — tekan Ctrl+T untuk probe JSON-RPC tools/list)",
                            Style::default().fg(SLATE_BASE),
                        )));
                    } else {
                        for t in m.discovered_tools.iter().take(10) {
                            lines.push(Line::from(Span::styled(
                                format!(
                                    "  • {} — {}",
                                    t.name,
                                    t.description.as_deref().unwrap_or("")
                                ),
                                Style::default().fg(Color::Green),
                            )));
                        }
                    }
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        "Space aktif/off · Ctrl+T probe tools · Ctrl+N kustom · Ctrl+D hapus",
                        Style::default().fg(SLATE_BASE),
                    )));
                    lines
                }
                None => vec![Line::from(
                    "Belum ada MCP terpasang. Pindah ke tab [1] MCP Market atau tekan Ctrl+N.",
                )],
            };
            render_detail_box(frame, cols[1], "Detail & Tools MCP", detail, &state.notice);
        }
        ExtensionsTab::Plugins => {
            let list = state.combined_plugins(mgr);
            let items: Vec<ListItem> = list
                .iter()
                .enumerate()
                .skip(start)
                .take(visible_rows.max(1))
                .map(|(idx, p)| {
                    let prefix = if idx == state.cursor { "▸ " } else { "  " };
                    let (tag, color) = if p.installed && p.enabled {
                        ("[AKTIF]  ", Color::Green)
                    } else if p.installed {
                        ("[OFF]    ", SLATE_BASE)
                    } else {
                        ("[KATALOG]", TERRACOTTA)
                    };
                    let oauth_tag = match &p.oauth {
                        Some(o) if mgr.is_oauth_connected(&o.provider_id) => " [OAuth ✓]",
                        Some(_) => " [OAuth]",
                        None => "",
                    };
                    let nstyle = if idx == state.cursor {
                        Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{prefix}{tag} "), Style::default().fg(color)),
                        Span::styled(format!("{:<22}", p.name), nstyle),
                        Span::styled(
                            format!(
                                " ({} MCP · {} Skill){}",
                                p.mcp_count, p.skill_count, oauth_tag
                            ),
                            Style::default().fg(SLATE_BASE),
                        ),
                    ]))
                })
                .collect();
            frame.render_widget(
                List::new(items).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(TERRACOTTA))
                        .title("Plugins (Enter pasang/toggle · Space aktif/off · Ctrl+D hapus)"),
                ),
                cols[0],
            );

            let detail = match list.get(state.cursor) {
                Some(p) => {
                    let manifest_opt = mgr
                        .plugins
                        .iter()
                        .find(|x| x.manifest.id == p.id)
                        .map(|x| x.manifest.clone())
                        .or_else(|| mgr.plugin_catalog().into_iter().find(|c| c.id == p.id));
                    let mut lines = vec![
                        Line::from(vec![
                            Span::styled("Plugin   : ", Style::default().fg(SLATE_BASE)),
                            Span::styled(
                                p.name.clone(),
                                Style::default()
                                    .fg(Color::White)
                                    .add_modifier(Modifier::BOLD),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("Kategori : ", Style::default().fg(SLATE_BASE)),
                            Span::styled(p.category.clone(), Style::default().fg(TERRACOTTA)),
                        ]),
                        Line::from(""),
                        Line::from(Span::raw(p.description.clone())),
                        Line::from(""),
                    ];
                    if let Some(m) = manifest_opt {
                        lines.push(Line::from(Span::styled(
                            format!("Bundled MCP ({}):", m.mcp_servers.len()),
                            Style::default().fg(FLAME_GOLD),
                        )));
                        for s in &m.mcp_servers {
                            lines.push(Line::from(format!(
                                "  • {} ({})",
                                s.name,
                                s.transport.summary()
                            )));
                        }
                        lines.push(Line::from(""));
                        lines.push(Line::from(Span::styled(
                            format!("Bundled Skills ({}):", m.skills.len()),
                            Style::default().fg(FLAME_GOLD),
                        )));
                        for sk in &m.skills {
                            lines.push(Line::from(format!("  • {} — {}", sk.name, sk.description)));
                        }
                    }
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        "Enter/Space pasang atau aktif/nonaktif satu paket · Ctrl+D hapus",
                        Style::default().fg(SLATE_BASE),
                    )));
                    lines
                }
                None => vec![Line::from("Tidak ada plugin cocok dengan filter.")],
            };
            render_detail_box(
                frame,
                cols[1],
                "Detail Bundle Plugin",
                detail,
                &state.notice,
            );
        }
        ExtensionsTab::Skills => {
            let list = state.combined_skills(mgr);
            let items: Vec<ListItem> = list
                .iter()
                .enumerate()
                .skip(start)
                .take(visible_rows.max(1))
                .map(|(idx, s)| {
                    let prefix = if idx == state.cursor { "▸ " } else { "  " };
                    let (tag, color) = if !s.installed {
                        ("[TEMPLATE]", TERRACOTTA)
                    } else if s.enabled {
                        ("[x]       ", Color::Green)
                    } else {
                        ("[ ]       ", SLATE_BASE)
                    };
                    let nstyle = if idx == state.cursor {
                        Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{prefix}{tag} "), Style::default().fg(color)),
                        Span::styled(format!("{:<22}", s.name), nstyle),
                        Span::styled(
                            format!(" ({})", s.origin_label),
                            Style::default().fg(SLATE_BASE),
                        ),
                    ]))
                })
                .collect();
            frame.render_widget(
                List::new(items).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(TERRACOTTA))
                        .title("Skills SKILL.md (Space aktif/off · Ctrl+N buat skill baru)"),
                ),
                cols[0],
            );

            let detail = match list.get(state.cursor) {
                Some(s) => {
                    let mut lines = vec![
                        Line::from(vec![
                            Span::styled("Skill  : ", Style::default().fg(SLATE_BASE)),
                            Span::styled(
                                s.name.clone(),
                                Style::default()
                                    .fg(Color::White)
                                    .add_modifier(Modifier::BOLD),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("Sumber : ", Style::default().fg(SLATE_BASE)),
                            Span::styled(s.origin_label.clone(), Style::default().fg(TERRACOTTA)),
                            Span::styled(
                                format!("  ·  {} karakter", s.instructions.chars().count()),
                                Style::default().fg(SLATE_BASE),
                            ),
                        ]),
                        Line::from(""),
                        Line::from(Span::styled(
                            s.description.clone(),
                            Style::default().fg(FLAME_GOLD),
                        )),
                        Line::from(""),
                        Line::from(Span::styled(
                            "Pratinjau Instruksi SKILL.md:",
                            Style::default().fg(SLATE_LIGHT),
                        )),
                    ];
                    for l in s.instructions.lines().take(10) {
                        lines.push(Line::from(Span::styled(
                            format!("  {l}"),
                            Style::default().fg(SLATE_BASE),
                        )));
                    }
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        "Space/Enter aktifkan ke konteks sesi · Ctrl+N buat skill baru · Ctrl+L OAuth",
                        Style::default().fg(SLATE_BASE),
                    )));
                    lines
                }
                None => vec![Line::from(
                    "Tidak ada skill cocok. Tekan Ctrl+N untuk membuat baru.",
                )],
            };
            render_detail_box(frame, cols[1], "Detail Skill", detail, &state.notice);
        }
    }
}

fn render_detail_box(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    mut lines: Vec<Line<'static>>,
    notice: &Option<String>,
) {
    if let Some(msg) = notice {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("▸ {msg}"),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )));
    }

    let widget = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(SLATE_BASE))
            .title(title),
    );
    frame.render_widget(widget, area);
}

fn render_modal(frame: &mut Frame, area: Rect, modal: &ExtensionsModal, notice: Option<&str>) {
    let (title, mut lines) = match modal {
        ExtensionsModal::EnvSecretPrompt {
            entry,
            missing_vars,
            idx,
            current_input,
            ..
        } => {
            let var = &missing_vars[*idx];
            let masked = "•".repeat(current_input.chars().count().min(48));
            (
                format!("Kredensial untuk MCP '{}'", entry.name),
                vec![
                    Line::from(Span::styled(
                        format!(
                            "  Server ini membutuhkan environment variable {} ({}/{}).",
                            var,
                            idx + 1,
                            missing_vars.len()
                        ),
                        Style::default().fg(SLATE_LIGHT),
                    )),
                    Line::from(Span::styled(
                        "  Nilai akan disimpan HANYA di ~/.harness/.env (tidak pernah di DB proyek/mcp.json).",
                        Style::default().fg(SLATE_BASE),
                    )),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled(format!("  ▸ {var} = "), Style::default().fg(FLAME_GOLD)),
                        Span::styled(masked, Style::default().fg(Color::Green)),
                    ]),
                    Line::from(""),
                    Line::from(Span::styled(
                        "  Enter simpan & lanjut · Kosongkan + Enter untuk lewati · Esc batal",
                        Style::default().fg(SLATE_BASE),
                    )),
                ],
            )
        }
        ExtensionsModal::NewCustomMcp {
            field_idx,
            name,
            transport_kind,
            target,
            env_var,
            env_val,
        } => {
            let f = |i: usize, lbl: &str, val: &str| {
                let m = if *field_idx == i { "▸ " } else { "  " };
                let st = if *field_idx == i {
                    Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(SLATE_LIGHT)
                };
                Line::from(vec![
                    Span::styled(format!("{m}{lbl:<16}: "), st),
                    Span::raw(val.to_string()),
                ])
            };
            let masked_env = "•".repeat(env_val.chars().count().min(40));
            (
                "Tambah Server MCP Kustom".to_string(),
                vec![
                    f(0, "Nama Server", name),
                    f(1, "Transport (Space)", transport_kind),
                    f(2, "URL / Command", target),
                    f(3, "Env Key (ops.)", env_var),
                    f(4, "Env Val (ops.)", &masked_env),
                    Line::from(""),
                    Line::from(Span::styled(
                        "  Tab/↑/↓ pindah kolom · Enter simpan di kolom terakhir · Esc batal",
                        Style::default().fg(SLATE_BASE),
                    )),
                ],
            )
        }
        ExtensionsModal::NewSkill {
            field_idx,
            slug,
            description,
            instructions,
        } => {
            let f = |i: usize, lbl: &str, val: &str| {
                let m = if *field_idx == i { "▸ " } else { "  " };
                let st = if *field_idx == i {
                    Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(SLATE_LIGHT)
                };
                Line::from(vec![
                    Span::styled(format!("{m}{lbl:<12}: "), st),
                    Span::raw(val.to_string()),
                ])
            };
            (
                "Buat Skill Baru (~/.harness/skills/<slug>/SKILL.md)".to_string(),
                vec![
                    f(0, "Slug", slug),
                    f(1, "Deskripsi", description),
                    f(2, "Instruksi", instructions),
                    Line::from(""),
                    Line::from(Span::styled(
                        "  Tab/↑/↓ pindah kolom · Enter simpan di kolom Instruksi · Esc batal",
                        Style::default().fg(SLATE_BASE),
                    )),
                ],
            )
        }
    };

    if let Some(msg) = notice {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("  {msg}"),
            Style::default().fg(Color::Yellow),
        )));
    }

    let widget = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(TERRACOTTA))
            .title(title),
    );
    frame.render_widget(widget, area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_spinner_blocks_list_mutation_keys_except_esc() {
        let dir = tempfile::tempdir().unwrap();
        let mut mgr = ExtensionManager::load_from(dir.path().to_path_buf(), None, vec![]);
        let mut state = ExtensionsViewState::open(ExtensionsTab::McpMarket);
        state.loading_label = Some("Loading...".into());
        assert!(matches!(
            state.handle_key(KeyCode::Enter, KeyModifiers::NONE, &mut mgr),
            ExtensionsAction::None
        ));
        assert!(matches!(
            state.handle_key(KeyCode::Esc, KeyModifiers::NONE, &mut mgr),
            ExtensionsAction::Close
        ));
    }

    #[test]
    fn oauth_connected_mcp_skips_required_env_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let mut mgr = ExtensionManager::load_from(dir.path().to_path_buf(), None, vec![]);
        mgr.save_oauth_token(crate::extensions::oauth::OAuthTokenRecord {
            provider_id: "github".into(),
            access_token: "gho_test_tok".into(),
            refresh_token: None,
            token_type: "Bearer".into(),
            expires_at_epoch: None,
            scopes: vec!["repo".into()],
            token_url: None,
            client_id: None,
            resource: None,
        })
        .unwrap();

        let mut state = ExtensionsViewState::open(ExtensionsTab::McpMarket);
        state.filter = "github".into();
        let action = state.handle_key(KeyCode::Enter, KeyModifiers::NONE, &mut mgr);
        assert!(state.modal.is_none());
        assert!(matches!(action, ExtensionsAction::ProbeMcpServer { .. }));
    }

    #[test]
    fn plugin_oauth_passes_bundled_http_mcp_resource_url_on_install_and_ctrl_l() {
        let dir = tempfile::tempdir().unwrap();
        let mut mgr = ExtensionManager::load_from(dir.path().to_path_buf(), None, vec![]);
        let mut state = ExtensionsViewState::open(ExtensionsTab::Plugins);
        state.filter = "nextjs-vercel-suite".into();

        let ctrl_l = state.handle_key(KeyCode::Char('l'), KeyModifiers::CONTROL, &mut mgr);
        match ctrl_l {
            ExtensionsAction::StartOAuthLogin {
                oauth,
                resource_url,
                ..
            } => {
                assert_eq!(oauth.provider_id, "vercel");
                assert_eq!(resource_url.as_deref(), Some("https://mcp.vercel.com"));
            }
            other => panic!("expected StartOAuthLogin from Ctrl+L, got {other:?}"),
        }

        state.loading_label = None;
        let install = state.handle_key(KeyCode::Enter, KeyModifiers::NONE, &mut mgr);
        match install {
            ExtensionsAction::StartOAuthLogin {
                resource_url,
                install_plugin_id,
                ..
            } => {
                assert_eq!(install_plugin_id.as_deref(), Some("nextjs-vercel-suite"));
                assert_eq!(resource_url.as_deref(), Some("https://mcp.vercel.com"));
            }
            other => panic!("expected StartOAuthLogin from install, got {other:?}"),
        }
    }

    #[test]
    fn extensions_modal_redacts_secrets_in_debug_and_handles_paste() {
        let mut state = ExtensionsViewState::open(ExtensionsTab::McpInstalled);
        state.modal = Some(ExtensionsModal::NewCustomMcp {
            field_idx: 4,
            name: "my-mcp".into(),
            transport_kind: "http".into(),
            target: "https://example.com/mcp".into(),
            env_var: "MY_SECRET_TOKEN".into(),
            env_val: String::new(),
        });
        state.handle_paste("tok-top-secret-999\n");
        let dbg = format!("{:?}", state.modal);
        assert!(!dbg.contains("tok-top-secret-999"));
        assert!(dbg.contains("[REDACTED]"));
        if let Some(ExtensionsModal::NewCustomMcp { env_val, .. }) = &state.modal {
            assert_eq!(env_val, "tok-top-secret-999");
        } else {
            panic!("expected NewCustomMcp modal");
        }

        state.modal = Some(ExtensionsModal::NewSkill {
            field_idx: 2,
            slug: "my-skill".into(),
            description: "desc".into(),
            instructions: String::new(),
        });
        state.handle_paste("line1\r\nline2");
        if let Some(ExtensionsModal::NewSkill { instructions, .. }) = &state.modal {
            assert_eq!(instructions, "line1\nline2");
        } else {
            panic!("expected NewSkill modal");
        }
    }
}
