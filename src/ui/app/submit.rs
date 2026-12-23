use super::*;

impl AppState {
    pub(super) fn show_doctor_report(&mut self) {
        let report = crate::doctor::run_doctor(
            self.runner.policy.root(),
            &self.registry,
            &self.extensions,
            &self.runner.active_model,
            self.runner.active_effort,
        );
        let est_chars = self.runner.history.estimated_chars();
        let max_chars = self
            .registry
            .find_model(&self.runner.active_model)
            .map(|m| m.max_context_chars())
            .unwrap_or(120_000);
        self.show_callout = true;
        self.callout_text = format!(
            "{} | riwayat={est_chars}/{max_chars} chars | undo_stack={} | state.db lokal (plaintext, 0600, memuat riwayat sesi) | detail lengkap: `dalang --doctor`",
            report.to_compact(),
            self.undo_stack.len()
        );
        self.monitor_event(
            "main",
            if report.healthy {
                EventLevel::Success
            } else {
                EventLevel::Warn
            },
            format!(
                "Doctor: {} OK · {} WARN · {} FAIL",
                report.summary.ok, report.summary.warn, report.summary.fail
            ),
        );
    }

    pub(super) fn submit_input(&mut self) {
        let raw = self.input.trim().to_string();
        if raw.is_empty() {
            return;
        }
        self.input.clear();
        self.input_cursor = 0;
        self.history_cursor = None;
        self.input_draft = None;
        if self.input_history.last().map(String::as_str) != Some(&raw) {
            self.input_history.push(raw.clone());
            const MAX_INPUT_HISTORY: usize = 200;
            if self.input_history.len() > MAX_INPUT_HISTORY {
                let excess = self.input_history.len() - MAX_INPUT_HISTORY;
                self.input_history.drain(..excess);
            }
        }

        if raw == "/quit" || raw == "/exit" {
            self.should_quit = true;
            return;
        }
        if raw == "/auto" {
            self.auto_approve_edits = !self.auto_approve_edits;
            if !self.auto_approve_edits {
                self.auto_approve_all = false;
            }
            self.status_notice = if self.auto_approve_edits {
                "Auto-edit AKTIF untuk sesi ini (edit_file/write_file otomatis diterapkan; run_command tetap butuh izin)."
                    .into()
            } else {
                "Auto-edit NONAKTIF (semua perubahan file meminta konfirmasi diff).".into()
            };
            return;
        }
        if raw == "/plan" {
            self.agent_mode = AgentMode::Plan;
            self.sync_preamble();
            self.status_notice =
                "Mode PLAN AKTIF (read-only: hanya list/read/search/git status/diff; tekan Tab atau /build untuk edit)."
                    .into();
            return;
        }
        if raw == "/build" {
            self.agent_mode = AgentMode::Build;
            self.sync_preamble();
            self.status_notice =
                "Mode BUILD AKTIF (akses edit file, shell, & MCP dengan persetujuan).".into();
            return;
        }
        if raw == "/yolo" || raw == "/auto all" {
            self.auto_approve_all = !self.auto_approve_all;
            self.auto_approve_edits = self.auto_approve_all;
            self.status_notice = if self.auto_approve_all {
                "Mode YOLO AKTIF: edit, shell aman, MCP, & langkah lanjutan otomatis berjalan tanpa tekan y (perintah destruktif tetap diblokir)."
                    .into()
            } else {
                "Mode YOLO NONAKTIF (kembali ke konfirmasi normal).".into()
            };
            return;
        }
        if raw == "/provider" || raw == "/connect" {
            self.provider_wizard = ProviderWizardState::open_picker(
                &self.registry,
                &self.runner.active_model.provider,
            );
            self.view = ActiveView::Provider;
            return;
        }
        if raw == "/models" {
            self.open_models_view();
            return;
        }
        if raw == "/mcp-inspect" || raw == "/mcp-inspect --json" {
            self.extensions.reload_oauth_store();
            self.mcp_inspect_scroll = 0;
            self.view = ActiveView::McpInspect;
            return;
        }
        if let Some(cmd) = raw.strip_prefix("/bg ") {
            let cmd = cmd.trim();
            if cmd.is_empty() {
                self.status_notice = "Penggunaan: /bg <perintah shell>".into();
            } else {
                match assess_shell_command(cmd) {
                    CommandSafetyVerdict::Block(reason) => {
                        self.status_notice = format!(
                            "Perintah /bg diblokir oleh kebijakan keamanan shell: {reason}"
                        );
                    }
                    CommandSafetyVerdict::Warn(reason) => {
                        self.status_notice = format!(
                            "Perintah /bg berisiko tinggi ({reason}) — jalankan manual di terminal bila yakin."
                        );
                    }
                    CommandSafetyVerdict::Allow => {
                        match crate::tools::background::start_background_command(
                            self.runner.policy.root(),
                            cmd,
                            None,
                        ) {
                            Ok(msg) => {
                                self.status_notice = msg.lines().next().unwrap_or(&msg).to_string();
                                self.monitor_event(
                                    "main",
                                    EventLevel::Info,
                                    format!("Background job dimulai: {cmd}"),
                                );
                            }
                            Err(err) => {
                                self.status_notice = format!("Gagal memulai /bg: {err}");
                            }
                        }
                    }
                }
            }
            return;
        }
        if raw == "/jobs" {
            self.jobs_scroll = 0;
            self.view = ActiveView::Jobs;
            return;
        }
        if let Some(id) = raw
            .strip_prefix("/jobs kill ")
            .or_else(|| raw.strip_prefix("/jobs stop "))
        {
            self.status_notice = crate::tools::background::stop_background_command(id.trim());
            return;
        }
        if raw == "/oauth" {
            self.extensions.reload_oauth_store();
            self.ext_view.switch_tab(ExtensionsTab::McpMarket);
            self.ext_view.notice = Some(
                "Pilih item berlabel [OAuth] lalu tekan Enter atau Ctrl+L untuk login browser (Ctrl+X putuskan)."
                    .into(),
            );
            self.view = ActiveView::Extensions;
            return;
        }
        if raw == "/sync" {
            if self.web_sync_running {
                self.status_notice = "Sinkronisasi web masih berjalan...".into();
                return;
            }
            let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
                self.status_notice = "Direktori ~/.harness tidak ditemukan.".into();
                return;
            };
            let Some(cfg) = crate::extensions::load_web_sync_config(&cfg_dir) else {
                self.status_notice =
                    "Belum login ke Harness Web. Jalankan `HARNESS_WEB_TOKEN=<TOKEN> harness --login-web` di terminal."
                        .into();
                return;
            };
            let root = self.runner.policy.root().to_path_buf();
            let tx = self.web_sync_tx.clone();
            self.web_sync_running = true;
            self.status_notice = format!("Menyinkronkan plugin dari {}...", cfg.base_url);
            self.monitor_event(
                "main",
                EventLevel::Info,
                format!("Sinkronisasi web dimulai ({})", cfg.base_url),
            );
            tokio::spawn(async move {
                let mut mgr = ExtensionManager::load_default(Some(&root));
                let res =
                    crate::extensions::sync_plugins_from_web(&mut mgr, &cfg.base_url, &cfg.token)
                        .await;
                let _ = tx.send(res);
            });
            return;
        }
        if raw == "/monitor" {
            self.view = ActiveView::Monitor;
            return;
        }
        if raw == "/tools" {
            let builtin = builtin_tool_definitions();
            let builtin_names: Vec<String> = builtin.iter().map(|t| t.name.clone()).collect();
            let mcp_names: Vec<String> = self
                .extensions
                .native_mcp_tool_definitions()
                .into_iter()
                .map(|t| t.name)
                .collect();
            self.show_callout = true;
            self.callout_text = format!(
                "Katalog tool — bawaan ({}): {} | MCP native ({}): {}",
                builtin_names.len(),
                builtin_names.join(", "),
                mcp_names.len(),
                if mcp_names.is_empty() {
                    "-".to_string()
                } else {
                    mcp_names.join(", ")
                }
            );
            return;
        }
        if let Some(path_arg) = raw.strip_prefix("/export ") {
            let path_str = path_arg.trim();
            if path_str.is_empty() {
                self.status_notice =
                    "Format: /export <path-file.json>, mis. /export sesi.json".into();
                return;
            }
            let root = self.runner.policy.root().to_path_buf();
            let meta = match self.store.save_session(&self.runner, self.session_id) {
                Ok(m) => m,
                Err(err) => {
                    self.status_notice = format!("Gagal menyimpan sesi sebelum ekspor: {err}");
                    return;
                }
            };
            self.session_id = Some(meta.session_id);
            self.project_id = Some(meta.project_id);
            match self
                .store
                .export_session_bundle(&root, Some(meta.session_id))
            {
                Ok(bundle) => {
                    let target = if Path::new(path_str).is_absolute() {
                        std::path::PathBuf::from(path_str)
                    } else {
                        root.join(path_str)
                    };
                    match serde_json::to_string_pretty(&bundle) {
                        Ok(json) => match crate::extensions::atomic_write_file(
                            &target,
                            json.as_bytes(),
                            false,
                        ) {
                            Ok(()) => {
                                let msg = format!(
                                    "Sesi #{} diekspor ke {} ({} pesan).",
                                    meta.session_id,
                                    display_root(&target),
                                    self.runner.history.len()
                                );
                                self.status_notice = msg.clone();
                                self.monitor_event("main", EventLevel::Success, msg);
                            }
                            Err(err) => {
                                self.status_notice = format!("Gagal menulis bundel sesi: {err}");
                            }
                        },
                        Err(err) => {
                            self.status_notice = format!("Gagal serialisasi bundel sesi: {err}");
                        }
                    }
                }
                Err(err) => {
                    self.status_notice = format!("Gagal mengekspor sesi: {err}");
                }
            }
            return;
        }
        if let Some(path_arg) = raw.strip_prefix("/import ") {
            let path_str = path_arg.trim();
            if path_str.is_empty() {
                self.status_notice =
                    "Format: /import <path-file.json>, mis. /import sesi.json".into();
                return;
            }
            let root = self.runner.policy.root().to_path_buf();
            let source = if Path::new(path_str).is_absolute() {
                std::path::PathBuf::from(path_str)
            } else {
                root.join(path_str)
            };
            let raw_text = match std::fs::read_to_string(&source) {
                Ok(text) => text,
                Err(err) => {
                    self.status_notice = format!("Gagal membaca bundel sesi: {err}");
                    return;
                }
            };
            if raw_text.len() > 64 * 1024 * 1024 {
                self.status_notice = "Bundel sesi melebihi batas 64 MB.".into();
                return;
            }
            let bundle: crate::session::restore::SessionBundle =
                match serde_json::from_str(&raw_text) {
                    Ok(bundle) => bundle,
                    Err(err) => {
                        self.status_notice = format!("Bundel sesi tidak valid: {err}");
                        return;
                    }
                };
            match self.store.import_session_bundle(&root, &bundle) {
                Ok(meta) => match self.store.restore_by_id(&root, meta.session_id) {
                    Ok(Some(restored)) => {
                        self.runner = restored.runner;
                        if self.runner.active_effort.is_none() {
                            self.runner.active_effort =
                                self.registry.saved_effort(&self.runner.active_model);
                        }
                        self.session_id = Some(restored.session_id);
                        self.project_id = Some(restored.project_id);
                        self.sync_preamble();
                        self.reset_transient_session_state();
                        self.view = ActiveView::Chat;
                        let msg = format!(
                            "Sesi diimpor sebagai #{} ({} pesan) dari {}.",
                            restored.session_id,
                            self.runner.history.len(),
                            display_root(&source)
                        );
                        self.status_notice = msg.clone();
                        self.monitor_event("main", EventLevel::Success, msg);
                    }
                    Ok(None) => {
                        self.status_notice = "Gagal memuat sesi hasil impor.".into();
                    }
                    Err(err) => {
                        self.status_notice = format!("Gagal memuat sesi hasil impor: {err}");
                    }
                },
                Err(err) => {
                    self.status_notice = format!("Gagal mengimpor sesi: {err}");
                }
            }
            return;
        }
        if raw == "/sessions" {
            self.open_sessions_view();
            return;
        }
        if let Some(keep_arg) = raw.strip_prefix("/prune ") {
            if let Ok(keep) = keep_arg.trim().parse::<usize>() {
                if keep == 0 {
                    self.status_notice =
                        "Format: /prune <jumlah_sesi_disimpan> minimal 1, mis. /prune 10".into();
                    return;
                }
                let root = self.runner.policy.root().to_path_buf();
                if let Some(active_sid) = self.session_id {
                    let active_would_be_removed = self
                        .store
                        .list_sessions(&root)
                        .ok()
                        .and_then(|list| list.iter().position(|s| s.id == active_sid))
                        .is_some_and(|pos| pos >= keep);
                    if active_would_be_removed {
                        self.status_notice = format!(
                            "Dibatalkan: sesi aktif (#{active_sid}) termasuk yang akan dihapus. Mulai /new dulu atau hapus manual lewat /sessions (F10)."
                        );
                        return;
                    }
                }
                match self.store.prune_old_sessions(&root, keep) {
                    Ok(removed) => {
                        self.status_notice = format!(
                            "Berhasil memangkas {removed} sesi lama (menyisakan maksimal {keep} terbaru)."
                        );
                    }
                    Err(err) => {
                        self.status_notice = format!("Gagal memangkas sesi: {err}");
                    }
                }
            } else {
                self.status_notice = "Format: /prune <jumlah_sesi_disimpan>, mis. /prune 10".into();
            }
            return;
        }
        if raw == "/undo" {
            if let Some(entries) = self.undo_stack.pop() {
                match undo_applied_changes(&self.runner.policy, &entries) {
                    Ok(reverted) => {
                        // Files created by the reverted batch no longer exist on disk: revoke their
                        // read grants so future requests never reference a missing file.
                        for entry in &entries {
                            if entry.was_new_file {
                                self.runner.policy.revoke_file(&entry.relative_path);
                            }
                        }
                        self.runner.policy.prune_stale_grants();
                        self.refresh_workspace_files();
                        self.refresh_payload_preview();
                        self.status_notice = format!(
                            "Undo berhasil pada {} file: {}",
                            reverted.len(),
                            reverted.join(", ")
                        );
                    }
                    Err(err) => {
                        self.undo_stack.push(entries);
                        self.status_notice = format!("Undo dibatalkan: {err}");
                    }
                }
            } else {
                self.status_notice =
                    "Tidak ada perubahan diff yang bisa di-undo pada sesi ini.".into();
            }
            return;
        }
        if raw == "/market" || raw == "/mcp market" {
            self.extensions.reload_oauth_store();
            self.ext_view.switch_tab(ExtensionsTab::McpMarket);
            self.view = ActiveView::Extensions;
            return;
        }
        if raw == "/mcp" {
            self.extensions.reload_oauth_store();
            let tab = if self.extensions.effective_mcp_servers().is_empty() {
                ExtensionsTab::McpMarket
            } else {
                ExtensionsTab::McpInstalled
            };
            self.ext_view.switch_tab(tab);
            self.view = ActiveView::Extensions;
            return;
        }
        if raw == "/plugins" || raw == "/plugin" {
            self.extensions.reload_oauth_store();
            self.ext_view.switch_tab(ExtensionsTab::Plugins);
            self.view = ActiveView::Extensions;
            return;
        }
        if raw == "/skills" {
            self.extensions.reload_oauth_store();
            self.ext_view.switch_tab(ExtensionsTab::Skills);
            self.view = ActiveView::Extensions;
            return;
        }
        if let Some(skill_arg) = raw.strip_prefix("/skill ") {
            let name = skill_arg.trim();
            if self.extensions.enable_skill_by_name(name)
                || self.extensions.install_starter_skill(name).unwrap_or(false)
            {
                self.sync_preamble();
                self.status_notice = format!("Skill '{name}' aktif di konteks sesi.");
            } else {
                self.status_notice = format!(
                    "Skill '{name}' tidak ditemukan. Buka /skills (F9) untuk melihat atau membuat baru."
                );
            }
            return;
        }
        if raw == "/files" {
            self.refresh_workspace_files();
            self.picker = ContextPickerState::from_policy(&self.runner.policy);
            self.refresh_payload_preview();
            self.view = ActiveView::Files;
            return;
        }
        if raw == "/review" {
            self.view = ActiveView::Review;
            return;
        }
        if raw == "/budget" {
            self.refresh_budget();
            self.view = ActiveView::Budget;
            return;
        }
        if raw == "/doctor" || raw == "/status" {
            self.show_doctor_report();
            return;
        }
        if raw == "/compact" {
            let compacted = self.runner.compact_history(4);
            if compacted > 0 {
                if let Ok(meta) = self.store.save_session(&self.runner, self.session_id) {
                    self.session_id = Some(meta.session_id);
                    self.project_id = Some(meta.project_id);
                }
                self.status_notice = format!(
                    "Riwayat dipadatkan: {compacted} pesan lama diringkas (4 pesan terbaru utuh)."
                );
            } else {
                self.status_notice = "Riwayat masih <= 4 pesan; belum perlu dipadatkan.".into();
            }
            return;
        }
        if let Some(arg) = raw.strip_prefix("/effort ") {
            let val = arg.trim().to_ascii_lowercase();
            if matches!(val.as_str(), "auto" | "default" | "none") {
                self.runner.active_effort = None;
                self.registry
                    .set_saved_effort(&self.runner.active_model, None);
                self.status_notice = "Effort diubah ke auto (default model).".into();
                return;
            }
            match ReasoningEffort::parse(&val) {
                Ok(lvl) => {
                    let mut override_note = "";
                    if let Some(m) = self.registry.find_model(&self.runner.active_model) {
                        if !m.effort.supports_selectable_effort() {
                            if m.effort.source == "api-metadata" {
                                self.status_notice = format!(
                                    "Ditolak: '{}' bersifat {} (terkunci dari metadata API).",
                                    m.id, m.effort.intrinsic_label
                                );
                                return;
                            }
                            override_note = " (override eksplisit pada model heuristik)";
                        } else if !m.effort.supports_level(lvl) {
                            self.status_notice = format!(
                                "Level '{lvl}' tidak didukung '{}'. Didukung: {}",
                                m.id,
                                m.effort.compact_badge()
                            );
                            return;
                        }
                    }
                    self.runner.active_effort = Some(lvl);
                    self.registry
                        .set_saved_effort(&self.runner.active_model, Some(lvl));
                    self.status_notice = format!("Effort aktif diubah ke {lvl}{override_note}.");
                }
                Err(err) => {
                    self.status_notice = err.to_string();
                }
            }
            return;
        }
        if let Some(rest) = raw.strip_prefix("/budget ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if let Some(usd_str) = parts.first() {
                if let Ok(usd) = usd_str.parse::<f64>() {
                    if !usd.is_finite() || usd <= 0.0 {
                        self.status_notice =
                            "Anggaran harus berupa angka positif yang valid.".into();
                        return;
                    }
                    let warn = match parts.get(1) {
                        Some(p) => match p.parse::<u8>() {
                            Ok(w) if (1..=100).contains(&w) => Some(w),
                            _ => {
                                self.status_notice =
                                    "Persentase peringatan harus antara 1 dan 100.".into();
                                return;
                            }
                        },
                        None => None,
                    };
                    if let Ok(meta) = self.store.save_session(&self.runner, self.session_id) {
                        self.session_id = Some(meta.session_id);
                        self.project_id = Some(meta.project_id);
                        let pricing = self.pricing_table();
                        let budget_micro = ((usd * 1_000_000.0).round() as i64).max(1);
                        match UsageMeter::new(&self.store, pricing) {
                            Ok(meter) => {
                                if let Err(err) = meter.update_project_budget(
                                    meta.project_id,
                                    Some(budget_micro),
                                    warn,
                                ) {
                                    self.status_notice = format!("Gagal menyimpan anggaran: {err}");
                                    return;
                                }
                            }
                            Err(err) => {
                                self.status_notice =
                                    format!("Gagal membuka pencatat anggaran: {err}");
                                return;
                            }
                        }
                        self.refresh_budget();
                        self.status_notice = format!(
                            "Anggaran diatur USD {usd:.2} (ambang {}%)",
                            warn.unwrap_or(80)
                        );
                        return;
                    }
                }
            }
            self.status_notice = "Format: /budget <usd> [warn_pct], mis. /budget 1.0 80".into();
            return;
        }
        if raw == "/new" {
            let root = self.runner.policy.root().to_path_buf();
            if let Ok(policy) = ContextPolicy::new(&root) {
                let mut fresh = SessionRunner::new(self.runner.active_model.clone(), policy);
                fresh.active_effort = self.runner.active_effort;
                self.runner = fresh;
                self.sync_preamble();
                self.session_id = None;
                self.reset_transient_session_state();
                self.status_notice = "Sesi baru dimulai".into();
            }
            return;
        }
        if raw == "/help" || raw == "?" {
            self.open_help_overlay();
            return;
        }
        if raw == "/copy" {
            match self.last_assistant_text() {
                Some(text) if !text.trim().is_empty() => {
                    let payload = base64_encode(text.as_bytes());
                    let seq = format!("\x1b]52;c;{payload}\x07");
                    use std::io::Write as _;
                    let mut out = std::io::stdout();
                    let _ = out.write_all(seq.as_bytes());
                    let _ = out.flush();
                    self.status_notice =
                        "Balasan terakhir disalin ke clipboard (OSC 52) — didukung terminal modern."
                            .into();
                }
                _ => {
                    self.status_notice = "Belum ada balasan asisten untuk disalin.".into();
                }
            }
            return;
        }
        if raw == "/init" {
            self.start_user_task(
                "Analisis struktur proyek ini (gunakan list_files/read_file seperlunya), lalu buat atau perbarui file `HARNESS.md` di root proyek berisi panduan singkat untuk agen AI berikutnya: ringkasan proyek, perintah build/test/lint, struktur folder penting, konvensi kode, dan hal yang harus dihindari. Gunakan write_file dan jelaskan ringkas setelah selesai."
                    .to_string(),
            );
            return;
        }
        if let Some(model_arg) = raw.strip_prefix("/model ") {
            match ModelRef::parse(model_arg.trim()) {
                Ok(target) => {
                    let saved = self.registry.saved_effort(&target);
                    self.apply_selected_model(target, saved);
                }
                Err(err) => {
                    self.status_notice = err.to_string();
                }
            }
            return;
        }

        if let Some(rest) = raw.strip_prefix('/') {
            let mut parts = rest.splitn(2, char::is_whitespace);
            let name = parts.next().unwrap_or("").to_lowercase();
            let args = parts.next().unwrap_or("").trim();
            if let Some(cc) = self.custom_commands.iter().find(|c| c.name == name) {
                let prompt = expand_custom_command(&cc.template, args);
                if prompt.is_empty() {
                    self.status_notice = format!(
                        "Perintah /{} kosong. Isi templat di .harness/commands/{}.md.",
                        cc.name, cc.name
                    );
                } else {
                    self.start_user_task(prompt);
                }
                return;
            }
        }

        self.start_user_task(raw);
    }

    pub(super) fn drain_pending_tool_queue_cancelled(&mut self) {
        while let Some(rem) = self.pending_tool_queue.pop_front() {
            self.runner
                .history
                .push(crate::provider::Message::tool_result(
                    rem.id,
                    rem.name,
                    "Dibatalkan oleh pengguna.",
                ));
        }
    }

    pub(super) fn cancel_discovery_in_flight(&mut self) {
        if let Some(handle) = self.discovery_in_flight.take() {
            handle.cancel();
            self.discovery_gen = self.discovery_gen.wrapping_add(1);
        }
    }

    pub(super) fn cancel_oauth_in_flight(&mut self) {
        if let Some(handle) = self.oauth_in_flight.take() {
            handle.cancel();
            self.oauth_gen = self.oauth_gen.wrapping_add(1);
            self.ext_view.loading_label = None;
        }
    }
}
