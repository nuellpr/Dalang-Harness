use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::provider::ContextFileSnapshot;

/// OpenCode media/read ingestion ceiling is 20 MB (module 405 `Nu=20971520`); text reads are
/// still paginated to 2000 lines / 51200 bytes per call by the read tool.
pub const DEFAULT_MAX_FILE_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum PolicyError {
    #[error("Root proyek tidak valid: {0}")]
    InvalidRoot(String),

    #[error("File tidak ditemukan: {0}")]
    NotFound(String),

    #[error("Path '{0}' berada di luar root proyek dan ditolak.")]
    OutsideRoot(String),

    #[error("Symlink '{0}' mengarah ke luar root proyek dan ditolak.")]
    SymlinkEscape(String),

    #[error("Target '{0}' bukan file reguler.")]
    NotAFile(String),

    #[error("File '{0}' tidak termasuk dalam daftar izin baca.")]
    NotGranted(String),

    #[error("File '{0}' bukan teks UTF-8 yang valid.")]
    NotUtf8(String),

    #[error("Ukuran file '{path}' ({size} byte) melebihi batas {max} byte.")]
    FileTooLarge {
        path: String,
        size: usize,
        max: usize,
    },

    #[error("Kesalahan I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// Computes lowercase hex SHA-256 of bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Returns `true` if a path segment refers to a sensitive internal/secret entry
/// (case-insensitive, stripping Windows trailing spaces/dots, and rejecting NTFS ADS `:`).
/// Covers VCS/agent internals, dotenv files, private keys, credential stores, and common
/// secret-bearing config files so read-only tools cannot silently exfiltrate them.
pub fn is_sensitive_segment(seg: &str) -> bool {
    if seg.contains(':') {
        return true;
    }
    let cleaned = seg.trim_end_matches([' ', '.']).to_ascii_lowercase();
    if cleaned.is_empty() {
        return false;
    }
    if cleaned == ".git"
        || cleaned == ".harness"
        || cleaned == ".dalang"
        || cleaned == ".env"
        || cleaned.starts_with(".env.")
    {
        return true;
    }
    const SENSITIVE_NAMES: [&str; 18] = [
        ".envrc",
        ".npmrc",
        ".netrc",
        ".git-credentials",
        ".htpasswd",
        ".pypirc",
        ".pgpass",
        ".aws",
        ".ssh",
        ".gnupg",
        ".kube",
        ".docker",
        ".vault-token",
        ".s3cfg",
        ".boto",
        "kubeconfig",
        "id_rsa",
        "id_ed25519",
    ];
    if SENSITIVE_NAMES.contains(&cleaned.as_str()) {
        return true;
    }
    if cleaned.starts_with("id_rsa")
        || cleaned.starts_with("id_dsa")
        || cleaned.starts_with("id_ecdsa")
        || cleaned.starts_with("id_ed25519")
    {
        return true;
    }
    const SENSITIVE_EXTS: [&str; 9] = [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
        ".ppk",
        ".ovpn",
    ];
    if SENSITIVE_EXTS.iter().any(|ext| cleaned.ends_with(ext)) {
        return true;
    }
    if cleaned.ends_with(".tfstate")
        || cleaned.contains(".tfstate.")
        || cleaned.ends_with(".tfvars")
    {
        return true;
    }
    // Secret/credential names are blocked when they are config/data files (e.g.
    // credentials.json, secrets.yaml, client_secret.json) but not directories or regular
    // source files such as `credentials.rs` or `src/secrets/mod.rs`.
    let is_config_like = cleaned.contains('.')
        && [
            ".json",
            ".yaml",
            ".yml",
            ".toml",
            ".ini",
            ".env",
            ".txt",
            ".conf",
            ".cfg",
            ".properties",
            ".xml",
        ]
        .iter()
        .any(|ext| cleaned.ends_with(ext));
    is_config_like
        && (cleaned.contains("credential")
            || cleaned.contains("secret")
            || cleaned.starts_with("service-account"))
}

/// Returns `true` if any segment of a relative path is sensitive.
pub fn is_sensitive_rel_path(rel: &str) -> bool {
    rel.split(['/', '\\']).any(is_sensitive_segment)
}

/// Normalizes a relative path string to forward slashes, collapsing `.` and empty (`//`) segments.
pub fn normalize_rel_path(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    s.split('/')
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Enforces project root boundaries, symlink containment, and explicit per-file read grants.
/// Note: a read grant here NEVER implies automatic write permission.
#[derive(Debug, Clone)]
pub struct ContextPolicy {
    root: PathBuf,
    granted_files: BTreeSet<String>,
    max_file_bytes: usize,
}

impl ContextPolicy {
    pub fn new(root: &Path) -> Result<Self, PolicyError> {
        let canonical = fs::canonicalize(root)
            .map_err(|e| PolicyError::InvalidRoot(format!("{}: {e}", root.display())))?;
        if !canonical.is_dir() {
            return Err(PolicyError::InvalidRoot(format!(
                "{} bukan direktori",
                canonical.display()
            )));
        }
        Ok(Self {
            root: canonical,
            granted_files: BTreeSet::new(),
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
        })
    }

    pub fn with_max_file_bytes(mut self, max_bytes: usize) -> Self {
        self.max_file_bytes = max_bytes;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn max_file_bytes(&self) -> usize {
        self.max_file_bytes
    }

    /// Validates that `candidate` (relative to root or absolute) resolves inside `self.root`,
    /// does not escape via symlink, and points to an existing regular file.
    pub fn validate_candidate(&self, candidate: &Path) -> Result<(PathBuf, String), PolicyError> {
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.root.join(candidate)
        };

        let symlink_meta = fs::symlink_metadata(&joined)
            .map_err(|_| PolicyError::NotFound(candidate.display().to_string()))?;
        let is_symlink = symlink_meta.file_type().is_symlink();

        let canonical = fs::canonicalize(&joined)
            .map_err(|_| PolicyError::NotFound(candidate.display().to_string()))?;

        if !canonical.starts_with(&self.root) {
            if is_symlink {
                return Err(PolicyError::SymlinkEscape(candidate.display().to_string()));
            }
            return Err(PolicyError::OutsideRoot(candidate.display().to_string()));
        }

        // Also check any intermediate directory component symlink that might escape.
        if !canonical.is_file() {
            return Err(PolicyError::NotAFile(candidate.display().to_string()));
        }

        let rel_norm = {
            let rel = canonical
                .strip_prefix(&self.root)
                .map_err(|_| PolicyError::OutsideRoot(candidate.display().to_string()))?;
            normalize_rel_path(rel)
        };

        Ok((canonical, rel_norm))
    }

    /// Grants read permission for a validated file inside the project root.
    pub fn grant_file(&mut self, candidate: &Path) -> Result<String, PolicyError> {
        let (_, rel) = self.validate_candidate(candidate)?;
        if is_sensitive_rel_path(&rel) {
            return Err(PolicyError::OutsideRoot(rel));
        }
        self.granted_files.insert(rel.clone());
        Ok(rel)
    }

    pub fn revoke_file(&mut self, relative_path: &str) -> bool {
        let norm = normalize_rel_path(Path::new(relative_path));
        self.granted_files.remove(&norm)
    }

    pub fn is_granted(&self, relative_path: &str) -> bool {
        let norm = normalize_rel_path(Path::new(relative_path));
        self.granted_files.contains(&norm)
    }

    pub fn granted_paths(&self) -> Vec<String> {
        self.granted_files.iter().cloned().collect()
    }

    /// Re-validates a target relative path against BOTH root containment and the grant list.
    pub fn validate_granted_target(&self, relative_path: &str) -> Result<PathBuf, PolicyError> {
        let norm = normalize_rel_path(Path::new(relative_path));
        if is_sensitive_rel_path(&norm) {
            return Err(PolicyError::OutsideRoot(norm));
        }
        if !self.granted_files.contains(&norm) {
            return Err(PolicyError::NotGranted(norm));
        }
        let (canonical, resolved_rel) = self.validate_candidate(Path::new(&norm))?;
        if is_sensitive_rel_path(&resolved_rel) {
            return Err(PolicyError::OutsideRoot(resolved_rel));
        }
        if !self.granted_files.contains(&resolved_rel) {
            return Err(PolicyError::NotGranted(resolved_rel));
        }
        Ok(canonical)
    }

    /// Validates a safe target path for creating a brand-new file inside `self.root`.
    /// Rejects path traversal, escaping symlink ancestors, existing files, and `.env`/`.git`/`.harness`/`.dalang`.
    pub fn validate_new_file_target(
        &self,
        relative_path: &str,
    ) -> Result<(PathBuf, String), PolicyError> {
        let raw = Path::new(relative_path);
        if raw.is_absolute() || relative_path.trim().is_empty() {
            return Err(PolicyError::OutsideRoot(relative_path.to_string()));
        }
        let norm = normalize_rel_path(raw);
        let mut segments = Vec::new();
        for comp in Path::new(&norm).components() {
            match comp {
                std::path::Component::Normal(s) => {
                    let seg = s.to_string_lossy();
                    if is_sensitive_segment(seg.as_ref()) {
                        return Err(PolicyError::OutsideRoot(norm));
                    }
                    segments.push(seg.into_owned());
                }
                std::path::Component::CurDir => {}
                _ => return Err(PolicyError::OutsideRoot(norm)),
            }
        }
        if segments.is_empty() {
            return Err(PolicyError::OutsideRoot(norm));
        }

        let clean_norm = segments.join("/");
        let target = self.root.join(&clean_norm);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(PolicyError::NotGranted(format!(
                "{clean_norm} (file sudah ada; harus dipilih di konteks baca terlebih dahulu)"
            )));
        }

        // Verify the nearest existing ancestor (including dangling symlinks) resolves inside `self.root`
        // and does not resolve into a sensitive directory (e.g., `.git`, `.harness`, `.dalang`).
        let mut ancestor = target.parent();
        while let Some(dir) = ancestor {
            if let Ok(meta) = fs::symlink_metadata(dir) {
                let canon_dir = if meta.file_type().is_symlink() {
                    let Ok(c) = fs::canonicalize(dir) else {
                        return Err(PolicyError::SymlinkEscape(clean_norm));
                    };
                    c
                } else {
                    fs::canonicalize(dir)?
                };
                if !canon_dir.starts_with(&self.root) {
                    return Err(PolicyError::SymlinkEscape(clean_norm));
                }
                if let Ok(rel_ancestor) = canon_dir.strip_prefix(&self.root) {
                    let rel_str = normalize_rel_path(rel_ancestor);
                    if !rel_str.is_empty() && is_sensitive_rel_path(&rel_str) {
                        return Err(PolicyError::SymlinkEscape(clean_norm));
                    }
                }
                break;
            }
            ancestor = dir.parent();
        }

        Ok((target, clean_norm))
    }

    /// Reads a granted file as UTF-8 text and computes its SHA-256 snapshot hash.
    pub fn read_granted_file(
        &self,
        relative_path: &str,
    ) -> Result<ContextFileSnapshot, PolicyError> {
        let norm = normalize_rel_path(Path::new(relative_path));
        let canonical = self.validate_granted_target(&norm)?;
        let meta_len = fs::metadata(&canonical)?.len();
        if meta_len > self.max_file_bytes as u64 {
            return Err(PolicyError::FileTooLarge {
                path: norm,
                size: usize::try_from(meta_len).unwrap_or(usize::MAX),
                max: self.max_file_bytes,
            });
        }
        let bytes = fs::read(&canonical)?;
        if bytes.len() > self.max_file_bytes {
            return Err(PolicyError::FileTooLarge {
                path: norm,
                size: bytes.len(),
                max: self.max_file_bytes,
            });
        }
        let content = String::from_utf8(bytes).map_err(|_| PolicyError::NotUtf8(norm.clone()))?;
        let sha256 = sha256_hex(content.as_bytes());
        Ok(ContextFileSnapshot {
            relative_path: norm,
            content,
            sha256,
        })
    }

    /// Reads all currently granted files in deterministic sorted order.
    /// Grants that no longer resolve to a readable file (deleted externally, replaced by a
    /// symlink escaping the root, no longer UTF-8, or oversized) are skipped instead of failing
    /// the whole operation, so one stale grant can never brick the session.
    pub fn read_all_granted(&self) -> Result<Vec<ContextFileSnapshot>, PolicyError> {
        let mut snapshots = Vec::with_capacity(self.granted_files.len());
        for rel in &self.granted_files {
            if let Ok(snapshot) = self.read_granted_file(rel) {
                snapshots.push(snapshot);
            }
        }
        Ok(snapshots)
    }

    /// Drops grants whose files no longer exist / are no longer readable; returns removed paths.
    pub fn prune_stale_grants(&mut self) -> Vec<String> {
        let stale: Vec<String> = self
            .granted_files
            .iter()
            .filter(|rel| self.read_granted_file(rel).is_err())
            .cloned()
            .collect();
        for rel in &stale {
            self.granted_files.remove(rel);
        }
        stale
    }

    /// Lists candidate files inside the project root, skipping common build/VCS dirs,
    /// `.gitignore` entries, and escaping symlinks.
    pub fn discover_project_files(&self) -> Vec<String> {
        let mut out = Vec::new();
        let gitignore = load_gitignore_rules(&self.root, "");
        self.walk_dir(&self.root, &gitignore, &mut out);
        out.sort();
        out.dedup();
        out
    }

    fn walk_dir(&self, dir: &Path, gitignore: &[String], out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            let lower = name_str.to_ascii_lowercase();
            if is_sensitive_segment(name_str.as_ref())
                || matches!(
                    lower.as_str(),
                    "target"
                        | "node_modules"
                        | ".venv"
                        | "venv"
                        | "dist"
                        | "build"
                        | ".next"
                        | ".nuxt"
                        | "__pycache__"
                        | ".pytest_cache"
                        | ".mypy_cache"
                        | ".turbo"
                        | "coverage"
                        | "vendor"
                )
            {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let is_dir = meta.file_type().is_dir();
            #[cfg(windows)]
            let is_reparse_point = {
                use std::os::windows::fs::MetadataExt;
                (meta.file_attributes() & 0x0400) != 0
            };
            #[cfg(not(windows))]
            let is_reparse_point = false;
            let rel_approx = path
                .strip_prefix(&self.root)
                .map(normalize_rel_path)
                .unwrap_or_else(|_| name_str.to_string());
            if is_path_or_ancestor_gitignored(&rel_approx, gitignore) {
                continue;
            }
            if is_dir {
                if !is_reparse_point {
                    // Nested `.gitignore` files add rules scoped to their own directory.
                    let child_rules = load_gitignore_rules(&path, &rel_approx);
                    if child_rules.is_empty() {
                        self.walk_dir(&path, gitignore, out);
                    } else {
                        let mut merged = gitignore.to_vec();
                        merged.extend(child_rules);
                        self.walk_dir(&path, &merged, out);
                    }
                }
            } else if meta.file_type().is_symlink() || is_reparse_point {
                if let Ok((_, rel)) = self.validate_candidate(&path) {
                    if !is_sensitive_rel_path(&rel)
                        && !is_path_or_ancestor_gitignored(&rel, gitignore)
                    {
                        out.push(rel);
                    }
                }
            } else if meta.file_type().is_file() && !is_sensitive_rel_path(&rel_approx) {
                out.push(rel_approx);
            }
        }
    }
}

/// Loads `<dir>/.gitignore` and converts each pattern into a root-relative rule.
/// `rel_prefix` is the directory's path relative to the project root (empty for root).
fn load_gitignore_rules(dir: &Path, rel_prefix: &str) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(dir.join(".gitignore")) else {
        return Vec::new();
    };
    let mut rules = Vec::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (negated, pat) = if let Some(rest) = line.strip_prefix('!') {
            (true, rest)
        } else {
            (false, line)
        };
        let pat = pat.replace('\\', "/");
        if pat.is_empty() {
            continue;
        }
        let scoped = if pat.starts_with('/') {
            // Anchored to the directory that contains this `.gitignore`.
            if rel_prefix.is_empty() {
                pat.clone()
            } else {
                format!("{rel_prefix}{pat}")
            }
        } else if rel_prefix.is_empty() {
            pat.clone()
        } else if pat.contains('/') {
            // A slash anywhere else also anchors to the `.gitignore`'s directory.
            format!("{rel_prefix}/{pat}")
        } else {
            // Bare names match at any depth below this directory.
            format!("{rel_prefix}/**/{pat}")
        };
        if negated {
            rules.push(format!("!{scoped}"));
        } else {
            rules.push(scoped);
        }
    }
    rules
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn is_path_or_ancestor_gitignored(rel_path: &str, patterns: &[String]) -> bool {
    let mut prefix = String::new();
    let parts: Vec<&str> = rel_path.split('/').collect();
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 {
            prefix.push('/');
        }
        prefix.push_str(part);
        let is_dir = idx + 1 < parts.len();
        if is_gitignored(&prefix, part, is_dir, patterns) {
            return true;
        }
    }
    false
}

fn is_gitignored(rel_path: &str, name: &str, is_dir: bool, patterns: &[String]) -> bool {
    let mut ignored = false;
    for raw_line in patterns {
        let (negated, raw_pat) = if let Some(rest) = raw_line.strip_prefix('!') {
            (true, rest)
        } else {
            (false, raw_line.as_str())
        };
        let dir_only = raw_pat.ends_with('/');
        if dir_only && !is_dir {
            continue;
        }
        let anchored = raw_pat.starts_with('/');
        let pat = raw_pat.trim_start_matches('/').trim_end_matches('/');
        if pat.is_empty() {
            continue;
        }

        let matched = if anchored || pat.contains('/') {
            glob_match(pat, rel_path)
                || rel_path.starts_with(&format!("{pat}/"))
                || pat
                    .strip_suffix("/*")
                    .is_some_and(|dir| rel_path.starts_with(&format!("{dir}/")))
                || pat.strip_suffix("/**").is_some_and(|base| {
                    let pfx = format!("{base}/");
                    rel_path.starts_with(&pfx) || glob_match(&format!("{base}/**/*"), rel_path)
                })
        } else {
            glob_match(pat, name) || glob_match(pat, rel_path)
        };

        if matched {
            ignored = !negated;
        }
    }
    ignored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_and_reads_file_inside_root() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("hello.txt"), "halo dunia").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        let rel = policy.grant_file(Path::new("hello.txt")).unwrap();
        assert_eq!(rel, "hello.txt");

        let snap = policy.read_granted_file("hello.txt").unwrap();
        assert_eq!(snap.content, "halo dunia");
        assert_eq!(snap.sha256, sha256_hex(b"halo dunia"));
    }

    #[test]
    fn rejects_ungranted_and_outside_root_paths() {
        let outer = tempfile::tempdir().unwrap();
        let project = outer.path().join("proj");
        fs::create_dir(&project).unwrap();
        fs::write(outer.path().join("secret.txt"), "rahasia").unwrap();
        fs::write(project.join("a.txt"), "isi a").unwrap();

        let mut policy = ContextPolicy::new(&project).unwrap();
        let err = policy.grant_file(Path::new("../secret.txt")).unwrap_err();
        assert!(matches!(err, PolicyError::OutsideRoot(_)));

        let err2 = policy.read_granted_file("a.txt").unwrap_err();
        assert!(matches!(err2, PolicyError::NotGranted(_)));
    }

    #[test]
    fn discover_skips_dotenv_and_internal_dirs() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".env"), "SECRET=1").unwrap();
        fs::write(dir.path().join(".env.local"), "SECRET=2").unwrap();
        fs::write(dir.path().join("src.rs"), "fn ok() {}").unwrap();

        let policy = ContextPolicy::new(dir.path()).unwrap();
        let files = policy.discover_project_files();
        assert_eq!(files, vec!["src.rs"]);
    }

    #[test]
    fn discover_respects_gitignore_and_common_build_dirs() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".gitignore"),
            "# comment\n*.log\nout/\ncustom_secret.txt\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join(".venv/lib")).unwrap();
        fs::create_dir_all(dir.path().join("out")).unwrap();
        fs::write(dir.path().join(".venv/lib/site.py"), "x = 1").unwrap();
        fs::write(dir.path().join("out/bundle.js"), "console.log(1)").unwrap();
        fs::write(dir.path().join("debug.log"), "noise").unwrap();
        fs::write(dir.path().join("custom_secret.txt"), "hidden").unwrap();
        fs::write(dir.path().join("main.rs"), "fn main() {}").unwrap();

        let policy = ContextPolicy::new(dir.path()).unwrap();
        let files = policy.discover_project_files();
        assert_eq!(files, vec![".gitignore", "main.rs"]);
    }

    #[test]
    fn blocks_case_variant_sensitive_paths_and_glob_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".gitignore"),
            "secrets/*\n.env*\n!keep.env\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("secrets")).unwrap();
        fs::write(dir.path().join("secrets/key.txt"), "x").unwrap();
        fs::write(dir.path().join("keep.env"), "ok").unwrap();
        fs::write(dir.path().join("src.rs"), "fn ok() {}").unwrap();

        let policy = ContextPolicy::new(dir.path()).unwrap();
        assert!(policy.validate_new_file_target(".ENV").is_err());
        assert!(policy
            .validate_new_file_target(".GIT/hooks/pre-commit")
            .is_err());
        assert!(policy.validate_new_file_target(".env.").is_err());
        let (_, norm) = policy.validate_new_file_target("sub/./a.txt").unwrap();
        assert_eq!(norm, "sub/a.txt");

        let files = policy.discover_project_files();
        assert!(files.contains(&"src.rs".to_string()));
        assert!(!files.contains(&"secrets/key.txt".to_string()));
    }

    #[test]
    fn nested_gitignore_rules_apply_to_their_subtree() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".gitignore"), "*.log\n").unwrap();
        fs::create_dir_all(dir.path().join("packages/web/src")).unwrap();
        fs::create_dir_all(dir.path().join("packages/web/dist")).unwrap();
        fs::write(
            dir.path().join("packages/web/.gitignore"),
            "dist/\n/generated.txt\n*.snap\n!keep.snap\n",
        )
        .unwrap();
        fs::write(dir.path().join("packages/web/src/app.ts"), "export {}").unwrap();
        fs::write(dir.path().join("packages/web/src/app.log"), "noise").unwrap();
        fs::write(dir.path().join("packages/web/src/ui.snap"), "noise").unwrap();
        fs::write(dir.path().join("packages/web/src/keep.snap"), "keep").unwrap();
        fs::write(dir.path().join("packages/web/generated.txt"), "noise").unwrap();
        fs::write(dir.path().join("packages/web/dist/bundle.js"), "noise").unwrap();
        fs::write(dir.path().join("generated.txt"), "root file").unwrap();

        let policy = ContextPolicy::new(dir.path()).unwrap();
        let files = policy.discover_project_files();
        assert!(files.contains(&"packages/web/src/app.ts".to_string()));
        assert!(files.contains(&"packages/web/src/keep.snap".to_string()));
        assert!(files.contains(&"generated.txt".to_string()));
        assert!(!files.contains(&"packages/web/src/app.log".to_string()));
        assert!(!files.contains(&"packages/web/src/ui.snap".to_string()));
        assert!(!files.contains(&"packages/web/generated.txt".to_string()));
        assert!(!files.contains(&"packages/web/dist/bundle.js".to_string()));
    }

    #[test]
    fn fast_walk_discovers_nested_files_and_skips_sensitive() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src/nested")).unwrap();
        fs::write(dir.path().join("src/nested/mod.rs"), "pub fn f() {}").unwrap();
        fs::write(dir.path().join("src/nested/.env.secret"), "NO").unwrap();

        let policy = ContextPolicy::new(dir.path()).unwrap();
        let files = policy.discover_project_files();
        assert_eq!(files, vec!["src/nested/mod.rs"]);
    }

    #[test]
    fn normalizes_dot_and_double_slash_rejects_ads_and_checks_size_before_read() {
        assert_eq!(
            normalize_rel_path(Path::new("././src//./mod.rs")),
            "src/mod.rs"
        );
        assert_eq!(normalize_rel_path(Path::new("a\\b\\.\\c.txt")), "a/b/c.txt");
        assert!(is_sensitive_segment("foo.txt:ads"));
        assert!(is_sensitive_rel_path("sub/file.txt::$DATA"));

        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("big.txt"), "0123456789abcdef").unwrap();

        let mut policy = ContextPolicy::new(dir.path())
            .unwrap()
            .with_max_file_bytes(8);
        assert!(policy.validate_new_file_target("note.txt:hidden").is_err());
        assert!(policy.validate_new_file_target("sub/a.txt:$DATA").is_err());

        policy.grant_file(Path::new("big.txt")).unwrap();
        let err = policy.read_granted_file("././big.txt").unwrap_err();
        assert!(matches!(
            err,
            PolicyError::FileTooLarge {
                size: 16,
                max: 8,
                ..
            }
        ));

        assert!(is_path_or_ancestor_gitignored(
            "out/secret.txt",
            &["out/".to_string()]
        ));
        assert!(is_path_or_ancestor_gitignored(
            "sub/debug.log",
            &["*.log".to_string()]
        ));
        assert!(!is_path_or_ancestor_gitignored(
            "src/lib.rs",
            &["out/".to_string(), "*.log".to_string()]
        ));
    }

    #[test]
    fn blocks_private_keys_credential_stores_and_secret_configs_but_not_source_files() {
        for rel in [
            "deploy/prod.pem",
            "certs/server.key",
            ".envrc",
            ".npmrc",
            "home/.netrc",
            ".git-credentials",
            "ssh/id_rsa",
            "ssh/id_ed25519.bak",
            "kubeconfig",
            ".aws/credentials",
            "credentials.json",
            "config/secrets.yaml",
            "client_secret.json",
            "terraform.tfstate",
            "infra/prod.tfvars",
            "service-account-prod.json",
        ] {
            assert!(is_sensitive_rel_path(rel), "expected {rel} to be blocked");
        }
        for rel in [
            "src/credentials.rs",
            "src/secrets/mod.rs",
            "src/key.rs",
            "docs/secrets.md",
            "src/lib.rs",
        ] {
            assert!(
                !is_sensitive_rel_path(rel),
                "expected {rel} to remain readable"
            );
        }
    }

    #[test]
    fn read_all_granted_skips_missing_or_unreadable_files_instead_of_failing() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("keep.txt"), "masih ada").unwrap();
        fs::write(dir.path().join("gone.txt"), "akan dihapus").unwrap();

        let mut policy = ContextPolicy::new(dir.path()).unwrap();
        policy.grant_file(Path::new("keep.txt")).unwrap();
        policy.grant_file(Path::new("gone.txt")).unwrap();
        fs::remove_file(dir.path().join("gone.txt")).unwrap();

        let snaps = policy.read_all_granted().expect("tolerant read");
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].relative_path, "keep.txt");

        let stale = policy.prune_stale_grants();
        assert_eq!(stale, vec!["gone.txt".to_string()]);
        assert!(!policy.is_granted("gone.txt"));
        assert!(policy.is_granted("keep.txt"));
    }
}
