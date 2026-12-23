use super::*;

impl AppState {
    pub(super) fn process_next_queued_tool(&mut self) {
        while let Some(tc) = self.pending_tool_queue.pop_front() {
            if self.agent_mode == AgentMode::Plan
                && (self.extensions.resolve_native_mcp_tool(&tc.name).is_some()
                    || !matches!(
                        classify_tool(&tc.name),
                        ToolKind::ReadOnly | ToolKind::Agent
                    ))
            {
                self.runner.history.push(crate::provider::Message::tool_result(
                    tc.id,
                    tc.name,
                    "Diblokir (Mode PLAN read-only): tekan Tab atau ketik /build untuk beralih ke mode BUILD.",
                ));
                continue;
            }
            if let Some((srv, orig_tool)) = self.extensions.resolve_native_mcp_tool(&tc.name) {
                let server_id = srv.id.clone();
                if self.auto_approve_all {
                    self.active_tool_calls
                        .push((tc.id.clone(), tc.name.clone()));
                    self.mcp_call_running = true;
                    self.activity_detail = Some(format!("{server_id}.{orig_tool}"));
                    self.activity_started = Some(std::time::Instant::now());
                    self.status_notice =
                        format!("Menjalankan tool MCP '{server_id}.{orig_tool}' (YOLO)...");
                    self.monitor
                        .record_tool_start(&format!("mcp {server_id}.{orig_tool}"));
                    self.monitor.set_main(
                        AgentState::Tool,
                        format!("Menjalankan MCP {server_id}.{orig_tool} (YOLO)"),
                    );
                    self.monitor_event(
                        "main",
                        EventLevel::Info,
                        format!("MCP {server_id}.{orig_tool} dimulai (YOLO)"),
                    );
                    let tx = self.mcp_call_tx.clone();
                    let session_gen = self.session_gen;
                    let native_id = tc.id;
                    let native_name = tc.name;
                    let args = tc.arguments;
                    tokio::spawn(async move {
                        let result = call_mcp_tool(&srv, &orig_tool, args).await;
                        let _ = tx.send(McpCallResult {
                            gen_id: session_gen,
                            server_id,
                            tool_name: orig_tool,
                            native_tool_call: Some((native_id, native_name)),
                            result,
                        });
                    });
                    return;
                }
                self.pending_mcp_call = Some((
                    srv,
                    McpToolCallRequest {
                        server_id,
                        tool_name: orig_tool.clone(),
                        arguments: tc.arguments,
                    },
                ));
                self.pending_mcp_native_call = Some((tc.id, tc.name));
                self.status_notice = format!(
                    "Model meminta eksekusi tool MCP '{orig_tool}' — tekan [y] setuju atau [n] tolak."
                );
                self.monitor.set_main(
                    AgentState::WaitingApproval,
                    format!("Menunggu persetujuan MCP '{orig_tool}'"),
                );
                self.monitor_event(
                    "main",
                    EventLevel::Warn,
                    format!("Menunggu persetujuan MCP {orig_tool}"),
                );
                return;
            }
            match classify_tool(&tc.name) {
                ToolKind::ReadOnly => {
                    let mut batch = vec![tc];
                    while let Some(next_tc) = self.pending_tool_queue.front() {
                        if self
                            .extensions
                            .resolve_native_mcp_tool(&next_tc.name)
                            .is_none()
                            && matches!(classify_tool(&next_tc.name), ToolKind::ReadOnly)
                        {
                            if let Some(popped) = self.pending_tool_queue.pop_front() {
                                batch.push(popped);
                            }
                        } else {
                            break;
                        }
                    }

                    let tx = self.readonly_tool_tx.clone();
                    let session_gen = self.session_gen;
                    let batch_label = if batch.len() == 1 {
                        format_tool_call_summary(&batch[0])
                    } else {
                        format!("{} tool read-only paralel", batch.len())
                    };
                    self.monitor.record_tool_start(&batch_label);
                    self.monitor
                        .set_main(AgentState::Tool, format!("Menjalankan {batch_label}"));
                    self.monitor_event(
                        "main",
                        EventLevel::Info,
                        format!("Tool dimulai: {batch_label}"),
                    );
                    self.activity_detail = Some(batch_label.clone());
                    self.activity_started = Some(std::time::Instant::now());
                    if batch.len() == 1 {
                        let single = batch.remove(0);
                        self.active_tool_calls
                            .push((single.id.clone(), single.name.clone()));
                        self.readonly_tool_running = Some(single.name.clone());
                        self.status_notice = format!("▸ Menjalankan {}...", single.name);
                        let mut policy = self.runner.policy.clone();
                        let mut snapshots = self.runner.last_snapshots.clone();
                        tokio::task::spawn_blocking(move || {
                            let output =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    exec_readonly_tool_sync(
                                        &mut policy,
                                        &mut snapshots,
                                        &single.name,
                                        &single.arguments,
                                    )
                                }))
                                .unwrap_or_else(|_| {
                                    "Error: tool gagal dijalankan (panic internal).".to_string()
                                });
                            let _ = tx.send(ReadOnlyToolResult {
                                gen_id: session_gen,
                                items: vec![(single.id, single.name, output)],
                                granted_paths: policy.granted_paths(),
                                snapshots,
                            });
                        });
                    } else {
                        for item in &batch {
                            self.active_tool_calls
                                .push((item.id.clone(), item.name.clone()));
                        }
                        let count = batch.len();
                        let label = format!("{count} tool paralel");
                        self.readonly_tool_running = Some(label.clone());
                        self.status_notice = format!("▸ Menjalankan {label}...");
                        let base_policy = self.runner.policy.clone();
                        let base_snapshots = self.runner.last_snapshots.clone();
                        tokio::spawn(async move {
                            let mut handles = Vec::with_capacity(batch.len());
                            for item in batch {
                                let fallback_id = item.id.clone();
                                let fallback_name = item.name.clone();
                                let mut p = base_policy.clone();
                                let mut s = base_snapshots.clone();
                                let handle = tokio::task::spawn_blocking(move || {
                                    let output = std::panic::catch_unwind(
                                        std::panic::AssertUnwindSafe(|| {
                                            exec_readonly_tool_sync(
                                                &mut p,
                                                &mut s,
                                                &item.name,
                                                &item.arguments,
                                            )
                                        }),
                                    )
                                    .unwrap_or_else(|_| {
                                        "Error: tool gagal dijalankan (panic internal).".to_string()
                                    });
                                    (item.id, item.name, output, p.granted_paths(), s)
                                });
                                handles.push((fallback_id, fallback_name, handle));
                            }
                            let mut items = Vec::with_capacity(handles.len());
                            let mut granted_paths = Vec::new();
                            let mut merged_snaps = base_snapshots;
                            for (fallback_id, fallback_name, h) in handles {
                                match h.await {
                                    Ok((id, name, output, grants, snaps)) => {
                                        items.push((id, name, output));
                                        granted_paths.extend(grants);
                                        for sn in snaps {
                                            if let Some(ex) = merged_snaps
                                                .iter_mut()
                                                .find(|e| e.relative_path == sn.relative_path)
                                            {
                                                *ex = sn;
                                            } else {
                                                merged_snaps.push(sn);
                                            }
                                        }
                                    }
                                    Err(join_err) => {
                                        // Never drop a tool result: the provider requires a
                                        // tool_result for every tool_call in the assistant turn.
                                        items.push((
                                            fallback_id,
                                            fallback_name,
                                            format!(
                                                "Error: tool gagal dijalankan (task error: {join_err})."
                                            ),
                                        ));
                                    }
                                }
                            }
                            let _ = tx.send(ReadOnlyToolResult {
                                gen_id: session_gen,
                                items,
                                granted_paths,
                                snapshots: merged_snaps,
                            });
                        });
                    }
                    return;
                }
                ToolKind::Write => {
                    let prepared = match tc.name.as_str() {
                        "edit_file" => prepare_edit_file(
                            &mut self.runner.policy,
                            &mut self.runner.last_snapshots,
                            &tc.id,
                            &tc.arguments,
                        ),
                        "write_file" => prepare_write_file(
                            &mut self.runner.policy,
                            &mut self.runner.last_snapshots,
                            &tc.id,
                            &tc.arguments,
                        ),
                        other => Err(format!("Error: tool tulis '{other}' tidak dikenal.")),
                    };
                    match prepared {
                        Ok(action) => {
                            if self.auto_approve_edits {
                                let rel = action.proposal.relative_path.clone();
                                self.monitor
                                    .record_tool_start(&format!("{} {rel}", tc.name));
                                self.monitor.set_main(
                                    AgentState::Tool,
                                    format!("Menerapkan perubahan '{rel}' (auto-edit)"),
                                );
                                match action.apply(&mut self.runner.policy) {
                                    Ok((msg, undo)) => {
                                        self.push_undo_batch(vec![undo]);
                                        self.refresh_workspace_files();
                                        self.status_notice = format!("Auto-edit diterapkan: {rel}");
                                        self.monitor
                                            .record_tool_end(&format!("{} {rel}", tc.name), true);
                                        self.runner.history.push(
                                            crate::provider::Message::tool_result(
                                                tc.id, tc.name, msg,
                                            ),
                                        );
                                    }
                                    Err(err) => {
                                        self.monitor
                                            .record_tool_end(&format!("{} {rel}", tc.name), false);
                                        self.runner.history.push(
                                            crate::provider::Message::tool_result(
                                                tc.id,
                                                tc.name,
                                                format!("Error menerapkan '{rel}': {err}"),
                                            ),
                                        );
                                    }
                                }
                            } else {
                                self.status_notice = format!(
                                    "Menunggu persetujuan perubahan '{}' ([y] terapkan, [a] auto-edit, [n] tolak)",
                                    action.proposal.relative_path
                                );
                                self.monitor.set_main(
                                    AgentState::WaitingApproval,
                                    format!(
                                        "Menunggu persetujuan diff '{}'",
                                        action.proposal.relative_path
                                    ),
                                );
                                self.monitor_event(
                                    "main",
                                    EventLevel::Warn,
                                    format!(
                                        "Menunggu persetujuan diff {}",
                                        action.proposal.relative_path
                                    ),
                                );
                                self.tool_approval_scroll = 0;
                                self.approval_armed_at = Some(std::time::Instant::now());
                                self.pending_tool_approval =
                                    Some(PendingToolApproval::Write(action));
                                return;
                            }
                        }
                        Err(err) => {
                            self.runner
                                .history
                                .push(crate::provider::Message::tool_result(tc.id, tc.name, err));
                        }
                    }
                }
                ToolKind::Shell => {
                    let tool_name = tc.name.clone();
                    let is_stop = tool_name == "stop_background_command";
                    let job_id = if is_stop {
                        tc.arguments
                            .get("job_id")
                            .and_then(|v| v.as_str())
                            .map(|s| s.trim().to_string())
                    } else {
                        None
                    };
                    let cmd = if is_stop {
                        format!(
                            "stop_background_command({})",
                            job_id.clone().unwrap_or_default()
                        )
                    } else {
                        tc.arguments
                            .get("command")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string()
                    };
                    let timeout_secs = tc.arguments.get("timeout_secs").and_then(|v| v.as_u64());
                    let missing_job = is_stop && job_id.as_deref().unwrap_or("").is_empty();
                    if cmd.is_empty() || missing_job {
                        self.runner
                            .history
                            .push(crate::provider::Message::tool_result(
                                tc.id,
                                tc.name,
                                if missing_job {
                                    "Error: argumen 'job_id' wajib diisi."
                                } else {
                                    "Error: argumen 'command' wajib diisi."
                                },
                            ));
                    } else {
                        let verdict = if is_stop {
                            CommandSafetyVerdict::Allow
                        } else {
                            assess_shell_command(&cmd)
                        };
                        if let CommandSafetyVerdict::Block(reason) = &verdict {
                            self.status_notice = format!("Perintah shell diblokir: {reason}");
                            self.runner.history.push(crate::provider::Message::tool_result(
                                tc.id,
                                tc.name,
                                format!("Error: perintah diblokir oleh kebijakan keamanan shell ({reason})."),
                            ));
                        } else if matches!(verdict, CommandSafetyVerdict::Warn(_))
                            && self.auto_approve_all
                        {
                            // YOLO must never silently run Warn-level commands (same rule as CLI).
                            let reason = match &verdict {
                                CommandSafetyVerdict::Warn(r) => *r,
                                _ => "perintah berisiko tinggi",
                            };
                            self.status_notice = format!(
                                "Perintah berisiko tinggi ({reason}) butuh konfirmasi manual: {cmd} ([y] jalankan, [n] tolak)"
                            );
                            self.monitor.set_main(
                                AgentState::WaitingApproval,
                                format!("Menunggu konfirmasi perintah berisiko: {cmd}"),
                            );
                            self.monitor_event(
                                "main",
                                EventLevel::Warn,
                                format!("Menunggu konfirmasi shell berisiko ({reason})"),
                            );
                            self.tool_approval_scroll = 0;
                            self.approval_armed_at = Some(std::time::Instant::now());
                            self.pending_tool_approval = Some(PendingToolApproval::Shell {
                                tool_call_id: tc.id,
                                tool_name,
                                command: cmd,
                                timeout_secs,
                                job_id,
                            });
                            return;
                        } else if self.auto_approve_all {
                            self.active_tool_calls
                                .push((tc.id.clone(), tool_name.clone()));
                            self.shell_call_running = true;
                            self.activity_detail = Some(cmd.clone());
                            self.activity_started = Some(std::time::Instant::now());
                            self.status_notice = if is_stop {
                                format!("Menghentikan job latar belakang (YOLO): {cmd}")
                            } else {
                                format!("Menjalankan shell (YOLO): {cmd}")
                            };
                            self.monitor
                                .record_tool_start(&format!("{tool_name}({cmd})"));
                            self.monitor.set_main(
                                AgentState::Tool,
                                format!("Menjalankan {tool_name}: {cmd}"),
                            );
                            self.monitor_event(
                                "main",
                                EventLevel::Info,
                                format!("Shell dimulai: {cmd}"),
                            );
                            let root = self.runner.policy.root().to_path_buf();
                            let tx = self.shell_call_tx.clone();
                            let session_gen = self.session_gen;
                            let tool_call_id = tc.id;
                            let args = tc.arguments;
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
                            return;
                        } else {
                            self.status_notice = if is_stop {
                                format!(
                                    "Perlu persetujuan menghentikan job latar belakang {cmd} ([y] jalankan, [n] tolak)"
                                )
                            } else {
                                "Perlu persetujuan menjalankan perintah shell ([y] jalankan, [n] tolak)"
                                    .into()
                            };
                            self.monitor.set_main(
                                AgentState::WaitingApproval,
                                format!("Menunggu persetujuan {tool_name}: {cmd}"),
                            );
                            self.monitor_event(
                                "main",
                                EventLevel::Warn,
                                format!("Menunggu persetujuan shell: {cmd}"),
                            );
                            self.tool_approval_scroll = 0;
                            self.approval_armed_at = Some(std::time::Instant::now());
                            self.pending_tool_approval = Some(PendingToolApproval::Shell {
                                tool_call_id: tc.id,
                                tool_name,
                                command: cmd,
                                timeout_secs,
                                job_id,
                            });
                            return;
                        }
                    }
                }
                ToolKind::Agent => {
                    let tool_call_id = tc.id.clone();
                    let tool_name = tc.name.clone();
                    let prepared = if tool_name == "delegate_task" {
                        parse_delegate_task_args(&tc.arguments)
                    } else {
                        Err(format!("Error: tool agen '{tool_name}' tidak dikenal."))
                    };
                    let args = match prepared {
                        Ok(args) => args,
                        Err(err) => {
                            self.runner
                                .history
                                .push(crate::provider::Message::tool_result(
                                    tool_call_id,
                                    tool_name,
                                    err,
                                ));
                            continue;
                        }
                    };
                    if self.subagent_running.is_some() {
                        self.runner
                            .history
                            .push(crate::provider::Message::tool_result(
                                tool_call_id,
                                tool_name,
                                "Error: masih ada subagent yang berjalan; tunggu hingga selesai.",
                            ));
                        continue;
                    }
                    let adapter = match self.registry.resolve_adapter(&self.runner.active_model) {
                        Ok(a) => a,
                        Err(err) => {
                            self.runner
                                .history
                                .push(crate::provider::Message::tool_result(
                                    tool_call_id,
                                    tool_name,
                                    format!("Error: gagal menyiapkan model untuk subagent: {err}"),
                                ));
                            continue;
                        }
                    };
                    self.subagent_gen = self.subagent_gen.wrapping_add(1);
                    let gen_id = self.subagent_gen;
                    let model_id = self.runner.active_model.as_id();
                    let agent_id = self.monitor.begin_subagent(
                        &args.label,
                        &args.task,
                        &model_id,
                        args.max_steps,
                    );
                    self.active_tool_calls
                        .push((tool_call_id.clone(), tool_name.clone()));
                    self.monitor
                        .record_tool_start(&format!("delegate_task({})", args.label));
                    let sub_limit_label = if args.max_steps > 0 {
                        format!("maks {} langkah", args.max_steps)
                    } else {
                        "tanpa batas langkah".to_string()
                    };
                    self.monitor.set_main(
                        AgentState::Working,
                        format!(
                            "Menunggu subagent '{agent_id}' ({}) — {sub_limit_label}",
                            args.label
                        ),
                    );
                    self.monitor_event(
                        "main",
                        EventLevel::Info,
                        format!("Delegasi ke subagent '{agent_id}' ({})", args.label),
                    );
                    let (handle, mut signal) = cancel_pair();
                    self.subagent_running = Some(SubagentRun {
                        gen_id,
                        agent_id: agent_id.clone(),
                        handle,
                    });
                    self.status_notice = format!(
                        "▸ Subagent '{agent_id}' ({}) berjalan ({sub_limit_label})...",
                        args.label
                    );
                    let policy = self.runner.policy.clone();
                    let model = self.runner.active_model.clone();
                    let ptx = self.subagent_progress_tx.clone();
                    let rtx = self.subagent_result_tx.clone();
                    let progress_agent = agent_id.clone();
                    let progress: SubagentProgressFn =
                        std::sync::Arc::new(move |p: SubagentProgress| {
                            let _ = ptx.send(SubagentProgressMsg {
                                gen_id,
                                agent_id: progress_agent.clone(),
                                progress: p,
                            });
                        });
                    let task = args.task.clone();
                    let max_steps = args.max_steps;
                    let result_agent = agent_id.clone();
                    tokio::spawn(async move {
                        let result = run_readonly_subagent(
                            adapter.as_ref(),
                            model,
                            policy,
                            &task,
                            max_steps,
                            &mut signal,
                            progress,
                        )
                        .await;
                        let _ = rtx.send(SubagentResultMsg {
                            gen_id,
                            agent_id: result_agent,
                            tool_call_id,
                            tool_name,
                            result,
                        });
                    });
                    return;
                }
                ToolKind::Unknown => {
                    self.monitor_event(
                        "main",
                        EventLevel::Warn,
                        format!("Tool tidak dikenal diminta model: {}", tc.name),
                    );
                    self.runner
                        .history
                        .push(crate::provider::Message::tool_result(
                            tc.id,
                            tc.name.clone(),
                            format!("Error: tool '{}' tidak dikenal.", tc.name),
                        ));
                }
            }
        }

        // Queue drained: continue agent loop. OpenCode parity: unlimited steps by default;
        // only prompt when an explicit HARNESS_MAX_STEPS override is configured.
        if let Some(step_limit) = agent_step_limit() {
            if self.agent_step_count < step_limit {
                self.agent_step_count += 1;
                self.dispatch_agent_step();
            } else {
                let _ = self.store.save_session(&self.runner, self.session_id);
                self.pending_continue_steps = true;
                self.status_notice = format!(
                    "Batas {step_limit} langkah tool tercapai — tekan [y] lanjut {step_limit} langkah lagi atau [n] berhenti."
                );
                self.monitor.set_main(
                    AgentState::WaitingApproval,
                    format!("Batas {step_limit} langkah — menunggu [y] lanjut / [n] berhenti"),
                );
            }
        } else {
            self.agent_step_count += 1;
            self.dispatch_agent_step();
        }
    }

    pub(super) fn poll_async(&mut self) -> bool {
        let mut changed = false;
        // Drain incremental streaming chunks immediately for real-time token rendering.
        while let Ok(delta) = self.delta_rx.try_recv() {
            if self.in_flight.is_some() {
                self.streaming_text.push_str(&delta);
                let chars = self.streaming_text.chars().count();
                {
                    let card = self.monitor.main_mut();
                    card.state = AgentState::Streaming;
                    card.chars = chars;
                    card.detail = format!("Menulis respons ({chars} karakter)");
                }
                changed = true;
            }
        }

        // Real-time subagent progress updates for the Agent Monitor.
        while let Ok(msg) = self.subagent_progress_rx.try_recv() {
            changed = true;
            if self.subagent_running.as_ref().map(|r| r.gen_id) != Some(msg.gen_id) {
                continue;
            }
            let p = msg.progress;
            let state = match p.phase {
                SubagentPhase::Thinking => AgentState::Working,
                SubagentPhase::Streaming => AgentState::Streaming,
                SubagentPhase::Tool => AgentState::Tool,
            };
            self.monitor.update_subagent(
                &msg.agent_id,
                state,
                p.detail,
                p.step,
                p.max_steps,
                p.streamed_chars,
                p.tool_calls,
            );
        }

        // Subagent completion: deliver its summary as the tool_result and continue the loop.
        while let Ok(done) = self.subagent_result_rx.try_recv() {
            changed = true;
            if self.subagent_running.as_ref().map(|r| r.gen_id) != Some(done.gen_id) {
                continue;
            }
            self.subagent_running = None;
            self.active_tool_calls
                .retain(|(id, _)| id != &done.tool_call_id);
            match done.result {
                Ok(output) => {
                    let clipped: String = output.chars().take(8000).collect();
                    self.status_notice = format!("▸ Subagent '{}' selesai", done.agent_id);
                    self.monitor.finish_subagent(
                        &done.agent_id,
                        AgentState::Done,
                        "Selesai — ringkasan dikembalikan ke agen utama",
                    );
                    self.monitor.record_tool_end("delegate_task", true);
                    self.runner
                        .history
                        .push(crate::provider::Message::tool_result(
                            done.tool_call_id,
                            done.tool_name,
                            clipped,
                        ));
                }
                Err(err) => {
                    self.status_notice = format!("▸ Subagent '{}' gagal: {err}", done.agent_id);
                    self.monitor
                        .finish_subagent(&done.agent_id, AgentState::Failed, err.clone());
                    self.monitor.record_tool_end("delegate_task", false);
                    self.runner
                        .history
                        .push(crate::provider::Message::tool_result(
                            done.tool_call_id,
                            done.tool_name,
                            format!("Error subagent: {err}"),
                        ));
                }
            }
            self.process_next_queued_tool();
        }

        while let Ok(oauth_res) = self.oauth_rx.try_recv() {
            changed = true;
            if oauth_res.gen_id != self.oauth_gen {
                continue;
            }
            self.oauth_in_flight = None;
            self.ext_view.loading_label = None;
            match oauth_res.result {
                Ok(token) => {
                    let provider_id = token.provider_id.clone();
                    if let Err(err) = self.extensions.save_oauth_token(token) {
                        self.ext_view.notice = Some(format!(
                            "Gagal menyimpan token OAuth '{provider_id}': {err}"
                        ));
                        continue;
                    }
                    if let Some(entry) = oauth_res.install_mcp {
                        let srv = self.extensions.install_mcp_from_market(&entry, &[]).clone();
                        self.sync_preamble();
                        let msg = format!(
                            "OAuth '{}' terhubung & MCP terpasang. Memindai daftar tool...",
                            oauth_res.label
                        );
                        self.ext_view.notice = Some(msg.clone());
                        self.status_notice = msg;
                        self.ext_view.loading_label =
                            Some(format!("Memindai tools/list dari '{}'...", srv.name));
                        self.probe_gen = self.probe_gen.wrapping_add(1);
                        let gen_id = self.probe_gen;
                        let tx = self.probe_tx.clone();
                        tokio::spawn(async move {
                            let server_id = srv.id.clone();
                            let server_name = srv.name.clone();
                            let result = probe_mcp_server(&srv).await;
                            let _ = tx.send(McpProbeResult {
                                gen_id,
                                server_id,
                                server_name,
                                result,
                            });
                        });
                    } else if let Some(plugin_id) = oauth_res.install_plugin_id {
                        match self.extensions.install_catalog_plugin(&plugin_id) {
                            Ok(()) => {
                                self.sync_preamble();
                                let bundled_mcps: Vec<McpServerConfig> = self
                                    .extensions
                                    .plugins
                                    .iter()
                                    .find(|p| p.manifest.id == plugin_id)
                                    .map(|p| p.manifest.mcp_servers.clone())
                                    .unwrap_or_default();
                                let msg = if bundled_mcps.is_empty() {
                                    format!(
                                        "OAuth '{}' terhubung & plugin terpasang.",
                                        oauth_res.label
                                    )
                                } else {
                                    format!(
                                        "OAuth '{}' terhubung & plugin terpasang. Memindai {} MCP bawaan...",
                                        oauth_res.label,
                                        bundled_mcps.len()
                                    )
                                };
                                self.ext_view.notice = Some(msg.clone());
                                self.status_notice = msg;
                                self.probe_gen = self.probe_gen.wrapping_add(1);
                                let gen_id = self.probe_gen;
                                for srv in bundled_mcps {
                                    let tx = self.probe_tx.clone();
                                    tokio::spawn(async move {
                                        let server_id = srv.id.clone();
                                        let server_name = srv.name.clone();
                                        let result = probe_mcp_server(&srv).await;
                                        let _ = tx.send(McpProbeResult {
                                            gen_id,
                                            server_id,
                                            server_name,
                                            result,
                                        });
                                    });
                                }
                            }
                            Err(err) => {
                                self.ext_view.notice = Some(format!(
                                    "OAuth terhubung, tetapi gagal pasang plugin: {err}"
                                ));
                            }
                        }
                    } else {
                        let msg = format!("OAuth '{}' berhasil terhubung.", oauth_res.label);
                        self.ext_view.notice = Some(msg.clone());
                        self.status_notice = msg;
                    }
                }
                Err(err) => {
                    self.ext_view.notice =
                        Some(format!("Login OAuth '{}' gagal: {err}", oauth_res.label));
                }
            }
        }

        while let Ok(sync_res) = self.web_sync_rx.try_recv() {
            changed = true;
            self.web_sync_running = false;
            match sync_res {
                Ok(summary) => {
                    let root = self.runner.policy.root().to_path_buf();
                    self.extensions = ExtensionManager::load_default(Some(&root));
                    self.sync_preamble();
                    self.status_notice = format!(
                        "Sinkronisasi {} selesai: +{} plugin/skill, +{} MCP.",
                        summary.account,
                        summary.installed_plugins.len(),
                        summary.installed_mcps.len()
                    );
                    self.monitor_event(
                        "main",
                        EventLevel::Success,
                        format!("Sinkronisasi web selesai ({})", summary.account),
                    );
                }
                Err(err) => {
                    self.status_notice = format!("Sinkronisasi web gagal: {err}");
                    self.monitor_event(
                        "main",
                        EventLevel::Error,
                        format!("Sinkronisasi web gagal: {err}"),
                    );
                }
            }
        }

        while let Ok(files) = self.workspace_files_rx.try_recv() {
            self.workspace_file_count = files.len();
            self.workspace_files = files;
            self.sync_preamble();
            changed = true;
        }

        while let Ok(mkt) = self.market_rx.try_recv() {
            changed = true;
            if mkt.gen_id != self.market_gen {
                continue;
            }
            self.ext_view.loading_label = None;
            match mkt.result {
                Ok(entries) => {
                    let n = entries.len();
                    self.ext_view.online_market_results = entries;
                    self.ext_view.cursor = 0;
                    self.ext_view.notice =
                        Some(format!("{n} server dimuat dari Official MCP Registry."));
                }
                Err(err) => {
                    self.ext_view.notice = Some(format!("Gagal cari registry: {err}"));
                }
            }
        }

        while let Ok(probe) = self.probe_rx.try_recv() {
            changed = true;
            if probe.gen_id != self.probe_gen {
                continue;
            }
            self.ext_view.loading_label = None;
            match probe.result {
                Ok(tools) => {
                    let count = tools.len();
                    self.extensions.update_mcp_tools(&probe.server_id, tools);
                    self.sync_preamble();
                    self.ext_view.notice = Some(format!(
                        "Probe '{}' berhasil: {count} tool ditemukan.",
                        probe.server_name
                    ));
                }
                Err(err) => {
                    self.ext_view.notice =
                        Some(format!("Probe '{}' gagal: {err}", probe.server_name));
                }
            }
        }

        while let Ok(res) = self.readonly_tool_rx.try_recv() {
            changed = true;
            if res.gen_id != self.session_gen {
                continue;
            }
            let running_label = self
                .readonly_tool_running
                .take()
                .unwrap_or_else(|| "tool".into());
            self.activity_detail = None;
            self.activity_started = None;
            for rel in res.granted_paths {
                let _ = self.runner.policy.grant_file(Path::new(&rel));
            }
            for sn in res.snapshots {
                if let Some(ex) = self
                    .runner
                    .last_snapshots
                    .iter_mut()
                    .find(|e| e.relative_path == sn.relative_path)
                {
                    *ex = sn;
                } else {
                    self.runner.last_snapshots.push(sn);
                }
            }
            for (tc_id, tc_name, output) in res.items {
                self.active_tool_calls.retain(|(id, _)| id != &tc_id);
                self.runner
                    .history
                    .push(crate::provider::Message::tool_result(
                        tc_id, tc_name, output,
                    ));
            }
            self.status_notice = format!("▸ {running_label} selesai");
            self.monitor.record_tool_end(&running_label, true);
            self.monitor_event(
                "main",
                EventLevel::Success,
                format!("Tool selesai: {running_label}"),
            );
            self.process_next_queued_tool();
        }

        while let Ok(sh_res) = self.shell_call_rx.try_recv() {
            changed = true;
            if sh_res.gen_id != self.session_gen {
                continue;
            }
            self.shell_call_running = false;
            self.activity_detail = None;
            self.activity_started = None;
            self.active_tool_calls
                .retain(|(id, _)| id != &sh_res.tool_call_id);
            let ok = !sh_res.output.trim_start().starts_with("Error");
            self.monitor.record_tool_end(&sh_res.tool_name, ok);
            self.runner
                .history
                .push(crate::provider::Message::tool_result(
                    sh_res.tool_call_id,
                    sh_res.tool_name,
                    sh_res.output,
                ));
            self.process_next_queued_tool();
        }

        while let Ok(call_res) = self.mcp_call_rx.try_recv() {
            changed = true;
            if call_res.gen_id != self.session_gen {
                continue;
            }
            self.mcp_call_running = false;
            self.activity_detail = None;
            self.activity_started = None;
            let usage_ok = call_res.result.is_ok();
            self.mcp_usage
                .entry(crate::ui::mcp_inspect::usage_key(
                    &call_res.server_id,
                    &call_res.tool_name,
                ))
                .or_default()
                .record(usage_ok);
            if let Some((tc_id, tc_name)) = call_res.native_tool_call {
                self.active_tool_calls.retain(|(id, _)| id != &tc_id);
                let content = match call_res.result {
                    Ok(output) => {
                        self.status_notice =
                            format!("▸ {}.{} selesai", call_res.server_id, call_res.tool_name);
                        self.monitor.record_tool_end(
                            &format!("mcp {}.{}", call_res.server_id, call_res.tool_name),
                            true,
                        );
                        crate::tools::finalize_mcp_output(output)
                    }
                    Err(err) => {
                        self.status_notice = format!(
                            "Tool MCP '{}.{}' gagal: {err}",
                            call_res.server_id, call_res.tool_name
                        );
                        self.monitor.record_tool_end(
                            &format!("mcp {}.{}", call_res.server_id, call_res.tool_name),
                            false,
                        );
                        format!("Error: {err}")
                    }
                };
                self.runner
                    .history
                    .push(crate::provider::Message::tool_result(
                        tc_id, tc_name, content,
                    ));
                self.process_next_queued_tool();
                continue;
            }
            match call_res.result {
                Ok(output) => {
                    let snippet: String = crate::tools::finalize_mcp_output(output);
                    let followup = format!(
                        "Hasil eksekusi tool MCP `{}.{}` (disetujui pengguna):\n```\n{}\n```\nLanjutkan jawaban berdasarkan hasil di atas.",
                        call_res.server_id, call_res.tool_name, snippet
                    );
                    self.status_notice = format!(
                        "Tool '{}.{}' selesai; melanjutkan ke model...",
                        call_res.server_id, call_res.tool_name
                    );
                    self.start_user_task(followup);
                }
                Err(err) => {
                    self.status_notice = format!(
                        "Tool MCP '{}.{}' gagal: {err}",
                        call_res.server_id, call_res.tool_name
                    );
                    // Keep the legacy (non-native) MCP flow moving: let the model explain the
                    // failure instead of stalling the turn silently.
                    let followup = format!(
                        "Tool MCP `{}.{}` gagal: {err}\nJelaskan error ini secara singkat ke pengguna.",
                        call_res.server_id, call_res.tool_name
                    );
                    self.start_user_task(followup);
                }
            }
        }

        while let Ok(disc) = self.discovery_rx.try_recv() {
            changed = true;
            if disc.gen_id != self.discovery_gen {
                continue;
            }
            self.discovery_in_flight = None;
            match disc.result {
                Ok((effective_base, models)) => {
                    let count = models.len();
                    if let Err(err) = self.registry.upsert_provider(
                        &disc.provider_name,
                        &effective_base,
                        disc.typed_api_key.as_deref(),
                        models.clone(),
                    ) {
                        self.provider_wizard.set_error(err.to_string());
                        continue;
                    }
                    self.provider_wizard.set_loaded_models(
                        disc.provider_name.clone(),
                        effective_base,
                        models,
                    );
                    self.refresh_budget();
                    self.status_notice = format!(
                        "{count} model dari '{}' termuat. Pilih model + effort (←/→) lalu Enter.",
                        disc.provider_name
                    );
                }
                Err(ProviderError::Cancelled) => {
                    self.provider_wizard
                        .set_error("Pemuatan daftar model dibatalkan.".into());
                }
                Err(err) => {
                    self.provider_wizard.set_error(err.to_string());
                }
            }
        }

        while let Ok(done) = self.result_rx.try_recv() {
            changed = true;
            if done.gen_id != self.in_flight_gen {
                continue;
            }
            self.in_flight = None;
            self.streaming_text.clear();
            match done.result {
                Ok(resp) => {
                    self.monitor_event(
                        "main",
                        EventLevel::Success,
                        format!("Respons diterima ({} karakter)", resp.text.chars().count()),
                    );
                    if !resp.native_tool_calls.is_empty() {
                        let mut assistant_msg = crate::provider::Message::assistant_with_tools(
                            resp.text.clone(),
                            resp.native_tool_calls.clone(),
                            resp.proposals.clone(),
                            resp.model_ref.clone(),
                        );
                        assistant_msg.thinking_blocks = resp.thinking_blocks.clone();
                        self.runner.history.push(assistant_msg);
                        if let Ok(meta) = self.store.save_session(&self.runner, self.session_id) {
                            self.session_id = Some(meta.session_id);
                            self.project_id = Some(meta.project_id);
                            let pricing = self.pricing_table();
                            if let Ok(meter) = UsageMeter::new(&self.store, pricing) {
                                if let Ok(rec) = meter.record_response(meta.session_id, &resp) {
                                    self.last_usage = Some(rec);
                                }
                            }
                        }
                        self.refresh_budget();
                        for tc in resp.native_tool_calls {
                            self.pending_tool_queue.push_back(tc);
                        }
                        self.process_next_queued_tool();
                        continue;
                    }

                    self.runner.history.push_assistant(
                        resp.text.clone(),
                        resp.proposals.clone(),
                        resp.model_ref.clone(),
                    );
                    // Keep `last_snapshots` captured BEFORE the provider request (set by
                    // `submit_agent_step_streaming`) so proposals are validated against the exact
                    // file content the model saw; refreshing here would defeat conflict detection.

                    if let Ok(meta) = self.store.save_session(&self.runner, self.session_id) {
                        self.session_id = Some(meta.session_id);
                        self.project_id = Some(meta.project_id);
                        let pricing = self.pricing_table();
                        if let Ok(meter) = UsageMeter::new(&self.store, pricing) {
                            if let Ok(rec) = meter.record_response(meta.session_id, &resp) {
                                self.last_usage = Some(rec);
                            }
                        }
                    }
                    self.refresh_budget();

                    if !resp.proposals.is_empty() {
                        if self.agent_mode == AgentMode::Plan {
                            self.status_notice =
                                "Mode PLAN (read-only): usulan edit file diabaikan.".into();
                        } else {
                            let (valid, blocked) = validate_batch_with_options(
                                &self.runner.policy,
                                &self.runner.last_snapshots,
                                &resp.proposals,
                                true,
                            );
                            if self.auto_approve_all && !valid.is_empty() {
                                let mut panel = ReviewPanelState::new(valid, blocked);
                                for item in &mut panel.items {
                                    item.decision = crate::ui::review::ReviewDecision::Accepted;
                                }
                                let report = apply_reviewed_changes(&self.runner.policy, &panel);
                                let applied = report.applied_files();
                                let undo_batch = report.undo_entries(&panel);
                                for entry in &undo_batch {
                                    if entry.was_new_file {
                                        let _ = self
                                            .runner
                                            .policy
                                            .grant_file(Path::new(&entry.relative_path));
                                    }
                                }
                                self.push_undo_batch(undo_batch);
                                self.refresh_workspace_files();
                                if let Some(sid) = self.session_id {
                                    let _ = self.store.record_diff_decisions(
                                        &mut self.runner,
                                        sid,
                                        report.to_decision_records(&panel),
                                    );
                                }
                                self.status_notice = if !applied.is_empty() {
                                    format!("YOLO menerapkan diff: {}", applied.join(", "))
                                } else {
                                    "Tidak ada perubahan diterapkan.".into()
                                };
                            } else {
                                let valid_count = valid.len();
                                self.review = Some(ReviewPanelState::new(valid, blocked));
                                self.view = ActiveView::Review;
                                self.status_notice = format!(
                                    "{valid_count} usulan diff siap ditinjau (a: terima, r: tolak, Enter: terapkan)"
                                );
                            }
                        }
                    } else if let Some(req) = resp.tool_calls.first().cloned() {
                        if self.agent_mode == AgentMode::Plan {
                            self.status_notice = format!(
                                "Mode PLAN (read-only): pemanggilan MCP '{}.{}' diblokir.",
                                req.server_id, req.tool_name
                            );
                        } else {
                            let active_srv = self
                                .extensions
                                .effective_mcp_servers()
                                .into_iter()
                                .find(|s| s.enabled && s.id == req.server_id);
                            if let Some(srv) = active_srv {
                                if self.auto_approve_all {
                                    self.mcp_call_running = true;
                                    self.activity_detail =
                                        Some(format!("{}.{}", req.server_id, req.tool_name));
                                    self.activity_started = Some(std::time::Instant::now());
                                    self.status_notice = format!(
                                        "Menjalankan tool MCP '{}.{}' (YOLO)...",
                                        req.server_id, req.tool_name
                                    );
                                    self.monitor.record_tool_start(&format!(
                                        "mcp {}.{}",
                                        req.server_id, req.tool_name
                                    ));
                                    self.monitor.set_main(
                                        AgentState::Tool,
                                        format!(
                                            "Menjalankan MCP {}.{} (YOLO)",
                                            req.server_id, req.tool_name
                                        ),
                                    );
                                    let tx = self.mcp_call_tx.clone();
                                    let session_gen = self.session_gen;
                                    tokio::spawn(async move {
                                        let result =
                                            call_mcp_tool(&srv, &req.tool_name, req.arguments)
                                                .await;
                                        let _ = tx.send(McpCallResult {
                                            gen_id: session_gen,
                                            server_id: req.server_id,
                                            tool_name: req.tool_name,
                                            native_tool_call: None,
                                            result,
                                        });
                                    });
                                } else {
                                    self.pending_mcp_call = Some((srv, req.clone()));
                                    self.status_notice =
                                        "Model meminta eksekusi tool MCP — tekan [y] untuk setuju atau [n] tolak."
                                            .into();
                                    self.monitor.set_main(
                                        AgentState::WaitingApproval,
                                        format!("Menunggu persetujuan MCP '{}'", req.tool_name),
                                    );
                                    self.monitor_event(
                                        "main",
                                        EventLevel::Warn,
                                        format!("Menunggu persetujuan MCP {}", req.tool_name),
                                    );
                                }
                            } else {
                                self.status_notice = format!(
                                    "Model meminta MCP '{}' yang tidak aktif/terpasang.",
                                    req.server_id
                                );
                            }
                        }
                    } else {
                        self.status_notice = format!("Selesai dari {}", resp.model_ref);
                    }
                    let awaiting = self.review.is_some()
                        || self.pending_mcp_call.is_some()
                        || self.mcp_call_running
                        || self.subagent_running.is_some();
                    if self.review.is_some() {
                        self.monitor.set_main(
                            AgentState::WaitingApproval,
                            "Menunggu tinjauan diff di /review (F3)",
                        );
                        self.monitor_event(
                            "main",
                            EventLevel::Warn,
                            "Diff siap ditinjau di /review",
                        );
                    } else if !awaiting {
                        self.monitor
                            .set_main(AgentState::Done, "Selesai — menunggu tugas berikutnya");
                    }
                    self.try_dequeue_next_prompt();
                }
                Err(err) => {
                    self.queued_prompts.clear();
                    self.status_notice = format!("Dihentikan: {err}");
                    self.monitor
                        .set_main(AgentState::Failed, format!("Dihentikan: {err}"));
                    self.monitor_event(
                        "main",
                        EventLevel::Error,
                        format!("Permintaan gagal: {err}"),
                    );
                }
            }
        }
        changed
    }
}
