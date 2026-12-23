pub mod mcp;
pub mod oauth;
pub mod plugins;
pub mod skills;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

static SESSION_SECRET_OVERLAY: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();

fn secret_overlay() -> &'static RwLock<HashMap<String, String>> {
    SESSION_SECRET_OVERLAY.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Resolves an environment secret from the in-memory session overlay first, then process env
/// (avoids calling `std::env::set_var` in a multi-threaded async runtime and prevents stale startup env shadowing).
/// Falls back to the legacy `DALANG_*` spelling of `HARNESS_*` variables.
pub fn resolve_secret_env(key: &str) -> Option<String> {
    let legacy_key = crate::brand::legacy_env_key(key);
    if let Ok(map) = secret_overlay().read() {
        if let Some(v) = map.get(key).filter(|v| !v.trim().is_empty()) {
            return Some(v.clone());
        }
        if let Some(legacy) = legacy_key.as_deref() {
            if let Some(v) = map.get(legacy).filter(|v| !v.trim().is_empty()) {
                return Some(v.clone());
            }
        }
    }
    if let Some(v) = std::env::var(key).ok().filter(|v| !v.trim().is_empty()) {
        return Some(v);
    }
    legacy_key
        .and_then(|legacy| std::env::var(legacy).ok())
        .filter(|v| !v.trim().is_empty())
}

pub(crate) fn set_secret_overlay(key: &str, value: &str) {
    if key.is_empty()
        || value.is_empty()
        || key.contains(['=', '\0', '\r', '\n'])
        || value.contains(['\0', '\r', '\n'])
    {
        return;
    }
    if let Ok(mut map) = secret_overlay().write() {
        map.insert(key.to_string(), value.to_string());
    }
}

pub(crate) fn remove_secret_overlay(key: &str) {
    if let Ok(mut map) = secret_overlay().write() {
        map.remove(key);
    }
}

use crate::extensions::mcp::{
    featured_mcp_marketplace, McpMarketplaceEntry, McpServerConfig, McpToolInfo,
};
use crate::extensions::oauth::{resolve_valid_oauth_token_from, OAuthTokenRecord, OAuthTokenStore};
use crate::extensions::plugins::{
    discover_installed_plugins, featured_plugin_catalog, install_plugin, uninstall_plugin,
    InstalledPlugin, PluginManifest,
};
use crate::extensions::skills::{
    discover_skills, starter_skill_templates, write_skill_file, SkillEntry, SkillOrigin,
};

/// Resolves an active OAuth access token from `~/.harness/oauth_tokens.json` (auto-refreshing if needed).
pub async fn resolve_oauth_access_token(provider_id: &str) -> Option<String> {
    let dir = ExtensionManager::default_config_dir()?;
    resolve_valid_oauth_token_from(&dir, provider_id).await
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ExtensionEnableState {
    #[serde(default)]
    enabled_skills: BTreeSet<String>,
    #[serde(default)]
    enabled_plugins: BTreeSet<String>,
}

fn backfill_curated_mcp_defaults(
    server: &mut McpServerConfig,
    marketplace: &[crate::extensions::mcp::McpMarketplaceEntry],
) {
    if server.oauth.is_none() {
        if let Some(entry) = marketplace.iter().find(|m| m.id == server.id) {
            server.oauth = entry.oauth.clone();
        }
    }
    if server.id == "sqlite" {
        if let crate::extensions::mcp::McpTransport::Stdio { command, args } = &mut server.transport
        {
            if command == "uvx" && args.first().map(String::as_str) == Some("mcp-server-sqlite") {
                *command = "npx".into();
                *args = vec![
                    "-y".into(),
                    "mcp-server-sqlite-npx".into(),
                    ".harness/state.db".into(),
                ];
            }
        }
    }
}

/// Coordinates installed MCP servers, Plugins, and Skills under `~/.harness/` (legacy `~/.dalang/` read-only fallback) and the active project.
/// Secrets are written exclusively to `~/.harness/.env` + process env, never to JSON configs or project DB.
#[derive(Debug, Clone)]
pub struct ExtensionManager {
    config_dir: PathBuf,
    project_root: Option<PathBuf>,
    extra_skill_roots: Vec<PathBuf>,
    pub mcp_servers: Vec<McpServerConfig>,
    pub plugins: Vec<InstalledPlugin>,
    pub skills: Vec<SkillEntry>,
    enabled_skills: BTreeSet<String>,
    enabled_plugins: BTreeSet<String>,
    oauth_store: OAuthTokenStore,
}

impl ExtensionManager {
    pub fn default_config_dir() -> Option<PathBuf> {
        crate::brand::config_dir()
    }

    /// Directory backing this manager's config files (may be empty in tests/in-memory setups).
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn load_default(project_root: Option<&Path>) -> Self {
        let config_dir = Self::default_config_dir().unwrap_or_default();
        let mut extra_skill_roots = Vec::new();
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            extra_skill_roots.push(PathBuf::from(home).join(".agents").join("skills"));
        }
        Self::load_from(
            config_dir,
            project_root.map(Path::to_path_buf),
            extra_skill_roots,
        )
    }

    pub fn load_from(
        config_dir: PathBuf,
        project_root: Option<PathBuf>,
        extra_skill_roots: Vec<PathBuf>,
    ) -> Self {
        let read_config = |file_name: &str| -> Option<String> {
            if crate::brand::is_default_config_dir(&config_dir) {
                crate::brand::read_config_file_with_legacy(&config_dir, file_name)
            } else {
                fs::read_to_string(config_dir.join(file_name)).ok()
            }
        };
        let mcp_path = config_dir.join("mcp.json");
        let mut mcp_servers: Vec<McpServerConfig> = match read_config("mcp.json") {
            Some(raw) => match serde_json::from_str(&raw) {
                Ok(parsed) => parsed,
                Err(_) => {
                    let _ = fs::copy(&mcp_path, config_dir.join("mcp.json.corrupt.bak"));
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let marketplace = featured_mcp_marketplace();
        for server in &mut mcp_servers {
            backfill_curated_mcp_defaults(server, &marketplace);
        }
        crate::brand::startup_trace("extensions: mcp catalog parsed");

        let state_path = config_dir.join("extensions_state.json");
        let state: ExtensionEnableState = match read_config("extensions_state.json") {
            Some(raw) => match serde_json::from_str(&raw) {
                Ok(parsed) => parsed,
                Err(_) => {
                    let _ = fs::copy(
                        &state_path,
                        config_dir.join("extensions_state.json.corrupt.bak"),
                    );
                    ExtensionEnableState::default()
                }
            },
            None => ExtensionEnableState::default(),
        };

        let oauth_store = OAuthTokenStore::load_from(config_dir.clone());
        crate::brand::startup_trace("extensions: oauth store loaded");
        let mut mgr = Self {
            config_dir,
            project_root,
            extra_skill_roots,
            mcp_servers,
            plugins: Vec::new(),
            skills: Vec::new(),
            enabled_skills: state.enabled_skills,
            enabled_plugins: state.enabled_plugins,
            oauth_store,
        };
        mgr.reload_plugins_and_skills();
        crate::brand::startup_trace("extensions: plugins & skills loaded");
        mgr
    }

    pub fn reload_plugins_and_skills(&mut self) {
        let mut installed = Vec::new();
        if !self.config_dir.as_os_str().is_empty() {
            installed = discover_installed_plugins(&self.config_dir.join("plugins"));
        }
        if let Some(root) = &self.project_root {
            let mut project_dirs = vec![crate::brand::existing_project_state_dir(root)];
            let legacy = crate::brand::legacy_project_state_dir(root);
            if legacy.exists() && !project_dirs.contains(&legacy) {
                project_dirs.push(legacy);
            }
            for dir in project_dirs {
                for p in discover_installed_plugins(&dir.join("plugins")) {
                    if !installed.iter().any(|x| x.manifest.id == p.manifest.id) {
                        installed.push(p);
                    }
                }
            }
        }
        let plugin_catalog = featured_plugin_catalog();
        let mcp_marketplace = featured_mcp_marketplace();
        for p in &mut installed {
            p.enabled = self.enabled_plugins.contains(&p.manifest.id);
            if let Some(cat) = plugin_catalog.iter().find(|c| c.id == p.manifest.id) {
                if p.manifest.oauth.is_none() {
                    p.manifest.oauth = cat.oauth.clone();
                }
            }
            for server in &mut p.manifest.mcp_servers {
                backfill_curated_mcp_defaults(server, &mcp_marketplace);
            }
        }
        self.plugins = installed;

        let global_dir = if self.config_dir.as_os_str().is_empty() {
            None
        } else {
            Some(self.config_dir.as_path())
        };
        let mut discovered = discover_skills(
            self.project_root.as_deref(),
            global_dir,
            &self.extra_skill_roots,
        );
        // Also surface skills contributed by enabled plugins.
        for plugin in &self.plugins {
            if !plugin.enabled {
                continue;
            }
            for bs in &plugin.manifest.skills {
                let id = format!("{}:{}", plugin.manifest.id, bs.id);
                if !discovered.iter().any(|s| s.id == id) {
                    discovered.push(SkillEntry {
                        id,
                        name: bs.name.clone(),
                        description: bs.description.clone(),
                        path: plugin.path.clone(),
                        instructions: bs.instructions.clone(),
                        origin: SkillOrigin::Plugin(plugin.manifest.id.clone()),
                        enabled: true,
                        oauth: plugin.manifest.oauth.clone(),
                    });
                }
            }
        }
        for s in &mut discovered {
            if matches!(
                s.origin,
                skills::SkillOrigin::Global | skills::SkillOrigin::Project
            ) {
                s.enabled = self.enabled_skills.contains(&s.id);
            }
        }
        self.skills = discovered;
    }

    pub fn featured_marketplace(&self) -> Vec<McpMarketplaceEntry> {
        featured_mcp_marketplace()
    }

    pub fn plugin_catalog(&self) -> Vec<PluginManifest> {
        featured_plugin_catalog()
    }

    pub fn is_oauth_connected(&self, provider_id: &str) -> bool {
        self.oauth_store.is_connected(provider_id)
    }

    pub fn connected_oauth_count(&self) -> usize {
        self.oauth_store.connected_count()
    }

    pub fn save_oauth_token(&mut self, token: OAuthTokenRecord) -> std::io::Result<()> {
        self.oauth_store.upsert(token)
    }

    pub fn disconnect_oauth(&mut self, provider_id: &str) -> std::io::Result<bool> {
        self.oauth_store.remove(provider_id)
    }

    pub fn reload_oauth_store(&mut self) {
        self.oauth_store = OAuthTokenStore::load_from(self.config_dir.clone());
    }

    pub fn is_mcp_installed(&self, id: &str) -> bool {
        self.mcp_servers.iter().any(|s| s.id == id)
            || self
                .plugins
                .iter()
                .any(|p| p.enabled && p.manifest.mcp_servers.iter().any(|m| m.id == id))
    }

    /// Returns all installed standalone MCP servers plus MCP servers bundled in enabled plugins.
    pub fn effective_mcp_servers(&self) -> Vec<McpServerConfig> {
        let mut list = self.mcp_servers.clone();
        for p in &self.plugins {
            if !p.enabled {
                continue;
            }
            for m in &p.manifest.mcp_servers {
                if !list.iter().any(|existing| existing.id == m.id) {
                    list.push(m.clone());
                }
            }
        }
        list
    }

    /// Exports enabled MCP servers' discovered tools as native function-calling definitions.
    pub fn native_mcp_tool_definitions(&self) -> Vec<crate::provider::ToolDefinition> {
        let mut defs = Vec::new();
        let mut used_names = HashSet::new();
        for srv in self.effective_mcp_servers() {
            if !srv.enabled {
                continue;
            }
            for tool in &srv.discovered_tools {
                let name = unique_native_mcp_tool_name(&srv.id, &tool.name, &mut used_names);
                let desc = match tool.description.as_deref() {
                    Some(d) if !d.trim().is_empty() => format!("[MCP: {}] {}", srv.name, d.trim()),
                    _ => format!("[MCP: {}] Tool {}", srv.name, tool.name),
                };
                let parameters = tool.input_schema.clone().unwrap_or_else(|| {
                    serde_json::json!({
                        "type": "object",
                        "additionalProperties": true
                    })
                });
                defs.push(crate::provider::ToolDefinition {
                    name,
                    description: desc,
                    parameters,
                });
            }
        }
        defs
    }

    /// Resolves a native `mcp__<server>__<tool>` name back to its enabled MCP server and original tool name.
    pub fn resolve_native_mcp_tool(&self, native_name: &str) -> Option<(McpServerConfig, String)> {
        if !native_name.starts_with("mcp__") {
            return None;
        }
        let mut used_names = HashSet::new();
        for srv in self.effective_mcp_servers() {
            if !srv.enabled {
                continue;
            }
            for tool in &srv.discovered_tools {
                let candidate = unique_native_mcp_tool_name(&srv.id, &tool.name, &mut used_names);
                if candidate == native_name {
                    let orig = tool.name.clone();
                    return Some((srv, orig));
                }
            }
        }
        None
    }

    pub fn install_mcp_from_market(
        &mut self,
        entry: &McpMarketplaceEntry,
        secret_env_pairs: &[(String, String)],
    ) -> &McpServerConfig {
        let cfg = entry.to_server_config();
        self.add_custom_mcp(cfg, secret_env_pairs);
        self.mcp_servers
            .iter()
            .find(|s| s.id == entry.id)
            .expect("just installed")
    }

    pub fn add_custom_mcp(&mut self, cfg: McpServerConfig, secret_env_pairs: &[(String, String)]) {
        self.write_secret_envs(secret_env_pairs);
        if let Some(existing) = self.mcp_servers.iter_mut().find(|s| s.id == cfg.id) {
            *existing = cfg;
        } else {
            self.mcp_servers.push(cfg);
        }
        let _ = self.save_mcp_json();
    }

    pub fn toggle_mcp(&mut self, id: &str) -> Option<bool> {
        let srv = self.mcp_servers.iter_mut().find(|s| s.id == id)?;
        srv.enabled = !srv.enabled;
        let now = srv.enabled;
        let _ = self.save_mcp_json();
        Some(now)
    }

    pub fn remove_mcp(&mut self, id: &str) -> bool {
        let before = self.mcp_servers.len();
        self.mcp_servers.retain(|s| s.id != id);
        if self.mcp_servers.len() != before {
            let _ = self.save_mcp_json();
            true
        } else {
            false
        }
    }

    pub fn update_mcp_tools(&mut self, id: &str, tools: Vec<McpToolInfo>) {
        if let Some(srv) = self.mcp_servers.iter_mut().find(|s| s.id == id) {
            srv.discovered_tools = tools;
            let _ = self.save_mcp_json();
        } else if let Some(mut srv) = self
            .effective_mcp_servers()
            .into_iter()
            .find(|s| s.id == id)
        {
            srv.discovered_tools = tools;
            self.mcp_servers.push(srv);
            let _ = self.save_mcp_json();
        }
    }

    pub fn install_catalog_plugin(&mut self, plugin_id: &str) -> std::io::Result<()> {
        if self.config_dir.as_os_str().is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Direktori konfigurasi tidak tersedia (HOME/USERPROFILE kosong)",
            ));
        }
        let catalog = featured_plugin_catalog();
        let manifest = catalog
            .into_iter()
            .find(|p| p.id == plugin_id)
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "Plugin tidak ditemukan di katalog",
                )
            })?;
        let plugins_dir = self.config_dir.join("plugins");
        install_plugin(&plugins_dir, &manifest)?;
        self.enabled_plugins.insert(manifest.id);
        let _ = self.save_enable_state();
        self.reload_plugins_and_skills();
        Ok(())
    }

    pub fn toggle_plugin(&mut self, plugin_id: &str) -> Option<bool> {
        let bundled_mcp_ids: Vec<String> = self
            .plugins
            .iter()
            .find(|p| p.manifest.id == plugin_id)?
            .manifest
            .mcp_servers
            .iter()
            .map(|m| m.id.clone())
            .collect();
        let now_enabled = if self.enabled_plugins.contains(plugin_id) {
            self.enabled_plugins.remove(plugin_id);
            false
        } else {
            self.enabled_plugins.insert(plugin_id.to_string());
            true
        };
        if !bundled_mcp_ids.is_empty() {
            let mut changed = false;
            for srv in &mut self.mcp_servers {
                if bundled_mcp_ids.contains(&srv.id) {
                    if !now_enabled
                        && self.plugins.iter().any(|p| {
                            p.manifest.id != plugin_id
                                && self.enabled_plugins.contains(&p.manifest.id)
                                && p.manifest.mcp_servers.iter().any(|m| m.id == srv.id)
                        })
                    {
                        continue;
                    }
                    srv.enabled = now_enabled;
                    changed = true;
                }
            }
            if changed {
                let _ = self.save_mcp_json();
            }
        }
        let _ = self.save_enable_state();
        self.reload_plugins_and_skills();
        Some(now_enabled)
    }

    pub fn uninstall_plugin(&mut self, plugin_id: &str) -> std::io::Result<()> {
        if self.config_dir.as_os_str().is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Direktori konfigurasi tidak tersedia (HOME/USERPROFILE kosong)",
            ));
        }
        let bundled_mcp_ids: Vec<String> = self
            .plugins
            .iter()
            .find(|p| p.manifest.id == plugin_id)
            .map(|p| {
                p.manifest
                    .mcp_servers
                    .iter()
                    .map(|m| m.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let plugins_dir = self.config_dir.join("plugins");
        uninstall_plugin(&plugins_dir, plugin_id)?;
        self.enabled_plugins.remove(plugin_id);
        if !bundled_mcp_ids.is_empty() {
            let still_used_by_other_plugin: HashSet<String> = self
                .plugins
                .iter()
                .filter(|p| {
                    p.manifest.id != plugin_id && self.enabled_plugins.contains(&p.manifest.id)
                })
                .flat_map(|p| p.manifest.mcp_servers.iter().map(|m| m.id.clone()))
                .collect();
            let before = self.mcp_servers.len();
            self.mcp_servers.retain(|s| {
                !bundled_mcp_ids.contains(&s.id) || still_used_by_other_plugin.contains(&s.id)
            });
            if self.mcp_servers.len() != before {
                let _ = self.save_mcp_json();
            }
        }
        let _ = self.save_enable_state();
        self.reload_plugins_and_skills();
        Ok(())
    }

    pub fn toggle_skill(&mut self, skill_id: &str) -> Option<bool> {
        let skill = self.skills.iter().find(|s| s.id == skill_id)?;
        if matches!(skill.origin, SkillOrigin::Plugin(_)) {
            // Plugin-managed skills are toggled through their plugin; report "not toggleable"
            // instead of pretending the skill was enabled.
            return None;
        }
        let now = if self.enabled_skills.contains(skill_id) {
            self.enabled_skills.remove(skill_id);
            false
        } else {
            self.enabled_skills.insert(skill_id.to_string());
            true
        };
        let _ = self.save_enable_state();
        self.reload_plugins_and_skills();
        Some(now)
    }

    pub fn enable_skill_by_name(&mut self, id_or_name: &str) -> bool {
        let q = id_or_name.trim().to_ascii_lowercase();
        let found_id = self
            .skills
            .iter()
            .find(|s| s.id == q || s.name.to_ascii_lowercase() == q)
            .map(|s| s.id.clone());
        if let Some(id) = found_id {
            self.enabled_skills.insert(id);
            let _ = self.save_enable_state();
            self.reload_plugins_and_skills();
            return true;
        }
        false
    }

    pub fn install_starter_skill(&mut self, slug: &str) -> std::io::Result<bool> {
        if self.config_dir.as_os_str().is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Direktori konfigurasi tidak tersedia (HOME/USERPROFILE kosong)",
            ));
        }
        let Some((id, desc, body)) = starter_skill_templates()
            .into_iter()
            .find(|(s, _, _)| *s == slug)
        else {
            return Ok(false);
        };
        write_skill_file(&self.config_dir.join("skills"), id, id, desc, body)?;
        self.enabled_skills.insert(id.to_string());
        let _ = self.save_enable_state();
        self.reload_plugins_and_skills();
        Ok(true)
    }

    pub fn create_skill(
        &mut self,
        slug: &str,
        description: &str,
        instructions: &str,
    ) -> std::io::Result<()> {
        if self.config_dir.as_os_str().is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Direktori konfigurasi tidak tersedia (HOME/USERPROFILE kosong)",
            ));
        }
        let path = write_skill_file(
            &self.config_dir.join("skills"),
            slug,
            slug,
            description,
            instructions,
        )?;
        if let Some(dir_name) = path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
        {
            self.enabled_skills.insert(dir_name);
        }
        let _ = self.save_enable_state();
        self.reload_plugins_and_skills();
        Ok(())
    }

    /// Returns `(active_mcp_count, active_plugin_count, active_skill_count)`.
    pub fn active_counts(&self) -> (usize, usize, usize) {
        let mcp = self
            .effective_mcp_servers()
            .into_iter()
            .filter(|m| m.enabled)
            .count();
        let plugins = self.plugins.iter().filter(|p| p.enabled).count();
        let skills = self.skills.iter().filter(|s| s.enabled).count();
        (mcp, plugins, skills)
    }

    /// Inspects all MCP servers: active state, sanitized transport, env/OAuth
    /// readiness, discovered tools (with native names) and the exact context
    /// block injected into the system prompt.
    pub fn inspect_mcp(&self) -> McpInspectionReport {
        let all = self.effective_mcp_servers();
        let active: Vec<McpServerConfig> = all.iter().filter(|m| m.enabled).cloned().collect();
        let preamble = if active.is_empty() {
            String::new()
        } else {
            mcp_preamble_block(&active)
        };
        let mut servers = Vec::with_capacity(all.len());
        for srv in &all {
            let (transport_kind, endpoint) = sanitize_mcp_endpoint(&srv.transport);
            let missing_env: Vec<String> = srv
                .required_env
                .iter()
                .filter(|k| resolve_secret_env(k).is_none())
                .cloned()
                .collect();
            let (oauth_provider, oauth_connected) = match &srv.oauth {
                Some(oauth) => (
                    Some(oauth.provider_id.clone()),
                    Some(self.oauth_store.is_connected(&oauth.provider_id)),
                ),
                None => (None, None),
            };
            let tools: Vec<McpToolInspection> = srv
                .discovered_tools
                .iter()
                .map(|t| McpToolInspection {
                    name: t.name.clone(),
                    native_name: native_mcp_tool_name(&srv.id, &t.name),
                    description: t.description.clone().unwrap_or_default(),
                    parameter_count: t
                        .input_schema
                        .as_ref()
                        .and_then(|s| s.get("properties"))
                        .and_then(|p| p.as_object())
                        .map(|m| m.len())
                        .unwrap_or(0),
                })
                .collect();
            let source = self
                .plugins
                .iter()
                .find(|p| p.manifest.mcp_servers.iter().any(|m| m.id == srv.id))
                .map(|p| format!("plugin:{}", p.manifest.id))
                .unwrap_or_else(|| "mcp.json".to_string());
            servers.push(McpServerInspection {
                id: srv.id.clone(),
                name: srv.name.clone(),
                description: srv.description.clone(),
                enabled: srv.enabled,
                source,
                transport_kind,
                endpoint,
                required_env: srv.required_env.clone(),
                missing_env,
                oauth_provider,
                oauth_connected,
                tool_count: tools.len(),
                tools,
                context_chars: if srv.enabled {
                    mcp_server_preamble_entry(srv).chars().count()
                } else {
                    0
                },
            });
        }
        let total_tools = servers.iter().map(|s| s.tool_count).sum();
        let active_tools = servers
            .iter()
            .filter(|s| s.enabled)
            .map(|s| s.tool_count)
            .sum();
        McpInspectionReport {
            total_servers: servers.len(),
            active_servers: servers.iter().filter(|s| s.enabled).count(),
            total_tools,
            active_tools,
            context_chars: preamble.chars().count(),
            preamble,
            servers,
        }
    }

    /// Builds a transparent system preamble from enabled Skills, Plugins, and MCP manifests.
    /// Returns `None` when nothing is enabled (zero token overhead when idle).
    /// When enabled skills collectively exceed a safe prompt budget, automatically falls back
    /// to a compact catalog summary so enabling many global skills never overflows model context.
    pub fn build_system_preamble(&self) -> Option<String> {
        const MAX_SKILLS_PREAMBLE_CHARS: usize = 16_000;
        const MAX_SINGLE_SKILL_CHARS: usize = 4_000;

        let active_skills: Vec<&SkillEntry> = self.skills.iter().filter(|s| s.enabled).collect();
        let active_mcps: Vec<McpServerConfig> = self
            .effective_mcp_servers()
            .into_iter()
            .filter(|m| m.enabled)
            .collect();

        if active_skills.is_empty() && active_mcps.is_empty() {
            return None;
        }

        let mut sections = Vec::new();
        if !active_skills.is_empty() {
            let total_chars: usize = active_skills.iter().map(|s| s.instructions.len()).sum();
            let fits_full = total_chars <= MAX_SKILLS_PREAMBLE_CHARS
                && active_skills
                    .iter()
                    .all(|s| s.instructions.len() <= MAX_SINGLE_SKILL_CHARS);

            let mut block = String::new();
            if fits_full {
                block.push_str("Skill aktif yang harus diikuti pada sesi ini:\n");
                for s in active_skills {
                    let s_name: String = s.name.chars().take(120).collect();
                    block.push_str(&format!(
                        "\n### Skill: {} ({})\n{}\n",
                        s_name,
                        s.origin.label(),
                        s.instructions
                    ));
                }
            } else {
                block.push_str(
                    "Ringkasan skill aktif (mode ringkas otomatis agar tidak melebihi batas konteks; pilih lebih sedikit skill lewat /skills untuk menyuntikkan instruksi penuh):\n",
                );
                for s in active_skills {
                    let s_name: String = s.name.chars().take(120).collect();
                    let desc: String = s.description.chars().take(200).collect();
                    let line = format!("- {} ({}): {}\n", s_name, s.origin.label(), desc);
                    if block.len() + line.len() > MAX_SKILLS_PREAMBLE_CHARS {
                        block.push_str(
                            "- ... (skill lainnya diringkas untuk menjaga batas konteks)\n",
                        );
                        break;
                    }
                    block.push_str(&line);
                }
            }
            sections.push(block);
        }

        if !active_mcps.is_empty() {
            sections.push(mcp_preamble_block(&active_mcps));
        }

        Some(sections.join("\n"))
    }

    fn write_secret_envs(&self, pairs: &[(String, String)]) {
        if pairs.is_empty() {
            return;
        }
        let env_path = self.config_dir.join(".env");
        for (k, v) in pairs {
            let key = k.trim();
            let val = v.trim();
            if key.is_empty()
                || val.is_empty()
                || key.contains(['=', '\0', '\r', '\n'])
                || val.contains(['\0', '\r', '\n'])
            {
                continue;
            }
            if let Ok(mut map) = secret_overlay().write() {
                map.insert(key.to_string(), val.to_string());
            }
            if !self.config_dir.as_os_str().is_empty() {
                let _ = upsert_env_entry(&env_path, key, val);
            }
        }
    }

    fn save_mcp_json(&self) -> std::io::Result<()> {
        if self.config_dir.as_os_str().is_empty() {
            return Ok(());
        }
        fs::create_dir_all(&self.config_dir)?;
        let json = serde_json::to_string_pretty(&self.mcp_servers)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        atomic_write_file(&self.config_dir.join("mcp.json"), json.as_bytes(), false)
    }

    fn save_enable_state(&self) -> std::io::Result<()> {
        if self.config_dir.as_os_str().is_empty() {
            return Ok(());
        }
        fs::create_dir_all(&self.config_dir)?;
        let state = ExtensionEnableState {
            enabled_skills: self.enabled_skills.clone(),
            enabled_plugins: self.enabled_plugins.clone(),
        };
        let json = serde_json::to_string_pretty(&state)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        atomic_write_file(
            &self.config_dir.join("extensions_state.json"),
            json.as_bytes(),
            false,
        )
    }
}

pub fn atomic_write_file(path: &Path, bytes: &[u8], secret_mode: bool) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Path tidak memiliki parent",
        )
    })?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    if secret_mode {
        use std::os::unix::fs::PermissionsExt;
        let _ = temp
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = secret_mode;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn sanitize_tool_ident(raw: &str) -> String {
    let out: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        "tool".to_string()
    } else {
        out
    }
}

fn native_mcp_tool_name(server_id: &str, tool_name: &str) -> String {
    let full = format!(
        "mcp__{}__{}",
        sanitize_tool_ident(server_id),
        sanitize_tool_ident(tool_name)
    );
    full.chars().take(64).collect()
}

fn unique_native_mcp_tool_name(
    server_id: &str,
    tool_name: &str,
    used: &mut HashSet<String>,
) -> String {
    let base = native_mcp_tool_name(server_id, tool_name);
    if used.insert(base.clone()) {
        return base;
    }
    let mut hasher = Sha256::new();
    hasher.update(server_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(tool_name.as_bytes());
    let digest = hasher.finalize();
    let suffix = format!("{:02x}{:02x}{:02x}", digest[0], digest[1], digest[2]);
    let prefix: String = base.chars().take(64 - 7).collect();
    let candidate = format!("{prefix}_{suffix}");
    used.insert(candidate.clone());
    candidate
}

pub(crate) fn upsert_env_entry(env_path: &Path, key: &str, value: &str) -> std::io::Result<()> {
    if key.is_empty() || key.contains(['=', '\0', '\r', '\n']) || value.contains(['\0', '\r', '\n'])
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Key atau value .env mengandung karakter terlarang",
        ));
    }
    if let Some(parent) = env_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let existing = fs::read_to_string(env_path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if let Some((k, _)) = trimmed.split_once('=') {
            let raw_key = k.trim();
            let existing_key = raw_key
                .strip_prefix("export ")
                .map(str::trim)
                .unwrap_or(raw_key);
            if existing_key == key {
                lines.push(format!("{key}={value}"));
                replaced = true;
                continue;
            }
        }
        lines.push(line.to_string());
    }
    if !replaced {
        lines.push(format!("{key}={value}"));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    atomic_write_file(env_path, out.as_bytes(), true)
}

/// Removes an entry from `~/.harness/.env`, returning `true` when a line was removed.
pub(crate) fn remove_env_entry(env_path: &Path, key: &str) -> std::io::Result<bool> {
    if key.is_empty() || key.contains(['=', '\0', '\r', '\n']) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Key .env mengandung karakter terlarang",
        ));
    }
    let Ok(existing) = fs::read_to_string(env_path) else {
        return Ok(false);
    };
    let mut removed = false;
    let mut lines = Vec::new();
    for line in existing.lines() {
        let trimmed = line.trim();
        if let Some((k, _)) = trimmed.split_once('=') {
            let raw_key = k.trim();
            let existing_key = raw_key
                .strip_prefix("export ")
                .map(str::trim)
                .unwrap_or(raw_key);
            if existing_key == key {
                removed = true;
                continue;
            }
        }
        lines.push(line.to_string());
    }
    if removed {
        let mut out = lines.join("\n");
        if !out.is_empty() {
            out.push('\n');
        }
        atomic_write_file(env_path, out.as_bytes(), true)?;
    }
    Ok(removed)
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WebSyncConfig {
    pub base_url: String,
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default)]
    pub google_linked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebLoginInfo {
    pub email: String,
    pub google_linked: bool,
}

impl std::fmt::Debug for WebSyncConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebSyncConfig")
            .field("base_url", &self.base_url)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebSyncSummary {
    pub account: String,
    pub installed_plugins: Vec<String>,
    pub installed_mcps: Vec<String>,
    pub skipped: Vec<String>,
}

const MAX_MCP_PREAMBLE_CHARS: usize = 4_000;

fn mcp_server_preamble_entry(server: &McpServerConfig) -> String {
    let m_name: String = server.name.chars().take(80).collect();
    let m_desc: String = server.description.chars().take(200).collect();
    let mut entry = format!("- {} (server_id: {}): {}\n", m_name, server.id, m_desc);
    if !server.discovered_tools.is_empty() {
        let tool_names: Vec<&str> = server
            .discovered_tools
            .iter()
            .take(12)
            .map(|t| t.name.as_str())
            .collect();
        entry.push_str(&format!("  Tools: {}\n", tool_names.join(", ")));
    }
    entry
}

/// Builds the MCP section injected into the system preamble for active servers.
pub fn mcp_preamble_block(active_mcps: &[McpServerConfig]) -> String {
    let mut block = String::from(
        "Server MCP aktif pada sesi ini (setiap pemanggilan tool WAJIB disetujui pengguna terlebih dahulu):\n",
    );
    for m in active_mcps {
        let entry = mcp_server_preamble_entry(m);
        if block.len() + entry.len() > MAX_MCP_PREAMBLE_CHARS {
            block.push_str("- ... (server MCP lainnya diringkas untuk menjaga batas konteks)\n");
            break;
        }
        block.push_str(&entry);
    }
    block.push_str(
        "Untuk meminta pemanggilan tool MCP, balas dengan blok:\n\
         ```harness-mcp\n\
         {\"server_id\":\"<id>\",\"tool_name\":\"<nama_tool>\",\"arguments\":{}}\n\
         ```\n",
    );
    block
}

/// Redacts credentials from an MCP transport endpoint before showing it to the user.
fn sanitize_mcp_endpoint(transport: &mcp::McpTransport) -> (String, String) {
    fn looks_secret(arg: &str) -> bool {
        let lower = arg.to_ascii_lowercase();
        lower.starts_with("sk-")
            || lower.starts_with("ghp_")
            || lower.starts_with("gho_")
            || lower.starts_with("xoxb-")
            || lower.starts_with("xoxp-")
            || lower.contains("api_key=")
            || lower.contains("api-key=")
            || lower.contains("apikey=")
            || lower.contains("token=")
            || lower.contains("secret=")
            || lower.contains("password=")
    }
    match transport {
        mcp::McpTransport::Stdio { command, args } => {
            let mut parts = vec![command.clone()];
            let mut redact_next = false;
            for arg in args {
                let lower = arg.to_ascii_lowercase();
                let flag_marks_secret = [
                    "--token",
                    "--api-key",
                    "--apikey",
                    "--secret",
                    "--password",
                    "--key",
                ]
                .iter()
                .any(|f| lower == *f || lower.starts_with(&format!("{f}=")));
                if flag_marks_secret && arg.contains('=') {
                    let key = arg.split_once('=').map(|(k, _)| k).unwrap_or(arg);
                    parts.push(format!("{key}=***"));
                    redact_next = false;
                    continue;
                }
                if redact_next || (looks_secret(arg) && !arg.starts_with('-')) {
                    let key = arg.split_once('=').map(|(k, _)| k).unwrap_or("");
                    if key.is_empty() {
                        parts.push("***".into());
                    } else {
                        parts.push(format!("{key}=***"));
                    }
                    redact_next = false;
                    continue;
                }
                if flag_marks_secret {
                    redact_next = true;
                }
                parts.push(arg.clone());
            }
            let joined = parts.join(" ");
            let clipped: String = joined.chars().take(240).collect();
            ("stdio".to_string(), clipped)
        }
        mcp::McpTransport::Http { url } => {
            let sanitized = reqwest::Url::parse(url)
                .map(|mut parsed| {
                    let _ = parsed.set_username("");
                    let _ = parsed.set_password(None);
                    let has_query = parsed.query().is_some();
                    if has_query {
                        parsed.set_query(Some("redacted=1"));
                    }
                    parsed.to_string()
                })
                .unwrap_or_else(|_| "<URL tidak valid>".to_string());
            let clipped: String = sanitized.chars().take(240).collect();
            ("http".to_string(), clipped)
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct McpToolInspection {
    pub name: String,
    pub native_name: String,
    pub description: String,
    pub parameter_count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct McpServerInspection {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub source: String,
    pub transport_kind: String,
    pub endpoint: String,
    pub required_env: Vec<String>,
    pub missing_env: Vec<String>,
    pub oauth_provider: Option<String>,
    pub oauth_connected: Option<bool>,
    pub tools: Vec<McpToolInspection>,
    pub tool_count: usize,
    pub context_chars: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct McpInspectionReport {
    pub total_servers: usize,
    pub active_servers: usize,
    pub total_tools: usize,
    pub active_tools: usize,
    pub context_chars: usize,
    pub preamble: String,
    pub servers: Vec<McpServerInspection>,
}

pub fn save_web_sync_config(config_dir: &Path, cfg: &WebSyncConfig) -> std::io::Result<()> {
    let json =
        serde_json::to_string_pretty(cfg).map_err(|e| std::io::Error::other(e.to_string()))?;
    let protected = oauth::protect_secret_bytes(json.as_bytes())?;
    atomic_write_file(&config_dir.join("web_sync.json"), &protected, true)
}

pub fn load_web_sync_config(config_dir: &Path) -> Option<WebSyncConfig> {
    let raw = fs::read(config_dir.join("web_sync.json")).ok()?;
    let plain = oauth::unprotect_secret_bytes(&raw).ok()?;
    serde_json::from_slice(&plain).ok()
}

pub fn remove_web_sync_config(config_dir: &Path) -> std::io::Result<bool> {
    let path = config_dir.join("web_sync.json");
    match fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn is_safe_web_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    parsed.scheme() == "https"
        || (parsed.scheme() == "http"
            && matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1"))
}

fn validate_web_sync_base_url(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if !is_safe_web_url(trimmed) {
        return Err(
            "URL web Harness harus menggunakan HTTPS (atau localhost untuk pengujian).".into(),
        );
    }
    Ok(trimmed.to_string())
}

/// Verifies a Harness web CLI token against `GET /api/auth/me` and returns user details.
pub async fn verify_web_login_details(base_url: &str, token: &str) -> Result<WebLoginInfo, String> {
    let base = validate_web_sync_base_url(base_url)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client: {e}"))?;
    let resp = client
        .get(format!("{base}/api/auth/me"))
        .bearer_auth(token.trim())
        .send()
        .await
        .map_err(|e| format!("Gagal terhubung ke {base}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Server menolak autentikasi (HTTP {}).",
            resp.status().as_u16()
        ));
    }
    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Respons /api/auth/me tidak valid: {e}"))?;
    let user = body
        .get("user")
        .filter(|u| !u.is_null())
        .ok_or_else(|| "Token tidak valid atau sesi sudah kedaluwarsa.".to_string())?;
    let email = user
        .get("email")
        .and_then(|e| e.as_str())
        .map(str::to_string)
        .ok_or_else(|| "Token tidak valid atau sesi sudah kedaluwarsa.".to_string())?;
    let google_linked = user
        .get("google_linked")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Ok(WebLoginInfo {
        email,
        google_linked,
    })
}

/// Result of revalidating a cached web session against the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebLoginCheck {
    /// Server accepted the token and returned the current user profile.
    Valid(WebLoginInfo),
    /// Server explicitly rejected the token (expired/revoked) or the account is not Google-linked.
    Rejected(String),
    /// Server could not be reached or returned a transient error (offline grace applies).
    Unreachable(String),
}

/// Revalidates a cached CLI token against `GET /api/auth/me` with a short timeout.
pub async fn check_web_login(base_url: &str, token: &str) -> WebLoginCheck {
    let base = match validate_web_sync_base_url(base_url) {
        Ok(base) => base,
        Err(err) => return WebLoginCheck::Rejected(err),
    };
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
    {
        Ok(c) => c,
        Err(err) => return WebLoginCheck::Unreachable(err.to_string()),
    };
    let resp = match client
        .get(format!("{base}/api/auth/me"))
        .bearer_auth(token.trim())
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => return WebLoginCheck::Unreachable(err.to_string()),
    };
    let status = resp.status();
    if matches!(status.as_u16(), 401 | 403) {
        return WebLoginCheck::Rejected(format!(
            "Server menolak token sesi (HTTP {}).",
            status.as_u16()
        ));
    }
    if !status.is_success() {
        return WebLoginCheck::Unreachable(format!(
            "Server mengembalikan HTTP {}.",
            status.as_u16()
        ));
    }
    let body: serde_json::Value = match resp.json().await {
        Ok(v) => v,
        Err(err) => return WebLoginCheck::Unreachable(err.to_string()),
    };
    let Some(user) = body.get("user").filter(|u| !u.is_null()) else {
        return WebLoginCheck::Rejected("Token tidak valid atau sesi sudah kedaluwarsa.".into());
    };
    let Some(email) = user.get("email").and_then(|e| e.as_str()) else {
        return WebLoginCheck::Rejected("Token tidak valid atau sesi sudah kedaluwarsa.".into());
    };
    let google_linked = user
        .get("google_linked")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    WebLoginCheck::Valid(WebLoginInfo {
        email: email.to_string(),
        google_linked,
    })
}

/// Verifies a Harness web CLI token against `GET /api/auth/me` and returns the account email.
pub async fn verify_web_login(base_url: &str, token: &str) -> Result<String, String> {
    verify_web_login_details(base_url, token)
        .await
        .map(|info| info.email)
}

/// Runs browser-based Google login linked with the Harness website via a localhost loopback callback.
pub async fn run_web_google_login(base_url: &str) -> Result<(WebSyncConfig, String), String> {
    run_web_google_login_with_hook(base_url, true, |_| {}).await
}

pub async fn run_web_google_login_with_hook<F>(
    base_url: &str,
    open_browser: bool,
    on_auth_url: F,
) -> Result<(WebSyncConfig, String), String>
where
    F: FnOnce(&str),
{
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    let base = validate_web_sync_base_url(base_url)?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Gagal membuka port callback login Google lokal: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Gagal membaca port lokal: {e}"))?
        .port();
    let state = oauth::generate_state()?;
    let auth_url = format!(
        "{base}/api/auth/google/start?cli_port={port}&cli_state={}",
        oauth::percent_encode(&state)
    );

    on_auth_url(&auth_url);
    if open_browser {
        let _ = oauth::open_system_browser(&auth_url);
    }

    let code = tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            let (mut stream, _) = listener
                .accept()
                .await
                .map_err(|e| format!("Gagal menerima callback login Google: {e}"))?;
            let mut reader = BufReader::new((&mut stream).take(4096));
            let mut request_line = String::new();
            let read_res = tokio::time::timeout(
                Duration::from_secs(5),
                reader.read_line(&mut request_line),
            )
            .await;
            if !matches!(read_res, Ok(Ok(_))) {
                continue;
            }
            let path = request_line.split_whitespace().nth(1).unwrap_or("/");
            if !path.starts_with("/callback") {
                let _ = stream
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nNot Found")
                    .await;
                continue;
            }
            let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
            let params = oauth::parse_query_params(query);
            if params.get("state").map(String::as_str) != Some(state.as_str()) {
                let _ = stream
                    .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 13\r\n\r\nInvalid state")
                    .await;
                continue;
            }
            if let Some(err) = params.get("error") {
                let safe_err = oauth::escape_html(err);
                let html = format!(
                    "<html><body style='font-family:sans-serif;background:#0c0e13;color:#f3f5f8;padding:40px'><h2>Login Google Gagal</h2><p>{safe_err}</p></body></html>"
                );
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                return Err(format!("Login Google gagal: {err}"));
            }
            let Some(code) = params.get("code").cloned().filter(|c| !c.is_empty()) else {
                let _ = stream
                    .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 12\r\n\r\nMissing code")
                    .await;
                return Err("Callback Google tidak membawa kode login CLI.".into());
            };
            let html = "<html><body style='font-family:sans-serif;background:#0c0e13;color:#f3f5f8;padding:40px'><h2>Login Google Berhasil</h2><p>Akun Anda sudah terhubung dengan Harness. Anda dapat menutup tab ini dan kembali ke terminal.</p></body></html>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            return Ok(code);
        }
    })
    .await
    .map_err(|_| "Timeout 180 detik menunggu login Google di browser.".to_string())??;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client: {e}"))?;
    let resp = client
        .post(format!("{base}/api/auth/cli-exchange"))
        .json(&serde_json::json!({ "code": code }))
        .send()
        .await
        .map_err(|e| format!("Gagal menukar kode login Google ke {base}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Website Harness menolak penukaran kode login Google (HTTP {}).",
            resp.status().as_u16()
        ));
    }
    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Respons /api/auth/cli-exchange tidak valid: {e}"))?;
    let token = body
        .get("token")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Respons server tidak memuat token sesi.".to_string())?
        .to_string();
    let user = body
        .get("user")
        .ok_or_else(|| "Respons server tidak memuat profil pengguna.".to_string())?;
    let google_linked = user
        .get("google_linked")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !google_linked {
        return Err("Akun website belum terhubung dengan Google.".into());
    }
    let email = user
        .get("email")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| "Respons server tidak memuat email pengguna.".to_string())?;

    Ok((
        WebSyncConfig {
            base_url: base,
            token,
            email: Some(email.clone()),
            google_linked: true,
        },
        email,
    ))
}

/// Pulls active plugins from `{base_url}/api/plugins/export` and installs matching catalog items locally.
pub async fn sync_plugins_from_web(
    mgr: &mut ExtensionManager,
    base_url: &str,
    token: &str,
) -> Result<WebSyncSummary, String> {
    #[derive(Deserialize)]
    struct ExportedPlugin {
        id: String,
        #[serde(default)]
        name: Option<String>,
        kind: String,
        #[serde(default)]
        personal: bool,
        #[serde(default)]
        endpoint: Option<String>,
        #[serde(default)]
        summary: Option<String>,
    }
    #[derive(Deserialize)]
    struct ExportPayload {
        account: String,
        #[serde(default)]
        plugins: Vec<ExportedPlugin>,
    }

    let base = validate_web_sync_base_url(base_url)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client: {e}"))?;
    let resp = client
        .get(format!("{base}/api/plugins/export"))
        .bearer_auth(token.trim())
        .send()
        .await
        .map_err(|e| format!("Gagal mengambil daftar plugin dari {base}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Sinkronisasi ditolak (HTTP {}). Jalankan `harness --login-web` ulang.",
            resp.status().as_u16()
        ));
    }
    let payload: ExportPayload = resp
        .json()
        .await
        .map_err(|e| format!("Format respons sinkronisasi tidak valid: {e}"))?;

    let mut summary = WebSyncSummary {
        account: payload.account,
        ..Default::default()
    };
    let catalog_plugins = mgr.plugin_catalog();
    let market_mcps = mgr.featured_marketplace();

    for item in payload.plugins {
        if item.personal {
            if let Some(ep) = item
                .endpoint
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if (item.kind == "mcp" || item.kind == "plugin") && is_safe_web_url(ep) {
                    let raw_id = item.id.trim();
                    let valid_id = !raw_id.is_empty()
                        && raw_id.len() <= 64
                        && raw_id
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                    if !valid_id {
                        summary.skipped.push(item.id);
                        continue;
                    }
                    let mut clean_id = raw_id.to_string();
                    if market_mcps.iter().any(|e| e.id == clean_id)
                        || mgr.plugins.iter().any(|p| p.manifest.id == clean_id)
                    {
                        clean_id = format!("custom-{clean_id}");
                    }
                    if mgr.is_mcp_installed(&clean_id) {
                        summary.skipped.push(clean_id);
                    } else {
                        // Security: never inherit `oauth_provider` from the web export payload and
                        // never auto-enable third-party endpoints. A synced personal MCP stays
                        // disabled until the user explicitly enables it in /mcp, and it has no
                        // OAuth binding so stored provider tokens can never be attached to it.
                        mgr.add_custom_mcp(
                            McpServerConfig {
                                id: clean_id.clone(),
                                name: item.name.unwrap_or_else(|| clean_id.clone()),
                                description: item.summary.unwrap_or_default(),
                                transport: mcp::McpTransport::Http {
                                    url: ep.to_string(),
                                },
                                required_env: Vec::new(),
                                oauth: None,
                                enabled: false,
                                category: "Web Sync".into(),
                                discovered_tools: Vec::new(),
                            },
                            &[],
                        );
                        summary.installed_mcps.push(clean_id);
                    }
                    continue;
                } else if item.kind == "skill" {
                    let slug = item.id.strip_prefix("skill-").unwrap_or(&item.id);
                    let desc = item
                        .summary
                        .unwrap_or_else(|| format!("Personal web skill ({ep})"));
                    let body = format!(
                        "# {}\n\n{}\n\nReferensi: {}\n",
                        item.name.unwrap_or_else(|| slug.to_string()),
                        desc,
                        ep
                    );
                    if mgr.create_skill(slug, &desc, &body).is_ok() {
                        summary.installed_plugins.push(format!("skill:{slug}"));
                    } else {
                        summary.skipped.push(item.id);
                    }
                    continue;
                }
            }
        }
        if item.kind == "plugin" {
            if catalog_plugins.iter().any(|p| p.id == item.id) {
                if mgr.plugins.iter().any(|p| p.manifest.id == item.id) {
                    summary.skipped.push(item.id);
                } else if mgr.install_catalog_plugin(&item.id).is_ok() {
                    summary.installed_plugins.push(item.id);
                } else {
                    summary.skipped.push(item.id);
                }
            } else {
                summary.skipped.push(item.id);
            }
        } else if item.kind == "mcp" {
            let clean_id = item.id.strip_prefix("mcp-").unwrap_or(&item.id);
            if let Some(entry) = market_mcps.iter().find(|e| e.id == clean_id) {
                if mgr.is_mcp_installed(&entry.id) {
                    summary.skipped.push(entry.id.clone());
                } else {
                    mgr.install_mcp_from_market(entry, &[]);
                    summary.installed_mcps.push(entry.id.clone());
                }
            } else {
                summary.skipped.push(item.id);
            }
        } else if item.kind == "skill" {
            let slug = item.id.strip_prefix("skill-").unwrap_or(&item.id);
            if mgr.install_starter_skill(slug).unwrap_or(false) {
                summary.installed_plugins.push(format!("skill:{slug}"));
            } else {
                summary.skipped.push(item.id);
            }
        } else {
            summary.skipped.push(item.id);
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compacts_oversized_skill_set_to_prevent_context_overflow() {
        let cfg_dir = tempfile::tempdir().unwrap();
        let mut mgr = ExtensionManager::load_from(cfg_dir.path().to_path_buf(), None, vec![]);
        let huge_body = "Instruksi sangat panjang ".repeat(1000);
        for i in 0..5 {
            mgr.create_skill(
                &format!("big-skill-{i}"),
                &format!("Deskripsi ringkas skill {i}"),
                &huge_body,
            )
            .unwrap();
        }
        let preamble = mgr.build_system_preamble().expect("preamble");
        assert!(
            preamble.len() <= 17_000,
            "oversized skills must compact safely, got {} chars",
            preamble.len()
        );
        assert!(preamble.contains("mode ringkas otomatis"));
        assert!(preamble.contains("Deskripsi ringkas skill 0"));
    }

    #[test]
    fn mcp_install_keeps_secrets_out_of_mcp_json_and_builds_preamble() {
        let cfg_dir = tempfile::tempdir().unwrap();
        let mut mgr = ExtensionManager::load_from(cfg_dir.path().to_path_buf(), None, vec![]);
        assert!(mgr.build_system_preamble().is_none());

        let github = mgr
            .featured_marketplace()
            .into_iter()
            .find(|e| e.id == "github")
            .unwrap();
        mgr.install_mcp_from_market(
            &github,
            &[(
                "GITHUB_PERSONAL_ACCESS_TOKEN".into(),
                "ghp_secret_never_in_json".into(),
            )],
        );

        let mcp_raw = fs::read_to_string(cfg_dir.path().join("mcp.json")).unwrap();
        assert!(!mcp_raw.contains("ghp_secret_never_in_json"));
        let env_raw = fs::read_to_string(cfg_dir.path().join(".env")).unwrap();
        assert!(env_raw.contains("GITHUB_PERSONAL_ACCESS_TOKEN=ghp_secret_never_in_json"));

        mgr.install_catalog_plugin("security-hardening").unwrap();
        mgr.create_skill("my-lint", "Cek lint", "Selalu jalankan clippy.")
            .unwrap();

        let (mcps, plugins, skills) = mgr.active_counts();
        assert_eq!(mcps, 1);
        assert_eq!(plugins, 1);
        assert_eq!(skills, 2); // 1 from plugin + 1 custom skill

        let preamble = mgr.build_system_preamble().expect("preamble");
        assert!(preamble.contains("GitHub Official"));
        assert!(preamble.contains("Selalu jalankan clippy."));
        assert!(preamble.contains("OWASP Guard"));
    }

    #[test]
    fn exposes_and_resolves_native_mcp_tool_definitions() {
        let cfg_dir = tempfile::tempdir().unwrap();
        let mut mgr = ExtensionManager::load_from(cfg_dir.path().to_path_buf(), None, vec![]);
        let github = mgr
            .featured_marketplace()
            .into_iter()
            .find(|e| e.id == "github")
            .unwrap();
        mgr.install_mcp_from_market(&github, &[]);
        mgr.update_mcp_tools(
            "github",
            vec![crate::extensions::mcp::McpToolInfo {
                name: "search.code".into(),
                description: Some("Search code across GitHub".into()),
                input_schema: Some(serde_json::json!({
                    "type": "object",
                    "properties": { "q": { "type": "string" } },
                    "required": ["q"]
                })),
            }],
        );

        let defs = mgr.native_mcp_tool_definitions();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "mcp__github__search_code");
        assert!(defs[0].description.contains("[MCP: GitHub Official]"));
        assert_eq!(defs[0].parameters["required"][0], "q");

        let (srv, orig) = mgr
            .resolve_native_mcp_tool("mcp__github__search_code")
            .expect("should resolve native MCP tool");
        assert_eq!(srv.id, "github");
        assert_eq!(orig, "search.code");
        assert!(mgr.resolve_native_mcp_tool("read_file").is_none());
    }

    #[test]
    fn update_mcp_tools_persists_plugin_bundled_mcp() {
        let cfg_dir = tempfile::tempdir().unwrap();
        let mut mgr = ExtensionManager::load_from(cfg_dir.path().to_path_buf(), None, vec![]);
        mgr.install_catalog_plugin("docs-research").unwrap();
        mgr.update_mcp_tools(
            "context7",
            vec![crate::extensions::mcp::McpToolInfo {
                name: "resolve-library-id".into(),
                description: Some("Resolve library".into()),
                input_schema: None,
            }],
        );

        let defs = mgr.native_mcp_tool_definitions();
        assert!(defs
            .iter()
            .any(|d| d.name == "mcp__context7__resolve-library-id"));
        let reloaded = ExtensionManager::load_from(cfg_dir.path().to_path_buf(), None, vec![]);
        assert!(reloaded
            .native_mcp_tool_definitions()
            .iter()
            .any(|d| d.name == "mcp__context7__resolve-library-id"));
    }

    #[tokio::test]
    async fn syncs_plugins_and_mcps_from_web_export_api() {
        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/plugins/export"))
            .and(header("authorization", "Bearer tok_cli_123"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "schema": "dalang.workspace.plugins.v1",
                "account": "dev@dalangharness.web.id",
                "plugins": [
                    { "id": "github-workflow", "kind": "plugin" },
                    { "id": "mcp-context7", "kind": "mcp" },
                    {
                        "id": "custom-crm-a1b2",
                        "name": "Internal CRM MCP",
                        "kind": "mcp",
                        "personal": true,
                        "endpoint": "https://crm.example.com/mcp",
                        "oauth_provider": "github",
                        "summary": "CRM internal"
                    }
                ]
            })))
            .mount(&server)
            .await;

        let cfg = WebSyncConfig {
            base_url: server.uri(),
            token: "tok_cli_123".into(),
            email: Some("dev@dalangharness.web.id".into()),
            google_linked: true,
        };
        let dbg_cfg = format!("{cfg:?}");
        assert!(!dbg_cfg.contains("tok_cli_123"));
        assert!(dbg_cfg.contains("[REDACTED]"));

        let cfg_dir = tempfile::tempdir().unwrap();
        let mut mgr = ExtensionManager::load_from(cfg_dir.path().to_path_buf(), None, vec![]);
        let summary = sync_plugins_from_web(&mut mgr, &server.uri(), "tok_cli_123")
            .await
            .unwrap();
        assert_eq!(summary.account, "dev@dalangharness.web.id");
        assert_eq!(summary.installed_plugins, vec!["github-workflow"]);
        assert_eq!(summary.installed_mcps, vec!["context7", "custom-crm-a1b2"]);
        assert!(mgr.is_mcp_installed("context7"));
        assert!(mgr.is_mcp_installed("custom-crm-a1b2"));
        // Synced personal MCP must never inherit oauth_provider from the export payload and
        // must stay disabled until the user explicitly enables it.
        let crm = mgr
            .mcp_servers
            .iter()
            .find(|s| s.id == "custom-crm-a1b2")
            .expect("synced custom MCP should be stored");
        assert!(crm.oauth.is_none());
        assert!(!crm.enabled);
    }

    #[test]
    fn backfills_oauth_config_for_legacy_installed_mcps() {
        let cfg_dir = tempfile::tempdir().unwrap();
        let legacy_mcp = serde_json::json!([{
            "id": "vercel",
            "name": "Vercel",
            "description": "Legacy entry without oauth",
            "category": "Developer & Code",
            "transport": { "kind": "http", "url": "https://mcp.vercel.com" },
            "required_env": [],
            "oauth": null,
            "enabled": true,
            "discovered_tools": []
        }]);
        fs::write(
            cfg_dir.path().join("mcp.json"),
            serde_json::to_string_pretty(&legacy_mcp).unwrap(),
        )
        .unwrap();

        let mgr = ExtensionManager::load_from(cfg_dir.path().to_path_buf(), None, vec![]);
        let vercel = mgr
            .mcp_servers
            .iter()
            .find(|s| s.id == "vercel")
            .expect("vercel MCP should be loaded");
        assert_eq!(
            vercel.oauth.as_ref().map(|o| o.provider_id.as_str()),
            Some("vercel")
        );

        let mut legacy_sqlite = McpServerConfig {
            id: "sqlite".into(),
            name: "SQLite".into(),
            description: "desc".into(),
            category: "Data".into(),
            transport: crate::extensions::mcp::McpTransport::Stdio {
                command: "uvx".into(),
                args: vec!["mcp-server-sqlite".into()],
            },
            required_env: vec![],
            oauth: None,
            enabled: true,
            discovered_tools: vec![],
        };
        backfill_curated_mcp_defaults(&mut legacy_sqlite, &featured_mcp_marketplace());
        assert_eq!(
            legacy_sqlite.transport,
            crate::extensions::mcp::McpTransport::Stdio {
                command: "npx".into(),
                args: vec![
                    "-y".into(),
                    "mcp-server-sqlite-npx".into(),
                    ".harness/state.db".into(),
                ],
            }
        );
    }

    #[test]
    fn inspect_mcp_reports_servers_tools_env_redaction_and_context() {
        let dir = tempfile::tempdir().unwrap();
        let mcp_json = serde_json::json!([
            {
                "id": "demo",
                "name": "Demo MCP",
                "description": "Server demo untuk inspeksi",
                "category": "dev",
                "transport": { "kind": "stdio", "command": "npx", "args": ["-y", "demo-mcp", "--token", "sk-super-secret", "--api-key=abc123"] },
                "required_env": ["DEMO_MCP_TOKEN"],
                "enabled": true,
                "discovered_tools": [
                    { "name": "search_docs", "description": "Cari dokumentasi", "input_schema": { "type": "object", "properties": { "q": { "type": "string" }, "limit": { "type": "integer" } } } },
                    { "name": "get_page", "description": "Ambil halaman", "input_schema": { "type": "object", "properties": { "url": { "type": "string" } } } }
                ]
            },
            {
                "id": "off",
                "name": "Nonaktif HTTP",
                "description": "Server nonaktif",
                "category": "web",
                "transport": { "kind": "http", "url": "https://mcp.example.com/mcp?api_key=secret-value&x=1" },
                "required_env": [],
                "enabled": false,
                "discovered_tools": []
            }
        ]);
        std::fs::write(
            dir.path().join("mcp.json"),
            serde_json::to_string_pretty(&mcp_json).unwrap(),
        )
        .unwrap();
        let mgr = ExtensionManager::load_from(dir.path().to_path_buf(), None, vec![]);
        let report = mgr.inspect_mcp();
        assert_eq!(report.total_servers, 2);
        assert_eq!(report.active_servers, 1);
        assert_eq!(report.active_tools, 2);
        assert_eq!(report.total_tools, 2);
        assert!(report.context_chars > 0);
        assert!(report.preamble.contains("demo"));
        assert!(report.preamble.contains("harness-mcp"));
        assert!(report.preamble.contains("search_docs"));

        let demo = report.servers.iter().find(|s| s.id == "demo").unwrap();
        assert!(demo.enabled);
        assert_eq!(demo.transport_kind, "stdio");
        assert!(!demo.endpoint.contains("sk-super-secret"));
        assert!(!demo.endpoint.contains("abc123"));
        assert!(demo.endpoint.contains("***"));
        assert_eq!(demo.tool_count, 2);
        assert_eq!(demo.tools[0].native_name, "mcp__demo__search_docs");
        assert_eq!(demo.tools[0].parameter_count, 2);
        assert_eq!(demo.missing_env, vec!["DEMO_MCP_TOKEN".to_string()]);
        assert!(demo.context_chars > 0);

        let off = report.servers.iter().find(|s| s.id == "off").unwrap();
        assert!(!off.enabled);
        assert_eq!(off.transport_kind, "http");
        assert!(!off.endpoint.contains("secret-value"));
        assert_eq!(off.context_chars, 0);

        // Serializes cleanly for `harness --inspect-mcp --output-format json`.
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"active_servers\":1"));
        assert!(!json.contains("sk-super-secret"));
        assert!(!json.contains("secret-value"));
    }

    #[test]
    fn secret_overlay_overrides_process_env() {
        let key = "HARNESS_TEST_OVERLAY_PRECEDENCE_KEY";
        set_secret_overlay(key, "new-rotated-secret");
        assert_eq!(
            resolve_secret_env(key).as_deref(),
            Some("new-rotated-secret")
        );
    }

    #[tokio::test]
    async fn web_google_login_exchanges_callback_code_for_session_token() {
        use wiremock::matchers::{body_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/cli-exchange"))
            .and(body_json(serde_json::json!({ "code": "cli_code_xyz" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "token": "web_sess_abc",
                "user": {
                    "id": 7,
                    "name": "Harness Dev",
                    "email": "dev@example.com",
                    "google_linked": true
                }
            })))
            .mount(&server)
            .await;

        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        let hit_task = tokio::spawn(async move {
            let auth_url = rx.await.unwrap();
            let parsed = reqwest::Url::parse(&auth_url).unwrap();
            let params: HashMap<String, String> = parsed
                .query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            let cli_port = params.get("cli_port").unwrap();
            let cli_state = params.get("cli_state").unwrap();
            let cb_url = format!(
                "http://127.0.0.1:{cli_port}/callback?code=cli_code_xyz&state={}",
                oauth::percent_encode(cli_state)
            );
            let resp = reqwest::get(cb_url).await.unwrap();
            assert!(resp.status().is_success());
        });

        let (cfg, email) = run_web_google_login_with_hook(&server.uri(), false, move |url| {
            let _ = tx.send(url.to_string());
        })
        .await
        .unwrap();
        hit_task.await.unwrap();

        assert_eq!(email, "dev@example.com");
        assert!(cfg.google_linked);
        assert_eq!(cfg.token, "web_sess_abc");
        assert_eq!(cfg.email.as_deref(), Some("dev@example.com"));
    }

    #[test]
    fn project_skills_can_be_toggled_enabled_and_injected_in_preamble() {
        let cfg_dir = tempfile::tempdir().unwrap();
        let proj_dir = tempfile::tempdir().unwrap();
        let dalang_skill = proj_dir
            .path()
            .join(".dalang")
            .join("skills")
            .join("proj-a");
        let agents_skill = proj_dir
            .path()
            .join(".agents")
            .join("skills")
            .join("proj-b");
        fs::create_dir_all(&dalang_skill).unwrap();
        fs::create_dir_all(&agents_skill).unwrap();
        fs::write(
            dalang_skill.join("SKILL.md"),
            "---\nname: Project Skill A\ndescription: Skill A\n---\nIkuti aturan A.",
        )
        .unwrap();
        fs::write(
            agents_skill.join("SKILL.md"),
            "---\nname: Project Skill B\ndescription: Skill B\n---\nIkuti aturan B.",
        )
        .unwrap();

        let mut mgr = ExtensionManager::load_from(
            cfg_dir.path().to_path_buf(),
            Some(proj_dir.path().to_path_buf()),
            vec![],
        );
        assert_eq!(mgr.skills.len(), 2);
        assert!(mgr.skills.iter().all(|s| !s.enabled));

        assert_eq!(mgr.toggle_skill("proj-a"), Some(true));
        assert!(
            mgr.skills
                .iter()
                .find(|s| s.id == "proj-a")
                .unwrap()
                .enabled
        );
        assert!(mgr.enable_skill_by_name("Project Skill B"));
        assert!(
            mgr.skills
                .iter()
                .find(|s| s.id == "proj-b")
                .unwrap()
                .enabled
        );

        let preamble = mgr.build_system_preamble().unwrap();
        assert!(preamble.contains("Ikuti aturan A."));
        assert!(preamble.contains("Ikuti aturan B."));

        // Reloading from disk preserves enabled state for project skills.
        let reloaded = ExtensionManager::load_from(
            cfg_dir.path().to_path_buf(),
            Some(proj_dir.path().to_path_buf()),
            vec![],
        );
        assert!(reloaded.skills.iter().all(|s| s.enabled));
    }

    #[test]
    fn toggle_and_uninstall_plugin_preserves_shared_mcp_from_other_enabled_plugin() {
        let cfg_dir = tempfile::tempdir().unwrap();
        let plugins_dir = cfg_dir.path().join("plugins");
        let shared_mcp = McpServerConfig {
            id: "shared-mcp".into(),
            name: "Shared MCP".into(),
            description: "Shared".into(),
            category: "Dev".into(),
            transport: crate::extensions::mcp::McpTransport::Http {
                url: "https://example.com/mcp".into(),
            },
            required_env: vec![],
            oauth: None,
            enabled: true,
            discovered_tools: vec![],
        };
        let p1 = PluginManifest {
            id: "plugin-one".into(),
            name: "Plugin One".into(),
            version: "1.0.0".into(),
            category: "Dev".into(),
            description: "One".into(),
            mcp_servers: vec![shared_mcp.clone()],
            skills: vec![],
            oauth: None,
        };
        let p2 = PluginManifest {
            id: "plugin-two".into(),
            name: "Plugin Two".into(),
            version: "1.0.0".into(),
            category: "Dev".into(),
            description: "Two".into(),
            mcp_servers: vec![shared_mcp.clone()],
            skills: vec![],
            oauth: None,
        };
        install_plugin(&plugins_dir, &p1).unwrap();
        install_plugin(&plugins_dir, &p2).unwrap();

        let mut mgr = ExtensionManager::load_from(cfg_dir.path().to_path_buf(), None, vec![]);
        mgr.add_custom_mcp(shared_mcp, &[]);
        assert_eq!(mgr.toggle_plugin("plugin-one"), Some(true));
        assert_eq!(mgr.toggle_plugin("plugin-two"), Some(true));

        // Disabling plugin-one must NOT disable shared-mcp while plugin-two is still enabled.
        assert_eq!(mgr.toggle_plugin("plugin-one"), Some(false));
        assert!(
            mgr.mcp_servers
                .iter()
                .find(|s| s.id == "shared-mcp")
                .unwrap()
                .enabled
        );

        // Uninstalling plugin-one must NOT delete shared-mcp while plugin-two is still enabled.
        mgr.uninstall_plugin("plugin-one").unwrap();
        assert!(mgr.mcp_servers.iter().any(|s| s.id == "shared-mcp"));

        // Disabling and uninstalling the last plugin disables and removes shared-mcp.
        assert_eq!(mgr.toggle_plugin("plugin-two"), Some(false));
        assert!(
            !mgr.mcp_servers
                .iter()
                .find(|s| s.id == "shared-mcp")
                .unwrap()
                .enabled
        );
        mgr.uninstall_plugin("plugin-two").unwrap();
        assert!(!mgr.mcp_servers.iter().any(|s| s.id == "shared-mcp"));
    }

    #[tokio::test]
    async fn check_web_login_classifies_valid_rejected_and_unreachable() {
        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/auth/me"))
            .and(header("authorization", "Bearer tok_ok"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "user": { "id": 1, "name": "Dev", "email": "dev@example.com", "google_linked": true },
                "installed_count": 0,
                "google_enabled": true
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/auth/me"))
            .and(header("authorization", "Bearer tok_revoked"))
            .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
                "error": "Silakan masuk terlebih dahulu."
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/auth/me"))
            .and(header("authorization", "Bearer tok_unlinked"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "user": { "id": 2, "name": "Dev2", "email": "dev2@example.com", "google_linked": false },
                "installed_count": 0,
                "google_enabled": true
            })))
            .mount(&server)
            .await;

        match check_web_login(&server.uri(), "tok_ok").await {
            WebLoginCheck::Valid(info) => {
                assert_eq!(info.email, "dev@example.com");
                assert!(info.google_linked);
            }
            other => panic!("expected Valid, got {other:?}"),
        }
        match check_web_login(&server.uri(), "tok_revoked").await {
            WebLoginCheck::Rejected(_) => {}
            other => panic!("expected Rejected, got {other:?}"),
        }
        match check_web_login(&server.uri(), "tok_unlinked").await {
            WebLoginCheck::Valid(info) => assert!(!info.google_linked),
            other => panic!("expected Valid(unlinked), got {other:?}"),
        }
        // Closed loopback port => Unreachable (offline grace).
        match check_web_login("http://127.0.0.1:9", "tok_ok").await {
            WebLoginCheck::Unreachable(_) => {}
            other => panic!("expected Unreachable, got {other:?}"),
        }
    }
}
