use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::usage::meter::{ProjectUsageSummary, RecordedUsage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetAlertLevel {
    Normal,
    WarningThreshold,
    BudgetExceeded,
}

/// View model rendered before sending the next request and in the TUI budget bar.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetView {
    pub spent_label: String,
    pub budget_label: String,
    pub last_request_cost_label: String,
    pub usage_pct: Option<f64>,
    pub alert_level: BudgetAlertLevel,
    pub warning_banner: Option<String>,
    pub is_incomplete: bool,
}

impl BudgetView {
    pub fn status_line(&self) -> String {
        let mut line = format!(
            "Total estimasi: {} | Anggaran: {} | Permintaan terakhir: {}",
            self.spent_label, self.budget_label, self.last_request_cost_label
        );
        if let Some(banner) = &self.warning_banner {
            line.push('\n');
            line.push_str(banner);
        }
        line
    }
}

pub fn format_micro_usd(micro_usd: i64) -> String {
    let usd = micro_usd as f64 / 1_000_000.0;
    if micro_usd != 0 && micro_usd.unsigned_abs() < 10_000 {
        format!("USD {usd:.4}")
    } else {
        format!("USD {usd:.2}")
    }
}

/// Evaluates threshold warnings and incomplete-data markers from a `ProjectUsageSummary`.
pub fn evaluate_budget_view(
    summary: &ProjectUsageSummary,
    last_request: Option<RecordedUsage>,
) -> BudgetView {
    let is_incomplete = summary.is_incomplete();

    let spent_label = if is_incomplete {
        if summary.total_events == summary.unknown_cost_events {
            "tidak lengkap (data biaya belum tersedia)".to_string()
        } else {
            format!(
                "{} (tidak lengkap; {} permintaan tanpa data biaya)",
                format_micro_usd(summary.total_known_micro_usd),
                summary.unknown_cost_events
            )
        }
    } else {
        format_micro_usd(summary.total_known_micro_usd)
    };

    let last_request_cost_label = match last_request {
        None => "-".to_string(),
        Some(r) => match r.estimated_micro_usd {
            Some(v) => format_micro_usd(v),
            None => "biaya tidak diketahui".to_string(),
        },
    };

    let (budget_label, usage_pct, alert_level, warning_banner) = match summary.budget_micro_usd {
        Some(budget) if budget > 0 => {
            let pct = (summary.total_known_micro_usd as f64 / budget as f64) * 100.0;
            let warn_pct = summary.warn_pct.unwrap_or(80);
            let spent_128 = i128::from(summary.total_known_micro_usd);
            let budget_128 = i128::from(budget);

            if spent_128 >= budget_128 {
                (
                    format_micro_usd(budget),
                    Some(pct),
                    BudgetAlertLevel::BudgetExceeded,
                    Some(format!(
                        "PERINGATAN ANGGARAN: Estimasi ({}) telah mencapai/melampaui batas {} sebelum permintaan berikutnya.",
                        format_micro_usd(summary.total_known_micro_usd),
                        format_micro_usd(budget)
                    )),
                )
            } else if spent_128 * 100 >= budget_128 * i128::from(warn_pct) {
                (
                    format_micro_usd(budget),
                    Some(pct),
                    BudgetAlertLevel::WarningThreshold,
                    Some(format!(
                        "PERINGATAN AMBANG ({warn_pct}%): Estimasi proyek ({}, {pct:.0}%) melewati ambang anggaran {} sebelum permintaan berikutnya.",
                        format_micro_usd(summary.total_known_micro_usd),
                        format_micro_usd(budget)
                    )),
                )
            } else {
                (
                    format_micro_usd(budget),
                    Some(pct),
                    BudgetAlertLevel::Normal,
                    None,
                )
            }
        }
        _ => (
            "Belum diatur".to_string(),
            None,
            BudgetAlertLevel::Normal,
            None,
        ),
    };

    BudgetView {
        spent_label,
        budget_label,
        last_request_cost_label,
        usage_pct,
        alert_level,
        warning_banner,
        is_incomplete,
    }
}

/// Renders the budget & usage status panel in Ratatui.
pub fn render_budget_panel(frame: &mut Frame, area: Rect, view: &BudgetView) {
    let color = match view.alert_level {
        BudgetAlertLevel::Normal if view.is_incomplete => Color::Yellow,
        BudgetAlertLevel::Normal => Color::Green,
        BudgetAlertLevel::WarningThreshold => Color::Yellow,
        BudgetAlertLevel::BudgetExceeded => Color::Red,
    };

    let widget = Paragraph::new(view.status_line())
        .style(Style::default().fg(color).add_modifier(Modifier::BOLD))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Pemantauan Biaya & Anggaran Proyek"),
        );
    frame.render_widget(widget, area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_incomplete_total_and_unknown_request_cost() {
        let summary = ProjectUsageSummary {
            project_id: 1,
            budget_micro_usd: Some(1_000_000),
            warn_pct: Some(80),
            total_known_micro_usd: 0,
            total_events: 1,
            unknown_cost_events: 1,
            total_input_tokens: 100,
            total_output_tokens: 0,
        };
        let last = RecordedUsage {
            inserted: true,
            estimated_micro_usd: None,
            cost_unknown: true,
        };
        let view = evaluate_budget_view(&summary, Some(last));
        assert!(view.is_incomplete);
        assert!(view.last_request_cost_label.contains("tidak diketahui"));
        assert!(view.spent_label.contains("tidak lengkap"));
        assert!(!view.spent_label.contains("USD 0.00"));
    }

    #[test]
    fn format_micro_usd_handles_i64_min_without_overflow() {
        let s = format_micro_usd(i64::MIN);
        assert!(s.starts_with("USD -"));
    }
}
