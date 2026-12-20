use super::*;

impl AppState {
    pub(super) fn show_doctor_report(&mut self) {
        let provider = &self.runner.active_model.provider;
        let base_url = self
            .registry
            .provider_base_url(provider)
            .unwrap_or_else(|| "tidak dikenal".into());
        let auth_status = if self.registry.has_api_key(provider) {
            "OK [REDACTED, ~/.dalang/.env]"
        } else {
            "BELUM DIATUR"
        };
        let effort_info = match self.registry.find_model(&self.runner.active_model) {
            Some(m) => format!("{} (sumber: {})", m.effort.intrinsic_label, m.effort.source),
            None => "belum dimuat — jalankan /models atau /provider".into(),
        };
        let est_chars = self.runner.history.estimated_chars();
        let max_chars = self
            .registry
            .find_model(&self.runner.active_model)
            .map(|m| m.max_context_chars())
            .unwrap_or(120_000);
        let (mcp_cnt, plug_cnt, skill_cnt) = self.extensions.active_counts();
        let oauth_cnt = self.extensions.connected_oauth_count();
        self.show_callout = true;
        self.callout_text = format!(
            "Doctor: provider={provider} ({base_url}) | auth={auth_status} | model={} | effort={} | profil: {effort_info} | ekstensi: mcp={mcp_cnt} plugin={plug_cnt} skill={skill_cnt} oauth={oauth_cnt} | riwayat={est_chars}/{max_chars} chars | undo_stack={} | state.db lokal (plaintext, 0600, memuat riwayat sesi)",
            self.runner.active_model,
            self.active_effort_label(),
            self.undo_stack.len()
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
        if raw == "/provider" {
            self.provider_wizard =
                ProviderWizardState::open_form(&self.registry, &self.runner.active_model.provider);
            self.view = ActiveView::Provider;
            return;
        }
        if raw == "/models" {
            self.open_models_view();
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
            let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
                self.status_notice = "Direktori ~/.dalang tidak ditemukan.".into();
                return;
            };
            let Some(cfg) = crate::extensions::load_web_sync_config(&cfg_dir) else {
                self.status_notice =
                    "Belum login ke Dalang Web. Jalankan `DALANG_WEB_TOKEN=<TOKEN> dalang --login-web` di terminal."
                        .into();
                return;
            };
            let root = self.runner.policy.root().to_path_buf();
            let tx = self.web_sync_tx.clone();
            self.status_notice = format!("Menyinkronkan plugin dari {}...", cfg.base_url);
            tokio::spawn(async move {
                let mut mgr = ExtensionManager::load_default(Some(&root));
                let res =
                    crate::extensions::sync_plugins_from_web(&mut mgr, &cfg.base_url, &cfg.token)
                        .await;
                let _ = tx.send(res);
            });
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
                "Analisis struktur proyek ini (gunakan list_files/read_file seperlunya), lalu buat atau perbarui file `DALANG.md` di root proyek berisi panduan singkat untuk agen AI berikutnya: ringkasan proyek, perintah build/test/lint, struktur folder penting, konvensi kode, dan hal yang harus dihindari. Gunakan write_file dan jelaskan ringkas setelah selesai."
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
                        "Perintah /{} kosong. Isi templat di .dalang/commands/{}.md.",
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
