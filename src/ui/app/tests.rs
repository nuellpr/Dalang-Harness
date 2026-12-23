use super::keys::apply_terminal_event;
use super::render::{cached_markdown_lines, render_ui};
use super::*;

#[test]
fn ctrl_w_with_multibyte_unicode_whitespace_does_not_panic() {
    let dir = tempfile::tempdir().unwrap();
    let policy = ContextPolicy::new(dir.path()).unwrap();
    let runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
    let store = SessionStore::open_in_memory().unwrap();
    let registry = ProviderRegistry::load_from(dir.path().to_path_buf());
    let extensions = ExtensionManager::load_from(dir.path().to_path_buf(), None, vec![]);
    let mut state = AppState::new(
        runner, store, registry, extensions, None, None, false, false, false,
    );
    state.input = "halo\u{00A0}dunia".to_string();
    state.input_cursor = state.input.chars().count();
    state.delete_word_before_cursor();
    assert_eq!(state.input, "halo\u{00A0}");
}

fn make_test_app_state(dir: &Path, plan_mode: bool) -> AppState {
    let policy = ContextPolicy::new(dir).unwrap();
    let runner = SessionRunner::new(ModelRef::new("openai", "gpt-4o-mini"), policy);
    let store = SessionStore::open_in_memory().unwrap();
    let registry = ProviderRegistry::load_from(dir.to_path_buf());
    let extensions = ExtensionManager::load_from(dir.to_path_buf(), None, vec![]);
    AppState::new(
        runner, store, registry, extensions, None, None, false, false, plan_mode,
    )
}

#[tokio::test]
async fn tui_f2_to_f10_shortcuts_switch_views_cancel_inflight_and_render_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    let backend = ratatui::backend::TestBackend::new(120, 40);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();

    state.discovery_in_flight = Some(cancel_pair().0);
    state.oauth_in_flight = Some(cancel_pair().0);
    state.ext_view.loading_label = Some("Loading".into());

    for fkey in [
        KeyCode::F(2),
        KeyCode::F(3),
        KeyCode::F(4),
        KeyCode::F(5),
        KeyCode::F(6),
        KeyCode::F(7),
        KeyCode::F(8),
        KeyCode::F(9),
        KeyCode::F(10),
    ] {
        state.handle_key(fkey, KeyModifiers::NONE);
        if fkey != KeyCode::F(6) {
            assert!(state.discovery_in_flight.is_none());
        }
        assert!(state.oauth_in_flight.is_none());
        assert!(state.ext_view.loading_label.is_none());
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    }
    assert!(state.discovery_gen > 0);
    assert!(state.oauth_gen > 0);
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
}

#[test]
fn tui_renders_mcp_inspector_and_background_jobs_views() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    let backend = ratatui::backend::TestBackend::new(110, 36);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();

    state.handle_key(KeyCode::F(12), KeyModifiers::NONE);
    assert!(matches!(state.view, ActiveView::McpInspect));
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(state.mcp_inspect_scroll, 1);
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(matches!(state.view, ActiveView::Chat));

    let root = dir.path().to_path_buf();
    let msg = crate::tools::background::start_background_command(
        &root,
        if cfg!(windows) {
            "Start-Sleep -Seconds 5"
        } else {
            "sleep 5"
        },
        None,
    )
    .expect("start bg job");
    let job_id = msg.split_whitespace().nth(1).unwrap().to_string();
    state.view = ActiveView::Jobs;
    state.jobs_scroll = 0;
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(state.jobs_scroll, 1);
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let _ = crate::tools::background::stop_background_command(&job_id);
}

#[test]
fn tui_ctrl_c_drains_pending_tool_queue_and_cancels_oauth_without_quitting() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);

    state.oauth_in_flight = Some(cancel_pair().0);
    state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(state.oauth_in_flight.is_none());
    assert!(!state.should_quit);

    state.pending_tool_approval = Some(PendingToolApproval::Shell {
        tool_call_id: "tc1".into(),
        tool_name: "run_command".into(),
        command: "echo hi".into(),
        timeout_secs: None,
        job_id: None,
    });
    state.pending_tool_queue.push_back(ToolCall {
        id: "tc2".into(),
        name: "read_file".into(),
        arguments: serde_json::json!({"path": "a.rs"}),
    });
    state.pending_tool_queue.push_back(ToolCall {
        id: "tc3".into(),
        name: "list_files".into(),
        arguments: serde_json::json!({}),
    });
    state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(state.pending_tool_queue.is_empty());
    assert!(!state.should_quit);
    let tool_ids: Vec<&str> = state
        .runner
        .history
        .messages()
        .iter()
        .filter(|m| m.role == crate::provider::Role::Tool)
        .filter_map(|m| m.tool_call_id.as_deref())
        .collect();
    assert_eq!(tool_ids, vec!["tc1", "tc2", "tc3"]);

    let dummy_srv = crate::extensions::mcp::McpServerConfig {
        id: "vercel".into(),
        name: "Vercel".into(),
        description: String::new(),
        category: "Dev".into(),
        transport: crate::extensions::mcp::McpTransport::Http {
            url: "https://mcp.vercel.com".into(),
        },
        required_env: vec![],
        oauth: None,
        enabled: true,
        discovered_tools: vec![],
    };
    state.pending_mcp_call = Some((
        dummy_srv,
        crate::provider::McpToolCallRequest {
            server_id: "vercel".into(),
            tool_name: "list_teams".into(),
            arguments: serde_json::json!({}),
        },
    ));
    state.pending_mcp_native_call = Some(("m1".into(), "mcp__vercel__list_teams".into()));
    state.pending_tool_queue.push_back(ToolCall {
        id: "m2".into(),
        name: "mcp__vercel__list_projects".into(),
        arguments: serde_json::json!({}),
    });
    state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(state.pending_tool_queue.is_empty());
    assert!(!state.should_quit);
    let tool_ids: Vec<&str> = state
        .runner
        .history
        .messages()
        .iter()
        .filter(|m| m.role == crate::provider::Role::Tool)
        .filter_map(|m| m.tool_call_id.as_deref())
        .collect();
    assert_eq!(tool_ids, vec!["tc1", "tc2", "tc3", "m1", "m2"]);
}

#[test]
fn tui_ctrl_and_alt_chars_do_not_insert_into_chat_input() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state.handle_key(KeyCode::Char('l'), KeyModifiers::CONTROL);
    state.handle_key(KeyCode::Char('v'), KeyModifiers::CONTROL);
    state.handle_key(KeyCode::Char('x'), KeyModifiers::ALT);
    state.handle_key(KeyCode::Char('a'), KeyModifiers::NONE);
    assert_eq!(state.input, "a");
}

#[test]
fn tui_plan_mode_blocks_proposals_and_fenced_mcp_and_drops_stale_gen_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), true);

    state.in_flight = Some((cancel_pair().0, Instant::now()));
    let gen_id = state.in_flight_gen;
    let _ = state.result_tx.send(InFlightResult {
        gen_id,
        result: Ok(crate::provider::ProviderResponse {
            request_ref: "r1".into(),
            model_ref: "openai:gpt-4o-mini".into(),
            text: "plan".into(),
            proposals: vec![crate::provider::FileProposal {
                relative_path: "a.txt".into(),
                proposed_content: "x".into(),
                rationale: None,
            }],
            tool_calls: vec![],
            native_tool_calls: vec![],
            usage: crate::provider::TokenUsage::default(),
            thinking_blocks: vec![],
        }),
    });
    state.poll_async();
    assert!(state.review.is_none());
    assert!(state.status_notice.contains("PLAN"));

    state.in_flight = Some((cancel_pair().0, Instant::now()));
    let gen_id = state.in_flight_gen;
    let _ = state.result_tx.send(InFlightResult {
        gen_id,
        result: Ok(crate::provider::ProviderResponse {
            request_ref: "r2".into(),
            model_ref: "openai:gpt-4o-mini".into(),
            text: "mcp".into(),
            proposals: vec![],
            tool_calls: vec![crate::provider::McpToolCallRequest {
                server_id: "vercel".into(),
                tool_name: "list_teams".into(),
                arguments: serde_json::json!({}),
            }],
            native_tool_calls: vec![],
            usage: crate::provider::TokenUsage::default(),
            thinking_blocks: vec![],
        }),
    });
    state.poll_async();
    assert!(state.pending_mcp_call.is_none());
    assert!(state.status_notice.contains("PLAN"));

    let hist_len = state.runner.history.len();
    state.reset_transient_session_state();
    state.oauth_gen = 1;
    state.ext_view.loading_label = Some("active".into());

    let _ = state.readonly_tool_tx.send(ReadOnlyToolResult {
        gen_id: 0,
        items: vec![("stale_ro".into(), "read_file".into(), "stale".into())],
        granted_paths: vec![],
        snapshots: vec![],
    });
    let _ = state.shell_call_tx.send(ShellCallResult {
        gen_id: 0,
        tool_call_id: "stale_sh".into(),
        tool_name: "run_command".into(),
        output: "stale".into(),
    });
    let _ = state.mcp_call_tx.send(McpCallResult {
        gen_id: 0,
        server_id: "vercel".into(),
        tool_name: "list_teams".into(),
        native_tool_call: Some(("stale_mcp".into(), "mcp__vercel__list_teams".into())),
        result: Ok("stale".into()),
    });
    let _ = state.oauth_tx.send(OAuthLoginResult {
        gen_id: 0,
        label: "Vercel".into(),
        install_mcp: None,
        install_plugin_id: None,
        result: Err("Dibatalkan".into()),
    });
    state.poll_async();
    assert_eq!(state.runner.history.len(), hist_len);
    assert_eq!(state.ext_view.loading_label.as_deref(), Some("active"));
}

#[tokio::test]
async fn tui_queues_prompts_while_busy_and_dequeues_when_idle() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state
        .registry
        .upsert_provider(
            "queue_test_prov",
            "http://127.0.0.1:9",
            Some("dummy-key"),
            vec![],
        )
        .unwrap();
    state.runner.active_model = ModelRef::new("queue_test_prov", "m1");
    let backend = ratatui::backend::TestBackend::new(120, 40);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();

    // Welcome view (empty history -> 9-row header) renders cleanly
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();

    state.shell_call_running = true;
    assert!(state.is_busy());
    state.start_user_task("pertanyaan antrean pertama".into());
    state.start_user_task("pertanyaan antrean kedua".into());
    assert_eq!(state.queued_prompts.len(), 2);
    assert!(state.runner.history.is_empty());

    state.try_dequeue_next_prompt();
    assert_eq!(state.queued_prompts.len(), 2);

    state.shell_call_running = false;
    assert!(!state.is_busy());
    state.try_dequeue_next_prompt();
    assert_eq!(state.queued_prompts.len(), 1);
    assert_eq!(
        state.queued_prompts.front().map(String::as_str),
        Some("pertanyaan antrean kedua")
    );
    assert_eq!(state.runner.history.len(), 1);
    assert_eq!(
        state.runner.history.messages()[0].text,
        "pertanyaan antrean pertama"
    );

    // Compact view (non-empty history -> 2-row header + pinned activity bar) renders cleanly
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
}

#[test]
fn tui_paste_routes_to_modals_ctrl_c_cancels_active_tools_and_web_sync_marks_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);

    // 1. Paste routes to /provider form when ActiveView::Provider
    state.view = ActiveView::Provider;
    state.provider_wizard.field_idx = 2;
    state.handle_paste("sk-pasted-key\n");
    assert_eq!(state.provider_wizard.api_key_input, "sk-pasted-key");

    // 2. Paste routes to /extensions modal when ActiveView::Extensions
    state.view = ActiveView::Extensions;
    state.ext_view.modal = Some(crate::ui::extensions::ExtensionsModal::NewSkill {
        field_idx: 0,
        slug: String::new(),
        description: String::new(),
        instructions: String::new(),
    });
    state.handle_paste("pasted-skill\r\n");
    match &state.ext_view.modal {
        Some(crate::ui::extensions::ExtensionsModal::NewSkill { slug, .. }) => {
            assert_eq!(slug, "pasted-skill");
        }
        other => panic!("expected NewSkill modal, got {other:?}"),
    }

    // 3. Ctrl+C while a tool is actively running pushes cancelled tool_result for active + queued calls
    state.view = ActiveView::Chat;
    state.shell_call_running = true;
    state
        .active_tool_calls
        .push(("call_active_sh".into(), "run_command".into()));
    state.pending_tool_queue.push_back(ToolCall {
        id: "call_queued_ro".into(),
        name: "read_file".into(),
        arguments: serde_json::json!({}),
    });
    state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(!state.shell_call_running);
    assert!(state.active_tool_calls.is_empty());
    assert!(state.pending_tool_queue.is_empty());
    let ids: Vec<Option<&str>> = state
        .runner
        .history
        .messages()
        .iter()
        .map(|m| m.tool_call_id.as_deref())
        .collect();
    assert!(ids.contains(&Some("call_active_sh")));
    assert!(ids.contains(&Some("call_queued_ro")));

    // 4. web_sync_rx marks changed = true immediately
    let _ = state.web_sync_tx.send(Err("offline".into()));
    assert!(state.poll_async());
    assert!(state.status_notice.contains("offline"));

    // 5. start_user_task restores draft & pops history on synchronous dispatch error
    state.runner.history.messages_mut().clear();
    state.runner.active_model = ModelRef::new("unregistered_prov", "m1");
    state.input.clear();
    state.start_user_task("draf penting pengguna".into());
    assert!(state.runner.history.is_empty());
    assert_eq!(state.input, "draf penting pengguna");

    // 6. cached_markdown_lines verifies text equality on hash collision
    let mut cache: HashMap<u64, (String, Vec<Line<'static>>)> = HashMap::new();
    let target = "teks asli";
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    target.hash(&mut hasher);
    cache.insert(
        hasher.finish(),
        ("teks berbeda".into(), vec![Line::from("SALAH")]),
    );
    let rendered = cached_markdown_lines(&mut cache, target);
    let joined: String = rendered
        .iter()
        .flat_map(|l| l.spans.iter().map(|s| s.content.as_ref()))
        .collect();
    assert!(joined.contains("teks asli"));
    assert!(!joined.contains("SALAH"));
}

#[tokio::test]
async fn tui_renders_and_interacts_across_narrow_standard_wide_terminals_for_all_views() {
    use crossterm::event::{Event, KeyEvent};

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alpha.rs"), "fn alpha() {}\n").unwrap();
    std::fs::write(dir.path().join("beta.rs"), "fn beta() {}\n").unwrap();

    for (w, h) in [(40u16, 12u16), (60, 18), (80, 24), (120, 40)] {
        let mut state = make_test_app_state(dir.path(), false);
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();

        let key =
            |code: KeyCode, modifiers: KeyModifiers| Event::Key(KeyEvent::new(code, modifiers));

        // 1. Chat view: markdown table (>48 char cell), code block, long input, paste, Ctrl+C
        state
            .runner
            .history
            .push_user("Tolong audit tabel dan kode ini", vec![]);
        let long_cell = "x".repeat(64);
        let rich_md = format!(
            "## Hasil Audit\n\n\
                 | Komponen | Detail Panjang |\n\
                 | --- | --- |\n\
                 | `src/ui/app.rs` | {long_cell} |\n\n\
                 ```rust\nfn main() {{\n    println!(\"hello\");\n}}\n```\n"
        );
        state
            .runner
            .history
            .push_assistant(rich_md, vec![], "openai:gpt-4o-mini");
        apply_terminal_event(&mut state, Event::Paste("input panjang ".repeat(12)));
        assert!(state.input.contains("input panjang"));
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();

        state.shell_call_running = true;
        state
            .active_tool_calls
            .push(("tc_narrow_1".into(), "run_command".into()));
        apply_terminal_event(&mut state, key(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(!state.should_quit);
        assert!(!state.shell_call_running);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();

        // 2. Context (Files) view: F2, navigate + toggle + Esc
        apply_terminal_event(&mut state, key(KeyCode::F(2), KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Files);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Down, KeyModifiers::NONE));
        apply_terminal_event(&mut state, key(KeyCode::Char(' '), KeyModifiers::NONE));
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Chat);

        // 3. Provider view: F5 opens picker; Ctrl+N opens custom form, paste Base URL + API key, render, Esc
        apply_terminal_event(&mut state, key(KeyCode::F(5), KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Provider);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Char('n'), KeyModifiers::CONTROL));
        state.provider_wizard.name_input.clear();
        state.provider_wizard.base_url_input.clear();
        state.provider_wizard.api_key_input.clear();
        state.provider_wizard.field_idx = 1;
        apply_terminal_event(
            &mut state,
            Event::Paste("https://router.example.com/v1\n".into()),
        );
        assert_eq!(
            state.provider_wizard.base_url_input,
            "https://router.example.com/v1"
        );
        apply_terminal_event(&mut state, key(KeyCode::Tab, KeyModifiers::NONE));
        apply_terminal_event(&mut state, Event::Paste("sk-test-narrow-123\r\n".into()));
        assert_eq!(state.provider_wizard.api_key_input, "sk-test-narrow-123");
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Chat);

        // 4. Extensions view: all 4 tabs + NewCustomMcp & NewSkill modals + Paste + Esc
        apply_terminal_event(&mut state, key(KeyCode::F(7), KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Extensions);
        // Tab 1: McpMarket
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Down, KeyModifiers::NONE));
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        // Tab 2: McpInstalled + NewCustomMcp modal
        apply_terminal_event(&mut state, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.ext_view.tab, ExtensionsTab::McpInstalled);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Char('n'), KeyModifiers::CONTROL));
        assert!(matches!(
            state.ext_view.modal,
            Some(crate::ui::extensions::ExtensionsModal::NewCustomMcp { .. })
        ));
        apply_terminal_event(&mut state, Event::Paste("custom-srv\n".into()));
        apply_terminal_event(&mut state, key(KeyCode::Tab, KeyModifiers::NONE));
        apply_terminal_event(&mut state, key(KeyCode::Tab, KeyModifiers::NONE));
        apply_terminal_event(&mut state, Event::Paste("https://mcp.example.com\n".into()));
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Esc, KeyModifiers::NONE));
        assert!(state.ext_view.modal.is_none());
        // Tab 3: Plugins
        apply_terminal_event(&mut state, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.ext_view.tab, ExtensionsTab::Plugins);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        // Tab 4: Skills + NewSkill modal
        apply_terminal_event(&mut state, key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.ext_view.tab, ExtensionsTab::Skills);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Char('n'), KeyModifiers::CONTROL));
        assert!(matches!(
            state.ext_view.modal,
            Some(crate::ui::extensions::ExtensionsModal::NewSkill { .. })
        ));
        apply_terminal_event(&mut state, Event::Paste("my-narrow-skill\n".into()));
        apply_terminal_event(&mut state, key(KeyCode::Tab, KeyModifiers::NONE));
        apply_terminal_event(&mut state, key(KeyCode::Tab, KeyModifiers::NONE));
        apply_terminal_event(&mut state, Event::Paste("baris 1\r\nbaris 2".into()));
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Esc, KeyModifiers::NONE));
        assert!(state.ext_view.modal.is_none());
        apply_terminal_event(&mut state, key(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Chat);

        // 5. Review view: valid items, then empty items + blocked_targets scroll
        let valid_prop = crate::change::proposal::ValidatedProposal {
                relative_path: "alpha.rs".into(),
                canonical_path: dir.path().join("alpha.rs"),
                snapshot_sha256: "deadbeef".into(),
                original_content: "fn alpha() {}\n".into(),
                proposed_content: "fn alpha() { /* ok */ }\n".into(),
                unified_diff: "--- a/alpha.rs\n+++ b/alpha.rs\n@@ -1 +1 @@\n-fn alpha() {}\n+fn alpha() { /* ok */ }\n".into(),
                rationale: Some("test".into()),
                is_new_file: false,
            };
        state.review = Some(ReviewPanelState::new(vec![valid_prop], vec![]));
        apply_terminal_event(&mut state, key(KeyCode::F(3), KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Review);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Char('a'), KeyModifiers::NONE));
        apply_terminal_event(&mut state, key(KeyCode::PageDown, KeyModifiers::NONE));
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();

        let blocked = (0..8)
            .map(|i| {
                (
                    format!(".env.{i}"),
                    crate::change::proposal::ProposalError::MissingSnapshot(format!(".env.{i}")),
                )
            })
            .collect();
        state.review = Some(ReviewPanelState::new(vec![], blocked));
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::PageDown, KeyModifiers::NONE));
        assert!(state.review.as_ref().unwrap().diff_scroll > 0);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Chat);

        // 6. Budget view: F4, render, Esc
        apply_terminal_event(&mut state, key(KeyCode::F(4), KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Budget);
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
        apply_terminal_event(&mut state, key(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(state.view, ActiveView::Chat);
    }
}

#[test]
fn tui_round6_esc_drains_tools_sessions_preserves_effort_and_budget_clamps_positive_usd() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);

    // 1. Esc while in_flight drains active_tool_calls + pending_tool_queue into cancelled tool_results
    let (handle, _sig) = cancel_pair();
    state.in_flight = Some((handle, Instant::now()));
    state
        .active_tool_calls
        .push(("call_esc_active".into(), "read_file".into()));
    state.pending_tool_queue.push_back(ToolCall {
        id: "call_esc_queued".into(),
        name: "list_files".into(),
        arguments: serde_json::json!({}),
    });
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.in_flight.is_none());
    assert!(state.active_tool_calls.is_empty());
    assert!(state.pending_tool_queue.is_empty());
    let ids: Vec<Option<&str>> = state
        .runner
        .history
        .messages()
        .iter()
        .map(|m| m.tool_call_id.as_deref())
        .collect();
    assert!(ids.contains(&Some("call_esc_active")));
    assert!(ids.contains(&Some("call_esc_queued")));

    // 2. /sessions restore preserves restored active_effort instead of overwriting with None
    state.runner.active_effort = Some(ReasoningEffort::High);
    let meta = state.store.save_session(&state.runner, None).unwrap();
    state.runner.active_effort = None;
    state.sessions_list = state.store.list_sessions(dir.path()).unwrap();
    state.sessions_cursor = state
        .sessions_list
        .iter()
        .position(|s| s.id == meta.session_id)
        .unwrap();
    state.view = ActiveView::Sessions;
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.runner.active_effort, Some(ReasoningEffort::High));

    // 3. /budget clamps tiny positive USD to >= 1 micro-USD instead of failing
    state.input = "/budget 0.0000001 75".into();
    state.submit_input();
    assert!(state.status_notice.contains("Anggaran diatur"));
    assert!(!state.status_notice.contains("Gagal"));
}

fn rendered_text(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    let area = buffer.area;
    let mut out = String::new();
    for y in 0..area.height {
        for x in 0..area.width {
            let idx = (y as usize) * (area.width as usize) + (x as usize);
            if let Some(cell) = buffer.content().get(idx) {
                out.push_str(cell.symbol());
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn tui_help_overlay_opens_via_f1_question_mark_and_slash_help() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    let backend = ratatui::backend::TestBackend::new(100, 30);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();

    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let welcome = rendered_text(&terminal);
    assert!(welcome.contains("Mulai cepat"));
    assert!(welcome.contains("HARNESS"));
    assert!(welcome.contains("/mcp-inspect"));
    assert!(welcome.contains("/bg npm run dev"));

    state.handle_key(KeyCode::F(1), KeyModifiers::NONE);
    assert!(matches!(state.overlay, Some(Overlay::Help { .. })));
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let help = rendered_text(&terminal);
    assert!(help.contains("Bantuan & Pintasan"));
    assert!(help.contains("Ctrl+P"));
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.overlay.is_none());

    // '?' pada input kosong membuka bantuan; saat mengetik tetap jadi karakter biasa.
    state.handle_key(KeyCode::Char('?'), KeyModifiers::NONE);
    assert!(matches!(state.overlay, Some(Overlay::Help { .. })));
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    state.input = "apa kabar".into();
    state.input_cursor = state.input.chars().count();
    state.handle_key(KeyCode::Char('?'), KeyModifiers::NONE);
    assert!(state.input.ends_with('?'));
    assert!(state.overlay.is_none());

    state.input = "/help".into();
    state.submit_input();
    assert!(matches!(state.overlay, Some(Overlay::Help { .. })));
}

#[test]
fn tui_command_palette_ctrl_p_filters_and_executes() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    let backend = ratatui::backend::TestBackend::new(110, 32);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();

    state.handle_key(KeyCode::Char('p'), KeyModifiers::CONTROL);
    assert!(matches!(state.overlay, Some(Overlay::Palette { .. })));
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    assert!(rendered_text(&terminal).contains("Command Palette"));

    for c in "plan".chars() {
        state.handle_key(KeyCode::Char(c), KeyModifiers::NONE);
    }
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(state.overlay.is_none());
    assert_eq!(state.agent_mode, AgentMode::Plan);
    assert!(state.status_notice.contains("PLAN"));

    state.handle_key(KeyCode::Char('p'), KeyModifiers::CONTROL);
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.overlay.is_none());
    assert_eq!(state.agent_mode, AgentMode::Plan);
}

#[test]
fn slash_copy_without_reply_reports_notice() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state.input = "/copy".into();
    state.submit_input();
    assert!(state.status_notice.contains("Belum ada balasan"));
    assert!(state.last_assistant_text().is_none());
}

#[test]
fn custom_commands_are_discovered_and_suggested() {
    let dir = tempfile::tempdir().unwrap();
    let cmds = dir.path().join(".dalang").join("commands");
    std::fs::create_dir_all(&cmds).unwrap();
    std::fs::write(
        cmds.join("audit-auth.md"),
        "---\ndescription: Audit auth\n---\nAudit $ARGUMENTS",
    )
    .unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    assert!(state
        .custom_commands
        .iter()
        .any(|c| c.name == "audit-auth" && c.description == "Audit auth"));
    state.input = "/aud".into();
    let matches = state.matching_slash_commands();
    assert!(matches
        .iter()
        .any(|(c, d)| c == "/audit-auth" && d == "Audit auth"));
    let items = state.palette_items();
    assert!(items.iter().any(|i| i.title == "/audit-auth"));
}

#[test]
fn header_shows_git_branch_and_welcome_renders_at_small_sizes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        dir.path().join(".git").join("HEAD"),
        "ref: refs/heads/main\n",
    )
    .unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    assert_eq!(state.git_branch.as_deref(), Some("main"));

    for (w, h) in [(40u16, 12u16), (80, 24)] {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    }
    let backend = ratatui::backend::TestBackend::new(100, 30);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let text = rendered_text(&terminal);
    assert!(text.contains("main"));
    assert!(text.contains("Mulai cepat"));
}

#[tokio::test]
async fn budget_exceeded_blocks_dispatch_and_restores_unsent_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state
        .registry
        .upsert_provider(
            "budget_prov",
            "http://127.0.0.1:9",
            Some("dummy-key"),
            vec![],
        )
        .unwrap();
    state.runner.active_model = ModelRef::new("budget_prov", "m1");

    state.budget_view.alert_level = BudgetAlertLevel::BudgetExceeded;
    state.budget_view.spent_label = "USD 1.00".into();
    state.budget_view.budget_label = "USD 1.00".into();

    assert!(!state.dispatch_agent_step());
    assert!(state.in_flight.is_none());
    assert!(state.status_notice.contains("terlampaui"));

    state.input.clear();
    state.start_user_task("tugas yang belum boleh dikirim".into());
    assert!(state.runner.history.is_empty());
    assert!(state.in_flight.is_none());
    assert_eq!(state.input, "tugas yang belum boleh dikirim");
    assert_eq!(state.queued_prompts.len(), 0);
}

#[tokio::test]
async fn closing_review_panel_via_esc_or_enter_dequeues_waiting_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state
        .registry
        .upsert_provider(
            "review_prov",
            "http://127.0.0.1:9",
            Some("dummy-key"),
            vec![],
        )
        .unwrap();
    state.runner.active_model = ModelRef::new("review_prov", "m1");

    // Esc from the review panel must clear the review and let queued prompts run.
    state.review = Some(ReviewPanelState::new(vec![], vec![]));
    state.view = ActiveView::Review;
    state
        .queued_prompts
        .push_back("lanjut setelah review".into());
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.review.is_none());
    assert_eq!(state.view, ActiveView::Chat);
    assert!(state.queued_prompts.is_empty());
    assert_eq!(state.runner.history.len(), 1);
    assert_eq!(
        state.runner.history.messages()[0].text,
        "lanjut setelah review"
    );
    state.in_flight = None;

    // Enter on an empty review panel also closes it and dequeues.
    state.review = Some(ReviewPanelState::new(vec![], vec![]));
    state.view = ActiveView::Review;
    state
        .queued_prompts
        .push_back("lanjut setelah enter".into());
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(state.review.is_none());
    assert!(state.queued_prompts.is_empty());
    assert_eq!(state.runner.history.len(), 2);
}

#[tokio::test]
async fn sessions_ctrl_d_requires_two_presses_and_prune_rejects_destructive_zero() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state.runner.history.push_user("sesi satu", vec![]);
    let meta = state.store.save_session(&state.runner, None).unwrap();

    // /prune 0 must be rejected without deleting anything.
    state.input = "/prune 0".into();
    state.submit_input();
    assert!(state.status_notice.contains("minimal 1"));
    assert_eq!(state.store.list_sessions(dir.path()).unwrap().len(), 1);

    // Ctrl+D once arms, Ctrl+D twice deletes.
    state.sessions_list = state.store.list_sessions(dir.path()).unwrap();
    state.sessions_cursor = 0;
    state.view = ActiveView::Sessions;
    state.handle_key(KeyCode::Char('d'), KeyModifiers::CONTROL);
    assert_eq!(state.pending_session_delete, Some(meta.session_id));
    assert_eq!(state.store.list_sessions(dir.path()).unwrap().len(), 1);

    // Any other key cancels the armed deletion.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(state.pending_session_delete, None);
    state.handle_key(KeyCode::Char('d'), KeyModifiers::CONTROL);
    assert_eq!(state.pending_session_delete, Some(meta.session_id));
    state.handle_key(KeyCode::Char('d'), KeyModifiers::CONTROL);
    assert_eq!(state.pending_session_delete, None);
    assert!(state.store.list_sessions(dir.path()).unwrap().is_empty());
    assert_eq!(state.session_id, None);
}

#[test]
fn open_palette_captures_f_keys_instead_of_switching_views_behind_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state.open_palette();
    state.handle_key(KeyCode::F(7), KeyModifiers::NONE);
    assert_eq!(state.view, ActiveView::Chat);
    assert!(matches!(state.overlay, Some(Overlay::Palette { .. })));
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.overlay.is_none());
}

#[test]
fn undo_of_new_file_revokes_grant_so_session_keeps_working() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    let path = dir.path().join("baru.txt");
    std::fs::write(&path, "isi baru\n").unwrap();
    state
        .runner
        .policy
        .grant_file(Path::new("baru.txt"))
        .unwrap();
    let sha = crate::context::policy::sha256_hex(b"isi baru\n");
    state.undo_stack.push(vec![UndoEntry {
        relative_path: "baru.txt".into(),
        previous_content: None,
        applied_sha256: sha,
        was_new_file: true,
    }]);

    state.input = "/undo".into();
    state.submit_input();

    assert!(!path.exists());
    assert!(!state.runner.policy.is_granted("baru.txt"));
    let snaps = state.runner.policy.read_all_granted().expect("tolerant");
    assert!(snaps.is_empty());
    assert!(state.status_notice.contains("Undo berhasil"));
}

#[test]
fn chat_history_render_cache_refreshes_when_history_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state.show_callout = false;
    state
        .runner
        .history
        .push_user("pesan pertama unik-aaa".to_string(), vec![]);
    let backend = ratatui::backend::TestBackend::new(100, 30);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let first = rendered_text(&terminal);
    assert!(first.contains("pesan pertama unik-aaa"));
    assert!(state.chat_history_cache.is_some());

    state.runner.history.push_assistant(
        "balasan kedua unik-bbb".to_string(),
        vec![],
        "openai:gpt-4o-mini",
    );
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let second = rendered_text(&terminal);
    assert!(second.contains("pesan pertama unik-aaa"));
    assert!(second.contains("balasan kedua unik-bbb"));

    // Compaction (length change) must also invalidate the cached render.
    state
        .runner
        .history
        .push_user("pesan ketiga unik-ccc".to_string(), vec![]);
    state
        .runner
        .history
        .push_user("pesan keempat unik-ddd".to_string(), vec![]);
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    assert!(state.runner.compact_history(1) > 0);
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let third = rendered_text(&terminal);
    assert!(third.contains("Ringkasan"));
    assert_eq!(
        state.chat_history_cache.as_ref().map(|(len, _, _)| *len),
        Some(state.runner.history.len())
    );
}

#[test]
fn transcript_scrolls_while_agent_runs_and_resumes_follow_at_bottom() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state.show_callout = false;
    for i in 0..40 {
        state
            .runner
            .history
            .push_user(format!("pesan panjang {i} untuk memenuhi layar"), vec![]);
    }
    let backend = ratatui::backend::TestBackend::new(90, 20);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    assert!(state.last_max_scroll > 0);
    assert!(state.auto_scroll);
    assert_eq!(state.scroll, state.last_max_scroll);

    // Agent starts streaming while the user scrolls up: the viewport must stay put and keep
    // showing earlier text even as new output arrives and tool steps complete.
    let (handle, _sig) = cancel_pair();
    state.in_flight = Some((handle, Instant::now()));
    state.streaming_text = "respons streaming yang sangat panjang ".repeat(20);
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let bottom_before = state.last_max_scroll;
    assert!(bottom_before > 0);

    state.handle_key(KeyCode::PageUp, KeyModifiers::NONE);
    assert!(!state.auto_scroll);
    let scroll_after_pgup = state.scroll;
    assert!(scroll_after_pgup < bottom_before);

    // More output arrives (deltas + an appended tool result) — scroll position must not jump.
    state.streaming_text.push_str(&" token-baru".repeat(40));
    state
        .runner
        .history
        .push(crate::provider::Message::tool_result(
            "t1",
            "read_file",
            "hasil tool",
        ));
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    assert!(!state.auto_scroll);
    assert_eq!(state.scroll, scroll_after_pgup);
    let text = rendered_text(&terminal);
    assert!(text.contains("baris baru di bawah"));
    assert!(text.contains("PgDn/End ikuti"));

    // Mouse wheel up also pauses follow mode; wheel down at the bottom resumes it.
    state.scroll = state.last_max_scroll;
    state.auto_scroll = true;
    let scrolled = apply_terminal_event(
        &mut state,
        Event::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert!(scrolled);
    assert!(!state.auto_scroll);

    state.handle_key(KeyCode::End, KeyModifiers::CONTROL);
    assert!(state.auto_scroll);
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    assert_eq!(state.scroll, state.last_max_scroll);

    // PageUp again then PageDown until bottom resumes follow mode.
    state.handle_key(KeyCode::PageUp, KeyModifiers::NONE);
    assert!(!state.auto_scroll);
    for _ in 0..10 {
        state.handle_key(KeyCode::PageDown, KeyModifiers::NONE);
    }
    assert!(state.auto_scroll);
    state.in_flight = None;
}

#[test]
fn esc_cancel_preserves_partial_streamed_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    let (handle, _sig) = cancel_pair();
    state.in_flight = Some((handle, Instant::now()));
    state.streaming_text = "jawaban parsial yang sudah terlihat pengguna".into();
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.in_flight.is_none());
    let last = state
        .runner
        .history
        .messages()
        .last()
        .expect("partial message");
    assert_eq!(last.role, crate::provider::Role::Assistant);
    assert!(last
        .text
        .contains("jawaban parsial yang sudah terlihat pengguna"));
    assert!(last.text.contains("dibatalkan — sebagian"));
    assert_eq!(state.monitor.main_card().state, AgentState::Cancelled);
    assert!(state
        .monitor
        .events
        .iter()
        .any(|e| e.text.contains("parsial disimpan")));
}

#[tokio::test]
async fn monitor_view_renders_agents_timeline_and_workers() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state.handle_key(KeyCode::F(11), KeyModifiers::NONE);
    assert_eq!(state.view, ActiveView::Monitor);
    state
        .monitor
        .set_main(AgentState::Streaming, "Menulis respons (120 karakter)");
    let agent_id =
        state
            .monitor
            .begin_subagent("audit-auth", "periksa alur login", "openai:gpt-4o-mini", 6);
    state.monitor.update_subagent(
        &agent_id,
        AgentState::Tool,
        "Menjalankan read_file(src/main.rs)",
        2,
        6,
        340,
        1,
    );
    state.readonly_tool_running = Some("read_file".into());
    state.queued_prompts.push_back("lanjut".into());
    let backend = ratatui::backend::TestBackend::new(120, 40);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|f| render_ui(f, &mut state)).unwrap();
    let text = rendered_text(&terminal);
    assert!(text.contains("Pemantauan Agen"));
    assert!(text.contains("Main agent"));
    assert!(text.contains("Subagent · read-only"));
    assert!(text.contains("audit-auth"));
    assert!(text.contains("Menjalankan read_file(src/main.rs)"));
    assert!(text.contains("langkah 2/6"));
    assert!(text.contains("Worker · tool"));
    assert!(text.contains("Linimasa Aktivitas"));
    assert!(text.contains("Subagent 'audit-auth' dimulai"));

    // Esc/Enter returns to the chat view.
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(state.view, ActiveView::Chat);
}

#[tokio::test]
async fn delegate_task_tool_reports_invalid_args_without_spawning() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state.pending_tool_queue.push_back(ToolCall {
        id: "call_bad".into(),
        name: "delegate_task".into(),
        arguments: serde_json::json!({"task": "   "}),
    });
    // Drain just this tool; the queue then tries to dispatch the next model step which fails
    // fast on the unreachable test provider, so we only assert the tool_result was recorded.
    state.process_next_queued_tool();
    let tool_msg = state
        .runner
        .history
        .messages()
        .iter()
        .find(|m| m.role == crate::provider::Role::Tool)
        .expect("tool result for invalid delegate args");
    assert_eq!(tool_msg.tool_call_id.as_deref(), Some("call_bad"));
    assert!(tool_msg.text.contains("'task' wajib diisi"));
    assert!(state.subagent_running.is_none());
}

#[tokio::test]
async fn delegate_task_spawns_monitored_subagent_and_reports_failure() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = make_test_app_state(dir.path(), false);
    state
        .registry
        .upsert_provider("sub_prov", "http://127.0.0.1:9", Some("dummy-key"), vec![])
        .unwrap();
    state.runner.active_model = ModelRef::new("sub_prov", "m1");
    state.pending_tool_queue.push_back(ToolCall {
        id: "call_sub".into(),
        name: "delegate_task".into(),
        arguments: serde_json::json!({"task": "riset modul auth", "label": "riset-auth", "max_steps": 2}),
    });
    state.process_next_queued_tool();
    assert!(state.subagent_running.is_some());
    assert!(state
        .monitor
        .agents
        .iter()
        .any(|a| a.name == "riset-auth" && a.role.contains("Subagent")));

    // Wait for the spawned task (connection refused on 127.0.0.1:9) to report back.
    let mut finished = false;
    for _ in 0..200 {
        state.poll_async();
        if state.subagent_running.is_none() {
            finished = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        finished,
        "subagent should finish quickly on connection refused"
    );
    let tool_msg = state
        .runner
        .history
        .messages()
        .iter()
        .find(|m| {
            m.role == crate::provider::Role::Tool && m.tool_call_id.as_deref() == Some("call_sub")
        })
        .expect("subagent tool_result");
    assert!(
        tool_msg.text.starts_with("Error subagent:"),
        "got: {}",
        tool_msg.text
    );
    let card = state
        .monitor
        .agents
        .iter()
        .find(|a| a.name == "riset-auth")
        .unwrap();
    assert_eq!(card.state, AgentState::Failed);
    // The main loop may have started the next request against the unreachable provider; cancel it
    // so the test ends cleanly.
    if let Some((h, _)) = state.in_flight.take() {
        h.cancel();
    }
}
