use super::render::render_ui;
use super::*;

impl AppState {
    fn handle_overlay_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        match overlay {
            Overlay::Help { mut scroll } => {
                match code {
                    KeyCode::Esc | KeyCode::Char('q') => return,
                    KeyCode::Up | KeyCode::Char('k') => scroll = scroll.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => scroll = scroll.saturating_add(1),
                    KeyCode::PageUp => scroll = scroll.saturating_sub(10),
                    KeyCode::PageDown => scroll = scroll.saturating_add(10),
                    KeyCode::Home => scroll = 0,
                    KeyCode::End => scroll = 10_000,
                    _ => {}
                }
                self.overlay = Some(Overlay::Help { scroll });
            }
            Overlay::Palette {
                mut query,
                mut cursor,
            } => {
                let items = self.palette_items();
                match code {
                    KeyCode::Esc => return,
                    KeyCode::Up => cursor = cursor.saturating_sub(1),
                    KeyCode::Down => {
                        let max = filter_palette(&items, &query).len().saturating_sub(1);
                        cursor = (cursor + 1).min(max);
                    }
                    KeyCode::PageUp => cursor = cursor.saturating_sub(8),
                    KeyCode::PageDown => {
                        let max = filter_palette(&items, &query).len().saturating_sub(1);
                        cursor = (cursor + 8).min(max);
                    }
                    KeyCode::Backspace => {
                        query.pop();
                        cursor = 0;
                    }
                    KeyCode::Char('u') if modifiers.contains(KeyModifiers::CONTROL) => {
                        query.clear();
                        cursor = 0;
                    }
                    KeyCode::Char(c)
                        if !modifiers.contains(KeyModifiers::CONTROL)
                            && !modifiers.contains(KeyModifiers::ALT) =>
                    {
                        query.push(c);
                        cursor = 0;
                    }
                    KeyCode::Enter => {
                        let filtered = filter_palette(&items, &query);
                        if let Some(&idx) = filtered.get(cursor) {
                            self.execute_palette_action(items[idx].action.clone());
                        }
                        return;
                    }
                    _ => {}
                }
                let len = filter_palette(&items, &query).len();
                if len == 0 {
                    cursor = 0;
                } else if cursor >= len {
                    cursor = len - 1;
                }
                self.overlay = Some(Overlay::Palette { query, cursor });
            }
        }
    }

    pub(super) fn handle_paste(&mut self, text: &str) {
        if self.view == ActiveView::Provider {
            self.provider_wizard.handle_paste(text);
            return;
        }
        if self.view == ActiveView::Extensions {
            self.ext_view.handle_paste(text);
            return;
        }
        if self.view != ActiveView::Chat
            || self.pending_continue_steps
            || self.pending_switch.is_some()
            || self.pending_mcp_call.is_some()
            || self.pending_tool_approval.is_some()
        {
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        const MAX_PASTE_CHARS: usize = 32_000;
        let current_chars = self.input.chars().count();
        let remaining = MAX_PASTE_CHARS.saturating_sub(current_chars);
        if remaining == 0 {
            self.status_notice = format!("Batas input {MAX_PASTE_CHARS} karakter tercapai.");
            return;
        }
        let clipped: String = normalized.chars().take(remaining).collect();
        let byte_idx = char_to_byte_idx(&self.input, self.input_cursor);
        self.input.insert_str(byte_idx, &clipped);
        self.input_cursor += clipped.chars().count();
        self.auto_scroll = true;
    }

    pub(super) fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
            if let Some((handle, _)) = self.in_flight.take() {
                handle.cancel();
                if let Some(run) = self.subagent_running.take() {
                    run.handle.cancel();
                }
                self.in_flight_gen = self.in_flight_gen.wrapping_add(1);
                self.session_gen = self.session_gen.wrapping_add(1);
                let partial = std::mem::take(&mut self.streaming_text);
                let kept_chars = partial.trim().chars().count();
                if kept_chars > 0 {
                    let model = self.runner.active_model.as_id();
                    self.runner
                        .history
                        .push(partial_assistant_message(&partial, &model));
                }
                self.streaming_text.clear();
                self.streaming_md_cache = None;
                self.pending_tool_queue.clear();
                self.active_tool_calls.clear();
                self.queued_prompts.clear();
                self.pending_tool_approval = None;
                self.monitor.mark_all_inactive();
                self.monitor.set_main(
                    AgentState::Cancelled,
                    if kept_chars > 0 {
                        format!("Dibatalkan — {kept_chars} karakter parsial disimpan")
                    } else {
                        "Permintaan dibatalkan".to_string()
                    },
                );
                self.monitor_event(
                    "main",
                    EventLevel::Warn,
                    if kept_chars > 0 {
                        format!("Permintaan dibatalkan; {kept_chars} karakter parsial disimpan")
                    } else {
                        "Permintaan dibatalkan".to_string()
                    },
                );
                self.status_notice = "Permintaan dibatalkan".into();
            } else if self.discovery_in_flight.is_some() {
                self.cancel_discovery_in_flight();
                self.provider_wizard
                    .set_error("Pemuatan model dibatalkan.".into());
            } else if self.oauth_in_flight.is_some() {
                self.cancel_oauth_in_flight();
                self.ext_view.notice = Some("Login OAuth dibatalkan.".into());
                self.status_notice = "Login OAuth dibatalkan.".into();
            } else if let Some(pending) = self.pending_tool_approval.take() {
                match pending {
                    PendingToolApproval::Write(action) => {
                        let rel = action.proposal.relative_path;
                        self.runner
                            .history
                            .push(crate::provider::Message::tool_result(
                                action.tool_call_id,
                                action.tool_name,
                                format!("Ditolak oleh pengguna untuk '{rel}'."),
                            ));
                    }
                    PendingToolApproval::Shell { tool_call_id, .. } => {
                        self.runner
                            .history
                            .push(crate::provider::Message::tool_result(
                                tool_call_id,
                                "run_command",
                                "Ditolak oleh pengguna.",
                            ));
                    }
                }
                self.drain_pending_tool_queue_cancelled();
                self.status_notice = "Persetujuan tool dibatalkan.".into();
                self.monitor
                    .set_main(AgentState::Cancelled, "Persetujuan tool dibatalkan");
                self.monitor_event(
                    "main",
                    EventLevel::Warn,
                    "Persetujuan tool dibatalkan oleh pengguna",
                );
            } else if let Some((_, req)) = self.pending_mcp_call.take() {
                if let Some((tc_id, tc_name)) = self.pending_mcp_native_call.take() {
                    self.runner
                        .history
                        .push(crate::provider::Message::tool_result(
                            tc_id,
                            tc_name,
                            "Ditolak pengguna: eksekusi tool MCP tidak diizinkan.",
                        ));
                }
                self.drain_pending_tool_queue_cancelled();
                self.status_notice = format!(
                    "Pemanggilan tool MCP '{}.{}' dibatalkan.",
                    req.server_id, req.tool_name
                );
            } else if self.pending_continue_steps {
                self.pending_continue_steps = false;
                self.status_notice = "Dihentikan setelah batas langkah tool.".into();
            } else if self.pending_switch.take().is_some() {
                self.status_notice = "Perpindahan model dibatalkan.".into();
            } else if self.shell_call_running
                || self.readonly_tool_running.is_some()
                || self.mcp_call_running
                || self.subagent_running.is_some()
            {
                self.shell_call_running = false;
                self.readonly_tool_running = None;
                self.mcp_call_running = false;
                self.activity_detail = None;
                self.activity_started = None;
                if let Some(run) = self.subagent_running.take() {
                    run.handle.cancel();
                    self.monitor.finish_subagent(
                        &run.agent_id,
                        AgentState::Cancelled,
                        "Dibatalkan oleh pengguna",
                    );
                }
                self.session_gen = self.session_gen.wrapping_add(1);
                self.subagent_gen = self.subagent_gen.wrapping_add(1);
                for (tc_id, tc_name) in std::mem::take(&mut self.active_tool_calls) {
                    self.runner
                        .history
                        .push(crate::provider::Message::tool_result(
                            tc_id,
                            tc_name,
                            "Dibatalkan oleh pengguna.",
                        ));
                }
                self.drain_pending_tool_queue_cancelled();
                self.status_notice = "Eksekusi tool dibatalkan.".into();
                self.monitor
                    .set_main(AgentState::Cancelled, "Eksekusi tool dibatalkan");
                self.monitor_event(
                    "main",
                    EventLevel::Warn,
                    "Eksekusi tool dibatalkan oleh pengguna",
                );
            } else {
                self.should_quit = true;
            }
            return;
        }

        if self.pending_continue_steps {
            match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.pending_continue_steps = false;
                    self.agent_step_count = 0;
                    self.dispatch_agent_step();
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.pending_continue_steps = false;
                    self.status_notice = "Dihentikan setelah batas langkah tool.".into();
                }
                _ => {}
            }
            return;
        }

        if let Some(pending) = self.pending_tool_approval.take() {
            // Ignore type-ahead keystrokes that arrive right as the approval prompt appears, so a
            // user who was mid-typing a message cannot accidentally approve a shell/write action.
            if self
                .approval_armed_at
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(350))
            {
                self.pending_tool_approval = Some(pending);
                return;
            }
            self.approval_armed_at = None;
            match pending {
                PendingToolApproval::Write(action) => {
                    let tc_id = action.tool_call_id.clone();
                    let tc_name = action.tool_name.clone();
                    let rel = action.proposal.relative_path.clone();

                    match code {
                        KeyCode::Char('y') | KeyCode::Char('Y') => {
                            let res = action.apply(&mut self.runner.policy);
                            match res {
                                Ok((msg, undo)) => {
                                    self.push_undo_batch(vec![undo]);
                                    self.refresh_workspace_files();
                                    self.status_notice = format!("Diterapkan: {rel}");
                                    self.runner.history.push(
                                        crate::provider::Message::tool_result(tc_id, tc_name, msg),
                                    );
                                }
                                Err(err) => {
                                    self.runner.history.push(
                                        crate::provider::Message::tool_result(
                                            tc_id,
                                            tc_name,
                                            format!("Error menerapkan '{rel}': {err}"),
                                        ),
                                    );
                                }
                            }
                            self.process_next_queued_tool();
                        }
                        KeyCode::Char('a') | KeyCode::Char('A') => {
                            self.auto_approve_edits = true;
                            match action.apply(&mut self.runner.policy) {
                                Ok((msg, undo)) => {
                                    self.push_undo_batch(vec![undo]);
                                    self.refresh_workspace_files();
                                    self.status_notice =
                                        format!("Auto-edit diaktifkan & diterapkan: {rel}");
                                    self.runner.history.push(
                                        crate::provider::Message::tool_result(tc_id, tc_name, msg),
                                    );
                                }
                                Err(err) => {
                                    self.runner.history.push(
                                        crate::provider::Message::tool_result(
                                            tc_id,
                                            tc_name,
                                            format!("Error menerapkan '{rel}': {err}"),
                                        ),
                                    );
                                }
                            }
                            self.process_next_queued_tool();
                        }
                        KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                            self.status_notice = format!("Perubahan '{rel}' ditolak.");
                            self.runner
                                .history
                                .push(crate::provider::Message::tool_result(
                                    tc_id,
                                    tc_name,
                                    format!("Ditolak oleh pengguna untuk '{rel}'."),
                                ));
                            self.process_next_queued_tool();
                        }
                        KeyCode::Up => {
                            self.tool_approval_scroll = self.tool_approval_scroll.saturating_sub(1);
                            self.pending_tool_approval = Some(PendingToolApproval::Write(action));
                        }
                        KeyCode::Down => {
                            self.tool_approval_scroll = self.tool_approval_scroll.saturating_add(1);
                            self.pending_tool_approval = Some(PendingToolApproval::Write(action));
                        }
                        KeyCode::PageUp => {
                            self.tool_approval_scroll = self.tool_approval_scroll.saturating_sub(8);
                            self.pending_tool_approval = Some(PendingToolApproval::Write(action));
                        }
                        KeyCode::PageDown => {
                            self.tool_approval_scroll = self.tool_approval_scroll.saturating_add(8);
                            self.pending_tool_approval = Some(PendingToolApproval::Write(action));
                        }
                        _ => {
                            self.pending_tool_approval = Some(PendingToolApproval::Write(action));
                        }
                    }
                }
                PendingToolApproval::Shell {
                    tool_call_id,
                    tool_name,
                    command,
                    timeout_secs,
                    job_id,
                } => match code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => {
                        self.active_tool_calls
                            .push((tool_call_id.clone(), tool_name.clone()));
                        self.shell_call_running = true;
                        self.activity_detail = Some(command.clone());
                        self.activity_started = Some(std::time::Instant::now());
                        self.status_notice = if tool_name == "stop_background_command" {
                            format!("Menghentikan: {command}")
                        } else {
                            format!("Menjalankan: {command}")
                        };
                        let root = self.runner.policy.root().to_path_buf();
                        let tx = self.shell_call_tx.clone();
                        let session_gen = self.session_gen;
                        let args = if let Some(job_id) = &job_id {
                            serde_json::json!({"job_id": job_id})
                        } else {
                            let mut a = serde_json::json!({"command": command});
                            if let Some(secs) = timeout_secs {
                                a["timeout_secs"] = serde_json::json!(secs);
                            }
                            a
                        };
                        let exec_name = tool_name.clone();
                        tokio::spawn(async move {
                            let output = exec_shell_tool(&exec_name, &root, &args).await;
                            let _ = tx.send(ShellCallResult {
                                gen_id: session_gen,
                                tool_call_id,
                                tool_name: exec_name,
                                output,
                            });
                        });
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                        self.status_notice = "Perintah shell ditolak oleh pengguna.".into();
                        self.runner
                            .history
                            .push(crate::provider::Message::tool_result(
                                tool_call_id,
                                tool_name,
                                "Ditolak oleh pengguna.",
                            ));
                        self.process_next_queued_tool();
                    }
                    _ => {
                        self.tool_approval_scroll = 0;
                        self.pending_tool_approval = Some(PendingToolApproval::Shell {
                            tool_call_id,
                            tool_name,
                            command,
                            timeout_secs,
                            job_id,
                        });
                    }
                },
            }
            return;
        }

        if let Some((srv, req)) = self.pending_mcp_call.clone() {
            match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.pending_mcp_call = None;
                    let native_tool_call = self.pending_mcp_native_call.take();
                    if let Some((ref tc_id, ref tc_name)) = native_tool_call {
                        self.active_tool_calls
                            .push((tc_id.clone(), tc_name.clone()));
                    }
                    self.mcp_call_running = true;
                    self.activity_detail = Some(format!("{}.{}", req.server_id, req.tool_name));
                    self.activity_started = Some(std::time::Instant::now());
                    self.status_notice = format!(
                        "Menjalankan tool MCP '{}.{}'...",
                        req.server_id, req.tool_name
                    );
                    let tx = self.mcp_call_tx.clone();
                    let session_gen = self.session_gen;
                    tokio::spawn(async move {
                        let result = call_mcp_tool(&srv, &req.tool_name, req.arguments).await;
                        let _ = tx.send(McpCallResult {
                            gen_id: session_gen,
                            server_id: req.server_id,
                            tool_name: req.tool_name,
                            native_tool_call,
                            result,
                        });
                    });
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.pending_mcp_call = None;
                    self.status_notice = format!(
                        "Pemanggilan tool MCP '{}.{}' ditolak oleh pengguna.",
                        req.server_id, req.tool_name
                    );
                    if let Some((tc_id, tc_name)) = self.pending_mcp_native_call.take() {
                        self.runner
                            .history
                            .push(crate::provider::Message::tool_result(
                                tc_id,
                                tc_name,
                                "Ditolak pengguna: eksekusi tool MCP tidak diizinkan.",
                            ));
                        self.process_next_queued_tool();
                    } else {
                        // Legacy (non-native) MCP flow: tell the model the call was denied so the
                        // turn can conclude instead of hanging.
                        self.start_user_task(format!(
                            "Pengguna menolak eksekusi tool MCP `{}.{}`. Jangan mengulanginya tanpa izin; jelaskan singkat dan lanjutkan.",
                            req.server_id, req.tool_name
                        ));
                    }
                }
                _ => {}
            }
            return;
        }

        if let Some((conf, target_effort)) = self.pending_switch.clone() {
            match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    match apply_model_switch(&mut self.runner, &conf, true) {
                        Ok(true) => {
                            self.runner.active_effort = target_effort;
                            self.registry
                                .set_saved_effort(&self.runner.active_model, target_effort);
                            self.registry.set_default_model(&self.runner.active_model);
                            let _ = self.store.save_session(&self.runner, self.session_id);
                            self.refresh_budget();
                            self.status_notice = format!(
                                "Berpindah ke {} (effort: {}, riwayat dipertahankan)",
                                conf.to_model,
                                self.active_effort_label()
                            );
                        }
                        Ok(false) => {}
                        Err(err) => {
                            self.status_notice = format!("Perpindahan ditolak: {err}");
                        }
                    }
                    self.pending_switch = None;
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    let _ = apply_model_switch(&mut self.runner, &conf, false);
                    self.status_notice = "Perpindahan dibatalkan. Sesi tetap utuh".into();
                    self.pending_switch = None;
                }
                _ => {}
            }
            return;
        }

        // Overlays (help / command palette) capture all keys before global F-key shortcuts so a
        // keypress can never switch views behind a visible overlay and desync the UI state.
        if self.overlay.is_some() {
            self.handle_overlay_key(code, modifiers);
            return;
        }

        match code {
            KeyCode::F(1) => {
                self.open_help_overlay();
                return;
            }
            KeyCode::F(2) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.refresh_workspace_files();
                self.picker = ContextPickerState::from_policy(&self.runner.policy);
                self.refresh_payload_preview();
                self.view = ActiveView::Files;
                return;
            }
            KeyCode::F(3) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.view = ActiveView::Review;
                return;
            }
            KeyCode::F(4) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.refresh_budget();
                self.view = ActiveView::Budget;
                return;
            }
            KeyCode::F(5) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.provider_wizard = ProviderWizardState::open_picker(
                    &self.registry,
                    &self.runner.active_model.provider,
                );
                self.view = ActiveView::Provider;
                return;
            }
            KeyCode::F(6) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.open_models_view();
                return;
            }
            KeyCode::F(7) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.extensions.reload_oauth_store();
                self.ext_view.switch_tab(ExtensionsTab::McpMarket);
                self.view = ActiveView::Extensions;
                return;
            }
            KeyCode::F(8) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.extensions.reload_oauth_store();
                self.ext_view.switch_tab(ExtensionsTab::Plugins);
                self.view = ActiveView::Extensions;
                return;
            }
            KeyCode::F(9) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.extensions.reload_oauth_store();
                self.ext_view.switch_tab(ExtensionsTab::Skills);
                self.view = ActiveView::Extensions;
                return;
            }
            KeyCode::F(10) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.open_sessions_view();
                return;
            }
            KeyCode::F(11) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.view = ActiveView::Monitor;
                return;
            }
            KeyCode::F(12) => {
                self.cancel_discovery_in_flight();
                self.cancel_oauth_in_flight();
                self.mcp_inspect_scroll = 0;
                self.view = ActiveView::McpInspect;
                return;
            }
            _ => {}
        }

        if self.view == ActiveView::Extensions {
            let action = self
                .ext_view
                .handle_key(code, modifiers, &mut self.extensions);
            match action {
                ExtensionsAction::None => {}
                ExtensionsAction::Close => {
                    if self.oauth_in_flight.is_some() {
                        self.cancel_oauth_in_flight();
                        self.status_notice = "Login OAuth dibatalkan.".into();
                    }
                    self.ext_view.loading_label = None;
                    self.market_gen = self.market_gen.wrapping_add(1);
                    self.probe_gen = self.probe_gen.wrapping_add(1);
                    self.overlay = None;
                    self.view = ActiveView::Chat;
                }
                ExtensionsAction::SyncPreamble(msg) => {
                    self.sync_preamble();
                    self.status_notice = msg;
                }
                ExtensionsAction::SearchOnlineRegistry { query } => {
                    self.market_gen = self.market_gen.wrapping_add(1);
                    let gen_id = self.market_gen;
                    let tx = self.market_tx.clone();
                    tokio::spawn(async move {
                        let result =
                            search_official_mcp_registry(OFFICIAL_MCP_REGISTRY_URL, &query).await;
                        let _ = tx.send(MarketSearchResult { gen_id, result });
                    });
                }
                ExtensionsAction::ProbeMcpServer { server } => {
                    self.sync_preamble();
                    self.probe_gen = self.probe_gen.wrapping_add(1);
                    let gen_id = self.probe_gen;
                    let tx = self.probe_tx.clone();
                    tokio::spawn(async move {
                        let server_id = server.id.clone();
                        let server_name = server.name.clone();
                        let result = probe_mcp_server(&server).await;
                        let _ = tx.send(McpProbeResult {
                            gen_id,
                            server_id,
                            server_name,
                            result,
                        });
                    });
                }
                ExtensionsAction::StartOAuthLogin {
                    label,
                    oauth,
                    resource_url,
                    install_mcp,
                    install_plugin_id,
                } => {
                    self.cancel_oauth_in_flight();
                    self.oauth_gen = self.oauth_gen.wrapping_add(1);
                    let oauth_gen = self.oauth_gen;
                    let (handle, mut signal) = cancel_pair();
                    self.oauth_in_flight = Some(handle);
                    let tx = self.oauth_tx.clone();
                    tokio::spawn(async move {
                        let result = tokio::select! {
                            biased;
                            _ = signal.cancelled() => Err("Dibatalkan oleh pengguna.".into()),
                            res = run_oauth_pkce_flow(&oauth, resource_url.as_deref(), true) => res,
                        };
                        let _ = tx.send(OAuthLoginResult {
                            gen_id: oauth_gen,
                            label,
                            install_mcp: install_mcp.map(|b| *b),
                            install_plugin_id,
                            result,
                        });
                    });
                }
                ExtensionsAction::DisconnectOAuth { provider_id, label } => {
                    match self.extensions.disconnect_oauth(&provider_id) {
                        Ok(true) => {
                            let msg = format!("Koneksi OAuth '{label}' diputuskan.");
                            self.ext_view.notice = Some(msg.clone());
                            self.status_notice = msg;
                        }
                        Ok(false) => {
                            self.ext_view.notice =
                                Some(format!("OAuth '{label}' belum terhubung."));
                        }
                        Err(err) => {
                            self.ext_view.notice =
                                Some(format!("Gagal memutuskan OAuth '{label}': {err}"));
                        }
                    }
                }
            }
            return;
        }

        if self.view == ActiveView::Provider {
            let action = self
                .provider_wizard
                .handle_key(code, modifiers, &self.registry);
            match action {
                ProviderAction::None => {}
                ProviderAction::Close => {
                    self.overlay = None;
                    self.view = ActiveView::Chat;
                }
                ProviderAction::CancelLoading => {
                    if let Some(handle) = self.discovery_in_flight.take() {
                        handle.cancel();
                        self.discovery_gen = self.discovery_gen.wrapping_add(1);
                    }
                }
                ProviderAction::StartDiscovery {
                    provider_name,
                    base_url,
                    api_key,
                    typed_new_key,
                } => {
                    self.start_model_discovery(provider_name, base_url, api_key, typed_new_key);
                }
                ProviderAction::ConnectProvider {
                    provider_name,
                    base_url,
                    api_key,
                } => match self.registry.save_api_key(&provider_name, &api_key) {
                    Ok(env_key) => {
                        let models = self.registry.known_models(&provider_name);
                        if !models.is_empty() {
                            let count = models.len();
                            self.provider_wizard = ProviderWizardState::open_models(
                                provider_name.clone(),
                                base_url,
                                models,
                                None,
                                None,
                            );
                            self.refresh_budget();
                            self.status_notice = format!(
                                    "API key '{provider_name}' tersimpan ({env_key}). {count} model katalog siap dipilih — Enter untuk pakai."
                                );
                        } else {
                            self.start_model_discovery(provider_name, base_url, api_key, true);
                        }
                    }
                    Err(err) => {
                        self.provider_wizard.error_message = Some(err.to_string());
                    }
                },
                ProviderAction::SelectModel { model, effort } => {
                    self.apply_selected_model(model, effort);
                }
            }
            return;
        }

        if code == KeyCode::Esc {
            if let Some((handle, _)) = self.in_flight.take() {
                handle.cancel();
                if let Some(run) = self.subagent_running.take() {
                    run.handle.cancel();
                }
                self.in_flight_gen = self.in_flight_gen.wrapping_add(1);
                self.session_gen = self.session_gen.wrapping_add(1);
                // Partial-result recovery: keep whatever text was already streamed instead of
                // discarding it, so the user can scroll back and copy/continue from it.
                let partial = std::mem::take(&mut self.streaming_text);
                let kept_chars = partial.trim().chars().count();
                if kept_chars > 0 {
                    let model = self.runner.active_model.as_id();
                    self.runner
                        .history
                        .push(partial_assistant_message(&partial, &model));
                }
                self.streaming_text.clear();
                self.streaming_md_cache = None;
                for (tc_id, tc_name) in std::mem::take(&mut self.active_tool_calls) {
                    self.runner
                        .history
                        .push(crate::provider::Message::tool_result(
                            tc_id,
                            tc_name,
                            "Dibatalkan oleh pengguna.",
                        ));
                }
                self.drain_pending_tool_queue_cancelled();
                self.monitor.mark_all_inactive();
                self.monitor.set_main(
                    AgentState::Cancelled,
                    if kept_chars > 0 {
                        format!("Dibatalkan — {kept_chars} karakter parsial disimpan")
                    } else {
                        "Permintaan dibatalkan oleh pengguna".to_string()
                    },
                );
                self.monitor_event(
                    "main",
                    EventLevel::Warn,
                    if kept_chars > 0 {
                        format!("Permintaan dibatalkan; {kept_chars} karakter parsial disimpan")
                    } else {
                        "Permintaan dibatalkan oleh pengguna".to_string()
                    },
                );
                self.status_notice = "Permintaan dibatalkan oleh pengguna".into();
            } else if self.view != ActiveView::Chat {
                let left_review = self.view == ActiveView::Review;
                self.pending_session_delete = None;
                self.view = ActiveView::Chat;
                if left_review {
                    // Leaving the review panel closes the pending review so queued prompts
                    // (which are blocked while a review is open) can proceed.
                    self.review = None;
                    self.try_dequeue_next_prompt();
                }
            } else if self.show_callout {
                self.show_callout = false;
            } else if !self.input.is_empty() {
                self.input.clear();
                self.input_cursor = 0;
            }
            return;
        }

        match self.view {
            ActiveView::Chat => {
                if modifiers.contains(KeyModifiers::CONTROL) {
                    match code {
                        KeyCode::Char('u') => {
                            self.input.clear();
                            self.input_cursor = 0;
                            return;
                        }
                        KeyCode::Char('w') => {
                            self.delete_word_before_cursor();
                            return;
                        }
                        KeyCode::Char('p') => {
                            self.open_palette();
                            return;
                        }
                        KeyCode::Home => {
                            self.scroll_chat_to_top();
                            return;
                        }
                        KeyCode::End => {
                            self.scroll_chat_to_bottom();
                            return;
                        }
                        _ => {}
                    }
                }

                match code {
                    KeyCode::Enter
                        if modifiers.contains(KeyModifiers::SHIFT)
                            || modifiers.contains(KeyModifiers::ALT) =>
                    {
                        let byte_idx = char_to_byte_idx(&self.input, self.input_cursor);
                        self.input.insert(byte_idx, '\n');
                        self.input_cursor += 1;
                    }
                    KeyCode::Enter => self.submit_input(),
                    KeyCode::Tab => {
                        if let Some((cmd, _)) = self.matching_slash_commands().first() {
                            self.input = cmd.clone();
                            self.input_cursor = self.input.chars().count();
                        } else {
                            self.agent_mode = self.agent_mode.toggle();
                            self.sync_preamble();
                            self.status_notice = match self.agent_mode {
                                AgentMode::Plan => "Beralih ke mode PLAN (read-only — tekan Tab untuk kembali ke BUILD).".into(),
                                AgentMode::Build => "Beralih ke mode BUILD (akses penuh dengan persetujuan diff/shell).".into(),
                            };
                        }
                    }
                    KeyCode::Left => {
                        self.input_cursor = self.input_cursor.saturating_sub(1);
                    }
                    KeyCode::Right => {
                        let max = self.input.chars().count();
                        if self.input_cursor < max {
                            self.input_cursor += 1;
                        }
                    }
                    KeyCode::Home => {
                        self.input_cursor = 0;
                    }
                    KeyCode::End => {
                        self.input_cursor = self.input.chars().count();
                    }
                    KeyCode::Backspace => {
                        if self.input_cursor > 0 {
                            let end = char_to_byte_idx(&self.input, self.input_cursor);
                            let start = char_to_byte_idx(&self.input, self.input_cursor - 1);
                            self.input.replace_range(start..end, "");
                            self.input_cursor -= 1;
                        }
                    }
                    KeyCode::Delete => {
                        let max = self.input.chars().count();
                        if self.input_cursor < max {
                            let start = char_to_byte_idx(&self.input, self.input_cursor);
                            let end = char_to_byte_idx(&self.input, self.input_cursor + 1);
                            self.input.replace_range(start..end, "");
                        }
                    }
                    // Transcript scrolling works even while the agent is streaming or running
                    // tools: scrolling up pauses follow mode, PgDn / Ctrl+End / End resumes it.
                    KeyCode::PageUp => {
                        self.scroll_chat_by(-10);
                    }
                    KeyCode::PageDown => {
                        self.scroll_chat_by(10);
                    }
                    KeyCode::Up if modifiers.contains(KeyModifiers::SHIFT) => {
                        self.scroll_chat_by(-3);
                    }
                    KeyCode::Down if modifiers.contains(KeyModifiers::SHIFT) => {
                        self.scroll_chat_by(3);
                    }
                    KeyCode::Up => {
                        if !self.input_history.is_empty() {
                            if self.history_cursor.is_none() {
                                self.input_draft = Some(self.input.clone());
                            }
                            let idx = match self.history_cursor {
                                None => self.input_history.len() - 1,
                                Some(0) => 0,
                                Some(i) => i - 1,
                            };
                            self.history_cursor = Some(idx);
                            self.input = self.input_history[idx].clone();
                            self.input_cursor = self.input.chars().count();
                        }
                    }
                    KeyCode::Down => {
                        if let Some(i) = self.history_cursor {
                            if i + 1 < self.input_history.len() {
                                self.history_cursor = Some(i + 1);
                                self.input = self.input_history[i + 1].clone();
                            } else {
                                self.history_cursor = None;
                                self.input = self.input_draft.take().unwrap_or_default();
                            }
                            self.input_cursor = self.input.chars().count();
                        }
                    }
                    KeyCode::Char(c)
                        if !modifiers.contains(KeyModifiers::CONTROL)
                            && !modifiers.contains(KeyModifiers::ALT) =>
                    {
                        if c == '?' && self.input.is_empty() {
                            self.open_help_overlay();
                            return;
                        }
                        let byte_idx = char_to_byte_idx(&self.input, self.input_cursor);
                        self.input.insert(byte_idx, c);
                        self.input_cursor += 1;
                    }
                    _ => {}
                }
            }
            ActiveView::Files => match code {
                KeyCode::Up => self.picker.move_up(),
                KeyCode::Down => self.picker.move_down(),
                KeyCode::Char(' ') => match self.picker.toggle_current(&mut self.runner.policy) {
                    Ok(granted) => {
                        self.refresh_payload_preview();
                        self.status_notice = if granted {
                            "File ditambahkan ke konteks baca".into()
                        } else {
                            "Izin baca file dicabut".into()
                        };
                    }
                    Err(err) => {
                        self.status_notice = format!("Ditolak: {err}");
                    }
                },
                KeyCode::Char('a') | KeyCode::Char('A') => {
                    let count = self.picker.select_all(&mut self.runner.policy);
                    self.refresh_payload_preview();
                    self.status_notice = format!("{count} file proyek dipilih ke konteks baca");
                }
                KeyCode::Char('c') | KeyCode::Char('C') => {
                    let count = self.picker.clear_all(&mut self.runner.policy);
                    self.refresh_payload_preview();
                    self.status_notice = format!("{count} file dicabut dari konteks baca");
                }
                KeyCode::Enter => {
                    self.view = ActiveView::Chat;
                }
                _ => {}
            },
            ActiveView::Review => {
                if let Some(panel) = &mut self.review {
                    let mut applied_now = false;
                    match code {
                        KeyCode::Up => panel.move_up(),
                        KeyCode::Down => panel.move_down(),
                        KeyCode::PageUp => panel.scroll_diff_up(),
                        KeyCode::PageDown => panel.scroll_diff_down(),
                        KeyCode::Char('a') | KeyCode::Char('A') => panel.accept_current(),
                        KeyCode::Char('r') | KeyCode::Char('R') => panel.reject_current(),
                        KeyCode::Enter => {
                            let any_decided = panel.items.iter().any(|it| {
                                !matches!(it.decision, crate::ui::review::ReviewDecision::Pending)
                            });
                            if !any_decided && !panel.items.is_empty() {
                                self.status_notice = "Belum ada file dipilih: tekan [a] terima, [r] tolak, atau [Esc] tutup.".into();
                            } else {
                                let report = apply_reviewed_changes(&self.runner.policy, panel);
                                let applied = report.applied_files().len();
                                let failed = report.failed_files().len();
                                let undo_batch = report.undo_entries(panel);
                                for entry in &undo_batch {
                                    if entry.was_new_file {
                                        let _ = self
                                            .runner
                                            .policy
                                            .grant_file(Path::new(&entry.relative_path));
                                    }
                                }
                                let decisions = report.to_decision_records(panel);
                                if let Some(sid) = self.session_id {
                                    let _ = self.store.record_diff_decisions(
                                        &mut self.runner,
                                        sid,
                                        decisions,
                                    );
                                }
                                self.status_notice = if failed > 0 {
                                    format!(
                                        "Diterapkan: {applied} file, GAGAL/KONFLIK: {failed} file (ketik /undo untuk batal)"
                                    )
                                } else {
                                    format!(
                                        "Perubahan disetujui diterapkan ke {applied} file (ketik /undo untuk batal)"
                                    )
                                };
                                self.push_undo_batch(undo_batch);
                                self.refresh_workspace_files();
                                applied_now = true;
                            }
                        }
                        _ => {}
                    }
                    if applied_now {
                        self.review = None;
                        self.view = ActiveView::Chat;
                        self.try_dequeue_next_prompt();
                    }
                }
            }
            ActiveView::Budget => {
                if code == KeyCode::Enter {
                    self.view = ActiveView::Chat;
                }
            }
            ActiveView::Sessions => {
                if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('d') {
                    if let Some(s) = self.sessions_list.get(self.sessions_cursor).cloned() {
                        if self.pending_session_delete != Some(s.id) {
                            self.pending_session_delete = Some(s.id);
                            self.status_notice = format!(
                                "Tekan Ctrl+D sekali lagi untuk menghapus permanen sesi #{} ({} pesan). Tombol lain membatalkan.",
                                s.id, s.message_count
                            );
                            return;
                        }
                        self.pending_session_delete = None;
                        let root = self.runner.policy.root().to_path_buf();
                        if self.store.delete_session(&root, s.id).unwrap_or(false) {
                            if self.session_id == Some(s.id) {
                                self.session_id = None;
                            }
                            self.sessions_list =
                                self.store.list_sessions(&root).unwrap_or_default();
                            self.sessions_cursor = self
                                .sessions_cursor
                                .min(self.sessions_list.len().saturating_sub(1));
                            self.status_notice = format!("Sesi #{} dihapus.", s.id);
                        }
                    }
                    return;
                }
                self.pending_session_delete = None;
                match code {
                    KeyCode::Up => {
                        self.sessions_cursor = self.sessions_cursor.saturating_sub(1);
                    }
                    KeyCode::Down => {
                        if self.sessions_cursor + 1 < self.sessions_list.len() {
                            self.sessions_cursor += 1;
                        }
                    }
                    KeyCode::Enter => {
                        if let Some(s) = self.sessions_list.get(self.sessions_cursor).cloned() {
                            let root = self.runner.policy.root().to_path_buf();
                            if let Ok(Some(restored)) = self.store.restore_by_id(&root, s.id) {
                                self.runner = restored.runner;
                                if self.runner.active_effort.is_none() {
                                    self.runner.active_effort =
                                        self.registry.saved_effort(&self.runner.active_model);
                                }
                                self.sync_preamble();
                                self.session_id = Some(restored.session_id);
                                self.project_id = Some(restored.project_id);
                                self.reset_transient_session_state();
                                self.auto_scroll = true;
                                self.status_notice = format!(
                                    "Sesi #{} dimuat ({} pesan).",
                                    s.id,
                                    self.runner.history.len()
                                );
                                self.view = ActiveView::Chat;
                            }
                        }
                    }
                    _ => {}
                }
            }
            ActiveView::Monitor => {
                if code == KeyCode::Enter || code == KeyCode::Esc {
                    self.view = ActiveView::Chat;
                }
            }
            ActiveView::McpInspect => match code {
                KeyCode::Up => self.mcp_inspect_scroll = self.mcp_inspect_scroll.saturating_sub(1),
                KeyCode::Down => {
                    self.mcp_inspect_scroll = self.mcp_inspect_scroll.saturating_add(1)
                }
                KeyCode::PageUp => {
                    self.mcp_inspect_scroll = self.mcp_inspect_scroll.saturating_sub(10)
                }
                KeyCode::PageDown => {
                    self.mcp_inspect_scroll = self.mcp_inspect_scroll.saturating_add(10)
                }
                KeyCode::Home => self.mcp_inspect_scroll = 0,
                KeyCode::End => self.mcp_inspect_scroll = u16::MAX / 2,
                _ => {}
            },
            ActiveView::Jobs => match code {
                KeyCode::Up => self.jobs_scroll = self.jobs_scroll.saturating_sub(1),
                KeyCode::Down => self.jobs_scroll = self.jobs_scroll.saturating_add(1),
                KeyCode::PageUp => self.jobs_scroll = self.jobs_scroll.saturating_sub(10),
                KeyCode::PageDown => self.jobs_scroll = self.jobs_scroll.saturating_add(10),
                KeyCode::Home => self.jobs_scroll = 0,
                KeyCode::End => self.jobs_scroll = u16::MAX / 2,
                _ => {}
            },
            ActiveView::Provider | ActiveView::Extensions => {}
        }
    }

    /// Handles mouse-wheel scrolling over the chat transcript (enabled via mouse capture).
    pub(super) fn handle_mouse(&mut self, kind: MouseEventKind) -> bool {
        if self.overlay.is_some() || self.view != ActiveView::Chat {
            return false;
        }
        if self.pending_tool_approval.is_some()
            || self.pending_continue_steps
            || self.pending_switch.is_some()
            || self.pending_mcp_call.is_some()
        {
            return false;
        }
        match kind {
            MouseEventKind::ScrollUp => {
                self.scroll_chat_by(-3);
                true
            }
            MouseEventKind::ScrollDown => {
                self.scroll_chat_by(3);
                true
            }
            _ => false,
        }
    }
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
    }
}

pub(super) fn apply_terminal_event(state: &mut AppState, ev: Event) -> bool {
    match ev {
        Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
            state.handle_key(key.code, key.modifiers);
            true
        }
        Event::Paste(text) => {
            state.handle_paste(&text);
            true
        }
        Event::Mouse(mouse) => state.handle_mouse(mouse.kind),
        Event::Resize(_, _) => true,
        _ => false,
    }
}

/// Runs the interactive full-screen TUI event loop (launched when `harness` is invoked without a task).
#[allow(clippy::too_many_arguments)]
pub async fn run_interactive_tui(
    runner: SessionRunner,
    store: SessionStore,
    registry: ProviderRegistry,
    extensions: ExtensionManager,
    session_id: Option<i64>,
    project_id: Option<i64>,
    auto_approve_edits: bool,
    auto_approve_all: bool,
    plan_mode: bool,
) -> io::Result<()> {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        prev_hook(info);
    }));

    enable_raw_mode()?;
    let _guard = TerminalGuard;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    crate::ui::splash::render_splash(&mut terminal, crate::ui::splash::splash_duration_ms())?;
    terminal.clear()?;

    let mut state = AppState::new(
        runner,
        store,
        registry,
        extensions,
        session_id,
        project_id,
        auto_approve_edits,
        auto_approve_all,
        plan_mode,
    );

    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<Event>();
    std::thread::Builder::new()
        .name("harness-tui-input".into())
        .spawn(move || {
            while let Ok(ev) = event::read() {
                if ev_tx.send(ev).is_err() {
                    break;
                }
            }
        })
        .map_err(io::Error::other)?;

    let mut needs_redraw = true;
    let mut first_frame_drawn = false;
    let mut last_tick = Instant::now();

    let loop_res: io::Result<()> = loop {
        if state.poll_async() {
            needs_redraw = true;
        }
        if state.should_quit {
            break Ok(());
        }
        if state.is_busy() && last_tick.elapsed() >= Duration::from_millis(80) {
            state.tick = state.tick.wrapping_add(1);
            last_tick = Instant::now();
            needs_redraw = true;
        }

        if needs_redraw {
            if let Err(err) = terminal.draw(|frame| render_ui(frame, &mut state)) {
                break Err(err);
            }
            if !first_frame_drawn {
                first_frame_drawn = true;
                crate::brand::startup_trace("TUI first frame drawn");
            }
            needs_redraw = false;
        }

        let tick_ms = if state.is_busy() { 16 } else { 200 };
        let sleep = tokio::time::sleep(Duration::from_millis(tick_ms));
        tokio::pin!(sleep);

        tokio::select! {
            maybe_ev = ev_rx.recv() => {
                match maybe_ev {
                    Some(first_ev) => {
                        if apply_terminal_event(&mut state, first_ev) {
                            needs_redraw = true;
                        }
                        while !state.should_quit {
                            match ev_rx.try_recv() {
                                Ok(ev) => {
                                    if apply_terminal_event(&mut state, ev) {
                                        needs_redraw = true;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    }
                    None => break Ok(()),
                }
            }
            _ = &mut sleep => {}
        }
    };

    drop(_guard);
    loop_res
}
