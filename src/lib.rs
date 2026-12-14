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

/// Formats a canonical path for display (strips Windows verbatim `\\?\` and `\\?\UNC\` prefixes if present).
pub fn display_root(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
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

    #[test]
    fn display_root_handles_verbatim_and_unc_prefixes() {
        assert_eq!(
            display_root(Path::new(r"\\?\UNC\server\share\proj")),
            r"\\server\share\proj"
        );
        assert_eq!(
            display_root(Path::new(r"\\?\C:\Users\dev\proj")),
            r"C:\Users\dev\proj"
        );
        assert_eq!(display_root(Path::new("/home/dev/proj")), "/home/dev/proj");
    }
}
