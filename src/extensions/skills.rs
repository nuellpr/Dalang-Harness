use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::extensions::oauth::OAuthConfig;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillOrigin {
    Project,
    Global,
    Plugin(String),
}

impl SkillOrigin {
    pub fn label(&self) -> String {
        match self {
            SkillOrigin::Project => "proyek".into(),
            SkillOrigin::Global => "global".into(),
            SkillOrigin::Plugin(pid) => format!("plugin:{pid}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub instructions: String,
    pub origin: SkillOrigin,
    pub enabled: bool,
    pub oauth: Option<OAuthConfig>,
}

fn strip_outer_quotes(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        return &trimmed[1..trimmed.len() - 1];
    }
    trimmed
}

/// Parses optional OAuth frontmatter fields (`oauth_provider`, `oauth_authorize_url`, `oauth_token_url`, `oauth_scopes`).
pub fn parse_skill_oauth(raw: &str) -> Option<OAuthConfig> {
    let normalized = raw.replace("\r\n", "\n");
    let trimmed = normalized.trim_start_matches('\u{feff}');
    let after_open = trimmed.strip_prefix("---\n")?;
    let mut fm_end = None;
    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        if line.trim_end_matches('\n') == "---" {
            fm_end = Some(offset);
            break;
        }
        offset += line.len();
    }
    let frontmatter = &after_open[..fm_end?];
    let mut provider_id = None;
    let mut authorize_url = None;
    let mut token_url = None;
    let mut scopes = Vec::new();
    for line in frontmatter.lines() {
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = strip_outer_quotes(v);
            if val.is_empty() {
                continue;
            }
            match key {
                "oauth_provider" => provider_id = Some(val.to_string()),
                "oauth_authorize_url" => authorize_url = Some(val.to_string()),
                "oauth_token_url" => token_url = Some(val.to_string()),
                "oauth_scopes" => {
                    scopes = val
                        .split([',', ' '])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                }
                _ => {}
            }
        }
    }
    provider_id.map(|pid| OAuthConfig {
        provider_id: pid,
        authorize_url,
        token_url,
        client_id: None,
        scopes,
        env_token_var: None,
    })
}

/// Parses optional YAML frontmatter (`name:` and `description:`) and body from a `SKILL.md` file.
pub fn parse_skill_markdown(fallback_id: &str, raw: &str) -> (String, String, String) {
    let normalized = raw.replace("\r\n", "\n");
    let trimmed = normalized.trim_start_matches('\u{feff}');
    if let Some(after_open) = trimmed.strip_prefix("---\n") {
        let mut close_span: Option<(usize, usize)> = None;
        let mut offset = 0usize;
        for line in after_open.split_inclusive('\n') {
            if line.trim_end_matches('\n') == "---" {
                close_span = Some((offset, offset + line.len()));
                break;
            }
            offset += line.len();
        }
        if let Some((fm_end, body_start)) = close_span {
            let frontmatter = &after_open[..fm_end];
            let body = after_open[body_start..].trim().to_string();
            let mut name = fallback_id.to_string();
            let mut description = String::new();
            for line in frontmatter.lines() {
                if line.starts_with(char::is_whitespace) {
                    continue;
                }
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim();
                    let val = strip_outer_quotes(v);
                    if key == "name" && !val.is_empty() {
                        name = val.to_string();
                    } else if key == "description" && !val.is_empty() {
                        description = val.to_string();
                    }
                }
            }
            if description.is_empty() {
                description = body
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("Instruksi skill kustom")
                    .trim_start_matches('#')
                    .trim()
                    .to_string();
            }
            return (name, description, body);
        }
    }
    let body = trimmed.trim().to_string();
    let description = body
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("Instruksi skill kustom")
        .trim_start_matches('#')
        .trim()
        .to_string();
    (fallback_id.to_string(), description, body)
}

fn scan_skills_dir(dir: &Path, origin: SkillOrigin, out: &mut BTreeMap<String, SkillEntry>) {
    const MAX_SKILL_BYTES: u64 = 128 * 1024;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let skill_dir = entry.path();
        let Ok(dir_meta) = fs::symlink_metadata(&skill_dir) else {
            continue;
        };
        if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
            continue;
        }
        let skill_md = skill_dir.join("SKILL.md");
        let Ok(md_meta) = fs::symlink_metadata(&skill_md) else {
            continue;
        };
        if md_meta.file_type().is_symlink() || !md_meta.is_file() || md_meta.len() > MAX_SKILL_BYTES
        {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&skill_md) else {
            continue;
        };
        let id = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if out.contains_key(&id) {
            continue;
        }
        let (name, description, instructions) = parse_skill_markdown(&id, &raw);
        let oauth = parse_skill_oauth(&raw);
        out.insert(
            id.clone(),
            SkillEntry {
                id,
                name,
                description,
                path: skill_md,
                instructions,
                origin: origin.clone(),
                enabled: false,
                oauth,
            },
        );
    }
}

/// Discovers `SKILL.md` directories across project workspace (highest priority) and global roots.
pub fn discover_skills(
    project_root: Option<&Path>,
    global_config_dir: Option<&Path>,
    extra_global_roots: &[PathBuf],
) -> Vec<SkillEntry> {
    let mut map = BTreeMap::new();
    if let Some(root) = project_root {
        scan_skills_dir(
            &root.join(crate::brand::PROJECT_DIR_NAME).join("skills"),
            SkillOrigin::Project,
            &mut map,
        );
        let legacy_skills = root
            .join(crate::brand::LEGACY_PROJECT_DIR_NAME)
            .join("skills");
        if legacy_skills.exists() {
            scan_skills_dir(&legacy_skills, SkillOrigin::Project, &mut map);
        }
        scan_skills_dir(
            &root.join(".agents").join("skills"),
            SkillOrigin::Project,
            &mut map,
        );
    }
    if let Some(gdir) = global_config_dir {
        scan_skills_dir(&gdir.join("skills"), SkillOrigin::Global, &mut map);
        if crate::brand::is_default_config_dir(gdir) {
            if let Some(legacy) = crate::brand::legacy_config_dir() {
                scan_skills_dir(&legacy.join("skills"), SkillOrigin::Global, &mut map);
            }
        }
    }
    for extra in extra_global_roots {
        scan_skills_dir(extra, SkillOrigin::Global, &mut map);
    }
    map.into_values().collect()
}

/// Starter skill templates users can install into `~/.harness/skills/` with one key.
pub fn starter_skill_templates() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        (
            "code-review",
            "Review perubahan kode untuk bug, edge case, keamanan, dan kesederhanaan.",
            "Saat meninjau kode:\n1. Periksa kebenaran logika, null/error handling, dan boundary condition.\n2. Sorot celah keamanan (injeksi, path traversal, kebocoran kredensial).\n3. Hindari saran kosmetik berlebihan; fokus pada risiko nyata.",
        ),
        (
            "tdd-workflow",
            "Tulis tes gagal terlebih dahulu sebelum implementasi, lalu verifikasi hijau.",
            "Ikuti siklus Red-Green-Refactor:\n1. Tulis unit test terkecil yang mereproduksi kebutuhan atau bug.\n2. Implementasikan kode minimal agar tes lulus.\n3. Pastikan seluruh test suite tetap hijau tanpa regresi.",
        ),
        (
            "security-audit",
            "Audit defensif berbasis OWASP Top 10 terhadap kode dan konfigurasi proyek.",
            "Periksa seluruh trust boundary:\n1. Validasi input, path kanonis, dan otorisasi.\n2. Pastikan tidak ada secret/API key hardcoded atau tercetak ke log.\n3. Berikan patch minimal untuk setiap temuan berisiko tinggi.",
        ),
        (
            "rust-clean-code",
            "Panduan idiomatik Rust: ownership bersih, error terstruktur, tanpa unwrap sembrono.",
            "Gunakan pola Rust idiomatik:\n1. Hindari `.unwrap()` pada jalur runtime produksi; gunakan `Result` dan `?`.\n2. Minimalkan clone yang tidak perlu dan jaga modularitas kecil.\n3. Pastikan kode lolos `cargo clippy --all-targets -- -D warnings`.",
        ),
        (
            "frontend-design",
            "Rancang UI web yang tajam, responsif, khas, dan bebas tampilan generik.",
            "Saat merancang atau memperbaiki antarmuka web:\n1. Tetapkan palet warna, skala tipografi, dan hierarki visual yang konsisten.\n2. Pastikan tata letak responsif di mobile maupun desktop tanpa overflow.\n3. Perhatikan state hover, focus-visible, loading, dan empty state.",
        ),
        (
            "systematic-debugging",
            "Investigasi akar masalah secara sistematis sebelum mengusulkan perbaikan.",
            "Saat menghadapi bug atau test gagal:\n1. Reproduksi masalah dan baca pesan error/stack trace lengkap.\n2. Lacak sumber data dan asumsi yang dilanggar hingga akar penyebab ditemukan.\n3. Perbaiki akar masalah sekali di tempat yang tepat, lalu verifikasi dengan tes.",
        ),
        (
            "api-design",
            "Desain kontrak REST/JSON API yang konsisten, aman, dan backward-compatible.",
            "Saat merancang endpoint API:\n1. Gunakan HTTP status code semantik, validasi payload di boundary, dan format error konsisten.\n2. Pastikan endpoint mutasi idempoten bila perlu dan punya batas pagination.\n3. Hindari breaking change pada field respons yang sudah ada.",
        ),
        (
            "sql-optimization",
            "Optimasi query SQL, indeks, dan migrasi skema tanpa downtime.",
            "Saat menulis atau mengoptimasi SQL:\n1. Periksa penggunaan indeks pada klausa WHERE, JOIN, dan ORDER BY.\n2. Hindari N+1 query dan `SELECT *` pada jalur panas.\n3. Buat migrasi skema idempoten dan aman untuk data produksi.",
        ),
        (
            "typescript-strict",
            "Pola TypeScript ketat tanpa `any`, validasi runtime di boundary, dan type narrowing.",
            "Gunakan TypeScript secara ketat:\n1. Hindari `any` dan type assertion paksa (`as`) tanpa validasi.\n2. Gunakan discriminated union dan exhaustive check untuk state.\n3. Validasi input eksternal (API/form/env) dengan parser skema sebelum dipakai.",
        ),
        (
            "react-nextjs-best-practices",
            "Pola React & Next.js modern: Server Components, memoization tepat guna, dan zero waterfall.",
            "Saat membangun aplikasi React/Next.js:\n1. Minimalkan `'use client'` dan hindari fetch berantai (waterfall) di client.\n2. Jangan simpan state turunan secara duplikat; hitung saat render.\n3. Bersihkan side-effect dan listener pada `useEffect`.",
        ),
        (
            "git-commit-pr",
            "Susun commit terfokus dan deskripsi PR yang jelas beserta bukti verifikasi.",
            "Saat menyiapkan perubahan untuk commit/PR:\n1. Pisahkan perubahan logis agar diff mudah ditinjau.\n2. Jelaskan *mengapa* perubahan dibuat, risiko regresi, dan perintah tes yang sudah dijalankan.\n3. Pastikan tidak ada file rahasia atau artefak sementara yang ikut ter-commit.",
        ),
        (
            "performance-audit",
            "Audit performa backend & frontend: latensi, bundle size, caching, dan Core Web Vitals.",
            "Saat mengaudit performa:\n1. Ukur bottleneck nyata (query lambat, re-render berlebih, aset gambar besar, blocking script).\n2. Terapkan caching, lazy loading, dan kompresi aset secara terukur.\n3. Verifikasi peningkatan setelah optimasi.",
        ),
        (
            "a11y-wcag",
            "Audit aksesibilitas web standar WCAG AA: semantik HTML, keyboard, ARIA, dan kontras.",
            "Pastikan antarmuka memenuhi WCAG 2.1 AA:\n1. Gunakan elemen semantik (`button`, `nav`, `main`, `label`) daripada `div` klikabel.\n2. Pastikan seluruh alur bisa diakses lewat keyboard dengan indikator fokus jelas.\n3. Pastikan rasio kontras teks normal minimal 4.5:1 dan teks besar 3:1.",
        ),
        (
            "architecture-adr",
            "Dokumentasikan keputusan arsitektur (ADR) secara ringkas: konteks, opsi, dan konsekuensi.",
            "Saat mengambil keputusan arsitektur penting:\n1. Ringkas konteks dan batasan sistem saat ini.\n2. Bandingkan minimal 2 opsi beserta trade-off biaya, kompleksitas, dan skalabilitas.\n3. Catat keputusan akhir beserta syarat kapan keputusan perlu ditinjau ulang.",
        ),
        (
            "google-workspace-oauth",
            "Panduan integrasi Google Workspace (Drive, Gmail, Calendar) dengan OAuth 2.0 PKCE.",
            "Saat bekerja dengan data Google Workspace:\n1. Pastikan koneksi OAuth aktif lewat /market -> Ctrl+O.\n2. Batasi scope ke read-only kecuali pengguna meminta mutasi eksplisit.\n3. Jangan pernah menampilkan token akses atau kredensial di output.",
        ),
    ]
}

pub fn sanitize_skill_slug(raw: &str) -> String {
    let mut slug = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if matches!(
        slug.as_str(),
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
    ) {
        slug.push_str("_skill");
    }
    slug
}

pub fn write_skill_file(
    skills_root: &Path,
    slug: &str,
    name: &str,
    description: &str,
    body: &str,
) -> std::io::Result<PathBuf> {
    let clean_slug = sanitize_skill_slug(slug);
    if clean_slug.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Nama slug skill tidak boleh kosong",
        ));
    }
    let clean_name = name.replace(['\r', '\n'], " ").trim().to_string();
    let clean_desc = description.replace(['\r', '\n'], " ").trim().to_string();
    let dir = skills_root.join(&clean_slug);
    fs::create_dir_all(&dir)?;
    let path = dir.join("SKILL.md");
    let content = format!("---\nname: {clean_name}\ndescription: {clean_desc}\n---\n\n{body}\n");
    crate::extensions::atomic_write_file(&path, content.as_bytes(), false)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_and_project_overrides_global() {
        let proj = tempfile::tempdir().unwrap();
        let global = tempfile::tempdir().unwrap();

        write_skill_file(
            &global.path().join("skills"),
            "code-review",
            "Global Review",
            "Global desc",
            "Global body",
        )
        .unwrap();
        write_skill_file(
            &proj.path().join(".harness").join("skills"),
            "code-review",
            "Project Review",
            "Project desc",
            "Project body",
        )
        .unwrap();

        let skills = discover_skills(Some(proj.path()), Some(global.path()), &[]);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "Project Review");
        assert_eq!(skills[0].origin, SkillOrigin::Project);
        assert_eq!(skills[0].instructions, "Project body");
    }

    #[test]
    fn starter_skill_templates_have_unique_slugs() {
        let templates = starter_skill_templates();
        assert!(templates.len() >= 14);
        let mut seen = std::collections::HashSet::new();
        for (slug, _, _) in templates {
            assert!(seen.insert(slug), "Duplicate starter skill slug: {slug}");
        }
    }

    #[test]
    fn guards_reserved_slug_and_frontmatter_newlines() {
        assert_eq!(sanitize_skill_slug("con"), "con_skill");
        let dir = tempfile::tempdir().unwrap();
        let path = write_skill_file(
            dir.path(),
            "safe",
            "Name\n---\nmalicious: true",
            "Desc\r\nline2",
            "Body text\n----\nStill body",
        )
        .unwrap();
        let raw = fs::read_to_string(path).unwrap();
        let (name, desc, body) = parse_skill_markdown("safe", &raw);
        assert_eq!(name, "Name --- malicious: true");
        assert_eq!(desc, "Desc  line2");
        assert!(body.contains("Still body"));
        assert_eq!(strip_outer_quotes("\"'inner'\""), "'inner'");
        assert_eq!(strip_outer_quotes("\"mismatched'"), "\"mismatched'");
    }
}
