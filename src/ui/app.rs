use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use tokio::sync::mpsc;

use crate::change::apply::{apply_reviewed_changes, undo_applied_changes, UndoEntry};
use crate::change::proposal::validate_batch_with_options;
use crate::context::policy::ContextPolicy;
use crate::display_root;
use crate::extensions::mcp::{
    call_mcp_tool, probe_mcp_server, search_official_mcp_registry, McpMarketplaceEntry,
    McpServerConfig, McpToolInfo, OFFICIAL_MCP_REGISTRY_URL,
};
use crate::extensions::oauth::{run_oauth_pkce_flow, OAuthTokenRecord};
use crate::extensions::ExtensionManager;
use crate::provider::registry::{discover_openai_models, DiscoveredModel, ProviderRegistry};
use crate::provider::{
    McpToolCallRequest, ModelRef, ProviderError, ProviderResponse, ReasoningEffort, Role, ToolCall,
};
use crate::session::restore::{SessionStore, SessionSummary};
use crate::session::run::{cancel_pair, CancelHandle, SessionError, SessionRunner};
use crate::session::switch::{apply_model_switch, prepare_model_switch, SwitchConfirmation};
use crate::tools::{
    assess_shell_command, build_agent_system_prompt_with_files, builtin_tool_definitions_for_mode,
    classify_tool, exec_git_diff, exec_git_status, exec_list_files, exec_read_file,
    exec_run_command, exec_search_files, prepare_edit_file, prepare_write_file,
    resolve_at_file_mentions, AgentMode, CommandSafetyVerdict, PendingWriteAction, ToolKind,
};
use crate::ui::budget::{evaluate_budget_view, render_budget_panel, BudgetAlertLevel, BudgetView};
use crate::ui::context::{
    build_payload_preview, render_context_panel, ContextPickerState, PayloadPreview,
};
use crate::ui::extensions::{
    render_extensions_panel, ExtensionsAction, ExtensionsTab, ExtensionsViewState,
};
use crate::ui::logo::{gunungan_logo_lines, FLAME_GOLD, SLATE_BASE, SLATE_LIGHT, TERRACOTTA};
use crate::ui::markdown::render_markdown_lines;
use crate::ui::provider::{
    render_provider_panel, ProviderAction, ProviderWizardStage, ProviderWizardState,
};
use crate::ui::review::{render_review_panel, ReviewPanelState};
use crate::ui::SPINNER_FRAMES;
use crate::usage::meter::{PricingTable, RecordedUsage, UsageMeter};

const MAX_AGENT_STEPS: usize = 12;
const MAX_YOLO_STEPS: usize = 48;

const SLASH_COMMANDS: [(&str, &str); 25] = [
    (
        "/plan",
        "Beralih ke mode PLAN (read-only: analisis & arsitektur; atau tekan Tab)",
    ),
    (
        "/build",
        "Kembali ke mode BUILD (akses penuh edit, shell, & MCP; atau tekan Tab)",
    ),
    (
        "/provider",
        "Tambah/ganti provider OpenAI-compatible & muat model + effort asli (F5)",
    ),
    (
        "/models",
        "Pilih model & effort sesungguhnya dari provider aktif (F6)",
    ),
    (
        "/effort ",
        "Atur level reasoning effort: auto|low|medium|high|xhigh|max",
    ),
    (
        "/auto",
        "Toggle auto-approve edit_file/write_file selama sesi ini",
    ),
    (
        "/yolo",
        "Toggle mode full-auto: auto-approve edit, shell aman, MCP, & lanjut langkah tanpa tekan y",
    ),
    (
        "/market",
        "Buka MCP Marketplace (kurasi provider besar + Official MCP Registry) (F7)",
    ),
    (
        "/mcp",
        "Kelola server MCP terpasang, probe JSON-RPC tools/list, tambah kustom",
    ),
    (
        "/plugins",
        "Pasang & aktifkan bundle Plugin (MCP + Skills sekaligus) (F8)",
    ),
    (
        "/skills",
        "Kelola & buat SKILL.md proyek/global untuk konteks sesi (F9)",
    ),
    (
        "/skill ",
        "Aktifkan cepat satu skill ke sesi, mis. /skill code-review",
    ),
    (
        "/oauth",
        "Buka Extensions Hub untuk login/kelola koneksi OAuth 2.0 + PKCE",
    ),
    (
        "/sync",
        "Sinkronkan plugin & MCP aktif dari akun dalangharness.web.id",
    ),
    (
        "/files",
        "Pilih/cabut file konteks baca & lihat pratinjau payload (F2)",
    ),
    (
        "/review",
        "Tinjau usulan diff per file (termasuk file baru) & terapkan (F3)",
    ),
    (
        "/undo",
        "Batalkan batch perubahan diff terakhir secara aman (cek hash)",
    ),
    (
        "/sessions",
        "Pilih, lanjutkan, atau hapus riwayat sesi proyek (F10)",
    ),
    (
        "/prune ",
        "Pangkas sesi lama proyek, mis. /prune 10 (sisakan 10 terbaru)",
    ),
    ("/model ", "Pindah cepat ke <provider>:<model>"),
    (
        "/budget ",
        "Lihat atau atur anggaran, mis. /budget 1.0 80 (F4)",
    ),
    ("/compact", "Padatkan riwayat pesan lama secara eksplisit"),
    (
        "/doctor",
        "Cek kesehatan provider, autentikasi, ekstensi, model, & konteks",
    ),
    ("/new", "Mulai sesi baru yang bersih untuk proyek ini"),
    ("/exit", "Keluar dari Dalang (alias /quit)"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Chat,
    Files,
    Review,
    Budget,
    Provider,
    Extensions,
    Sessions,
}

struct InFlightResult {
    gen_id: u64,
    result: Result<ProviderResponse, SessionError>,
}

enum PendingToolApproval {
    Write(PendingWriteAction),
    Shell {
        tool_call_id: String,
        command: String,
        timeout_secs: Option<u64>,
    },
}

struct ShellCallResult {
    gen_id: u64,
    tool_call_id: String,
    output: String,
}

struct DiscoveryResult {
    gen_id: u64,
    provider_name: String,
    typed_api_key: Option<String>,
    result: Result<(String, Vec<DiscoveredModel>), ProviderError>,
}

struct MarketSearchResult {
    gen_id: u64,
    result: Result<Vec<McpMarketplaceEntry>, String>,
}

struct McpProbeResult {
    gen_id: u64,
    server_id: String,
    server_name: String,
    result: Result<Vec<McpToolInfo>, String>,
}

struct McpCallResult {
    gen_id: u64,
    server_id: String,
    tool_name: String,
    native_tool_call: Option<(String, String)>,
    result: Result<String, String>,
}

struct ReadOnlyToolResult {
    gen_id: u64,
    items: Vec<(String, String, String)>,
    granted_paths: Vec<String>,
    snapshots: Vec<crate::provider::ContextFileSnapshot>,
}

fn exec_readonly_tool_sync(
    policy: &mut ContextPolicy,
    snapshots: &mut Vec<crate::provider::ContextFileSnapshot>,
    tool_name: &str,
    args: &serde_json::Value,
) -> String {
    match tool_name {
        "list_files" => exec_list_files(policy, args),
        "read_file" => exec_read_file(policy, snapshots, args),
        "search_files" => exec_search_files(policy, args),
        "git_status" => exec_git_status(policy),
        "git_diff" => exec_git_diff(policy, args),
        other => format!("Error: tool '{other}' tidak dikenal."),
    }
}

struct OAuthLoginResult {
    gen_id: u64,
    label: String,
    install_mcp: Option<McpMarketplaceEntry>,
    install_plugin_id: Option<String>,
    result: Result<OAuthTokenRecord, String>,
}

struct AppState {
    runner: SessionRunner,
    store: SessionStore,
    registry: ProviderRegistry,
    extensions: ExtensionManager,
    session_id: Option<i64>,
    project_id: Option<i64>,
    view: ActiveView,
    input: String,
    input_cursor: usize, // character index in `input`
    input_history: Vec<String>,
    history_cursor: Option<usize>,
    input_draft: Option<String>,
    queued_prompts: VecDeque<String>,
    scroll: u16,
    auto_scroll: bool,
    show_callout: bool,
    callout_text: String,
    status_notice: String,
    picker: ContextPickerState,
    review: Option<ReviewPanelState>,
    undo_stack: Vec<Vec<UndoEntry>>,
    provider_wizard: ProviderWizardState,
    ext_view: ExtensionsViewState,
    sessions_list: Vec<SessionSummary>,
    sessions_cursor: usize,
    pending_switch: Option<(SwitchConfirmation, Option<ReasoningEffort>)>,
    pending_mcp_call: Option<(McpServerConfig, McpToolCallRequest)>,
    pending_mcp_native_call: Option<(String, String)>,
    mcp_call_running: bool,
    auto_approve_edits: bool,
    auto_approve_all: bool,
    agent_mode: AgentMode,
    workspace_file_count: usize,
    workspace_files: Vec<String>,
    agent_step_count: usize,
    pending_tool_queue: VecDeque<ToolCall>,
    active_tool_calls: Vec<(String, String)>,
    pending_tool_approval: Option<PendingToolApproval>,
    tool_approval_scroll: u16,
    pending_continue_steps: bool,
    readonly_tool_running: Option<String>,
    shell_call_running: bool,
    last_usage: Option<RecordedUsage>,
    budget_view: BudgetView,
    in_flight: Option<(CancelHandle, Instant)>,
    in_flight_gen: u64,
    session_gen: u64,
    streaming_text: String,
    discovery_in_flight: Option<CancelHandle>,
    discovery_gen: u64,
    oauth_in_flight: Option<CancelHandle>,
    oauth_gen: u64,
    market_gen: u64,
    probe_gen: u64,
    cached_payload_preview: Option<PayloadPreview>,
    md_cache: HashMap<u64, (String, Vec<Line<'static>>)>,
    tick: usize,
    delta_rx: mpsc::UnboundedReceiver<String>,
    delta_tx: mpsc::UnboundedSender<String>,
    result_rx: mpsc::UnboundedReceiver<InFlightResult>,
    result_tx: mpsc::UnboundedSender<InFlightResult>,
    discovery_rx: mpsc::UnboundedReceiver<DiscoveryResult>,
    discovery_tx: mpsc::UnboundedSender<DiscoveryResult>,
    market_rx: mpsc::UnboundedReceiver<MarketSearchResult>,
    market_tx: mpsc::UnboundedSender<MarketSearchResult>,
    probe_rx: mpsc::UnboundedReceiver<McpProbeResult>,
    probe_tx: mpsc::UnboundedSender<McpProbeResult>,
    mcp_call_rx: mpsc::UnboundedReceiver<McpCallResult>,
    mcp_call_tx: mpsc::UnboundedSender<McpCallResult>,
    shell_call_rx: mpsc::UnboundedReceiver<ShellCallResult>,
    shell_call_tx: mpsc::UnboundedSender<ShellCallResult>,
    readonly_tool_rx: mpsc::UnboundedReceiver<ReadOnlyToolResult>,
    readonly_tool_tx: mpsc::UnboundedSender<ReadOnlyToolResult>,
    oauth_rx: mpsc::UnboundedReceiver<OAuthLoginResult>,
    oauth_tx: mpsc::UnboundedSender<OAuthLoginResult>,
    web_sync_rx: mpsc::UnboundedReceiver<Result<crate::extensions::WebSyncSummary, String>>,
    web_sync_tx: mpsc::UnboundedSender<Result<crate::extensions::WebSyncSummary, String>>,
    workspace_files_rx: mpsc::UnboundedReceiver<Vec<String>>,
    workspace_files_tx: mpsc::UnboundedSender<Vec<String>>,
    should_quit: bool,
}

fn format_tool_call_summary(tc: &ToolCall) -> String {
    let arg_str = match tc.name.as_str() {
        "list_files" => tc
            .arguments
            .get("path")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(".")
            .to_string(),
        "read_file" | "edit_file" | "write_file" => tc
            .arguments
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("?")
            .to_string(),
        "search_files" => tc
            .arguments
            .get("query")
            .and_then(|v| v.as_str())
            .unwrap_or("?")
            .to_string(),
        "run_command" => {
            let cmd = tc
                .arguments
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("?");
            let clipped: String = cmd.chars().take(48).collect();
            if cmd.chars().count() > 48 {
                format!("{clipped}...")
            } else {
                clipped
            }
        }
        "git_diff" => {
            let staged = tc
                .arguments
                .get("staged")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let path = tc
                .arguments
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match (staged, path.is_empty()) {
                (true, true) => "--staged".to_string(),
                (true, false) => format!("--staged {path}"),
                (false, true) => String::new(),
                (false, false) => path.to_string(),
            }
        }
        _ => String::new(),
    };
    if arg_str.is_empty() {
        tc.name.clone()
    } else {
        format!("{}({})", tc.name, arg_str)
    }
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    fn new(
        mut runner: SessionRunner,
        store: SessionStore,
        registry: ProviderRegistry,
        extensions: ExtensionManager,
        session_id: Option<i64>,
        project_id: Option<i64>,
        auto_approve_edits: bool,
        auto_approve_all: bool,
        plan_mode: bool,
    ) -> Self {
        if runner.active_effort.is_none() {
            runner.active_effort = registry.saved_effort(&runner.active_model);
        }
        let picker = ContextPickerState::from_policy(&runner.policy);
        let provider_wizard =
            ProviderWizardState::open_form(&registry, &runner.active_model.provider);
        let ext_view = ExtensionsViewState::open(ExtensionsTab::McpMarket);
        let (delta_tx, delta_rx) = mpsc::unbounded_channel();
        let (result_tx, result_rx) = mpsc::unbounded_channel();
        let (discovery_tx, discovery_rx) = mpsc::unbounded_channel();
        let (market_tx, market_rx) = mpsc::unbounded_channel();
        let (probe_tx, probe_rx) = mpsc::unbounded_channel();
        let (mcp_call_tx, mcp_call_rx) = mpsc::unbounded_channel();
        let (shell_call_tx, shell_call_rx) = mpsc::unbounded_channel();
        let (readonly_tool_tx, readonly_tool_rx) = mpsc::unbounded_channel();
        let (oauth_tx, oauth_rx) = mpsc::unbounded_channel();
        let (web_sync_tx, web_sync_rx) = mpsc::unbounded_channel();
        let (workspace_files_tx, workspace_files_rx) = mpsc::unbounded_channel();
        let callout_text = if runner.history.is_empty() {
            "Ketik tugas + Enter (Shift+Enter baris baru). Pintasan: F2 /files · F5 /provider · F7 /market · F8 /plugins · F9 /skills · F10 /sessions."
                .to_string()
        } else {
            format!(
                "Melanjutkan sesi terakhir proyek ({} pesan tersimpan). Ketik /sessions (F10) untuk pilih sesi lain, /undo untuk batalkan diff terakhir, atau /new.",
                runner.history.len()
            )
        };
        let mut state = Self {
            runner,
            store,
            registry,
            extensions,
            session_id,
            project_id,
            view: ActiveView::Chat,
            input: String::new(),
            input_cursor: 0,
            input_history: Vec::new(),
            history_cursor: None,
            input_draft: None,
            queued_prompts: VecDeque::new(),
            scroll: 0,
            auto_scroll: true,
            show_callout: true,
            callout_text,
            status_notice: String::new(),
            picker,
            review: None,
            undo_stack: Vec::new(),
            provider_wizard,
            ext_view,
            sessions_list: Vec::new(),
            sessions_cursor: 0,
            pending_switch: None,
            pending_mcp_call: None,
            pending_mcp_native_call: None,
            mcp_call_running: false,
            auto_approve_edits: auto_approve_edits || auto_approve_all,
            auto_approve_all,
            agent_mode: if plan_mode {
                AgentMode::Plan
            } else {
                AgentMode::Build
            },
            workspace_file_count: 0,
            workspace_files: Vec::new(),
            agent_step_count: 0,
            pending_tool_queue: VecDeque::new(),
            active_tool_calls: Vec::new(),
            pending_tool_approval: None,
            tool_approval_scroll: 0,
            pending_continue_steps: false,
            readonly_tool_running: None,
            shell_call_running: false,
            last_usage: None,
            budget_view: BudgetView {
                spent_label: "USD 0.00".into(),
                budget_label: "Belum diatur".into(),
                last_request_cost_label: "-".into(),
                usage_pct: None,
                alert_level: BudgetAlertLevel::Normal,
                warning_banner: None,
                is_incomplete: false,
            },
            in_flight: None,
            in_flight_gen: 0,
            session_gen: 0,
            streaming_text: String::new(),
            discovery_in_flight: None,
            discovery_gen: 0,
            oauth_in_flight: None,
            oauth_gen: 0,
            market_gen: 0,
            probe_gen: 0,
            cached_payload_preview: None,
            md_cache: HashMap::new(),
            tick: 0,
            delta_rx,
            delta_tx,
            result_rx,
            result_tx,
            discovery_rx,
            discovery_tx,
            market_rx,
            market_tx,
            probe_rx,
            probe_tx,
            mcp_call_rx,
            mcp_call_tx,
            shell_call_rx,
            shell_call_tx,
            readonly_tool_rx,
            readonly_tool_tx,
            oauth_rx,
            oauth_tx,
            web_sync_rx,
            web_sync_tx,
            workspace_files_rx,
            workspace_files_tx,
            should_quit: false,
        };
        state.refresh_workspace_files();
        state.sync_preamble();
        state.refresh_budget();
        state
    }

    fn is_busy(&self) -> bool {
        self.in_flight.is_some()
            || self.discovery_in_flight.is_some()
            || self.oauth_in_flight.is_some()
            || self.shell_call_running
            || self.readonly_tool_running.is_some()
            || self.mcp_call_running
            || self.ext_view.loading_label.is_some()
    }

    fn refresh_workspace_files(&self) {
        let policy = self.runner.policy.clone();
        let tx = self.workspace_files_tx.clone();
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::spawn_blocking(move || {
                let files = policy.discover_project_files();
                let _ = tx.send(files);
            });
        } else {
            let _ = tx.send(policy.discover_project_files());
        }
    }

    fn sync_preamble(&mut self) {
        let mut parts = Vec::new();
        parts.push(build_agent_system_prompt_with_files(
            &self.runner.policy,
            self.agent_mode,
            &self.workspace_files,
        ));
        if self.agent_mode == AgentMode::Build {
            parts.push(SessionRunner::default_proposal_guidance().to_string());
        }
        if let Some(ext) = self.extensions.build_system_preamble() {
            parts.push(ext);
        }
        self.runner.system_preamble = Some(parts.join("\n\n"));
    }

    fn pricing_table(&self) -> PricingTable {
        let mut table = PricingTable::with_defaults();
        self.registry.augment_pricing(&mut table);
        table
    }

    fn active_effort_label(&self) -> String {
        if let Some(e) = self.runner.active_effort {
            return e.as_str().to_string();
        }
        if let Some(m) = self.registry.find_model(&self.runner.active_model) {
            if !m.effort.supports_selectable_effort() {
                return "fixed".to_string();
            }
            if let Some(def) = m.effort.default_level {
                return format!("auto({def})");
            }
        }
        "auto".to_string()
    }

    fn matching_slash_commands(&self) -> Vec<(&'static str, &'static str)> {
        if !self.input.starts_with('/') || self.input.contains('\n') {
            return Vec::new();
        }
        let q = self.input.trim_start();
        SLASH_COMMANDS
            .iter()
            .copied()
            .filter(|(cmd, _)| cmd.starts_with(q) || q.starts_with(cmd.trim_end()))
            .collect()
    }

    fn refresh_budget(&mut self) {
        let Some(pid) = self.project_id else {
            return;
        };
        let pricing = self.pricing_table();
        if let Ok(meter) = UsageMeter::new(&self.store, pricing) {
            if let Ok(summary) = meter.project_summary(pid) {
                self.budget_view = evaluate_budget_view(&summary, self.last_usage);
            }
        }
    }

    fn open_sessions_view(&mut self) {
        let root = self.runner.policy.root().to_path_buf();
        self.sessions_list = self.store.list_sessions(&root).unwrap_or_default();
        self.sessions_cursor = self
            .session_id
            .and_then(|sid| self.sessions_list.iter().position(|s| s.id == sid))
            .unwrap_or(0);
        self.view = ActiveView::Sessions;
    }

    fn start_model_discovery(
        &mut self,
        provider_name: String,
        base_url: String,
        api_key: String,
        typed_new_key: bool,
    ) {
        if let Some(prev) = self.discovery_in_flight.take() {
            prev.cancel();
        }
        self.discovery_gen = self.discovery_gen.wrapping_add(1);
        let gen_id = self.discovery_gen;
        let (handle, mut signal) = cancel_pair();
        self.discovery_in_flight = Some(handle);
        self.provider_wizard.stage = ProviderWizardStage::Loading {
            provider_name: provider_name.clone(),
            base_url: base_url.clone(),
        };
        self.view = ActiveView::Provider;

        let tx = self.discovery_tx.clone();
        let typed_api_key = if typed_new_key {
            Some(api_key.clone())
        } else {
            None
        };

        tokio::spawn(async move {
            let result = tokio::select! {
                biased;
                _ = signal.cancelled() => Err(ProviderError::Cancelled),
                res = discover_openai_models(&base_url, &api_key) => res,
            };
            let _ = tx.send(DiscoveryResult {
                gen_id,
                provider_name,
                typed_api_key,
                result,
            });
        });
    }

    fn open_models_view(&mut self) {
        let provider = self.runner.active_model.provider.clone();
        if let Some(entry) = self.registry.get(&provider) {
            if !entry.models.is_empty() {
                self.provider_wizard = ProviderWizardState::open_models(
                    entry.name.clone(),
                    entry.base_url.clone(),
                    entry.models.clone(),
                    Some(&self.runner.active_model.model),
                    self.runner.active_effort,
                );
                self.view = ActiveView::Provider;
                return;
            }
        }
        if provider != "anthropic" {
            if let (Some(base_url), Some(api_key)) = (
                self.registry.provider_base_url(&provider),
                self.registry.resolve_api_key(&provider),
            ) {
                self.provider_wizard = ProviderWizardState::open_form(&self.registry, &provider);
                self.start_model_discovery(provider, base_url, api_key, false);
                return;
            }
        }
        self.provider_wizard = ProviderWizardState::open_form(&self.registry, &provider);
        self.view = ActiveView::Provider;
    }

    fn apply_selected_model(&mut self, target: ModelRef, effort: Option<ReasoningEffort>) {
        let adapter = match self.registry.resolve_adapter(&target) {
            Ok(a) => a,
            Err(err) => {
                self.status_notice = format!("Gagal menyiapkan model: {err}");
                self.view = ActiveView::Chat;
                return;
            }
        };

        if !self.runner.history.is_empty() && target != self.runner.active_model {
            match prepare_model_switch(&self.runner, target, adapter.as_ref()) {
                Ok(conf) => {
                    self.pending_switch = Some((conf, effort));
                }
                Err(err) => {
                    self.status_notice =
                        format!("Gagal membaca file konteks untuk pindah model: {err}");
                }
            }
            self.view = ActiveView::Chat;
        } else {
            self.runner.active_model = target.clone();
            self.runner.active_effort = effort;
            self.registry.set_saved_effort(&target, effort);
            self.registry.set_default_model(&target);
            let _ = self.store.save_session(&self.runner, self.session_id);
            self.refresh_budget();
            let eff_label = self.active_effort_label();
            self.status_notice = format!("Aktif: {target} (effort: {eff_label})");
            self.view = ActiveView::Chat;
        }
    }

    fn refresh_payload_preview(&mut self) {
        self.cached_payload_preview =
            build_payload_preview(&self.runner.policy, &self.runner.active_model).ok();
    }

    fn push_undo_batch(&mut self, batch: Vec<UndoEntry>) {
        const MAX_UNDO_STACK: usize = 50;
        if batch.is_empty() {
            return;
        }
        self.undo_stack.push(batch);
        if self.undo_stack.len() > MAX_UNDO_STACK {
            let excess = self.undo_stack.len() - MAX_UNDO_STACK;
            self.undo_stack.drain(..excess);
        }
    }

    fn reset_transient_session_state(&mut self) {
        if let Some((handle, _)) = self.in_flight.take() {
            handle.cancel();
        }
        self.in_flight_gen = self.in_flight_gen.wrapping_add(1);
        self.session_gen = self.session_gen.wrapping_add(1);
        self.readonly_tool_running = None;
        self.shell_call_running = false;
        self.mcp_call_running = false;
        self.active_tool_calls.clear();
        self.streaming_text.clear();
        self.pending_tool_queue.clear();
        self.queued_prompts.clear();
        self.pending_tool_approval = None;
        self.pending_mcp_call = None;
        self.pending_mcp_native_call = None;
        self.pending_continue_steps = false;
        self.agent_step_count = 0;
        self.review = None;
        self.pending_switch = None;
        self.undo_stack.clear();
        self.picker = ContextPickerState::from_policy(&self.runner.policy);
        self.refresh_payload_preview();
        self.refresh_budget();
    }

    fn delete_word_before_cursor(&mut self) {
        let byte_idx = char_to_byte_idx(&self.input, self.input_cursor);
        let before = &self.input[..byte_idx];
        let trimmed_end = before.trim_end();
        let cut = trimmed_end
            .rfind(|c: char| c.is_whitespace())
            .map(|i| i + trimmed_end[i..].chars().next().map_or(0, char::len_utf8))
            .unwrap_or(0);
        self.input.replace_range(cut..byte_idx, "");
        self.input_cursor = self.input[..cut].chars().count();
    }

    fn start_user_task(&mut self, task: String) {
        if self.pending_tool_approval.is_some()
            || self.pending_mcp_call.is_some()
            || self.pending_continue_steps
            || self.pending_switch.is_some()
        {
            self.status_notice = "Masih menunggu persetujuan/konfirmasi modal...".into();
            return;
        }
        if self.in_flight.is_some()
            || self.mcp_call_running
            || self.shell_call_running
            || self.readonly_tool_running.is_some()
        {
            const MAX_QUEUED_PROMPTS: usize = 8;
            if self.queued_prompts.len() >= MAX_QUEUED_PROMPTS {
                self.status_notice = "Antrean prompt penuh (maks 8).".into();
            } else {
                self.queued_prompts.push_back(task);
                self.status_notice = format!(
                    "Ditambahkan ke antrean ({} prompt menunggu; berjalan otomatis setelah giliran ini).",
                    self.queued_prompts.len()
                );
            }
            return;
        }
        let auto_granted = resolve_at_file_mentions(&task, &mut self.runner.policy);
        let ctx_paths = self.runner.policy.granted_paths();
        let saved_task = task.clone();
        self.runner.history.push_user(task, ctx_paths);
        self.agent_step_count = 0;
        self.pending_tool_queue.clear();
        if !auto_granted.is_empty() {
            self.status_notice = format!("@file ditambahkan: {}", auto_granted.join(", "));
        }
        if !self.dispatch_agent_step() {
            self.runner.history.messages_mut().pop();
            if self.input.is_empty() {
                self.input = saved_task;
                self.input_cursor = self.input.chars().count();
            }
        }
    }

    fn try_dequeue_next_prompt(&mut self) {
        if self.in_flight.is_some()
            || self.pending_tool_approval.is_some()
            || self.pending_mcp_call.is_some()
            || self.mcp_call_running
            || self.shell_call_running
            || self.readonly_tool_running.is_some()
            || self.pending_continue_steps
            || self.pending_switch.is_some()
            || self.review.is_some()
        {
            return;
        }
        if let Some(next_task) = self.queued_prompts.pop_front() {
            self.start_user_task(next_task);
        }
    }

    fn dispatch_agent_step(&mut self) -> bool {
        if self.in_flight.is_some() {
            return true;
        }
        self.sync_preamble();
        let adapter = match self.registry.resolve_adapter(&self.runner.active_model) {
            Ok(a) => a,
            Err(err) => {
                self.status_notice = format!("{err}");
                return false;
            }
        };
        let max_chars = adapter.max_context_chars().max(1);
        let est_chars = self.runner.history.estimated_chars();
        if est_chars.saturating_mul(100) >= max_chars.saturating_mul(82)
            && self.runner.history.len() > 8
        {
            let compacted = self.runner.compact_history(6);
            if compacted > 0 {
                self.status_notice = format!(
                    "Auto-compact: {compacted} pesan lama diringkas otomatis agar konteks tetap lega."
                );
            }
        }

        self.in_flight_gen = self.in_flight_gen.wrapping_add(1);
        let gen_id = self.in_flight_gen;
        let (handle, mut signal) = cancel_pair();
        self.in_flight = Some((handle, Instant::now()));
        self.streaming_text.clear();
        self.show_callout = false;
        self.auto_scroll = true;

        let (delta_tx, delta_rx) = mpsc::unbounded_channel();
        self.delta_tx = delta_tx;
        self.delta_rx = delta_rx;

        let mut cloned_runner = self.runner.clone();
        let tx = self.result_tx.clone();
        let dtx = self.delta_tx.clone();
        let mut tools = builtin_tool_definitions_for_mode(self.agent_mode);
        if self.agent_mode == AgentMode::Build {
            tools.extend(self.extensions.native_mcp_tool_definitions());
        }

        tokio::spawn(async move {
            let result = cloned_runner
                .submit_agent_step_streaming(adapter.as_ref(), tools, &mut signal, dtx)
                .await;
            let _ = tx.send(InFlightResult { gen_id, result });
        });
        true
    }

    fn process_next_queued_tool(&mut self) {
        while let Some(tc) = self.pending_tool_queue.pop_front() {
            if self.agent_mode == AgentMode::Plan
                && (self.extensions.resolve_native_mcp_tool(&tc.name).is_some()
                    || !matches!(classify_tool(&tc.name), ToolKind::ReadOnly))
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
                    self.status_notice =
                        format!("Menjalankan tool MCP '{server_id}.{orig_tool}' (YOLO)...");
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
                    if batch.len() == 1 {
                        let single = batch.remove(0);
                        self.active_tool_calls
                            .push((single.id.clone(), single.name.clone()));
                        self.readonly_tool_running = Some(single.name.clone());
                        self.status_notice = format!("▸ Menjalankan {}...", single.name);
                        let mut policy = self.runner.policy.clone();
                        let mut snapshots = self.runner.last_snapshots.clone();
                        tokio::task::spawn_blocking(move || {
                            let output = exec_readonly_tool_sync(
                                &mut policy,
                                &mut snapshots,
                                &single.name,
                                &single.arguments,
                            );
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
                                let mut p = base_policy.clone();
                                let mut s = base_snapshots.clone();
                                handles.push(tokio::task::spawn_blocking(move || {
                                    let output = exec_readonly_tool_sync(
                                        &mut p,
                                        &mut s,
                                        &item.name,
                                        &item.arguments,
                                    );
                                    (item.id, item.name, output, p.granted_paths(), s)
                                }));
                            }
                            let mut items = Vec::with_capacity(handles.len());
                            let mut granted_paths = Vec::new();
                            let mut merged_snaps = base_snapshots;
                            for h in handles {
                                if let Ok((id, name, output, grants, snaps)) = h.await {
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
                                match action.apply(&mut self.runner.policy) {
                                    Ok((msg, undo)) => {
                                        self.push_undo_batch(vec![undo]);
                                        self.refresh_workspace_files();
                                        self.status_notice = format!("Auto-edit diterapkan: {rel}");
                                        self.runner.history.push(
                                            crate::provider::Message::tool_result(
                                                tc.id, tc.name, msg,
                                            ),
                                        );
                                    }
                                    Err(err) => {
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
                                self.tool_approval_scroll = 0;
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
                    let cmd = tc
                        .arguments
                        .get("command")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let timeout_secs = tc.arguments.get("timeout_secs").and_then(|v| v.as_u64());
                    if cmd.is_empty() {
                        self.runner
                            .history
                            .push(crate::provider::Message::tool_result(
                                tc.id,
                                tc.name,
                                "Error: argumen 'command' wajib diisi.",
                            ));
                    } else if let CommandSafetyVerdict::Block(reason) = assess_shell_command(&cmd) {
                        self.status_notice = format!("Perintah shell diblokir: {reason}");
                        self.runner.history.push(crate::provider::Message::tool_result(
                            tc.id,
                            tc.name,
                            format!("Error: perintah diblokir oleh kebijakan keamanan shell ({reason})."),
                        ));
                    } else if self.auto_approve_all {
                        self.active_tool_calls
                            .push((tc.id.clone(), "run_command".to_string()));
                        self.shell_call_running = true;
                        self.status_notice = format!("Menjalankan shell (YOLO): {cmd}");
                        let root = self.runner.policy.root().to_path_buf();
                        let tx = self.shell_call_tx.clone();
                        let session_gen = self.session_gen;
                        let tool_call_id = tc.id;
                        let args = tc.arguments;
                        tokio::spawn(async move {
                            let output = exec_run_command(&root, &args).await;
                            let _ = tx.send(ShellCallResult {
                                gen_id: session_gen,
                                tool_call_id,
                                output,
                            });
                        });
                        return;
                    } else {
                        self.status_notice =
                            "Perlu persetujuan menjalankan perintah shell ([y] jalankan, [n] tolak)"
                                .into();
                        self.tool_approval_scroll = 0;
                        self.pending_tool_approval = Some(PendingToolApproval::Shell {
                            tool_call_id: tc.id,
                            command: cmd,
                            timeout_secs,
                        });
                        return;
                    }
                }
                ToolKind::Unknown => {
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

        // Queue drained: continue agent loop or prompt user to continue at step limit.
        let step_limit = if self.auto_approve_all {
            MAX_YOLO_STEPS
        } else {
            MAX_AGENT_STEPS
        };
        if self.agent_step_count < step_limit {
            self.agent_step_count += 1;
            self.dispatch_agent_step();
        } else {
            let _ = self.store.save_session(&self.runner, self.session_id);
            self.pending_continue_steps = true;
            self.status_notice = format!(
                "Batas {step_limit} langkah tool tercapai — tekan [y] lanjut {step_limit} langkah lagi atau [n] berhenti."
            );
        }
    }

    fn poll_async(&mut self) -> bool {
        let mut changed = false;
        // Drain incremental streaming chunks immediately for real-time token rendering.
        while let Ok(delta) = self.delta_rx.try_recv() {
            if self.in_flight.is_some() {
                self.streaming_text.push_str(&delta);
                changed = true;
            }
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
                }
                Err(err) => {
                    self.status_notice = format!("Sinkronisasi web gagal: {err}");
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
            self.auto_scroll = true;
            self.process_next_queued_tool();
        }

        while let Ok(sh_res) = self.shell_call_rx.try_recv() {
            changed = true;
            if sh_res.gen_id != self.session_gen {
                continue;
            }
            self.shell_call_running = false;
            self.active_tool_calls
                .retain(|(id, _)| id != &sh_res.tool_call_id);
            self.runner
                .history
                .push(crate::provider::Message::tool_result(
                    sh_res.tool_call_id,
                    "run_command",
                    sh_res.output,
                ));
            self.auto_scroll = true;
            self.process_next_queued_tool();
        }

        while let Ok(call_res) = self.mcp_call_rx.try_recv() {
            changed = true;
            if call_res.gen_id != self.session_gen {
                continue;
            }
            self.mcp_call_running = false;
            if let Some((tc_id, tc_name)) = call_res.native_tool_call {
                self.active_tool_calls.retain(|(id, _)| id != &tc_id);
                let content = match call_res.result {
                    Ok(output) => {
                        self.status_notice =
                            format!("▸ {}.{} selesai", call_res.server_id, call_res.tool_name);
                        output.chars().take(6000).collect()
                    }
                    Err(err) => {
                        self.status_notice = format!(
                            "Tool MCP '{}.{}' gagal: {err}",
                            call_res.server_id, call_res.tool_name
                        );
                        format!("Error: {err}")
                    }
                };
                self.runner
                    .history
                    .push(crate::provider::Message::tool_result(
                        tc_id, tc_name, content,
                    ));
                self.auto_scroll = true;
                self.process_next_queued_tool();
                continue;
            }
            match call_res.result {
                Ok(output) => {
                    let snippet: String = output.chars().take(6000).collect();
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
                    self.auto_scroll = true;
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
                    self.runner.last_snapshots =
                        self.runner.policy.read_all_granted().unwrap_or_default();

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
                                    self.status_notice = format!(
                                        "Menjalankan tool MCP '{}.{}' (YOLO)...",
                                        req.server_id, req.tool_name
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
                                    self.pending_mcp_call = Some((srv, req));
                                    self.status_notice =
                                        "Model meminta eksekusi tool MCP — tekan [y] untuk setuju atau [n] tolak."
                                            .into();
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
                    self.try_dequeue_next_prompt();
                }
                Err(err) => {
                    self.queued_prompts.clear();
                    self.status_notice = format!("Dihentikan: {err}");
                }
            }
        }
        changed
    }

    fn show_doctor_report(&mut self) {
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
            "Doctor: provider={provider} ({base_url}) | auth={auth_status} | model={} | effort={} | profil: {effort_info} | ekstensi: mcp={mcp_cnt} plugin={plug_cnt} skill={skill_cnt} oauth={oauth_cnt} | riwayat={est_chars}/{max_chars} chars | undo_stack={} | state.db bebas secret",
            self.runner.active_model,
            self.active_effort_label(),
            self.undo_stack.len()
        );
    }

    fn submit_input(&mut self) {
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
                    "Belum login ke Dalang Web. Jalankan `dalang --login-web --web-token <TOKEN>` di terminal."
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
                let root = self.runner.policy.root().to_path_buf();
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
                        self.refresh_workspace_files();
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
            self.show_callout = true;
            self.callout_text =
                "Pintasan: F2 /files · F3 /review · F4 /budget · F5 /provider · F6 /models · F7 /market · F8 /plugins · F9 /skills · F10 /sessions · /undo · /compact · /doctor · Shift+Enter baris baru"
                    .into();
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

        self.start_user_task(raw);
    }

    fn drain_pending_tool_queue_cancelled(&mut self) {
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

    fn cancel_discovery_in_flight(&mut self) {
        if let Some(handle) = self.discovery_in_flight.take() {
            handle.cancel();
            self.discovery_gen = self.discovery_gen.wrapping_add(1);
        }
    }

    fn cancel_oauth_in_flight(&mut self) {
        if let Some(handle) = self.oauth_in_flight.take() {
            handle.cancel();
            self.oauth_gen = self.oauth_gen.wrapping_add(1);
            self.ext_view.loading_label = None;
        }
    }

    fn handle_paste(&mut self, text: &str) {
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
        let byte_idx = char_to_byte_idx(&self.input, self.input_cursor);
        self.input.insert_str(byte_idx, &normalized);
        self.input_cursor += normalized.chars().count();
        self.auto_scroll = true;
    }

    fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
            if let Some((handle, _)) = self.in_flight.take() {
                handle.cancel();
                self.in_flight_gen = self.in_flight_gen.wrapping_add(1);
                self.streaming_text.clear();
                self.pending_tool_queue.clear();
                self.active_tool_calls.clear();
                self.queued_prompts.clear();
                self.pending_tool_approval = None;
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
            {
                self.shell_call_running = false;
                self.readonly_tool_running = None;
                self.mcp_call_running = false;
                self.session_gen = self.session_gen.wrapping_add(1);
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
                    command,
                    timeout_secs,
                } => match code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => {
                        self.active_tool_calls
                            .push((tool_call_id.clone(), "run_command".to_string()));
                        self.shell_call_running = true;
                        self.status_notice = format!("Menjalankan: {command}");
                        let root = self.runner.policy.root().to_path_buf();
                        let tx = self.shell_call_tx.clone();
                        let session_gen = self.session_gen;
                        let mut args = serde_json::json!({"command": command});
                        if let Some(secs) = timeout_secs {
                            args["timeout_secs"] = serde_json::json!(secs);
                        }
                        tokio::spawn(async move {
                            let output = exec_run_command(&root, &args).await;
                            let _ = tx.send(ShellCallResult {
                                gen_id: session_gen,
                                tool_call_id,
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
                                "run_command",
                                "Ditolak oleh pengguna.",
                            ));
                        self.process_next_queued_tool();
                    }
                    _ => {
                        self.tool_approval_scroll = 0;
                        self.pending_tool_approval = Some(PendingToolApproval::Shell {
                            tool_call_id,
                            command,
                            timeout_secs,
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

        match code {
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
                self.provider_wizard = ProviderWizardState::open_form(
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
                ProviderAction::SelectModel { model, effort } => {
                    self.apply_selected_model(model, effort);
                }
            }
            return;
        }

        if code == KeyCode::Esc {
            if let Some((handle, _)) = self.in_flight.take() {
                handle.cancel();
                self.in_flight_gen = self.in_flight_gen.wrapping_add(1);
                self.streaming_text.clear();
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
                self.status_notice = "Permintaan dibatalkan oleh pengguna".into();
            } else if self.view != ActiveView::Chat {
                self.view = ActiveView::Chat;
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
                            self.input = (*cmd).to_string();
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
                    KeyCode::PageUp => {
                        self.auto_scroll = false;
                        self.scroll = self.scroll.saturating_sub(5);
                    }
                    KeyCode::PageDown => {
                        self.scroll = self.scroll.saturating_add(5);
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
            ActiveView::Provider | ActiveView::Extensions => {}
        }
    }
}

fn cached_markdown_lines(
    cache: &mut HashMap<u64, (String, Vec<Line<'static>>)>,
    text: &str,
) -> Vec<Line<'static>> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let key = hasher.finish();
    if let Some((cached_text, hit)) = cache.get(&key) {
        if cached_text == text {
            return hit.clone();
        }
    }
    let rendered = render_markdown_lines(text);
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(key, (text.to_string(), rendered.clone()));
    rendered
}

fn render_ui(frame: &mut Frame, state: &mut AppState) {
    let slash_matches = if state.view == ActiveView::Chat
        && state.pending_switch.is_none()
        && state.pending_mcp_call.is_none()
        && state.pending_tool_approval.is_none()
        && !state.pending_continue_steps
    {
        state.matching_slash_commands()
    } else {
        Vec::new()
    };
    let popup_height = if slash_matches.is_empty() {
        0
    } else {
        (slash_matches.len() as u16).min(9) + 2
    };
    let input_line_count = state.input.split('\n').count().clamp(1, 4) as u16;
    let input_box_height = input_line_count + 2;

    let granted_count = state.runner.policy.granted_paths().len();
    let effort_label = state.active_effort_label();
    let est_chars = state.runner.history.estimated_chars();
    let max_chars = state
        .registry
        .find_model(&state.runner.active_model)
        .map(|m| m.max_context_chars())
        .unwrap_or(120_000)
        .max(1);
    let ctx_pct = est_chars.saturating_mul(100) / max_chars;
    let ctx_color = if ctx_pct >= 80 {
        Color::Red
    } else if ctx_pct >= 55 {
        FLAME_GOLD
    } else {
        Color::Green
    };

    let is_welcome = state.view == ActiveView::Chat
        && state.runner.history.is_empty()
        && state.in_flight.is_none()
        && state.streaming_text.is_empty()
        && !state.show_callout;
    let header_height = if is_welcome { 9 } else { 2 };

    let root_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_height), // Welcome logo or compact 2-row status header
            Constraint::Min(5),                // Main pane
            Constraint::Length(popup_height),  // Optional slash-command popup
            Constraint::Length(1),             // Pinned 1-row live activity bar
            Constraint::Length(input_box_height), // Multiline prompt input `> `
            Constraint::Length(1),             // Split footer bar
        ])
        .split(frame.area());

    let mut model_spans = vec![
        Span::styled(
            state.runner.active_model.as_id(),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  ·  effort: {effort_label}"),
            Style::default().fg(FLAME_GOLD),
        ),
        Span::styled(
            format!("  ·  {} file workspace", state.workspace_file_count),
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            format!("  ·  ctx:{ctx_pct}%"),
            Style::default().fg(ctx_color),
        ),
    ];
    if granted_count > 0 {
        model_spans.push(Span::styled(
            format!("  ·  {granted_count} pinned"),
            Style::default().fg(SLATE_BASE),
        ));
    }
    match state.agent_mode {
        AgentMode::Build => {
            model_spans.push(Span::styled(
                "  ·  [BUILD]",
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        AgentMode::Plan => {
            model_spans.push(Span::styled(
                "  ·  [PLAN · READ-ONLY]",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    }
    if state.auto_approve_all {
        model_spans.push(Span::styled(
            "  ·  YOLO",
            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
        ));
    } else if state.auto_approve_edits {
        model_spans.push(Span::styled(
            "  ·  auto-edit",
            Style::default().fg(Color::Green),
        ));
    }

    if is_welcome {
        // Header: Gunungan Wayang pixel-art logo (from logo.jpeg) on left, metadata on right
        let header_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(22), Constraint::Min(30)])
            .split(root_layout[0]);

        frame.render_widget(Paragraph::new(gunungan_logo_lines()), header_cols[0]);

        let meta_lines = vec![
            Line::from(""),
            Line::from(vec![
                Span::styled(
                    "Dalang CLI ",
                    Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                ),
                Span::styled(env!("CARGO_PKG_VERSION"), Style::default().fg(FLAME_GOLD)),
            ]),
            Line::from(Span::styled(
                "Satu Dalang, semua model",
                Style::default().fg(SLATE_LIGHT),
            )),
            Line::from(model_spans),
            Line::from(Span::styled(
                display_root(state.runner.policy.root()),
                Style::default().fg(SLATE_BASE),
            )),
            Line::from(Span::styled(
                format!(
                    "Biaya: {} / {}",
                    state.budget_view.spent_label, state.budget_view.budget_label
                ),
                Style::default().fg(if state.budget_view.warning_banner.is_some() {
                    Color::Red
                } else {
                    SLATE_BASE
                }),
            )),
        ];
        frame.render_widget(Paragraph::new(meta_lines), header_cols[1]);
    } else {
        let mut row1 = vec![
            Span::styled(
                " ◆ Dalang ",
                Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                concat!(env!("CARGO_PKG_VERSION"), "  ·  "),
                Style::default().fg(FLAME_GOLD),
            ),
        ];
        row1.extend(model_spans);
        let row2 = Line::from(vec![
            Span::styled(
                format!("   {}  ·  ", display_root(state.runner.policy.root())),
                Style::default().fg(SLATE_BASE),
            ),
            Span::styled(
                format!(
                    "Biaya: {} / {}",
                    state.budget_view.spent_label, state.budget_view.budget_label
                ),
                Style::default().fg(if state.budget_view.warning_banner.is_some() {
                    Color::Red
                } else {
                    SLATE_LIGHT
                }),
            ),
        ]);
        frame.render_widget(Paragraph::new(vec![Line::from(row1), row2]), root_layout[0]);
    }

    // Main content (priority: Tool approval modal > MCP approval modal > model switch modal > active view)
    if let Some(pending) = &state.pending_tool_approval {
        match pending {
            PendingToolApproval::Write(action) => {
                let mut modal_lines = vec![Line::from(Span::styled(
                    format!(
                        "File: {} ({})",
                        action.proposal.relative_path,
                        if action.proposal.is_new_file {
                            "FILE BARU"
                        } else {
                            "EDIT"
                        }
                    ),
                    Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                ))];
                if let Some(reason) = &action.proposal.rationale {
                    modal_lines.push(Line::from(Span::styled(
                        format!("Alasan: {reason}"),
                        Style::default().fg(SLATE_LIGHT),
                    )));
                }
                modal_lines.push(Line::from(""));
                for dline in action.proposal.unified_diff.lines() {
                    let style = if dline.starts_with('+') && !dline.starts_with("+++") {
                        Style::default().fg(Color::Green)
                    } else if dline.starts_with('-') && !dline.starts_with("---") {
                        Style::default().fg(Color::Red)
                    } else if dline.starts_with("@@") {
                        Style::default().fg(Color::Cyan)
                    } else {
                        Style::default().fg(SLATE_LIGHT)
                    };
                    modal_lines.push(Line::from(Span::styled(dline.to_string(), style)));
                }
                modal_lines.push(Line::from(""));
                modal_lines.push(Line::from(Span::styled(
                    "[y] Terapkan   [a] Auto-edit sesi ini   [n/Esc] Tolak   [↑/↓/PgUp/PgDn] Scroll",
                    Style::default()
                        .fg(FLAME_GOLD)
                        .add_modifier(Modifier::BOLD),
                )));
                let modal = Paragraph::new(modal_lines)
                    .wrap(Wrap { trim: false })
                    .scroll((state.tool_approval_scroll, 0))
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(TERRACOTTA))
                            .title("Persetujuan Perubahan File (Diff)"),
                    );
                frame.render_widget(modal, root_layout[1]);
            }
            PendingToolApproval::Shell { command, .. } => {
                let risk_badge = match assess_shell_command(command) {
                    CommandSafetyVerdict::Block(reason) => {
                        format!("\n  [DIBLOKIR] : {reason}")
                    }
                    CommandSafetyVerdict::Warn(reason) => {
                        format!("\n  [PERINGATAN]: {reason}")
                    }
                    CommandSafetyVerdict::Allow => String::new(),
                };
                let modal = Paragraph::new(format!(
                    "Model meminta menjalankan perintah shell:\n\n  Root     : {}\n  Perintah : {}{}\n\nTekan [y] untuk menjalankan, atau [n] / [Esc] untuk menolak.",
                    display_root(state.runner.policy.root()),
                    command,
                    risk_badge
                ))
                .style(Style::default().fg(FLAME_GOLD))
                .wrap(Wrap { trim: false })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(TERRACOTTA))
                        .title("Persetujuan Perintah Shell"),
                );
                frame.render_widget(modal, root_layout[1]);
            }
        }
    } else if let Some((srv, req)) = &state.pending_mcp_call {
        let pretty_args =
            serde_json::to_string_pretty(&req.arguments).unwrap_or_else(|_| "{}".into());
        let modal = Paragraph::new(format!(
            "Model meminta eksekusi tool MCP:\n\n  Server   : {} ({})\n  Tool     : {}\n  Argumen  :\n{}\n\nTekan [y] untuk mengizinkan eksekusi, atau [n] / [Esc] untuk menolak.",
            srv.name, srv.id, req.tool_name, pretty_args
        ))
        .style(Style::default().fg(FLAME_GOLD))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(TERRACOTTA))
                .title("Persetujuan Eksekusi Tool MCP"),
        );
        frame.render_widget(modal, root_layout[1]);
    } else if let Some((conf, _)) = &state.pending_switch {
        let modal = Paragraph::new(format!(
            "{}\n\nTekan [y] untuk mengonfirmasi dan melanjutkan, atau [n] / [Esc] untuk membatalkan.",
            conf.warning_text()
        ))
        .style(Style::default().fg(FLAME_GOLD))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(TERRACOTTA))
                .title("Konfirmasi Perpindahan Model"),
        );
        frame.render_widget(modal, root_layout[1]);
    } else if state.pending_continue_steps {
        let step_limit = if state.auto_approve_all {
            MAX_YOLO_STEPS
        } else {
            MAX_AGENT_STEPS
        };
        let modal = Paragraph::new(format!(
            "Agent telah menyelesaikan {step_limit} langkah tool berturut-turut.\n\nTekan [y] untuk melanjutkan {step_limit} langkah lagi, atau [n] / [Esc] untuk berhenti."
        ))
        .style(Style::default().fg(FLAME_GOLD))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(TERRACOTTA))
                .title("Batas Langkah Agent"),
        );
        frame.render_widget(modal, root_layout[1]);
    } else {
        match state.view {
            ActiveView::Chat => {
                let mut lines: Vec<Line> = Vec::new();
                if let Some(banner) = &state.budget_view.warning_banner {
                    lines.push(Line::from(vec![
                        Span::styled("▎ ", Style::default().fg(Color::Red)),
                        Span::styled(
                            banner.clone(),
                            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                    lines.push(Line::from(""));
                }
                if state.show_callout {
                    lines.push(Line::from(vec![
                        Span::styled("▎ ", Style::default().fg(TERRACOTTA)),
                        Span::styled(
                            "Dalang siap digunakan",
                            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                    lines.push(Line::from(vec![
                        Span::styled("▎ ", Style::default().fg(TERRACOTTA)),
                        Span::styled(state.callout_text.clone(), Style::default().fg(SLATE_LIGHT)),
                    ]));
                    lines.push(Line::from(vec![
                        Span::styled("▎ ", Style::default().fg(TERRACOTTA)),
                        Span::styled("esc to dismiss", Style::default().fg(SLATE_BASE)),
                    ]));
                    lines.push(Line::from(""));
                }
                for msg in state.runner.history.messages() {
                    if msg.role == Role::Tool {
                        let tname = msg.tool_name.as_deref().unwrap_or("tool");
                        let is_err = msg.text.trim_start().starts_with("Error:");
                        let (icon, icon_color) = if is_err {
                            ("✗", Color::Red)
                        } else {
                            ("✓", Color::Green)
                        };
                        let total_lines = msg.text.lines().count();
                        let first_line: String = msg
                            .text
                            .lines()
                            .next()
                            .unwrap_or("selesai")
                            .chars()
                            .take(86)
                            .collect();
                        let suffix = if total_lines > 1 {
                            format!(" (+{} baris)", total_lines - 1)
                        } else {
                            String::new()
                        };
                        lines.push(Line::from(vec![
                            Span::styled(format!("  {icon} "), Style::default().fg(icon_color)),
                            Span::styled(tname.to_string(), Style::default().fg(Color::Cyan)),
                            Span::styled(
                                format!(" — {first_line}{suffix}"),
                                Style::default().fg(SLATE_BASE),
                            ),
                        ]));
                        continue;
                    }
                    if msg.role == Role::Assistant && !msg.tool_calls.is_empty() {
                        if !msg.text.trim().is_empty() {
                            let label = msg.model_ref.as_deref().unwrap_or("Dalang");
                            lines.push(Line::from(Span::styled(
                                format!("● {label}"),
                                Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                            )));
                            lines.extend(cached_markdown_lines(&mut state.md_cache, &msg.text));
                        }
                        for tc in &msg.tool_calls {
                            lines.push(Line::from(vec![
                                Span::styled("  ▸ ", Style::default().fg(TERRACOTTA)),
                                Span::styled(
                                    format_tool_call_summary(tc),
                                    Style::default().fg(SLATE_LIGHT),
                                ),
                            ]));
                        }
                        if !msg.text.trim().is_empty() {
                            lines.push(Line::from(""));
                        }
                        continue;
                    }
                    let (label, color) = match msg.role {
                        Role::User => ("Kamu", TERRACOTTA),
                        Role::Assistant => {
                            (msg.model_ref.as_deref().unwrap_or("Dalang"), FLAME_GOLD)
                        }
                        Role::System => ("Sistem", SLATE_BASE),
                        Role::Tool => ("Tool", Color::Cyan),
                    };
                    lines.push(Line::from(Span::styled(
                        format!("● {label}"),
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    )));
                    if msg.role == Role::Assistant {
                        lines.extend(cached_markdown_lines(&mut state.md_cache, &msg.text));
                    } else {
                        for l in msg.text.lines() {
                            lines.push(Line::from(format!("  {l}")));
                        }
                    }
                    lines.push(Line::from(""));
                }

                if state.shell_call_running {
                    let spin = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
                    lines.push(Line::from(Span::styled(
                        format!("{spin} Menjalankan perintah shell..."),
                        Style::default().fg(FLAME_GOLD),
                    )));
                } else if let Some(ref tool_name) = state.readonly_tool_running {
                    let spin = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
                    lines.push(Line::from(Span::styled(
                        format!("{spin} Menjalankan tool {tool_name}..."),
                        Style::default().fg(Color::Cyan),
                    )));
                } else if state.mcp_call_running {
                    let spin = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
                    lines.push(Line::from(Span::styled(
                        format!("{spin} Menjalankan tool MCP..."),
                        Style::default().fg(FLAME_GOLD),
                    )));
                } else if let Some((_, started)) = &state.in_flight {
                    let frame_char = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
                    let secs = started.elapsed().as_secs_f32();
                    if !state.streaming_text.is_empty() {
                        lines.push(Line::from(Span::styled(
                            format!("● {} {frame_char} ({secs:.1}s)", state.runner.active_model),
                            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD),
                        )));
                        lines.extend(render_markdown_lines(&state.streaming_text));
                        lines.push(Line::from(Span::styled(
                            "  ▍",
                            Style::default().fg(TERRACOTTA),
                        )));
                    } else {
                        lines.push(Line::from(Span::styled(
                            format!(
                                "{frame_char} Mengirim ke {} ({effort_label}, {secs:.1}s · Esc untuk batal)",
                                state.runner.active_model
                            ),
                            Style::default().fg(FLAME_GOLD),
                        )));
                    }
                }

                let chat = Paragraph::new(lines).wrap(Wrap { trim: false });
                let content_rows =
                    u16::try_from(chat.line_count(root_layout[1].width)).unwrap_or(u16::MAX);
                let max_scroll = content_rows.saturating_sub(root_layout[1].height);
                if state.auto_scroll {
                    state.scroll = max_scroll;
                } else if state.scroll >= max_scroll {
                    state.scroll = max_scroll;
                    state.auto_scroll = true;
                }

                frame.render_widget(chat.scroll((state.scroll, 0)), root_layout[1]);
            }
            ActiveView::Files => {
                let fallback = PayloadPreview {
                    project_root: display_root(state.runner.policy.root()),
                    target_model: state.runner.active_model.as_id(),
                    files: vec![],
                    total_bytes: 0,
                };
                let preview = state.cached_payload_preview.as_ref().unwrap_or(&fallback);
                render_context_panel(
                    frame,
                    root_layout[1],
                    &state.picker,
                    &state.runner.policy,
                    preview,
                );
            }
            ActiveView::Review => {
                if let Some(panel) = &state.review {
                    render_review_panel(frame, root_layout[1], panel);
                } else {
                    let empty = Paragraph::new(
                        "Belum ada usulan diff pada sesi ini. Tekan Esc untuk kembali.",
                    )
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .title("Tinjauan Diff"),
                    );
                    frame.render_widget(empty, root_layout[1]);
                }
            }
            ActiveView::Budget => {
                render_budget_panel(frame, root_layout[1], &state.budget_view);
            }
            ActiveView::Provider => {
                render_provider_panel(
                    frame,
                    root_layout[1],
                    &state.provider_wizard,
                    &state.registry,
                    state.tick,
                );
            }
            ActiveView::Extensions => {
                render_extensions_panel(
                    frame,
                    root_layout[1],
                    &state.ext_view,
                    &state.extensions,
                    state.tick,
                );
            }
            ActiveView::Sessions => {
                let items: Vec<ListItem> = state
                    .sessions_list
                    .iter()
                    .enumerate()
                    .map(|(idx, s)| {
                        let active_mark = if state.session_id == Some(s.id) {
                            " [AKTIF]"
                        } else {
                            ""
                        };
                        let prefix = if idx == state.sessions_cursor {
                            "▸ "
                        } else {
                            "  "
                        };
                        let style = if idx == state.sessions_cursor {
                            Style::default().fg(FLAME_GOLD).add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::White)
                        };
                        ListItem::new(Line::from(vec![
                            Span::styled(format!("{prefix}#{:<3}", s.id), style),
                            Span::styled(
                                format!(
                                    " {} ({} pesan){} — ",
                                    s.updated_at, s.message_count, active_mark
                                ),
                                Style::default().fg(SLATE_BASE),
                            ),
                            Span::styled(s.preview.clone(), style),
                        ]))
                    })
                    .collect();
                let list = if items.is_empty() {
                    List::new(vec![ListItem::new(
                        "  Belum ada sesi tersimpan untuk proyek ini.",
                    )])
                } else {
                    List::new(items)
                };
                let mut list_state = ListState::default();
                if !state.sessions_list.is_empty() {
                    list_state.select(Some(
                        state.sessions_cursor.min(state.sessions_list.len() - 1),
                    ));
                }
                frame.render_stateful_widget(
                    list.block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(TERRACOTTA))
                            .title("Riwayat Sesi Proyek (Enter muat · Ctrl+D hapus · Esc kembali)"),
                    ),
                    root_layout[1],
                    &mut list_state,
                );
            }
        }
    }

    // Slash-command autocomplete popup
    if !slash_matches.is_empty() {
        let popup_lines: Vec<Line> = slash_matches
            .iter()
            .take(9)
            .map(|(cmd, desc)| {
                Line::from(vec![
                    Span::styled(
                        format!("  {:<11}", cmd.trim()),
                        Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(*desc, Style::default().fg(SLATE_LIGHT)),
                ])
            })
            .collect();
        let popup = Paragraph::new(popup_lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(SLATE_BASE))
                .title("Perintah (Tab lengkapi · Enter jalankan)"),
        );
        frame.render_widget(popup, root_layout[2]);
    }

    // Pinned 1-row live activity bar directly above the input box
    let spin = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
    let max_steps = if state.auto_approve_all {
        MAX_YOLO_STEPS
    } else {
        MAX_AGENT_STEPS
    };
    let step_badge = if state.agent_step_count > 0 {
        format!(" · langkah {}/{max_steps}", state.agent_step_count + 1)
    } else {
        String::new()
    };
    let queue_badge = if state.queued_prompts.is_empty() {
        String::new()
    } else {
        format!(" · {} antrean", state.queued_prompts.len())
    };
    let activity_line = if state.shell_call_running {
        Line::from(Span::styled(
            format!(" {spin} Menjalankan perintah shell...{step_badge}{queue_badge}"),
            Style::default().fg(FLAME_GOLD),
        ))
    } else if let Some(ref tool_name) = state.readonly_tool_running {
        Line::from(Span::styled(
            format!(" {spin} Menjalankan {tool_name}...{step_badge}{queue_badge}"),
            Style::default().fg(Color::Cyan),
        ))
    } else if state.mcp_call_running {
        Line::from(Span::styled(
            format!(" {spin} Menjalankan tool MCP...{step_badge}{queue_badge}"),
            Style::default().fg(FLAME_GOLD),
        ))
    } else if let Some((_, started)) = &state.in_flight {
        let secs = started.elapsed().as_secs_f32();
        if !state.streaming_text.is_empty() {
            Line::from(Span::styled(
                format!(
                    " {spin} Menulis respons ({secs:.1}s){step_badge}{queue_badge} · Anda masih bisa mengetik untuk antre · Esc batal"
                ),
                Style::default().fg(FLAME_GOLD),
            ))
        } else {
            Line::from(Span::styled(
                format!(
                    " {spin} Mengirim ke {} ({effort_label}, {secs:.1}s){step_badge}{queue_badge} · Esc untuk batal",
                    state.runner.active_model
                ),
                Style::default().fg(FLAME_GOLD),
            ))
        }
    } else if let Some(ref label) = state.ext_view.loading_label {
        Line::from(Span::styled(
            format!(" {spin} {label}"),
            Style::default().fg(Color::Cyan),
        ))
    } else if !state.queued_prompts.is_empty() {
        Line::from(Span::styled(
            format!(
                " {} prompt dalam antrean menunggu...",
                state.queued_prompts.len()
            ),
            Style::default().fg(FLAME_GOLD),
        ))
    } else {
        Line::from(vec![
            Span::styled(
                " Enter kirim · Alt+Enter baris baru · ↑/↓ riwayat · @file · Esc batal  ·  konteks ",
                Style::default().fg(SLATE_BASE),
            ),
            Span::styled(format!("{ctx_pct}%"), Style::default().fg(ctx_color)),
        ])
    };
    frame.render_widget(Paragraph::new(activity_line), root_layout[3]);

    // Multiline cursor-editable input box `> `
    let input_lines: Vec<Line> = state
        .input
        .split('\n')
        .enumerate()
        .map(|(i, l)| {
            let prefix = if i == 0 { "> " } else { "· " };
            Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default().fg(TERRACOTTA).add_modifier(Modifier::BOLD),
                ),
                Span::raw(l.to_string()),
            ])
        })
        .collect();
    let before_byte = char_to_byte_idx(&state.input, state.input_cursor);
    let before = &state.input[..before_byte];
    let row_offset = before.matches('\n').count() as u16;
    let input_scroll_y = row_offset.saturating_sub(input_line_count.saturating_sub(1));
    let input_box = Paragraph::new(input_lines)
        .scroll((input_scroll_y, 0))
        .block(
            Block::default()
                .borders(Borders::TOP | Borders::BOTTOM)
                .border_style(Style::default().fg(TERRACOTTA)),
        );
    frame.render_widget(input_box, root_layout[4]);

    if state.view == ActiveView::Chat
        && state.pending_switch.is_none()
        && state.pending_mcp_call.is_none()
        && state.pending_tool_approval.is_none()
        && !state.pending_continue_steps
    {
        let col_offset = before
            .rsplit('\n')
            .next()
            .map(|s| s.chars().count())
            .unwrap_or(0) as u16;
        let cursor_x = root_layout[4]
            .x
            .saturating_add(2)
            .saturating_add(col_offset);
        let cursor_y = root_layout[4]
            .y
            .saturating_add(1)
            .saturating_add(row_offset.saturating_sub(input_scroll_y));
        let area = frame.area();
        if cursor_x < root_layout[4].x.saturating_add(root_layout[4].width)
            && cursor_y < root_layout[4].y.saturating_add(root_layout[4].height)
            && cursor_x < area.width
            && cursor_y < area.height
        {
            frame.set_cursor_position((cursor_x, cursor_y));
        }
    }

    // Split footer bar
    let footer_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(root_layout[5]);

    let (mcp_cnt, plug_cnt, skill_cnt) = state.extensions.active_counts();
    let left_text = if state.status_notice.is_empty() {
        " ? help · /provider · /market · /sessions · /undo".to_string()
    } else {
        format!(" {}", state.status_notice)
    };
    let auto_badge = if state.auto_approve_all {
        " · YOLO"
    } else if state.auto_approve_edits {
        " · AUTO"
    } else {
        ""
    };
    let right_text = format!(
        "{} · {} · {} · {}f{auto_badge} · mcp:{}/p:{}/s:{} ",
        state.runner.active_model.provider,
        state.runner.active_model.model,
        effort_label,
        granted_count,
        mcp_cnt,
        plug_cnt,
        skill_cnt
    );

    frame.render_widget(
        Paragraph::new(Span::styled(left_text, Style::default().fg(SLATE_BASE))),
        footer_cols[0],
    );
    frame.render_widget(
        Paragraph::new(Span::styled(right_text, Style::default().fg(SLATE_LIGHT)))
            .alignment(ratatui::layout::Alignment::Right),
        footer_cols[1],
    );
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            DisableBracketedPaste,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
    }
}

fn apply_terminal_event(state: &mut AppState, ev: Event) -> bool {
    match ev {
        Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
            state.handle_key(key.code, key.modifiers);
            true
        }
        Event::Paste(text) => {
            state.handle_paste(&text);
            true
        }
        Event::Resize(_, _) => true,
        _ => false,
    }
}

/// Runs the interactive full-screen TUI event loop (launched when `dalang` is invoked without a task).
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
            DisableBracketedPaste,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        prev_hook(info);
    }));

    enable_raw_mode()?;
    let _guard = TerminalGuard;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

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
        .name("dalang-tui-input".into())
        .spawn(move || {
            while let Ok(ev) = event::read() {
                if ev_tx.send(ev).is_err() {
                    break;
                }
            }
        })
        .map_err(io::Error::other)?;

    let mut needs_redraw = true;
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

#[cfg(test)]
mod tests {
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
    fn tui_ctrl_c_drains_pending_tool_queue_and_cancels_oauth_without_quitting() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = make_test_app_state(dir.path(), false);

        state.oauth_in_flight = Some(cancel_pair().0);
        state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(state.oauth_in_flight.is_none());
        assert!(!state.should_quit);

        state.pending_tool_approval = Some(PendingToolApproval::Shell {
            tool_call_id: "tc1".into(),
            command: "echo hi".into(),
            timeout_secs: None,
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

            // 3. Provider view: F5, paste Base URL + API key, render, Esc
            apply_terminal_event(&mut state, key(KeyCode::F(5), KeyModifiers::NONE));
            assert_eq!(state.view, ActiveView::Provider);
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
                        crate::change::proposal::ProposalError::MissingSnapshot(format!(
                            ".env.{i}"
                        )),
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
}
