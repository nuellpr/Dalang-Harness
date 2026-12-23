use std::fs;
use std::path::Path;
use std::time::Duration;

use harness::context::policy::{ContextPolicy, PolicyError};
use harness::provider::primary::PrimaryProvider;
use harness::provider::secondary::SecondaryProvider;
use harness::provider::{ModelRef, ProviderError};
use harness::session::run::{cancel_pair, SessionError, SessionRunner};
use harness::session::switch::switch_and_continue;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn switch_between_two_providers_preserves_history_order_after_confirmation() {
    let primary_srv = MockServer::start().await;
    let secondary_srv = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{ "message": { "content": "Jawaban pertama dari penyedia A" } }],
            "usage": { "prompt_tokens": 50, "completion_tokens": 20 }
        })))
        .mount(&primary_srv)
        .await;

    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "content": [{ "type": "text", "text": "Jawaban lanjutan dari penyedia B" }],
            "usage": { "input_tokens": 90, "output_tokens": 30 }
        })))
        .mount(&secondary_srv)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let policy = ContextPolicy::new(dir.path()).unwrap();
    let primary = PrimaryProvider::with_config("key-a", primary_srv.uri(), 50_000).unwrap();
    let secondary = SecondaryProvider::with_config("key-b", secondary_srv.uri(), 50_000).unwrap();

    let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
    let (_h, mut cancel) = cancel_pair();

    let first = runner
        .submit_task(&primary, "Tugas awal: jelaskan error parser", &mut cancel)
        .await
        .expect("turn 1");
    assert_eq!(first.text, "Jawaban pertama dari penyedia A");

    let second = switch_and_continue(
        &mut runner,
        ModelRef::new("anthropic", "claude-3-5-sonnet"),
        &secondary,
        "Lanjutkan: usulkan perbaikan",
        true,
        &mut cancel,
    )
    .await
    .expect("turn 2")
    .expect("confirmed");
    assert_eq!(second.text, "Jawaban lanjutan dari penyedia B");

    let received = secondary_srv.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"], "Tugas awal: jelaskan error parser");
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["content"], "Jawaban pertama dari penyedia A");
    assert_eq!(messages[2]["role"], "user");
    assert_eq!(messages[2]["content"], "Lanjutkan: usulkan perbaikan");
}

#[tokio::test]
async fn cancelled_switch_sends_zero_requests_to_secondary_and_keeps_session() {
    let primary_srv = MockServer::start().await;
    let secondary_srv = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{ "message": { "content": "Jawaban A" } }]
        })))
        .mount(&primary_srv)
        .await;

    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "content": [{ "type": "text", "text": "Seharusnya tidak dipanggil" }]
        })))
        .mount(&secondary_srv)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let policy = ContextPolicy::new(dir.path()).unwrap();
    let primary = PrimaryProvider::with_config("key-a", primary_srv.uri(), 50_000).unwrap();
    let secondary = SecondaryProvider::with_config("key-b", secondary_srv.uri(), 50_000).unwrap();

    let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
    let (_h, mut cancel) = cancel_pair();

    runner
        .submit_task(&primary, "Tugas awal", &mut cancel)
        .await
        .unwrap();

    let result = switch_and_continue(
        &mut runner,
        ModelRef::new("anthropic", "claude-3-5-sonnet"),
        &secondary,
        "Lanjutkan",
        false,
        &mut cancel,
    )
    .await
    .unwrap();

    assert!(result.is_none());
    assert!(secondary_srv.received_requests().await.unwrap().is_empty());
    assert_eq!(runner.active_model.as_id(), "openai:gpt-4o-mini");
    assert_eq!(runner.history.len(), 2);
}

#[tokio::test]
async fn payload_includes_only_selected_file_and_rejects_outside_symlink() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{ "message": { "content": "OK" } }]
        })))
        .mount(&srv)
        .await;

    let outer = tempfile::tempdir().unwrap();
    let proj = outer.path().join("project");
    fs::create_dir(&proj).unwrap();

    let outside_secret = outer.path().join("outside_secret.txt");
    fs::write(&outside_secret, "RAHASIA_LUAR_ROOT").unwrap();
    fs::write(proj.join("selected.txt"), "MARKER_TERPILIH_ALPHA").unwrap();
    fs::write(proj.join("unselected.txt"), "MARKER_TIDAK_TERPILIH_BETA").unwrap();

    let mut policy = ContextPolicy::new(&proj).unwrap();

    // Attempt symlink pointing outside project root (best-effort on Windows without symlink privilege).
    let link_path = proj.join("escape_link.txt");
    #[cfg(unix)]
    let link_res = std::os::unix::fs::symlink(&outside_secret, &link_path);
    #[cfg(windows)]
    let link_res = std::os::windows::fs::symlink_file(&outside_secret, &link_path);

    if link_res.is_ok() {
        let err = policy.grant_file(Path::new("escape_link.txt")).unwrap_err();
        assert!(matches!(
            err,
            PolicyError::SymlinkEscape(_) | PolicyError::OutsideRoot(_)
        ));
    }

    // Path traversal outside root must always be rejected.
    let traversal_err = policy
        .grant_file(Path::new("../outside_secret.txt"))
        .unwrap_err();
    assert!(matches!(traversal_err, PolicyError::OutsideRoot(_)));

    // Grant only selected.txt.
    policy.grant_file(Path::new("selected.txt")).unwrap();

    let adapter = PrimaryProvider::with_config("k", srv.uri(), 50_000).unwrap();
    let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
    let (_h, mut cancel) = cancel_pair();

    runner
        .submit_task(&adapter, "Analisis file terpilih", &mut cancel)
        .await
        .unwrap();

    let received = srv.received_requests().await.unwrap();
    let raw_body = String::from_utf8(received[0].body.clone()).unwrap();
    assert!(raw_body.contains("MARKER_TERPILIH_ALPHA"));
    assert!(!raw_body.contains("MARKER_TIDAK_TERPILIH_BETA"));
    assert!(!raw_body.contains("RAHASIA_LUAR_ROOT"));
}

#[tokio::test]
async fn timeout_does_not_mutate_project_files() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(2))
                .set_body_json(serde_json::json!({
                    "choices": [{ "message": { "content": "terlambat" } }]
                })),
        )
        .mount(&srv)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.rs");
    fs::write(&file, "fn original() {}\n").unwrap();

    let mut policy = ContextPolicy::new(dir.path()).unwrap();
    policy.grant_file(Path::new("app.rs")).unwrap();

    let adapter = PrimaryProvider::with_config("k", srv.uri(), 50_000).unwrap();
    let mut runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy)
        .with_timeout(Duration::from_millis(80));
    let (_h, mut cancel) = cancel_pair();

    let err = runner
        .submit_task(&adapter, "Ubah fungsi", &mut cancel)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        SessionError::Provider(ProviderError::Timeout)
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), "fn original() {}\n");
}
