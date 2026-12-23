//! Stage icons & micro-animations for agent workflow phases (thinking, install,
//! reading, read/done, inspect, search, running, MCP) inspired by opencode's TUI.

use ratatui::style::Color;

use crate::ui::logo::{FLAME_GOLD, TERRACOTTA};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkStage {
    Thinking,
    Writing,
    Installing,
    Reading,
    Read,
    Inspecting,
    Searching,
    Running,
    Mcp,
    Done,
    Failed,
}

impl WorkStage {
    /// Human label shown next to the animated icon.
    pub fn label(self) -> &'static str {
        match self {
            WorkStage::Thinking => "Berpikir",
            WorkStage::Writing => "Menulis",
            WorkStage::Installing => "Install",
            WorkStage::Reading => "Membaca",
            WorkStage::Read => "Dibaca",
            WorkStage::Inspecting => "Inspect",
            WorkStage::Searching => "Mencari",
            WorkStage::Running => "Menjalankan",
            WorkStage::Mcp => "MCP",
            WorkStage::Done => "Selesai",
            WorkStage::Failed => "Gagal",
        }
    }

    pub fn color(self) -> Color {
        match self {
            WorkStage::Thinking => FLAME_GOLD,
            WorkStage::Writing => FLAME_GOLD,
            WorkStage::Installing => TERRACOTTA,
            WorkStage::Reading | WorkStage::Read => Color::Cyan,
            WorkStage::Inspecting => Color::LightMagenta,
            WorkStage::Searching => Color::LightBlue,
            WorkStage::Running => FLAME_GOLD,
            WorkStage::Mcp => TERRACOTTA,
            WorkStage::Done => Color::Green,
            WorkStage::Failed => Color::Red,
        }
    }

    /// Static glyph for history lines / labels.
    pub fn glyph(self) -> &'static str {
        match self {
            WorkStage::Thinking => "✻",
            WorkStage::Writing => "✎",
            WorkStage::Installing => "⬇",
            WorkStage::Reading => "◐",
            WorkStage::Read => "✓",
            WorkStage::Inspecting => "◎",
            WorkStage::Searching => "⌕",
            WorkStage::Running => "▶",
            WorkStage::Mcp => "◈",
            WorkStage::Done => "✓",
            WorkStage::Failed => "✗",
        }
    }

    /// Animated glyph (pure Unicode symbols, no braille dependency) for the frame tick.
    pub fn animated(self, tick: usize) -> String {
        match self {
            WorkStage::Thinking => {
                const FRAMES: [&str; 8] = ["✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳"];
                FRAMES[tick % FRAMES.len()].to_string()
            }
            WorkStage::Writing => {
                const FRAMES: [&str; 4] = ["✎", "✏", "✎", "✏"];
                FRAMES[tick % FRAMES.len()].to_string()
            }
            WorkStage::Installing => {
                const FRAMES: [&str; 8] = ["⬇▁", "⬇▂", "⬇▃", "⬇▄", "⬇▅", "⬇▆", "⬇▇", "⬇█"];
                FRAMES[tick % FRAMES.len()].to_string()
            }
            WorkStage::Reading => {
                const FRAMES: [&str; 4] = ["◐", "◓", "◑", "◒"];
                FRAMES[tick % FRAMES.len()].to_string()
            }
            WorkStage::Read => "✓".to_string(),
            WorkStage::Inspecting => {
                const FRAMES: [&str; 4] = ["◎", "◉", "◎", "○"];
                FRAMES[tick % FRAMES.len()].to_string()
            }
            WorkStage::Searching => {
                const FRAMES: [&str; 4] = ["⌕ ", "⌕·", "⌕•", "⌕·"];
                FRAMES[tick % FRAMES.len()].to_string()
            }
            WorkStage::Running => {
                const FRAMES: [&str; 4] = ["▶ ", "▶▸", "▶▶", "▶▸"];
                FRAMES[tick % FRAMES.len()].to_string()
            }
            WorkStage::Mcp => {
                const FRAMES: [&str; 4] = ["◈ ", "◈·", "◈•", "◈·"];
                FRAMES[tick % FRAMES.len()].to_string()
            }
            WorkStage::Done => "✓".to_string(),
            WorkStage::Failed => "✗".to_string(),
        }
    }
}

/// Maps a tool name to its workflow stage.
pub fn stage_for_tool(tool_name: &str) -> WorkStage {
    match tool_name {
        "read_file" | "list_files" | "git_status" => WorkStage::Reading,
        "search_files" => WorkStage::Searching,
        "git_diff" => WorkStage::Inspecting,
        "edit_file" | "write_file" => WorkStage::Installing,
        "run_command" => WorkStage::Running,
        "stop_background_command" | "delegate_task" => WorkStage::Running,
        "check_background_command" | "list_background_commands" => WorkStage::Inspecting,
        other if other.starts_with("mcp__") => WorkStage::Mcp,
        _ => WorkStage::Inspecting,
    }
}

/// True when a shell command looks like a dependency/package installation.
pub fn looks_like_install(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    const MARKERS: [&str; 24] = [
        "install",
        "npm i ",
        "npm add",
        "pnpm add",
        "pnpm i ",
        "yarn add",
        "bun add",
        "bun install",
        "pip install",
        "pip3 install",
        "uv pip install",
        "uv add",
        "cargo add",
        "cargo install",
        "go install",
        "go get ",
        "apt install",
        "apt-get install",
        "brew install",
        "winget install",
        "choco install",
        "scoop install",
        "composer require",
        "gem install",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

/// Stage for a shell command: install commands get the download/gear stage.
pub fn stage_for_shell_command(command: &str) -> WorkStage {
    if looks_like_install(command) {
        WorkStage::Installing
    } else {
        WorkStage::Running
    }
}

/// Stage shown when a tool result arrives (read tools become "Dibaca", errors "Gagal").
pub fn stage_for_tool_result(tool_name: &str, is_error: bool) -> WorkStage {
    if is_error {
        return WorkStage::Failed;
    }
    match tool_name {
        "read_file" | "list_files" | "git_status" => WorkStage::Read,
        _ => WorkStage::Done,
    }
}

/// Compact live status text: `"<animated> <Label> · <detail>"`.
pub fn live_status(stage: WorkStage, tick: usize, detail: &str) -> String {
    let anim = stage.animated(tick);
    if detail.trim().is_empty() {
        format!("{anim} {}", stage.label())
    } else {
        format!("{anim} {} · {detail}", stage.label())
    }
}

/// Animated batik/wayang loading bar used by the splash screen and long phases.
pub fn batik_progress_bar(progress: f32, width: usize, frame: usize) -> String {
    let width = width.max(6);
    let filled = ((progress.clamp(0.0, 1.0)) * width as f32).round() as usize;
    const MOTIFS: [char; 4] = ['❖', '◆', '❖', '◇'];
    let mut out = String::with_capacity(width * 3);
    for i in 0..width {
        if i < filled {
            out.push(MOTIFS[(i + frame) % MOTIFS.len()]);
        } else {
            out.push('─');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stage_has_distinct_glyph_label_and_animation() {
        let stages = [
            WorkStage::Thinking,
            WorkStage::Writing,
            WorkStage::Installing,
            WorkStage::Reading,
            WorkStage::Read,
            WorkStage::Inspecting,
            WorkStage::Searching,
            WorkStage::Running,
            WorkStage::Mcp,
            WorkStage::Done,
            WorkStage::Failed,
        ];
        for stage in stages {
            assert!(!stage.glyph().is_empty());
            assert!(!stage.label().is_empty());
            assert!(!stage.animated(0).is_empty());
        }
        assert_ne!(
            WorkStage::Thinking.animated(0),
            WorkStage::Thinking.animated(1)
        );
        assert_ne!(
            WorkStage::Reading.animated(0),
            WorkStage::Reading.animated(1)
        );
        assert_ne!(WorkStage::Reading.glyph(), WorkStage::Read.glyph());
        assert_ne!(WorkStage::Searching.glyph(), WorkStage::Inspecting.glyph());
    }

    #[test]
    fn maps_tools_and_install_commands_to_stages() {
        assert_eq!(stage_for_tool("read_file"), WorkStage::Reading);
        assert_eq!(stage_for_tool("search_files"), WorkStage::Searching);
        assert_eq!(stage_for_tool("git_diff"), WorkStage::Inspecting);
        assert_eq!(stage_for_tool("write_file"), WorkStage::Installing);
        assert_eq!(stage_for_tool("mcp__github__search"), WorkStage::Mcp);
        assert_eq!(
            stage_for_tool("check_background_command"),
            WorkStage::Inspecting
        );
        assert!(looks_like_install("npm install lodash"));
        assert!(looks_like_install("cargo add serde"));
        assert!(looks_like_install("pip install requests"));
        assert!(!looks_like_install("cargo test"));
        assert_eq!(
            stage_for_shell_command("pnpm add zod"),
            WorkStage::Installing
        );
        assert_eq!(stage_for_shell_command("ls -la"), WorkStage::Running);
        assert_eq!(stage_for_tool_result("read_file", false), WorkStage::Read);
        assert_eq!(stage_for_tool_result("read_file", true), WorkStage::Failed);
    }

    #[test]
    fn batik_progress_bar_changes_motifs_with_frame() {
        let a = batik_progress_bar(0.5, 10, 0);
        let b = batik_progress_bar(0.5, 10, 1);
        assert_ne!(a, b);
        assert_eq!(a.chars().count(), 10);
        assert!(a.contains('❖') || a.contains('◆'));
        assert!(batik_progress_bar(1.0, 8, 0).chars().all(|c| c != '─'));
    }
}
