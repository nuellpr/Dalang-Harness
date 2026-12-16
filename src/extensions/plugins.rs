use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::extensions::mcp::McpServerConfig;
use crate::extensions::oauth::OAuthConfig;
use crate::extensions::skills::write_skill_file;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundledSkill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
}

/// Plugin bundle combining MCP servers and Skills as one toggleable unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthConfig>,
    #[serde(default)]
    pub mcp_servers: Vec<McpServerConfig>,
    #[serde(default)]
    pub skills: Vec<BundledSkill>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlugin {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub path: PathBuf,
}

/// Curated plugin catalog bundling popular MCP servers + domain skills.
/// Curated plugin catalog bundled with the binary.
/// Single source of truth: `website/backend/curated_catalog.json` (shared with the Web API).
pub fn featured_plugin_catalog() -> Vec<PluginManifest> {
    #[derive(Deserialize)]
    struct CatalogFile {
        plugins: Vec<PluginManifest>,
    }
    static CATALOG: std::sync::OnceLock<Vec<PluginManifest>> = std::sync::OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let raw = include_str!("../../website/backend/curated_catalog.json");
            serde_json::from_str::<CatalogFile>(raw)
                .expect("katalog plugin bawaan (curated_catalog.json) tidak valid")
                .plugins
        })
        .clone()
}

pub fn is_valid_plugin_id(id: &str) -> bool {
    if id.is_empty()
        || id.len() > 64
        || id == "."
        || id == ".."
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return false;
    }
    !matches!(
        id.to_ascii_lowercase().as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

pub fn install_plugin(
    plugins_dir: &Path,
    manifest: &PluginManifest,
) -> std::io::Result<InstalledPlugin> {
    if !is_valid_plugin_id(&manifest.id) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("ID plugin tidak valid: '{}'", manifest.id),
        ));
    }
    let dir = plugins_dir.join(&manifest.id);
    fs::create_dir_all(&dir)?;
    let manifest_path = dir.join("plugin.json");
    let json =
        serde_json::to_string_pretty(manifest).map_err(|e| std::io::Error::other(e.to_string()))?;
    crate::extensions::atomic_write_file(&manifest_path, json.as_bytes(), false)?;

    let skills_dir = dir.join("skills");
    for s in &manifest.skills {
        let _ = write_skill_file(&skills_dir, &s.id, &s.name, &s.description, &s.instructions);
    }

    Ok(InstalledPlugin {
        manifest: manifest.clone(),
        enabled: true,
        path: manifest_path,
    })
}

pub fn uninstall_plugin(plugins_dir: &Path, plugin_id: &str) -> std::io::Result<()> {
    if !is_valid_plugin_id(plugin_id) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("ID plugin tidak valid: '{plugin_id}'"),
        ));
    }
    let dir = plugins_dir.join(plugin_id);
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

pub fn discover_installed_plugins(plugins_dir: &Path) -> Vec<InstalledPlugin> {
    const MAX_PLUGIN_MANIFEST_BYTES: u64 = 256 * 1024;
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let entry_path = entry.path();
        if fs::symlink_metadata(&entry_path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(true)
        {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().to_string();
        let manifest_path = entry_path.join("plugin.json");
        let Ok(meta) = fs::symlink_metadata(&manifest_path) else {
            continue;
        };
        if meta.file_type().is_symlink()
            || !meta.is_file()
            || meta.len() > MAX_PLUGIN_MANIFEST_BYTES
        {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&manifest_path) {
            if let Ok(manifest) = serde_json::from_str::<PluginManifest>(&raw) {
                if !is_valid_plugin_id(&manifest.id) || manifest.id != dir_name {
                    continue;
                }
                out.push(InstalledPlugin {
                    manifest,
                    enabled: false,
                    path: manifest_path,
                });
            }
        }
    }
    out.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_discovers_and_uninstalls_plugin_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = featured_plugin_catalog();
        let target = &catalog[0];
        let installed = install_plugin(dir.path(), target).unwrap();
        assert!(installed.path.exists());

        let found = discover_installed_plugins(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].manifest.id, target.id);
        assert!(dir
            .path()
            .join(&target.id)
            .join("skills")
            .join(&target.skills[0].id)
            .join("SKILL.md")
            .exists());

        uninstall_plugin(dir.path(), &target.id).unwrap();
        assert!(discover_installed_plugins(dir.path()).is_empty());
    }

    #[test]
    fn featured_plugin_catalog_has_unique_ids() {
        let catalog = featured_plugin_catalog();
        assert!(catalog.len() >= 14);
        let mut seen = std::collections::HashSet::new();
        for p in catalog {
            assert!(seen.insert(p.id.clone()), "Duplicate plugin id: {}", p.id);
        }
    }

    #[test]
    fn rejects_path_traversal_plugin_ids() {
        let dir = tempfile::tempdir().unwrap();
        assert!(uninstall_plugin(dir.path(), "../escape").is_err());
        assert!(uninstall_plugin(dir.path(), "").is_err());
        assert!(uninstall_plugin(dir.path(), "a/b").is_err());

        let mut bad = featured_plugin_catalog()[0].clone();
        bad.id = "../../evil".into();
        assert!(install_plugin(dir.path(), &bad).is_err());

        for reserved in ["con", "NUL", "com1", "LPT9"] {
            assert!(!is_valid_plugin_id(reserved), "{reserved} must be rejected");
        }
    }
}
