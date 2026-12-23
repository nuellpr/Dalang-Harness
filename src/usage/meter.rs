use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::params;
use serde::Deserialize;

use crate::provider::{ProviderResponse, TokenUsage};
use crate::session::restore::{SessionStore, StoreError};

const MIGRATION_002_USAGE: &str = include_str!("../../migrations/002_usage.sql");
const MIGRATION_003_USAGE_PRESERVE: &str = include_str!("../../migrations/003_usage_preserve.sql");

/// Pricing rate expressed in micro-USD per 1,000,000 tokens (1 USD = 1_000_000 micro-USD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelRate {
    pub input_micro_usd_per_million: u64,
    pub output_micro_usd_per_million: u64,
}

impl ModelRate {
    pub const fn new(input_micro_usd_per_million: u64, output_micro_usd_per_million: u64) -> Self {
        Self {
            input_micro_usd_per_million,
            output_micro_usd_per_million,
        }
    }
}

/// Configurable model pricing table.
#[derive(Debug, Clone, Default)]
pub struct PricingTable {
    rates: HashMap<String, ModelRate>,
    catalog_fallback: bool,
}

impl PricingTable {
    pub fn empty() -> Self {
        Self {
            rates: HashMap::new(),
            catalog_fallback: false,
        }
    }

    pub fn with_defaults() -> Self {
        let mut t = Self::empty();
        t.catalog_fallback = true;
        t.set_rate("openai:gpt-4o-mini", ModelRate::new(150_000, 600_000));
        t.set_rate("openai:gpt-4o", ModelRate::new(2_500_000, 10_000_000));
        t.set_rate(
            "anthropic:claude-3-5-sonnet",
            ModelRate::new(3_000_000, 15_000_000),
        );
        t.set_rate(
            "anthropic:claude-3-5-haiku",
            ModelRate::new(800_000, 4_000_000),
        );
        if let Some(path) = Self::default_override_path() {
            if path.exists() {
                let _ = t.apply_overrides_from_path(&path);
            } else if let Some(legacy) = crate::brand::legacy_config_dir() {
                let legacy_path = legacy.join("pricing.json");
                if legacy_path.exists() {
                    let _ = t.apply_overrides_from_path(&legacy_path);
                }
            }
        }
        t
    }

    pub fn default_override_path() -> Option<PathBuf> {
        crate::brand::config_dir().map(|dir| dir.join("pricing.json"))
    }

    /// Loads external model pricing overrides from a JSON map (`model_ref` -> rate).
    /// Accepts either `input_usd_per_million`/`output_usd_per_million` or exact micro-USD fields.
    pub fn apply_overrides_from_path(&mut self, path: &Path) -> Result<usize, String> {
        #[derive(Deserialize)]
        struct PricingOverrideEntry {
            input_usd_per_million: Option<f64>,
            output_usd_per_million: Option<f64>,
            input_micro_usd_per_million: Option<u64>,
            output_micro_usd_per_million: Option<u64>,
        }

        let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let map: HashMap<String, PricingOverrideEntry> = serde_json::from_str(&raw)
            .map_err(|e| format!("Format pricing.json tidak valid: {e}"))?;
        let mut applied = 0usize;
        for (model_ref, entry) in map {
            let input = entry.input_micro_usd_per_million.or_else(|| {
                entry
                    .input_usd_per_million
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .map(|v| (v * 1_000_000.0).round() as u64)
            });
            let output = entry.output_micro_usd_per_million.or_else(|| {
                entry
                    .output_usd_per_million
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .map(|v| (v * 1_000_000.0).round() as u64)
            });
            if let (Some(inp), Some(out)) = (input, output) {
                self.set_rate(model_ref, ModelRate::new(inp, out));
                applied += 1;
            }
        }
        Ok(applied)
    }

    pub fn set_rate(&mut self, model_ref: impl Into<String>, rate: ModelRate) {
        self.rates.insert(model_ref.into(), rate);
    }

    /// Estimates cost in micro-USD. Returns `None` if rate or either token count is missing
    /// (never silently treats missing data as zero).
    pub fn estimate_micro_usd(&self, model_ref: &str, usage: TokenUsage) -> Option<i64> {
        let rate = self.rates.get(model_ref).copied().or_else(|| {
            if self.catalog_fallback {
                crate::provider::catalog::pricing_rate(model_ref)
            } else {
                None
            }
        })?;
        let input = usage.input_tokens?;
        let output = usage.output_tokens?;
        let input_num = u128::from(input) * u128::from(rate.input_micro_usd_per_million);
        let output_num = u128::from(output) * u128::from(rate.output_micro_usd_per_million);
        let total_num = input_num.checked_add(output_num)?;
        i64::try_from(total_num / 1_000_000).ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedUsage {
    pub inserted: bool,
    pub estimated_micro_usd: Option<i64>,
    pub cost_unknown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectUsageSummary {
    pub project_id: i64,
    pub budget_micro_usd: Option<i64>,
    pub warn_pct: Option<u8>,
    pub total_known_micro_usd: i64,
    pub total_events: u64,
    pub unknown_cost_events: u64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
}

impl ProjectUsageSummary {
    /// True if any recorded event lacked pricing or token data.
    pub fn is_incomplete(&self) -> bool {
        self.unknown_cost_events > 0
    }

    pub fn is_budget_exceeded(&self) -> bool {
        matches!(self.budget_micro_usd, Some(b) if b > 0 && self.total_known_micro_usd >= b)
    }
}

/// Records normalized token usage with `request_ref` deduplication and summarizes project spend.
pub struct UsageMeter<'a> {
    store: &'a SessionStore,
    pricing: PricingTable,
}

impl<'a> UsageMeter<'a> {
    pub fn new(store: &'a SessionStore, pricing: PricingTable) -> Result<Self, StoreError> {
        store.apply_migration("002_usage", MIGRATION_002_USAGE)?;
        store.apply_migration("003_usage_preserve", MIGRATION_003_USAGE_PRESERVE)?;
        Ok(Self { store, pricing })
    }

    pub fn set_project_budget(
        &self,
        project_id: i64,
        budget_micro_usd: Option<i64>,
        warn_pct: Option<u8>,
    ) -> Result<(), StoreError> {
        if let Some(b) = budget_micro_usd {
            if b <= 0 {
                return Err(StoreError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Anggaran proyek harus lebih besar dari 0",
                )));
            }
        }
        if let Some(w) = warn_pct {
            if !(1..=100).contains(&w) {
                return Err(StoreError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Ambang peringatan anggaran harus antara 1% dan 100%",
                )));
            }
        }
        self.store.conn().execute(
            "UPDATE project SET budget_micro_usd = ?1, warn_pct = ?2 WHERE id = ?3",
            params![budget_micro_usd, warn_pct.map(i64::from), project_id],
        )?;
        Ok(())
    }

    /// Atomically updates project budget and/or warning percentage without clearing omitted fields.
    pub fn update_project_budget(
        &self,
        project_id: i64,
        budget_micro_usd: Option<i64>,
        warn_pct: Option<u8>,
    ) -> Result<(), StoreError> {
        if let Some(b) = budget_micro_usd {
            if b <= 0 {
                return Err(StoreError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Anggaran proyek harus lebih besar dari 0",
                )));
            }
        }
        if let Some(w) = warn_pct {
            if !(1..=100).contains(&w) {
                return Err(StoreError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Ambang peringatan anggaran harus antara 1% dan 100%",
                )));
            }
        }
        self.store.conn().execute(
            "UPDATE project
             SET budget_micro_usd = COALESCE(?1, budget_micro_usd),
                 warn_pct = COALESCE(?2, warn_pct)
             WHERE id = ?3",
            params![budget_micro_usd, warn_pct.map(i64::from), project_id],
        )?;
        Ok(())
    }

    /// Inserts a usage event deduplicated by `request_ref`. Duplicate IDs are ignored and do not
    /// increase totals.
    pub fn record_usage(
        &self,
        session_id: i64,
        request_ref: &str,
        model_ref: &str,
        usage: TokenUsage,
    ) -> Result<RecordedUsage, StoreError> {
        let estimated = self.pricing.estimate_micro_usd(model_ref, usage);
        let rows = self.store.conn().execute(
            "INSERT OR IGNORE INTO usage_event
             (session_id, request_ref, model_ref, input_tokens, output_tokens, estimated_micro_usd)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                session_id,
                request_ref,
                model_ref,
                usage
                    .input_tokens
                    .map(|v| i64::try_from(v).unwrap_or(i64::MAX)),
                usage
                    .output_tokens
                    .map(|v| i64::try_from(v).unwrap_or(i64::MAX)),
                estimated,
            ],
        )?;
        Ok(RecordedUsage {
            inserted: rows > 0,
            estimated_micro_usd: estimated,
            cost_unknown: estimated.is_none(),
        })
    }

    pub fn record_response(
        &self,
        session_id: i64,
        response: &ProviderResponse,
    ) -> Result<RecordedUsage, StoreError> {
        self.record_usage(
            session_id,
            &response.request_ref,
            &response.model_ref,
            response.usage,
        )
    }

    pub fn project_summary(&self, project_id: i64) -> Result<ProjectUsageSummary, StoreError> {
        let conn = self.store.conn();
        let tx = conn.unchecked_transaction()?;

        let (budget_micro_usd, warn_pct_i64): (Option<i64>, Option<i64>) = tx.query_row(
            "SELECT budget_micro_usd, warn_pct FROM project WHERE id = ?1",
            params![project_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;

        let (total_known, total_events, unknown_events, total_in, total_out): (
            i64,
            i64,
            i64,
            i64,
            i64,
        ) = tx.query_row(
            "SELECT
                COALESCE(SUM(u.estimated_micro_usd), 0),
                COUNT(u.id),
                COALESCE(SUM(CASE WHEN u.estimated_micro_usd IS NULL THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(u.input_tokens), 0),
                COALESCE(SUM(u.output_tokens), 0)
             FROM usage_event u
             INNER JOIN session s ON s.id = u.session_id
             WHERE s.project_id = ?1",
            params![project_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;

        let arch_res = tx.query_row(
            "SELECT
                COALESCE(SUM(archived_known_micro_usd), 0),
                COALESCE(SUM(archived_events), 0),
                COALESCE(SUM(archived_unknown_events), 0),
                COALESCE(SUM(archived_input_tokens), 0),
                COALESCE(SUM(archived_output_tokens), 0)
             FROM project_archived_usage
             WHERE project_id = ?1",
            params![project_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        );
        let (arch_known, arch_events, arch_unknown, arch_in, arch_out): (i64, i64, i64, i64, i64) =
            match arch_res {
                Ok(vals) => vals,
                Err(rusqlite::Error::SqliteFailure(_, Some(msg)))
                    if msg.contains("no such table") =>
                {
                    (0, 0, 0, 0, 0)
                }
                Err(err) => return Err(err.into()),
            };

        tx.commit()?;

        let total_known = total_known.saturating_add(arch_known);
        let total_events = total_events.saturating_add(arch_events);
        let unknown_events = unknown_events.saturating_add(arch_unknown);
        let total_in = total_in.saturating_add(arch_in);
        let total_out = total_out.saturating_add(arch_out);

        Ok(ProjectUsageSummary {
            project_id,
            budget_micro_usd,
            warn_pct: warn_pct_i64.and_then(|v| u8::try_from(v).ok()),
            total_known_micro_usd: total_known,
            total_events: total_events.max(0) as u64,
            unknown_cost_events: unknown_events.max(0) as u64,
            total_input_tokens: total_in.max(0) as u64,
            total_output_tokens: total_out.max(0) as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_rate_or_tokens_returns_none_not_zero() {
        let table = PricingTable::with_defaults();
        assert!(table
            .estimate_micro_usd(
                "unknown:model",
                TokenUsage {
                    input_tokens: Some(1000),
                    output_tokens: Some(500)
                }
            )
            .is_none());
        assert!(table
            .estimate_micro_usd(
                "openai:gpt-4o-mini",
                TokenUsage {
                    input_tokens: None,
                    output_tokens: Some(500)
                }
            )
            .is_none());
    }

    #[test]
    fn deleting_session_preserves_project_cumulative_spend() {
        let dir = tempfile::tempdir().unwrap();
        let policy = crate::context::policy::ContextPolicy::new(dir.path()).unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();
        let runner = crate::session::run::SessionRunner::new(
            crate::provider::ModelRef::new("openai", "gpt-4o-mini"),
            policy,
        );
        let meta = store.save_session(&runner, None).unwrap();
        {
            let meter = UsageMeter::new(&store, PricingTable::with_defaults()).unwrap();
            meter
                .record_usage(
                    meta.session_id,
                    "req-del-1",
                    "openai:gpt-4o-mini",
                    TokenUsage {
                        input_tokens: Some(1_000_000),
                        output_tokens: Some(1_000_000),
                    },
                )
                .unwrap();
            let before = meter.project_summary(meta.project_id).unwrap();
            assert_eq!(before.total_known_micro_usd, 750_000);
        }
        assert!(store.delete_session(dir.path(), meta.session_id).unwrap());
        let meter = UsageMeter::new(&store, PricingTable::with_defaults()).unwrap();
        let after = meter.project_summary(meta.project_id).unwrap();
        assert_eq!(after.total_known_micro_usd, 750_000);
        assert_eq!(after.total_events, 1);
    }

    #[test]
    fn loads_pricing_overrides_from_json_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pricing.json");
        std::fs::write(
            &path,
            r#"{
                "openai:gpt-4o-mini": { "input_usd_per_million": 0.25, "output_usd_per_million": 1.0 },
                "custom:my-model": { "input_micro_usd_per_million": 500000, "output_micro_usd_per_million": 2000000 }
            }"#,
        )
        .unwrap();
        let mut table = PricingTable::with_defaults();
        assert_eq!(table.apply_overrides_from_path(&path).unwrap(), 2);
        let usage = TokenUsage {
            input_tokens: Some(1_000_000),
            output_tokens: Some(1_000_000),
        };
        assert_eq!(
            table.estimate_micro_usd("openai:gpt-4o-mini", usage),
            Some(1_250_000)
        );
        assert_eq!(
            table.estimate_micro_usd("custom:my-model", usage),
            Some(2_500_000)
        );
    }

    #[test]
    fn update_project_budget_is_atomic_and_preserves_omitted_fields() {
        let dir = tempfile::tempdir().unwrap();
        let policy = crate::context::policy::ContextPolicy::new(dir.path()).unwrap();
        let mut store = SessionStore::open_in_memory().unwrap();
        let runner = crate::session::run::SessionRunner::new(
            crate::provider::ModelRef::new("openai", "gpt-4o-mini"),
            policy,
        );
        let meta = store.save_session(&runner, None).unwrap();
        let meter = UsageMeter::new(&store, PricingTable::with_defaults()).unwrap();

        meter
            .update_project_budget(meta.project_id, Some(2_000_000), Some(75))
            .unwrap();
        meter
            .update_project_budget(meta.project_id, None, Some(90))
            .unwrap();
        let s1 = meter.project_summary(meta.project_id).unwrap();
        assert_eq!(s1.budget_micro_usd, Some(2_000_000));
        assert_eq!(s1.warn_pct, Some(90));

        meter
            .update_project_budget(meta.project_id, Some(5_000_000), None)
            .unwrap();
        let s2 = meter.project_summary(meta.project_id).unwrap();
        assert_eq!(s2.budget_micro_usd, Some(5_000_000));
        assert_eq!(s2.warn_pct, Some(90));

        assert!(meter
            .update_project_budget(meta.project_id, Some(0), None)
            .is_err());
        assert!(meter
            .update_project_budget(meta.project_id, None, Some(101))
            .is_err());
    }
}
