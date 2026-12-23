use super::*;

/// A user-defined slash command loaded from `<root>/.harness/commands/*.md`
/// (legacy `.dalang/commands` also read) or `~/.harness/commands/*.md`
/// (`~/.dalang/commands` legacy). Invoked as `/<name> <args>`; `$ARGUMENTS` in
/// the template body is replaced with the raw argument text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CustomCommand {
    pub name: String,
    pub description: String,
    pub template: String,
    pub origin: &'static str,
}

/// Loads custom slash commands. Project commands override global commands with
/// the same name. Missing directories are ignored.
pub(super) fn discover_custom_commands(project_root: &Path) -> Vec<CustomCommand> {
    let mut map: std::collections::BTreeMap<String, CustomCommand> =
        std::collections::BTreeMap::new();
    if let Some(home) = crate::brand::home_dir() {
        let global = home.join(crate::brand::CONFIG_DIR_NAME);
        scan_commands_dir(&global.join("commands"), "global", &mut map);
        if let Some(legacy) = crate::brand::legacy_config_dir() {
            if legacy != global {
                scan_commands_dir(&legacy.join("commands"), "global", &mut map);
            }
        }
    }
    let legacy_project = crate::brand::legacy_project_state_dir(project_root);
    if legacy_project.exists() {
        scan_commands_dir(&legacy_project.join("commands"), "proyek", &mut map);
    }
    scan_commands_dir(
        &project_root
            .join(crate::brand::PROJECT_DIR_NAME)
            .join("commands"),
        "proyek",
        &mut map,
    );
    map.into_values().collect()
}

fn scan_commands_dir(
    dir: &Path,
    origin: &'static str,
    out: &mut std::collections::BTreeMap<String, CustomCommand>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let name = normalize_command_name(stem);
        if name.is_empty() || is_builtin_command(&name) {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let (description, body) = parse_command_file(&content);
        let template = body.trim().to_string();
        if template.is_empty() {
            continue;
        }
        let description = description.unwrap_or_else(|| format!("Perintah kustom ({origin})"));
        out.insert(
            name.clone(),
            CustomCommand {
                name,
                description,
                template,
                origin,
            },
        );
    }
}

fn is_builtin_command(name: &str) -> bool {
    let with_slash = format!("/{name}");
    SLASH_COMMANDS
        .iter()
        .any(|(cmd, _)| cmd.trim_end() == with_slash)
}

fn normalize_command_name(stem: &str) -> String {
    let mut out = String::new();
    for ch in stem.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches(|c| c == '-' || c == '_').to_string()
}

/// Parses optional `---` frontmatter (`description: ...`) and returns
/// `(description, body)`. The closing delimiter must be a line that is exactly `---`.
fn parse_command_file(content: &str) -> (Option<String>, String) {
    let normalized = content.replace("\r\n", "\n");
    if let Some(rest) = normalized.strip_prefix("---\n") {
        let mut offset = 0usize;
        let mut close_span: Option<(usize, usize)> = None;
        for line in rest.split_inclusive('\n') {
            if line.trim_end_matches('\n') == "---" {
                close_span = Some((offset, offset + line.len()));
                break;
            }
            offset += line.len();
        }
        if let Some((fm_end, body_start)) = close_span {
            let front = &rest[..fm_end];
            let mut description = None;
            for line in front.lines() {
                let line = line.trim();
                if let Some(value) = line
                    .strip_prefix("description:")
                    .or_else(|| line.strip_prefix("deskripsi:"))
                {
                    let cleaned = value.trim().trim_matches('"').trim_matches('\'').trim();
                    if !cleaned.is_empty() {
                        description = Some(cleaned.to_string());
                    }
                }
            }
            let body = rest[body_start..]
                .strip_prefix('\n')
                .unwrap_or(&rest[body_start..])
                .to_string();
            return (description, body);
        }
    }
    (None, normalized)
}

/// Replaces `$ARGUMENTS` / `${ARGUMENTS}` with `args` in a single pass over the
/// template (arguments that themselves contain `$ARGUMENTS` are never re-expanded);
/// if the template has no placeholder but arguments were supplied, they are appended
/// as a new paragraph.
pub(super) fn expand_custom_command(template: &str, args: &str) -> String {
    let args = args.trim();
    let mut expanded = String::with_capacity(template.len() + args.len());
    let mut has_placeholder = false;
    let mut rest = template;
    loop {
        let braced = rest.find("${ARGUMENTS}").map(|p| (p, "${ARGUMENTS}".len()));
        let plain = rest.find("$ARGUMENTS").map(|p| (p, "$ARGUMENTS".len()));
        let next = match (braced, plain) {
            (Some(b), Some(p)) => Some(if b.0 <= p.0 { b } else { p }),
            (Some(b), None) => Some(b),
            (None, Some(p)) => Some(p),
            (None, None) => None,
        };
        let Some((pos, len)) = next else {
            break;
        };
        has_placeholder = true;
        expanded.push_str(&rest[..pos]);
        expanded.push_str(args);
        rest = &rest[pos + len..];
    }
    expanded.push_str(rest);
    if !has_placeholder && !args.is_empty() {
        if !expanded.ends_with('\n') {
            expanded.push_str("\n\n");
        }
        expanded.push_str(args);
    }
    expanded.trim().to_string()
}

/// Standard base64 (RFC 4648) with padding — used for OSC 52 clipboard copy.
pub(super) fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Best-effort current git branch from `.git/HEAD` (no subprocess). Supports regular
/// repositories as well as worktrees/submodules where `.git` is a `gitdir: ...` pointer file.
pub(super) fn detect_git_branch(root: &Path) -> Option<String> {
    let dot_git = root.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        let raw = std::fs::read_to_string(&dot_git).ok()?;
        let gitdir = raw.trim().strip_prefix("gitdir:")?.trim();
        if gitdir.is_empty() {
            return None;
        }
        let path = Path::new(gitdir);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        }
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(rest) = head.strip_prefix("ref: ") {
        if let Some(branch) = rest.strip_prefix("refs/heads/") {
            return Some(branch.to_string());
        }
        return Some(rest.to_string());
    }
    if head.len() >= 7 && head.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(head[..7].to_string());
    }
    None
}

/* ------------------------------------------------------------------------- */
/* Command palette                                                           */
/* ------------------------------------------------------------------------- */

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PaletteAction {
    /// Slash command text. A trailing space means "prefill input" instead of
    /// submitting immediately (used for commands that expect an argument).
    Command(String),
    ToggleMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PaletteItem {
    pub title: String,
    pub hint: String,
    pub action: PaletteAction,
}

/// Builds the command palette entries: mode toggle, built-in slash commands,
/// and user-defined custom commands.
pub(super) fn build_palette_items(custom: &[CustomCommand], plan_mode: bool) -> Vec<PaletteItem> {
    let mut items = Vec::with_capacity(SLASH_COMMANDS.len() + custom.len() + 1);
    items.push(PaletteItem {
        title: if plan_mode {
            "Beralih ke mode BUILD".to_string()
        } else {
            "Beralih ke mode PLAN (read-only)".to_string()
        },
        hint: "Tab · toggle mode PLAN ⇄ BUILD".to_string(),
        action: PaletteAction::ToggleMode,
    });
    for (cmd, desc) in SLASH_COMMANDS {
        items.push(PaletteItem {
            title: cmd.trim().to_string(),
            hint: (*desc).to_string(),
            action: PaletteAction::Command((*cmd).to_string()),
        });
    }
    for cc in custom {
        items.push(PaletteItem {
            title: format!("/{}", cc.name),
            hint: format!("{} · kustom {}", cc.description, cc.origin),
            action: PaletteAction::Command(format!("/{} ", cc.name)),
        });
    }
    items
}

/// Case-insensitive token filter over title + hint; empty query keeps all items.
pub(super) fn filter_palette(items: &[PaletteItem], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..items.len()).collect();
    }
    let tokens: Vec<&str> = q.split_whitespace().collect();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            let hay = format!("{} {}", item.title, item.hint).to_lowercase();
            tokens.iter().all(|t| hay.contains(t))
        })
        .map(|(idx, _)| idx)
        .collect()
}

/* ------------------------------------------------------------------------- */
/* Help overlay                                                              */
/* ------------------------------------------------------------------------- */

/// Builds the scrollable help overlay content (keymap, built-in commands,
/// custom commands, and tips).
pub(super) fn help_lines(custom: &[CustomCommand]) -> Vec<Line<'static>> {
    let heading = |text: &str| {
        Line::from(Span::styled(
            text.to_string(),
            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
        ))
    };
    let row = |key: &str, desc: &str| {
        Line::from(vec![
            Span::styled(
                format!("  {key:<16}"),
                Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
            ),
            Span::styled(desc.to_string(), Style::default().fg(SLATE_LIGHT)),
        ])
    };
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(vec![
            Span::styled(
                "Harness ",
                Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
            ),
            Span::styled(env!("CARGO_PKG_VERSION"), Style::default().fg(FLAME_GOLD)),
            Span::styled(
                "  ·  Satu Harness, semua model",
                Style::default().fg(SLATE_BASE),
            ),
        ]),
        Line::from(""),
    ];

    lines.push(heading("MODE & INPUT"));
    lines.push(row("Tab", "Toggle PLAN ⇄ BUILD"));
    lines.push(row("F1 / ?", "Buka bantuan & pintasan ini"));
    lines.push(row("Ctrl+P", "Command palette (cari & jalankan perintah)"));
    lines.push(row("Enter", "Kirim · Alt/Shift+Enter baris baru"));
    lines.push(row("↑ / ↓", "Riwayat input"));
    lines.push(row(
        "PgUp / PgDn",
        "Gulir transcript 10 baris (tetap bisa saat agen berjalan)",
    ));
    lines.push(row("Shift+↑ / ↓", "Gulir transcript 3 baris"));
    lines.push(row(
        "Ctrl+Home / End",
        "Lompat ke atas / bawah transcript (ikuti output)",
    ));
    lines.push(row(
        "Roda mouse",
        "Gulir transcript (PgDn/End untuk ikuti lagi)",
    ));
    lines.push(row("Esc", "Tutup overlay / batalkan permintaan"));
    lines.push(row("Ctrl+C", "Batalkan tool berjalan (kosong = keluar)"));
    lines.push(row("Ctrl+W / Ctrl+U", "Hapus kata / seluruh input"));
    lines.push(Line::from(""));

    lines.push(heading("PANEL"));
    lines.push(row("F2 /files", "Pilih file konteks & pratinjau payload"));
    lines.push(row("F3 /review", "Tinjau & terapkan diff per file"));
    lines.push(row("F4 /budget", "Anggaran proyek"));
    lines.push(row("F5 /connect", "Hubungkan provider & pasang API key"));
    lines.push(row("F6 /models", "Pilih model & reasoning effort"));
    lines.push(row("F7 /market", "MCP Marketplace"));
    lines.push(row("F8 /plugins", "Plugin Suite"));
    lines.push(row("F9 /skills", "Skills & Extensions Hub"));
    lines.push(row("F10 /sessions", "Riwayat sesi proyek"));
    lines.push(row(
        "F11 /monitor",
        "Panel pemantauan agen real-time (main, subagent, worker)",
    ));
    lines.push(row(
        "F12 /mcp-inspect",
        "Inspeksi MCP aktif, tools, pemakaian & konteks",
    ));
    lines.push(Line::from(""));

    lines.push(heading("PERINTAH BAWAAN"));
    for (cmd, desc) in SLASH_COMMANDS {
        lines.push(row(cmd.trim(), desc));
    }
    lines.push(Line::from(""));

    lines.push(heading("PERINTAH KUSTOM"));
    if custom.is_empty() {
        lines.push(Line::from(Span::styled(
            "  Belum ada. Buat .harness/commands/<nama>.md (proyek) atau",
            Style::default().fg(SLATE_BASE),
        )));
        lines.push(Line::from(Span::styled(
            "  ~/.harness/commands/<nama>.md (global); gunakan $ARGUMENTS di isi prompt.",
            Style::default().fg(SLATE_BASE),
        )));
    } else {
        for cc in custom {
            lines.push(row(
                &format!("/{}", cc.name),
                &format!("{} · kustom {}", cc.description, cc.origin),
            ));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_arguments_placeholder_and_appends_when_missing() {
        assert_eq!(
            expand_custom_command("Review $ARGUMENTS dengan teliti", "src/auth.rs"),
            "Review src/auth.rs dengan teliti"
        );
        assert_eq!(
            expand_custom_command("Audit ${ARGUMENTS} sekarang", "endpoint login"),
            "Audit endpoint login sekarang"
        );
        assert_eq!(
            expand_custom_command("Ringkas proyek ini", "fokus pada auth"),
            "Ringkas proyek ini\n\nfokus pada auth"
        );
        assert_eq!(
            expand_custom_command("Ringkas proyek ini", ""),
            "Ringkas proyek ini"
        );
    }

    #[test]
    fn base64_encodes_with_padding() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"hello world"), "aGVsbG8gd29ybGQ=");
    }

    #[test]
    fn parses_frontmatter_and_normalizes_names() {
        let (desc, body) = parse_command_file(
            "---\ndescription: \"Review PR yang rapi\"\n---\nPeriksa $ARGUMENTS",
        );
        assert_eq!(desc.as_deref(), Some("Review PR yang rapi"));
        assert_eq!(body.trim(), "Periksa $ARGUMENTS");
        let (desc, body) = parse_command_file("Tanpa frontmatter");
        assert!(desc.is_none());
        assert_eq!(body, "Tanpa frontmatter");
        assert_eq!(normalize_command_name("Review PR!"), "review-pr");
        assert_eq!(normalize_command_name("  __audit  "), "audit");
    }

    #[test]
    fn discovers_project_commands_and_ignores_builtins() {
        let dir = tempfile::tempdir().unwrap();
        let cmds = dir.path().join(".dalang").join("commands");
        std::fs::create_dir_all(&cmds).unwrap();
        std::fs::write(
            cmds.join("review-pr.md"),
            "---\ndescription: Review PR\n---\nPeriksa $ARGUMENTS",
        )
        .unwrap();
        std::fs::write(cmds.join("plan.md"), "Tidak boleh menimpa /plan").unwrap();
        std::fs::write(cmds.join("empty.md"), "   \n").unwrap();
        std::fs::write(cmds.join("notes.txt"), "bukan markdown").unwrap();

        let found = discover_custom_commands(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "review-pr");
        assert_eq!(found[0].description, "Review PR");
        assert_eq!(found[0].origin, "proyek");
    }

    #[test]
    fn detects_git_branch_and_short_sha() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(detect_git_branch(dir.path()), None);
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        std::fs::write(
            dir.path().join(".git").join("HEAD"),
            "ref: refs/heads/main\n",
        )
        .unwrap();
        assert_eq!(detect_git_branch(dir.path()).as_deref(), Some("main"));
        std::fs::write(
            dir.path().join(".git").join("HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();
        assert_eq!(detect_git_branch(dir.path()).as_deref(), Some("0123456"));
    }

    #[test]
    fn palette_filters_and_includes_custom_commands() {
        let custom = vec![CustomCommand {
            name: "review-pr".into(),
            description: "Review pull request".into(),
            template: "x".into(),
            origin: "proyek",
        }];
        let items = build_palette_items(&custom, false);
        assert_eq!(items[0].action, PaletteAction::ToggleMode);
        assert!(items.iter().any(|i| i.title == "/review-pr"));
        let idx = filter_palette(&items, "review-pr");
        assert_eq!(idx.len(), 1);
        assert_eq!(items[idx[0]].title, "/review-pr");
        let budget = filter_palette(&items, "anggaran");
        assert!(budget.iter().any(|&i| items[i].title == "/budget"));
        assert!(filter_palette(&items, "tidak-ada-yang-cocok").is_empty());
    }

    #[test]
    fn help_lines_include_keymap_and_custom_section() {
        let lines = help_lines(&[]);
        let text: String = lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("Ctrl+P"));
        assert!(text.contains("F10 /sessions"));
        assert!(text.contains("PERINTAH KUSTOM"));
    }

    #[test]
    fn arguments_containing_placeholder_are_not_expanded_twice() {
        assert_eq!(
            expand_custom_command(
                "Review ${ARGUMENTS} selesai",
                "pakai $ARGUMENTS dan ${ARGUMENTS}"
            ),
            "Review pakai $ARGUMENTS dan ${ARGUMENTS} selesai"
        );
        assert_eq!(expand_custom_command("Ulangi $ARGUMENTS", "x"), "Ulangi x");
    }

    #[test]
    fn frontmatter_requires_exact_closing_delimiter_line() {
        let (desc, body) =
            parse_command_file("---\ndescription: Tes\n---\nIsi --- bukan penutup\n----\nakhir");
        assert_eq!(desc.as_deref(), Some("Tes"));
        assert!(body.starts_with("Isi --- bukan penutup"));
        // Tanpa penutup yang valid, seluruh konten diperlakukan sebagai body.
        let (desc, body) = parse_command_file("---\ndescription: Tanpa penutup\nisi");
        assert!(desc.is_none());
        assert!(body.contains("Tanpa penutup"));
    }

    #[test]
    fn detects_git_branch_from_worktree_gitdir_pointer() {
        let dir = tempfile::tempdir().unwrap();
        let real_git_dir = dir.path().join("actual-gitdir");
        std::fs::create_dir_all(&real_git_dir).unwrap();
        std::fs::write(real_git_dir.join("HEAD"), "ref: refs/heads/feature-x\n").unwrap();
        std::fs::write(dir.path().join(".git"), "gitdir: actual-gitdir\n").unwrap();
        assert_eq!(detect_git_branch(dir.path()).as_deref(), Some("feature-x"));
    }
}
