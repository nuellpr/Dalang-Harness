use harness::context::policy::ContextPolicy;
use harness::provider::{ModelRef, TokenUsage};
use harness::session::restore::SessionStore;
use harness::session::run::SessionRunner;
use harness::ui::budget::{evaluate_budget_view, BudgetAlertLevel};
use harness::usage::meter::{ModelRate, PricingTable, UsageMeter};

#[test]
fn budget_threshold_warns_when_crossing_80_pct_and_deduplicates_request_ref() {
    let proj = tempfile::tempdir().unwrap();
    let policy = ContextPolicy::new(proj.path()).unwrap();
    let runner = SessionRunner::new(ModelRef::new("openai", "test-model"), policy);

    let mut store = SessionStore::open_in_memory().unwrap();
    let meta = store.save_session(&runner, None).unwrap();

    // 1 USD per 1M input tokens (1 micro-USD per input token) for exact deterministic math.
    let mut pricing = PricingTable::empty();
    pricing.set_rate("openai:test-model", ModelRate::new(1_000_000, 1_000_000));

    let meter = UsageMeter::new(&store, pricing).unwrap();
    // Budget: USD 1.00 (1_000_000 micro-USD), warn at 80%.
    meter
        .set_project_budget(meta.project_id, Some(1_000_000), Some(80))
        .unwrap();

    // First request: USD 0.79 (790_000 micro-USD) -> below 80% threshold.
    let r1 = meter
        .record_usage(
            meta.session_id,
            "req-001",
            "openai:test-model",
            TokenUsage {
                input_tokens: Some(700_000),
                output_tokens: Some(90_000),
            },
        )
        .unwrap();
    assert!(r1.inserted);
    assert_eq!(r1.estimated_micro_usd, Some(790_000));

    let summary_79 = meter.project_summary(meta.project_id).unwrap();
    let view_79 = evaluate_budget_view(&summary_79, Some(r1));
    assert_eq!(view_79.alert_level, BudgetAlertLevel::Normal);
    assert!(view_79.warning_banner.is_none());

    // Duplicate request_ref must NOT increase total.
    let dup = meter
        .record_usage(
            meta.session_id,
            "req-001",
            "openai:test-model",
            TokenUsage {
                input_tokens: Some(700_000),
                output_tokens: Some(90_000),
            },
        )
        .unwrap();
    assert!(!dup.inserted);
    assert_eq!(
        meter
            .project_summary(meta.project_id)
            .unwrap()
            .total_known_micro_usd,
        790_000
    );

    // Second request: +USD 0.02 -> total USD 0.81 (810_000 micro-USD) -> crosses 80% threshold!
    let r2 = meter
        .record_usage(
            meta.session_id,
            "req-002",
            "openai:test-model",
            TokenUsage {
                input_tokens: Some(15_000),
                output_tokens: Some(5_000),
            },
        )
        .unwrap();
    assert!(r2.inserted);
    assert_eq!(r2.estimated_micro_usd, Some(20_000));

    let summary_81 = meter.project_summary(meta.project_id).unwrap();
    assert_eq!(summary_81.total_known_micro_usd, 810_000);
    let view_81 = evaluate_budget_view(&summary_81, Some(r2));
    assert_eq!(view_81.alert_level, BudgetAlertLevel::WarningThreshold);
    assert!(view_81.warning_banner.is_some());
}

#[test]
fn missing_pricing_or_tokens_marks_request_unknown_and_total_incomplete() {
    let proj = tempfile::tempdir().unwrap();
    let policy = ContextPolicy::new(proj.path()).unwrap();
    let runner = SessionRunner::new(ModelRef::new("custom", "unpriced-v1"), policy);

    let mut store = SessionStore::open_in_memory().unwrap();
    let meta = store.save_session(&runner, None).unwrap();

    // Empty pricing table -> missing rate.
    let meter = UsageMeter::new(&store, PricingTable::empty()).unwrap();
    let rec = meter
        .record_usage(
            meta.session_id,
            "req-unpriced",
            "custom:unpriced-v1",
            TokenUsage {
                input_tokens: Some(500),
                output_tokens: Some(200),
            },
        )
        .unwrap();
    assert!(rec.inserted);
    assert!(rec.cost_unknown);
    assert_eq!(rec.estimated_micro_usd, None);

    // Also test missing token count with a known model.
    let mut pricing_with_known = PricingTable::with_defaults();
    pricing_with_known.set_rate("openai:gpt-4o-mini", ModelRate::new(150_000, 600_000));
    let meter2 = UsageMeter::new(&store, pricing_with_known).unwrap();
    let rec2 = meter2
        .record_usage(
            meta.session_id,
            "req-missing-tokens",
            "openai:gpt-4o-mini",
            TokenUsage {
                input_tokens: Some(500),
                output_tokens: None,
            },
        )
        .unwrap();
    assert!(rec2.cost_unknown);
    assert_eq!(rec2.estimated_micro_usd, None);

    let summary = meter2.project_summary(meta.project_id).unwrap();
    assert!(summary.is_incomplete());
    assert_eq!(summary.unknown_cost_events, 2);

    let view = evaluate_budget_view(&summary, Some(rec2));
    assert!(view.is_incomplete);
    assert!(view.last_request_cost_label.contains("tidak diketahui"));
    assert!(view.spent_label.contains("tidak lengkap"));
    assert!(!view.spent_label.contains("USD 0.00"));
}
