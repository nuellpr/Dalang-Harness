use std::fs;
use std::path::Path;

use harness::change::apply::{apply_reviewed_changes, ApplyError};
use harness::change::proposal::validate_batch;
use harness::context::policy::ContextPolicy;
use harness::provider::FileProposal;
use harness::ui::review::{ReviewDecision, ReviewPanelState};

#[test]
fn partial_approval_modifies_only_accepted_file() {
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("a.rs");
    let path_b = dir.path().join("b.rs");
    fs::write(&path_a, "fn a() { 1 }\n").unwrap();
    fs::write(&path_b, "fn b() { 1 }\n").unwrap();

    let mut policy = ContextPolicy::new(dir.path()).unwrap();
    policy.grant_file(Path::new("a.rs")).unwrap();
    policy.grant_file(Path::new("b.rs")).unwrap();
    let snaps = policy.read_all_granted().unwrap();

    let proposals = vec![
        FileProposal {
            relative_path: "a.rs".into(),
            proposed_content: "fn a() { 2 }\n".into(),
            rationale: Some("update a".into()),
        },
        FileProposal {
            relative_path: "b.rs".into(),
            proposed_content: "fn b() { 2 }\n".into(),
            rationale: Some("update b".into()),
        },
    ];

    let (valid, blocked) = validate_batch(&policy, &snaps, &proposals);
    assert!(blocked.is_empty());
    assert_eq!(valid.len(), 2);

    let mut panel = ReviewPanelState::new(valid, blocked);
    assert!(panel.set_decision("a.rs", ReviewDecision::Accepted));
    assert!(panel.set_decision("b.rs", ReviewDecision::Rejected));

    let report = apply_reviewed_changes(&policy, &panel);
    assert!(report.all_accepted_succeeded());
    assert_eq!(report.applied_files(), vec!["a.rs"]);

    assert_eq!(fs::read_to_string(&path_a).unwrap(), "fn a() { 2 }\n");
    assert_eq!(fs::read_to_string(&path_b).unwrap(), "fn b() { 1 }\n");
}

#[test]
fn rejects_unselected_outside_root_and_new_file_targets() {
    let outer = tempfile::tempdir().unwrap();
    let proj = outer.path().join("proj");
    fs::create_dir(&proj).unwrap();

    let outside = outer.path().join("outside.txt");
    fs::write(&outside, "luar").unwrap();
    fs::write(proj.join("allowed.rs"), "fn ok() {}\n").unwrap();
    fs::write(proj.join("unselected.rs"), "fn untouched() {}\n").unwrap();

    let mut policy = ContextPolicy::new(&proj).unwrap();
    policy.grant_file(Path::new("allowed.rs")).unwrap();
    let snaps = policy.read_all_granted().unwrap();

    let proposals = vec![
        FileProposal {
            relative_path: "unselected.rs".into(),
            proposed_content: "hacked".into(),
            rationale: None,
        },
        FileProposal {
            relative_path: "../outside.txt".into(),
            proposed_content: "hacked".into(),
            rationale: None,
        },
        FileProposal {
            relative_path: "brand_new.rs".into(),
            proposed_content: "new file".into(),
            rationale: None,
        },
    ];

    let (valid, blocked) = validate_batch(&policy, &snaps, &proposals);
    assert!(valid.is_empty());
    assert_eq!(blocked.len(), 3);

    assert_eq!(
        fs::read_to_string(proj.join("unselected.rs")).unwrap(),
        "fn untouched() {}\n"
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "luar");
    assert!(!proj.join("brand_new.rs").exists());
}

#[test]
fn conflict_after_diff_prevents_overwrite_and_surfaces_partial_failure() {
    let dir = tempfile::tempdir().unwrap();
    let clean = dir.path().join("clean.rs");
    let conflict = dir.path().join("conflict.rs");
    fs::write(&clean, "clean v1\n").unwrap();
    fs::write(&conflict, "conflict v1\n").unwrap();

    let mut policy = ContextPolicy::new(dir.path()).unwrap();
    policy.grant_file(Path::new("clean.rs")).unwrap();
    policy.grant_file(Path::new("conflict.rs")).unwrap();
    let snaps = policy.read_all_granted().unwrap();

    let proposals = vec![
        FileProposal {
            relative_path: "clean.rs".into(),
            proposed_content: "clean v2\n".into(),
            rationale: None,
        },
        FileProposal {
            relative_path: "conflict.rs".into(),
            proposed_content: "conflict v2 ai\n".into(),
            rationale: None,
        },
    ];

    let (valid, blocked) = validate_batch(&policy, &snaps, &proposals);
    let mut panel = ReviewPanelState::new(valid, blocked);
    panel.set_decision("clean.rs", ReviewDecision::Accepted);
    panel.set_decision("conflict.rs", ReviewDecision::Accepted);

    // External edit happens after diff is shown.
    fs::write(&conflict, "conflict v2 user edit\n").unwrap();

    let report = apply_reviewed_changes(&policy, &panel);
    assert!(!report.all_accepted_succeeded());
    assert_eq!(report.applied_files(), vec!["clean.rs"]);
    assert_eq!(report.failed_files().len(), 1);
    assert_eq!(report.failed_files()[0].0, "conflict.rs");
    assert!(matches!(
        report.failed_files()[0].1,
        ApplyError::Conflict { .. }
    ));

    assert_eq!(fs::read_to_string(&clean).unwrap(), "clean v2\n");
    assert_eq!(
        fs::read_to_string(&conflict).unwrap(),
        "conflict v2 user edit\n"
    );
}
