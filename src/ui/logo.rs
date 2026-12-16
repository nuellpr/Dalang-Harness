use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

/// Palette sampled from `logo.jpeg` (Gunungan Wayang) adapted for dark terminals.
pub const TERRACOTTA: Color = Color::Rgb(210, 114, 72);
pub const SLATE_LIGHT: Color = Color::Rgb(176, 188, 206);
pub const SLATE_BASE: Color = Color::Rgb(118, 131, 150);
pub const FLAME_GOLD: Color = Color::Rgb(236, 176, 98);

/// 18x16 pixel grid faithfully representing the Gunungan Wayang in `logo.jpeg`:
/// - `F`: top flame crest
/// - `O`: terracotta Gunungan outline, tree of life, and gate
/// - `S`: slate geometric dashes & checkered pedestal
/// - `.`: transparent background
const GUNUNGAN_GRID: [&str; 16] = [
    "........FF........",
    ".......F..F.......",
    "........OO........",
    ".......OOOO.......",
    "......O.OO.O......",
    ".....OS.OO.SO.....",
    "....O.S.OO.S.O....",
    "...OS..OOOO..SO...",
    "..O.S.O.OO.O.S.O..",
    ".O..S..OOOO..S..O.",
    ".O.OOOO.OO.OOOO.O.",
    "..O.SS.OOOO.SS.O..",
    "..OO.OO.OO.OO.OO..",
    "..OO.OO....OO.OO..",
    "..SS.SS.SS.SS.SS..",
    "..SS.SS.SS.SS.SS..",
];

fn pixel_color(ch: u8) -> Option<Color> {
    match ch {
        b'F' => Some(FLAME_GOLD),
        b'O' => Some(TERRACOTTA),
        b'S' => Some(SLATE_LIGHT),
        b'B' => Some(SLATE_BASE),
        _ => None,
    }
}

/// Renders the Gunungan Wayang from `logo.jpeg` into 8 crisp terminal rows using Unicode half-blocks.
pub fn gunungan_logo_lines() -> Vec<Line<'static>> {
    let mut lines = Vec::with_capacity(GUNUNGAN_GRID.len() / 2);
    for pair in GUNUNGAN_GRID.as_chunks::<2>().0 {
        let top = pair[0].as_bytes();
        let bot = pair[1].as_bytes();
        let mut spans = Vec::with_capacity(top.len() + 1);
        spans.push(Span::raw(" "));
        for (&t, &b) in top.iter().zip(bot.iter()) {
            let tc = pixel_color(t);
            let bc = pixel_color(b);
            let span = match (tc, bc) {
                (Some(fg), Some(bg)) if fg == bg => Span::styled("█", Style::default().fg(fg)),
                (Some(fg), Some(bg)) => Span::styled("▀", Style::default().fg(fg).bg(bg)),
                (Some(fg), None) => Span::styled("▀", Style::default().fg(fg)),
                (None, Some(fg)) => Span::styled("▄", Style::default().fg(fg)),
                (None, None) => Span::raw(" "),
            };
            spans.push(span);
        }
        lines.push(Line::from(spans));
    }
    lines
}

/// Monochrome half-block Gunungan banner shown in `dalang --help`.
pub const CLI_LOGO: &str = "       ▄▀▀▄
       ▄██▄
     ▄█ ██ █▄
   ▄█ ▀▄██▄▀ █▄
 ▄▀ █ ▀▄██▄▀ █ ▀▄
 ▀▄▀██▀▄██▄▀██▀▄▀
  ██ ██ ▀▀ ██ ██
  ██ ██ ██ ██ ██

Dalang Harness — Satu Dalang, semua model.
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_eight_half_block_rows_for_gunungan_logo() {
        let rows = gunungan_logo_lines();
        assert_eq!(rows.len(), 8);
        assert!(rows.iter().all(|r| r.spans.len() == 19));
    }

    #[test]
    fn cli_logo_banner_contains_logo_and_tagline() {
        assert!(CLI_LOGO.contains("██"));
        assert!(CLI_LOGO.contains("Satu Dalang, semua model"));
        assert!(CLI_LOGO.lines().count() >= 9);
    }
}
