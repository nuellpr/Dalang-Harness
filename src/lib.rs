pub mod activity;
pub mod auth_cli;
pub mod brand;
pub mod change;
pub mod context;
pub mod doctor;
pub mod extensions;
pub mod gui;
pub mod provider;
pub mod session;
pub mod settings;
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

/// Strips terminal control characters (C0/C1/DEL) except newline, carriage return, and tab.
/// Prevents untrusted model output or file excerpts from injecting ANSI/OSC escape sequences.
pub fn sanitize_terminal_text(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .collect()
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

    #[test]
    fn sanitize_terminal_text_strips_escape_sequences_but_keeps_layout() {
        let raw = "ok\x1b]52;c;ZXZpbA==\x07\nline2\tcol\x7f\u{9b}31m";
        let cleaned = sanitize_terminal_text(raw);
        assert_eq!(cleaned, "ok]52;c;ZXZpbA==\nline2\tcol31m");
        assert!(!cleaned
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')));
    }
}
