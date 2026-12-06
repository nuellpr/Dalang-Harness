pub mod change;
pub mod context;
pub mod extensions;
pub mod provider;
pub mod session;
pub mod tools;
pub mod ui;
pub mod usage;

use std::path::{Path, PathBuf};

/// Resolves and canonicalizes the active working directory as the project root.
pub fn resolve_project_root(dir: Option<&Path>) -> std::io::Result<PathBuf> {
    let base = match dir {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir()?,
    };
    std::fs::canonicalize(base)
}

/// Formats a canonical path for display (strips Windows verbatim `\\?\` prefix if present).
pub fn display_root(path: &Path) -> String {
    let raw = path.to_string_lossy();
    raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_given_directory_as_canonical_root() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = resolve_project_root(Some(dir.path())).expect("canonical root");
        assert!(root.is_absolute());
        assert_eq!(root, std::fs::canonicalize(dir.path()).unwrap());
    }
}
