use std::fs;
use std::path::Path;

use harness::context::policy::ContextPolicy;
use harness::provider::{DiffDecisionRecord, FileProposal, ModelRef};
use harness::session::restore::SessionStore;
use harness::session::run::SessionRunner;

#[test]
fn restores_project_a_after_restart_and_isolates_project_b() {
    let db_dir = tempfile::tempdir().unwrap();
    let db_path = db_dir.path().join("dalang.db");

    let proj_a = tempfile::tempdir().unwrap();
    let proj_b = tempfile::tempdir().unwrap();
    fs::write(proj_a.path().join("alpha.rs"), "fn alpha() {}\n").unwrap();
    fs::write(proj_b.path().join("beta.rs"), "fn beta() {}\n").unwrap();

    // First process lifecycle: work on Project A, record decision, and close DB.
    {
        let mut policy_a = ContextPolicy::new(proj_a.path()).unwrap();
        policy_a.grant_file(Path::new("alpha.rs")).unwrap();

        let mut runner_a =
            SessionRunner::new(ModelRef::new("anthropic", "claude-3-5-sonnet"), policy_a);
        runner_a
            .history
            .push_user("Audit fungsi alpha", vec!["alpha.rs".into()]);
        runner_a.history.push_assistant(
            "Fungsi alpha aman.",
            vec![],
            "anthropic:claude-3-5-sonnet",
        );

        let mut store = SessionStore::open(&db_path).unwrap();
        let meta = store.save_session(&runner_a, None).unwrap();
        store
            .record_diff_decisions(
                &mut runner_a,
                meta.session_id,
                vec![DiffDecisionRecord {
                    relative_path: "alpha.rs".into(),
                    accepted: true,
                    applied: true,
                    snapshot_sha256: "deadbeef".into(),
                }],
            )
            .unwrap();
    }

    // Second process lifecycle (after terminal restart): reopen DB.
    {
        let mut store = SessionStore::open(&db_path).unwrap();

        // Project A resumes with last model, grants, history, and decisions.
        let resumed_a = store
            .restore_latest(proj_a.path())
            .unwrap()
            .expect("project A should resume");
        assert_eq!(
            resumed_a.runner.active_model.as_id(),
            "anthropic:claude-3-5-sonnet"
        );
        assert_eq!(resumed_a.runner.policy.granted_paths(), vec!["alpha.rs"]);
        assert_eq!(resumed_a.runner.history.len(), 2);
        assert_eq!(resumed_a.runner.history.messages()[1].decisions.len(), 1);

        // Project B must NOT see Project A's history or grants.
        assert!(store.restore_latest(proj_b.path()).unwrap().is_none());

        // Saving Project B keeps both projects cleanly isolated.
        let mut policy_b = ContextPolicy::new(proj_b.path()).unwrap();
        policy_b.grant_file(Path::new("beta.rs")).unwrap();
        let mut runner_b = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy_b);
        runner_b
            .history
            .push_user("Kerjakan beta", vec!["beta.rs".into()]);
        store.save_session(&runner_b, None).unwrap();

        let resumed_b = store
            .restore_latest(proj_b.path())
            .unwrap()
            .expect("project B should resume");
        assert_eq!(resumed_b.runner.policy.granted_paths(), vec!["beta.rs"]);
        assert_eq!(resumed_b.runner.active_model.as_id(), "openai:gpt-4o-mini");
        assert_eq!(resumed_b.runner.history.len(), 1);
    }
}

#[test]
fn restored_historical_proposals_are_never_auto_applied() {
    let db_dir = tempfile::tempdir().unwrap();
    let db_path = db_dir.path().join("dalang.db");
    let proj = tempfile::tempdir().unwrap();
    let file = proj.path().join("target.rs");
    fs::write(&file, "fn untouched() {}\n").unwrap();

    {
        let mut policy = ContextPolicy::new(proj.path()).unwrap();
        policy.grant_file(Path::new("target.rs")).unwrap();
        let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
        runner
            .history
            .push_user("Usulkan edit", vec!["target.rs".into()]);
        runner.history.push_assistant(
            "Usulan tersedia",
            vec![FileProposal {
                relative_path: "target.rs".into(),
                proposed_content: "fn overwritten() {}\n".into(),
                rationale: None,
            }],
            "openai:gpt-4o-mini",
        );
        let mut store = SessionStore::open(&db_path).unwrap();
        store.save_session(&runner, None).unwrap();
    }

    let store = SessionStore::open(&db_path).unwrap();
    let resumed = store.restore_latest(proj.path()).unwrap().unwrap();
    assert_eq!(resumed.runner.history.messages()[1].proposals.len(), 1);
    assert_eq!(fs::read_to_string(&file).unwrap(), "fn untouched() {}\n");
}
