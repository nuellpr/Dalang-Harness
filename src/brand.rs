//! Central branding, path and environment compatibility helpers.
//!
//! Harness keeps reading legacy `~/.dalang` config and `DALANG_*` environment
//! variables so existing installations keep working after the rebrand.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

pub const APP_NAME: &str = "Harness";
pub const BIN_NAME: &str = "harness";
pub const TAGLINE: &str = "Satu Harness, semua model.";
pub const CONFIG_DIR_NAME: &str = ".harness";
pub const LEGACY_CONFIG_DIR_NAME: &str = ".dalang";
pub const PROJECT_DIR_NAME: &str = ".harness";
pub const LEGACY_PROJECT_DIR_NAME: &str = ".dalang";
pub const ENV_PREFIX: &str = "HARNESS_";
pub const LEGACY_ENV_PREFIX: &str = "DALANG_";

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// Marks process start for optional startup tracing (`HARNESS_TRACE_STARTUP=1`).
pub fn mark_process_start() {
    let _ = PROCESS_START.get_or_init(Instant::now);
}

/// Prints elapsed milliseconds to stderr when `HARNESS_TRACE_STARTUP` is set.
pub fn startup_trace(stage: &str) {
    if std::env::var_os("HARNESS_TRACE_STARTUP").is_none() {
        return;
    }
    let elapsed_ms = PROCESS_START
        .get_or_init(Instant::now)
        .elapsed()
        .as_secs_f64()
        * 1000.0;
    eprintln!("[harness-startup] {elapsed_ms:7.1} ms  {stage}");
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// Global config directory: `~/.harness`.
pub fn config_dir() -> Option<PathBuf> {
    home_dir().map(|h| h.join(CONFIG_DIR_NAME))
}

/// Legacy global config directory: `~/.dalang`.
pub fn legacy_config_dir() -> Option<PathBuf> {
    home_dir().map(|h| h.join(LEGACY_CONFIG_DIR_NAME))
}

/// Returns the legacy counterpart of a Harness/Dalang env var name, if any.
/// `HARNESS_OPENAI_API_KEY` <-> `DALANG_OPENAI_API_KEY`.
pub fn legacy_env_key(key: &str) -> Option<String> {
    if let Some(rest) = key.strip_prefix(ENV_PREFIX) {
        return Some(format!("{LEGACY_ENV_PREFIX}{rest}"));
    }
    key.strip_prefix(LEGACY_ENV_PREFIX)
        .map(|rest| format!("{ENV_PREFIX}{rest}"))
}

/// Reads an env var by its Harness name, falling back to the legacy `DALANG_*`
/// spelling when the new variable is unset.
pub fn env_var(key: &str) -> Option<String> {
    if let Ok(v) = std::env::var(key) {
        if !v.trim().is_empty() {
            return Some(v);
        }
    }
    legacy_env_key(key)
        .and_then(|legacy| std::env::var(legacy).ok().filter(|v| !v.trim().is_empty()))
}

/// Reads a config file from the primary path, falling back to the same file
/// name inside `~/.dalang` when the primary is missing (migration support).
pub fn read_config_file_with_legacy(primary: &Path, file_name: &str) -> Option<String> {
    if let Ok(raw) = std::fs::read_to_string(primary.join(file_name)) {
        return Some(raw);
    }
    let legacy_dir = legacy_config_dir()?;
    if legacy_dir == primary {
        return None;
    }
    std::fs::read_to_string(legacy_dir.join(file_name)).ok()
}

/// True when `path` is the default `~/.harness` config directory.
pub fn is_default_config_dir(path: &Path) -> bool {
    config_dir().is_some_and(|dir| dir == path)
}

/// Project state directory: `<root>/.harness`.
pub fn project_state_dir(root: &Path) -> PathBuf {
    root.join(PROJECT_DIR_NAME)
}

/// Legacy project state directory: `<root>/.dalang`.
pub fn legacy_project_state_dir(root: &Path) -> PathBuf {
    root.join(LEGACY_PROJECT_DIR_NAME)
}

/// Picks the project state directory to use: `.harness` when it exists or when
/// there is no legacy directory, otherwise the existing `.dalang` (so old
/// sessions/plugins keep working without a destructive migration).
pub fn existing_project_state_dir(root: &Path) -> PathBuf {
    let primary = project_state_dir(root);
    if primary.exists() {
        return primary;
    }
    let legacy = legacy_project_state_dir(root);
    if legacy.exists() {
        return legacy;
    }
    primary
}

/// Default SQLite state DB path for a project, preferring `.harness/state.db`
/// and falling back to an existing `.dalang/state.db`.
pub fn project_state_db_path(root: &Path) -> PathBuf {
    existing_project_state_dir(root).join("state.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_env_key_maps_both_directions() {
        assert_eq!(
            legacy_env_key("HARNESS_OPENAI_API_KEY").as_deref(),
            Some("DALANG_OPENAI_API_KEY")
        );
        assert_eq!(
            legacy_env_key("DALANG_WEB_TOKEN").as_deref(),
            Some("HARNESS_WEB_TOKEN")
        );
        assert_eq!(legacy_env_key("DEEPSEEK_API_KEY"), None);
    }

    #[test]
    fn project_state_dir_falls_back_to_existing_legacy_dir() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(existing_project_state_dir(root), root.join(".harness"));
        std::fs::create_dir_all(root.join(".dalang")).unwrap();
        assert_eq!(existing_project_state_dir(root), root.join(".dalang"));
        std::fs::create_dir_all(root.join(".harness")).unwrap();
        assert_eq!(existing_project_state_dir(root), root.join(".harness"));
    }
}
