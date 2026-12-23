//! Startup splash animation: "Dalang" wordmark in batik/wayang style.
//!
//! Shown briefly on interactive TUI launch, animated with a shimmering batik
//! weave and Gunungan Wayang crest. Any key skips it. Disable with
//! `HARNESS_NO_SPLASH=1`; tune duration with `HARNESS_SPLASH_MS=<ms>`.

use std::io;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyEventKind};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Terminal;

use crate::ui::icons::batik_progress_bar;
use crate::ui::logo::{gunungan_logo_lines, FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};
use crate::ui::SPINNER_FRAMES;

const WORDMARK: [&str; 6] = [
    "██████╗  █████╗ ██╗      █████╗ ███╗   ██╗ ██████╗ ",
    "██╔══██╗██╔══██╗██║     ██╔══██╗████╗  ██║██╔════╝ ",
    "██║  ██║███████║██║     ███████║██╔██╗ ██║██║  ███╗",
    "██║  ██║██╔══██║██║     ██╔══██║██║╚██╗██║██║   ██║",
    "██████╔╝██║  ██║███████╗██║  ██║██║ ╚████║╚██████╔╝",
    "╚═════╝ ╚═╝  ╚═╝╚══════╝╚═╝  ╚═╝╚═╝  ╚═══╝ ╚═════╝ ",
];

const WORDMARK_COLORS: [Color; 6] = [
    TERRACOTTA,
    FLAME_GOLD,
    TERRACOTTA,
    FLAME_GOLD,
    TERRACOTTA,
    SLATE_LIGHT,
];

pub fn splash_enabled() -> bool {
    std::env::var_os("HARNESS_NO_SPLASH").is_none()
}

pub fn splash_duration_ms() -> u64 {
    if !splash_enabled() {
        return 0;
    }
    std::env::var("HARNESS_SPLASH_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(720)
}

fn batik_border(width: usize, frame: usize) -> Line<'static> {
    let motifs = ['❖', '◆', '❖', '◇', '❖', '◈', '❖', '◆'];
    let inner = width.saturating_sub(2).max(4);
    let mut spans = Vec::with_capacity(inner + 2);
    spans.push(Span::styled("╠", Style::default().fg(TERRACOTTA)));
    for i in 0..inner {
        let (ch, color) = if i % 4 == 0 {
            (motifs[(i / 4 + frame) % motifs.len()], FLAME_GOLD)
        } else if i % 4 == 2 {
            ('◆', TERRACOTTA)
        } else {
            ('═', SLATE_BASE)
        };
        spans.push(Span::styled(
            ch.to_string(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ));
    }
    spans.push(Span::styled("╣", Style::default().fg(TERRACOTTA)));
    Line::from(spans)
}

fn wordmark_lines(frame: usize, width: u16) -> Vec<Line<'static>> {
    if width < 58 {
        return vec![
            Line::from(Span::styled(
                "D A L A N G",
                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                "✦ wayang · batik · harness ✦",
                Style::default().fg(TERRACOTTA),
            )),
        ];
    }
    WORDMARK
        .iter()
        .enumerate()
        .map(|(row, text)| {
            let base = WORDMARK_COLORS[row % WORDMARK_COLORS.len()];
            let highlight = if row % 2 == 0 {
                Color::Rgb(255, 214, 150)
            } else {
                Color::Rgb(255, 236, 200)
            };
            let mut spans = Vec::with_capacity(text.chars().count());
            for (col, ch) in text.chars().enumerate() {
                let wave = (col + row * 3 + frame) % 11;
                let style = if ch == '█' && wave < 2 {
                    Style::default().fg(highlight).add_modifier(Modifier::BOLD)
                } else if ch == '█' && wave == 2 {
                    Style::default().fg(SLATE_LIGHT)
                } else {
                    Style::default().fg(base)
                };
                spans.push(Span::styled(ch.to_string(), style));
            }
            Line::from(spans)
        })
        .collect()
}

/// Builds one animation frame of the Dalang batik/wayang splash screen.
pub fn splash_frame_lines(frame: usize, width: u16) -> Vec<Line<'static>> {
    let border_width = (width as usize).saturating_sub(4).clamp(20, 64);
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(20);
    lines.push(batik_border(border_width, frame));
    for logo_line in gunungan_logo_lines() {
        lines.push(logo_line);
    }
    lines.extend(wordmark_lines(frame, width));
    lines.push(Line::from(vec![
        Span::styled(
            "✦ D A L A N G ✦",
            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "   wayang · batik · harness",
            Style::default().fg(SLATE_LIGHT),
        ),
    ]));

    let frames = 12usize;
    let progress = ((frame + 1) as f32 / frames as f32).clamp(0.0, 1.0);
    let bar = batik_progress_bar(progress, 22, frame);
    let spin = SPINNER_FRAMES[frame % SPINNER_FRAMES.len()];
    lines.push(Line::from(vec![
        Span::styled(format!("{spin} "), Style::default().fg(FLAME_GOLD)),
        Span::styled(bar, Style::default().fg(TERRACOTTA)),
        Span::styled(
            format!("  Menyalakan dalang… {}%", (progress * 100.0) as u32),
            Style::default().fg(SLATE_LIGHT),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        "Tekan tombol apa saja untuk melewati",
        Style::default().fg(SLATE_BASE),
    )));
    lines.push(batik_border(border_width, frame + 1));
    lines
}

/// Renders the animated splash on an already-initialized terminal, returning
/// early when the user presses a key. `duration_ms == 0` skips the splash.
pub fn render_splash(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    duration_ms: u64,
) -> io::Result<()> {
    if duration_ms == 0 {
        return Ok(());
    }
    const FRAMES: u64 = 12;
    let step = (duration_ms / FRAMES).max(16);
    for frame in 0..FRAMES {
        let area = terminal.size()?;
        terminal.draw(|f| {
            let lines = splash_frame_lines(frame as usize, area.width);
            let height = (lines.len() as u16).min(area.height);
            let y = area.height.saturating_sub(height) / 2;
            let rect = Rect {
                x: 0,
                y,
                width: area.width,
                height,
            };
            f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), rect);
        })?;
        let deadline = Instant::now() + Duration::from_millis(step);
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let remaining = deadline - now;
            if crossterm::event::poll(remaining)? {
                match crossterm::event::read()? {
                    Event::Key(key) if key.kind == KeyEventKind::Press => return Ok(()),
                    Event::Key(_) | Event::Resize(_, _) | Event::Mouse(_) => {}
                    Event::Paste(_) | Event::FocusGained | Event::FocusLost => return Ok(()),
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(lines: &[Line<'static>]) -> String {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn splash_frames_show_dalang_wordmark_and_batik_motifs() {
        let frame0 = plain(&splash_frame_lines(0, 80));
        assert!(frame0.contains("D A L A N G"));
        assert!(frame0.contains("wayang · batik · harness"));
        assert!(frame0.contains('❖') || frame0.contains('◆'));
        assert!(frame0.contains("Menyalakan dalang"));
        assert!(frame0.contains('█'));
        assert!(frame0.lines().count() >= 16);
    }

    #[test]
    fn splash_animates_between_frames_and_handles_narrow_terminals() {
        let f0 = plain(&splash_frame_lines(0, 80));
        let f5 = plain(&splash_frame_lines(5, 80));
        assert_ne!(f0, f5, "splash should animate between frames");
        let narrow = plain(&splash_frame_lines(3, 40));
        assert!(narrow.contains("D A L A N G"));
        assert!(narrow.contains("wayang"));
    }
}
