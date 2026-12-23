use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind,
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
use crate::session::subagent::{
    parse_delegate_task_args, run_readonly_subagent, SubagentPhase, SubagentProgress,
    SubagentProgressFn,
};
use crate::session::switch::{apply_model_switch, prepare_model_switch, SwitchConfirmation};
use crate::tools::{
    assess_shell_command, build_agent_system_prompt_with_files, builtin_tool_definitions,
    builtin_tool_definitions_for_mode, classify_tool, exec_readonly_tool, exec_shell_tool,
    prepare_edit_file, prepare_write_file, resolve_at_file_mentions, AgentMode,
    CommandSafetyVerdict, PendingWriteAction, ToolKind,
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
use crate::ui::mcp_inspect::McpUsageStat;
use crate::ui::monitor::{
    render_monitor_panel, AgentState, EventLevel, MonitorState, MonitorSummary, WorkerStatus,
};
use crate::ui::provider::{
    render_provider_panel, ProviderAction, ProviderWizardStage, ProviderWizardState,
};
use crate::ui::review::{render_review_panel, ReviewPanelState};
use crate::ui::SPINNER_FRAMES;

mod commands;
use crate::usage::meter::{PricingTable, RecordedUsage, UsageMeter};
use commands::*;

/// OpenCode parity: no default agent step cap; optional override via HARNESS_MAX_STEPS.
fn agent_step_limit() -> Option<usize> {
    crate::brand::env_var("HARNESS_MAX_STEPS")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
}

const SLASH_COMMANDS: &[(&str, &str)] = &[
    (
        "/plan",
        "Beralih ke mode PLAN (read-only: analisis & arsitektur; atau tekan Tab)",
    ),
    (
        "/build",
        "Kembali ke mode BUILD (akses penuh edit, shell, & MCP; atau tekan Tab)",
    ),
    (
        "/connect",
        "Hubungkan provider bawaan (318+ provider) & pasang API key ala opencode (F5)",
    ),
    (
        "/provider",
        "Alias /connect: pilih provider atau tambah provider kustom (F5)",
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
        "/mcp-inspect",
        "Inspeksi MCP aktif: server, tools, pemakaian & konteks yang disuntikkan",
    ),
    (
        "/bg ",
        "Jalankan perintah shell di latar belakang, mis. /bg npm run dev",
    ),
    (
        "/jobs",
        "Lihat job latar belakang (atau /jobs kill <id> untuk menghentikan)",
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
    (
        "/monitor",
        "Buka panel pemantauan agen real-time: main agent, subagent, & worker latar (F11)",
    ),
    (
        "/tools",
        "Tampilkan katalog tool aktif: builtin + MCP native",
    ),
    (
        "/export ",
        "Ekspor sesi aktif ke bundel JSON, mis. /export sesi.json",
    ),
    (
        "/import ",
        "Impor bundel sesi JSON sebagai sesi baru, mis. /import sesi.json",
    ),
    ("/new", "Mulai sesi baru yang bersih untuk proyek ini"),
    (
        "/init",
        "Minta model membuat/memperbarui DALANG.md panduan proyek",
    ),
    (
        "/copy",
        "Salin balasan asisten terakhir ke clipboard terminal (OSC 52)",
    ),
    (
        "/help",
        "Buka overlay bantuan: pintasan, slash commands, & perintah kustom (F1)",
    ),
    ("/exit", "Keluar dari Harness (alias /quit)"),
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
    Monitor,
    McpInspect,
    Jobs,
}

struct InFlightResult {
    gen_id: u64,
    result: Result<ProviderResponse, SessionError>,
}

enum PendingToolApproval {
    Write(PendingWriteAction),
    Shell {
        tool_call_id: String,
        tool_name: String,
        command: String,
        timeout_secs: Option<u64>,
        job_id: Option<String>,
    },
}

struct ShellCallResult {
    gen_id: u64,
    tool_call_id: String,
    tool_name: String,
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

struct SubagentProgressMsg {
    gen_id: u64,
    agent_id: String,
    progress: SubagentProgress,
}

struct SubagentResultMsg {
    gen_id: u64,
    agent_id: String,
    tool_call_id: String,
    tool_name: String,
    result: Result<String, String>,
}

struct SubagentRun {
    gen_id: u64,
    agent_id: String,
    handle: CancelHandle,
}

fn exec_readonly_tool_sync(
    policy: &mut ContextPolicy,
    snapshots: &mut Vec<crate::provider::ContextFileSnapshot>,
    tool_name: &str,
    args: &serde_json::Value,
) -> String {
    exec_readonly_tool(policy, snapshots, tool_name, args)
}

struct OAuthLoginResult {
    gen_id: u64,
    label: String,
    install_mcp: Option<McpMarketplaceEntry>,
    install_plugin_id: Option<String>,
    result: Result<OAuthTokenRecord, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Overlay {
    Help { scroll: u16 },
    Palette { query: String, cursor: usize },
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
    last_max_scroll: u16,
    last_content_rows: u16,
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
    pending_session_delete: Option<i64>,
    pending_switch: Option<(SwitchConfirmation, Option<ReasoningEffort>)>,
    pending_mcp_call: Option<(McpServerConfig, McpToolCallRequest)>,
    pending_mcp_native_call: Option<(String, String)>,
    mcp_call_running: bool,
    auto_approve_edits: bool,
    auto_approve_all: bool,
    agent_mode: AgentMode,
    workspace_file_count: usize,
    workspace_files: Vec<String>,
    overlay: Option<Overlay>,
    custom_commands: Vec<CustomCommand>,
    git_branch: Option<String>,
    agent_step_count: usize,
    pending_tool_queue: VecDeque<ToolCall>,
    active_tool_calls: Vec<(String, String)>,
    pending_tool_approval: Option<PendingToolApproval>,
    approval_armed_at: Option<std::time::Instant>,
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
    streaming_md_cache: Option<(String, Vec<Line<'static>>)>,
    chat_history_cache: Option<(usize, u64, Vec<Line<'static>>)>,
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
    monitor: MonitorState,
    subagent_running: Option<SubagentRun>,
    subagent_gen: u64,
    subagent_progress_rx: mpsc::UnboundedReceiver<SubagentProgressMsg>,
    subagent_progress_tx: mpsc::UnboundedSender<SubagentProgressMsg>,
    subagent_result_rx: mpsc::UnboundedReceiver<SubagentResultMsg>,
    subagent_result_tx: mpsc::UnboundedSender<SubagentResultMsg>,
    web_sync_running: bool,
    mcp_usage: HashMap<String, McpUsageStat>,
    mcp_inspect_scroll: u16,
    jobs_scroll: u16,
    activity_detail: Option<String>,
    activity_started: Option<Instant>,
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
        "delegate_task" => {
            let label = tc
                .arguments
                .get("label")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    tc.arguments
                        .get("task")
                        .and_then(|v| v.as_str())
                        .map(|t| t.split_whitespace().take(4).collect::<Vec<_>>().join(" "))
                })
                .unwrap_or_else(|| "subagent".to_string());
            let clipped: String = label.chars().take(32).collect();
            format!("agent:{clipped}")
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

/// Builds an assistant message from a partially streamed reply so cancellation never loses text
/// the user already saw (REA-style partial-result recovery).
fn partial_assistant_message(text: &str, model: &str) -> crate::provider::Message {
    crate::provider::Message {
        role: Role::Assistant,
        text: format!("{}\n\n_(respons dibatalkan — sebagian)_", text.trim_end()),
        context_paths: Vec::new(),
        proposals: Vec::new(),
        decisions: Vec::new(),
        model_ref: Some(model.to_string()),
        tool_calls: Vec::new(),
        tool_call_id: None,
        tool_name: None,
        thinking_blocks: Vec::new(),
    }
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
        let provider_wizard = ProviderWizardState::idle();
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
        let (subagent_progress_tx, subagent_progress_rx) = mpsc::unbounded_channel();
        let (subagent_result_tx, subagent_result_rx) = mpsc::unbounded_channel();
        let monitor = MonitorState::new(&runner.active_model.as_id());
        let custom_commands = discover_custom_commands(runner.policy.root());
        let git_branch = detect_git_branch(runner.policy.root());
        let resumed_session = !runner.history.is_empty();
        let callout_text = if runner.history.is_empty() {
            "Ketik tugas + Enter (Shift+Enter baris baru). Pintasan: F2 /files · F5 /connect (pasang API key) · F6 /models · F7 /market · F8 /plugins · F9 /skills · F10 /sessions."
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
            last_max_scroll: 0,
            last_content_rows: 0,
            show_callout: resumed_session,
            callout_text,
            status_notice: String::new(),
            picker,
            review: None,
            undo_stack: Vec::new(),
            provider_wizard,
            ext_view,
            sessions_list: Vec::new(),
            sessions_cursor: 0,
            pending_session_delete: None,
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
            overlay: None,
            custom_commands,
            git_branch,
            agent_step_count: 0,
            pending_tool_queue: VecDeque::new(),
            active_tool_calls: Vec::new(),
            pending_tool_approval: None,
            approval_armed_at: None,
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
            streaming_md_cache: None,
            chat_history_cache: None,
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
            monitor,
            subagent_running: None,
            subagent_gen: 0,
            subagent_progress_rx,
            subagent_progress_tx,
            subagent_result_rx,
            subagent_result_tx,
            web_sync_running: false,
            mcp_usage: HashMap::new(),
            mcp_inspect_scroll: 0,
            jobs_scroll: 0,
            activity_detail: None,
            activity_started: None,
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
            || self.subagent_running.is_some()
            || self.web_sync_running
            || self.ext_view.loading_label.is_some()
    }

    /// Records a monitor timeline event (used by the Agent Monitor view).
    fn monitor_event(&mut self, agent: &str, level: EventLevel, text: impl Into<String>) {
        self.monitor.push_event(agent, level, text);
    }

    /// Scrolls the chat transcript by `delta` lines (positive = down). Scrolling up disables
    /// follow mode so incoming agent output never yanks the viewport away from the reader.
    pub(super) fn scroll_chat_by(&mut self, delta: i32) {
        if delta < 0 {
            self.auto_scroll = false;
            self.scroll = self
                .scroll
                .saturating_sub(delta.unsigned_abs().min(u16::MAX as u32) as u16);
        } else if delta > 0 {
            let max_scroll = self.last_max_scroll;
            self.scroll = self
                .scroll
                .saturating_add(delta.min(u16::MAX as i32) as u16);
            if self.scroll >= max_scroll {
                self.scroll = max_scroll;
                self.auto_scroll = true;
            }
        }
    }

    /// Jumps to the top of the transcript and leaves follow mode.
    pub(super) fn scroll_chat_to_top(&mut self) {
        self.auto_scroll = false;
        self.scroll = 0;
    }

    /// Jumps to the bottom of the transcript and resumes follow mode.
    pub(super) fn scroll_chat_to_bottom(&mut self) {
        self.auto_scroll = true;
        self.scroll = self.last_max_scroll;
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

    fn matching_slash_commands(&self) -> Vec<(String, String)> {
        if !self.input.starts_with('/') || self.input.contains('\n') {
            return Vec::new();
        }
        let q = self.input.trim_start();
        let mut out: Vec<(String, String)> = SLASH_COMMANDS
            .iter()
            .filter(|(cmd, _)| cmd.starts_with(q) || q.starts_with(cmd.trim_end()))
            .map(|(cmd, desc)| ((*cmd).to_string(), (*desc).to_string()))
            .collect();
        for cc in &self.custom_commands {
            let cmd = format!("/{}", cc.name);
            if cmd.starts_with(q) || q == cmd || q.starts_with(&format!("{cmd} ")) {
                out.push((cmd, cc.description.clone()));
            }
        }
        out
    }

    fn open_help_overlay(&mut self) {
        self.overlay = Some(Overlay::Help { scroll: 0 });
    }

    fn open_palette(&mut self) {
        self.overlay = Some(Overlay::Palette {
            query: String::new(),
            cursor: 0,
        });
    }

    fn palette_items(&self) -> Vec<PaletteItem> {
        build_palette_items(&self.custom_commands, self.agent_mode == AgentMode::Plan)
    }

    fn last_assistant_text(&self) -> Option<String> {
        self.runner
            .history
            .messages()
            .iter()
            .rev()
            .find(|m| m.role == Role::Assistant && !m.text.trim().is_empty())
            .map(|m| m.text.clone())
    }

    fn execute_palette_action(&mut self, action: PaletteAction) {
        match action {
            PaletteAction::Command(cmd) => {
                self.input = cmd;
                self.input_cursor = self.input.chars().count();
                if !self.input.ends_with(' ') {
                    self.submit_input();
                }
            }
            PaletteAction::ToggleMode => {
                self.agent_mode = self.agent_mode.toggle();
                self.sync_preamble();
                self.status_notice = match self.agent_mode {
                    AgentMode::Plan => {
                        "Beralih ke mode PLAN (read-only — tekan Tab untuk kembali ke BUILD)."
                            .into()
                    }
                    AgentMode::Build => {
                        "Beralih ke mode BUILD (akses penuh dengan persetujuan diff/shell).".into()
                    }
                };
            }
        }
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
        let base_url = self
            .registry
            .provider_base_url(&provider)
            .unwrap_or_default();
        let models = self.registry.known_models(&provider);
        if !models.is_empty() {
            self.provider_wizard = ProviderWizardState::open_models(
                provider,
                base_url,
                models,
                Some(&self.runner.active_model.model),
                self.runner.active_effort,
            );
            self.view = ActiveView::Provider;
            return;
        }
        if let Some(api_key) = self.registry.resolve_api_key(&provider) {
            if !base_url.is_empty() {
                self.provider_wizard = ProviderWizardState::open_picker(&self.registry, &provider);
                self.start_model_discovery(provider, base_url, api_key, false);
                return;
            }
        }
        self.provider_wizard = ProviderWizardState::open_picker(&self.registry, &provider);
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
        if let Some(run) = self.subagent_running.take() {
            run.handle.cancel();
        }
        self.subagent_gen = self.subagent_gen.wrapping_add(1);
        self.web_sync_running = false;
        self.in_flight_gen = self.in_flight_gen.wrapping_add(1);
        self.session_gen = self.session_gen.wrapping_add(1);
        self.readonly_tool_running = None;
        self.shell_call_running = false;
        self.mcp_call_running = false;
        self.active_tool_calls.clear();
        self.streaming_text.clear();
        self.streaming_md_cache = None;
        self.chat_history_cache = None;
        self.pending_tool_queue.clear();
        self.queued_prompts.clear();
        self.pending_tool_approval = None;
        self.pending_mcp_call = None;
        self.pending_mcp_native_call = None;
        self.pending_continue_steps = false;
        self.overlay = None;
        self.agent_step_count = 0;
        self.review = None;
        self.pending_switch = None;
        self.pending_session_delete = None;
        self.undo_stack.clear();
        self.monitor.mark_all_inactive();
        self.monitor
            .sync_main_model(&self.runner.active_model.as_id());
        self.monitor
            .set_main(AgentState::Idle, "Siap menerima tugas");
        self.auto_scroll = true;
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
            || self.subagent_running.is_some()
        {
            const MAX_QUEUED_PROMPTS: usize = 8;
            if self.queued_prompts.len() >= MAX_QUEUED_PROMPTS {
                self.status_notice = "Antrean prompt penuh (maks 8).".into();
            } else {
                self.queued_prompts.push_back(task);
                self.monitor_event(
                    "main",
                    EventLevel::Warn,
                    format!(
                        "Prompt diantrekan ({} menunggu giliran)",
                        self.queued_prompts.len()
                    ),
                );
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
        let preview: String = task.trim().chars().take(64).collect();
        self.monitor_event(
            "main",
            EventLevel::Info,
            format!("Tugas pengguna: {preview}"),
        );
        self.runner.history.push_user(task, ctx_paths);
        self.agent_step_count = 0;
        self.pending_tool_queue.clear();
        // A new user prompt always resumes follow mode at the bottom of the transcript.
        self.auto_scroll = true;
        self.scroll = u16::MAX;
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
            || self.subagent_running.is_some()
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
        // Enforce the project budget like the CLI: once the known spend reaches the configured
        // limit, stop dispatching further model requests until the user raises the budget.
        if self.budget_view.alert_level == BudgetAlertLevel::BudgetExceeded {
            self.status_notice = format!(
                "Anggaran proyek terlampaui ({} / {}). Naikkan dengan /budget <usd> untuk melanjutkan.",
                self.budget_view.spent_label, self.budget_view.budget_label
            );
            return false;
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
        self.monitor.total_requests += 1;
        self.monitor
            .sync_main_model(&self.runner.active_model.as_id());
        self.monitor.set_main(
            AgentState::Working,
            format!(
                "Mengirim permintaan ke {} (langkah {})",
                self.runner.active_model,
                self.agent_step_count + 1
            ),
        );
        self.monitor_event(
            "main",
            EventLevel::Info,
            format!("Permintaan dikirim ke {}", self.runner.active_model),
        );

        let (delta_tx, delta_rx) = mpsc::unbounded_channel();
        self.delta_tx = delta_tx;
        self.delta_rx = delta_rx;

        let mut cloned_runner = self.runner.fork_for_request();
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
}

mod keys;
mod render;
mod submit;
mod tools;

pub use keys::run_interactive_tui;

#[cfg(test)]
mod tests;
