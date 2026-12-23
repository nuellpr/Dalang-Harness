use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use clap::Parser;
use harness::activity::{ProgressEmitter, Timings};
use harness::change::apply::apply_reviewed_changes;
use harness::change::proposal::validate_batch_with_options;
use harness::context::policy::ContextPolicy;
use harness::extensions::mcp::call_mcp_tool;
use harness::extensions::ExtensionManager;
use harness::provider::registry::ProviderRegistry;
use harness::provider::{Message, ModelRef, ReasoningEffort};
use harness::session::restore::SessionStore;
use harness::session::run::{cancel_pair, SessionRunner};
use harness::session::subagent::{
    parse_delegate_task_args, run_readonly_subagent, SubagentProgress, SubagentProgressFn,
};
use harness::session::switch::{apply_model_switch, prepare_model_switch};
use harness::tools::{
    assess_shell_command, build_agent_system_prompt_for_mode, builtin_tool_definitions_for_mode,
    classify_tool, exec_git_diff, exec_git_status, exec_list_files, exec_read_file,
    exec_search_files, exec_shell_tool, finalize_mcp_output, finalize_tool_output,
    prepare_edit_file, prepare_write_file, resolve_at_file_mentions, AgentMode,
    CommandSafetyVerdict, ToolKind,
};
use harness::ui::app::run_interactive_tui;
use harness::ui::budget::evaluate_budget_view;
use harness::ui::review::{ReviewDecision, ReviewPanelState};
use harness::usage::meter::{PricingTable, UsageMeter};
use harness::{display_root, resolve_project_root, sanitize_terminal_text};

#[derive(Debug, Parser)]
#[command(
    name = "harness",
    version,
    about = "Harness — satu harness, semua model: jalankan tugas AI di folder proyek aktif",
    before_help = harness::ui::logo::CLI_LOGO
)]
pub struct Cli {
    /// Tugas yang ingin dikerjakan AI pada proyek di direktori aktif
    pub task: Option<String>,

    /// Target penyedia dan model, mis. openai:gpt-4o-mini, bangunweb:gpt-6.2-sol, atau anthropic:claude-3-5-sonnet
    #[arg(short, long)]
    pub model: Option<String>,

    /// Level reasoning effort untuk model penalaran (low, medium, high, xhigh, max)
    #[arg(short = 'e', long = "effort")]
    pub effort: Option<String>,

    /// File konteks relatif terhadap root proyek (boleh diulang)
    #[arg(short, long = "file")]
    pub files: Vec<PathBuf>,

    /// Aktifkan skill SKILL.md ke konteks sesi (boleh diulang)
    #[arg(long = "skill")]
    pub skills: Vec<String>,

    /// Mulai sesi baru secara eksplisit (perilaku default)
    #[arg(long)]
    pub new_session: bool,

    /// Lanjutkan sesi terakhir proyek secara eksplisit (default: selalu mulai sesi baru)
    #[arg(short = 'c', long = "continue", conflicts_with = "new_session")]
    pub continue_session: bool,

    /// Mode non-interaktif (cetak satu jawaban lalu keluar)
    #[arg(short = 'p', long = "print")]
    pub print_mode: bool,

    /// Lokasi database lokal SQLite (default: .harness/state.db di root proyek; fallback .dalang/state.db)
    #[arg(long)]
    pub db: Option<PathBuf>,

    /// Batas anggaran kumulatif proyek dalam USD (mis. 1.00)
    #[arg(long)]
    pub budget_usd: Option<f64>,

    /// Persentase ambang peringatan anggaran (mis. 80)
    #[arg(long)]
    pub warn_pct: Option<u8>,

    /// Otomatis terapkan edit_file/write_file tanpa konfirmasi per file
    #[arg(short = 'y', long = "yes", alias = "auto-edit")]
    pub auto_edit: bool,

    /// Mode full-auto: otomatis setujui edit, perintah shell aman, tool MCP, dan lanjut langkah tanpa tekan y/Enter
    #[arg(long = "yolo", alias = "auto-all", alias = "full-auto")]
    pub yolo: bool,

    /// Mulai dalam mode PLAN (read-only: hanya analisis, arsitektur, & review tanpa edit/shell)
    #[arg(long = "plan")]
    pub plan_mode: bool,

    /// Simpan token login dari website Harness (https://dalangharness.web.id/plugins -> Ekspor Config)
    #[arg(long = "login-web")]
    pub login_web: bool,

    /// Token sesi CLI dari website Harness untuk --login-web (atau env HARNESS_WEB_TOKEN / DALANG_WEB_TOKEN;
    /// lebih aman karena tidak muncul di daftar proses maupun riwayat shell)
    #[arg(long = "web-token", env = "HARNESS_WEB_TOKEN", hide_env_values = true)]
    pub web_token: Option<String>,

    /// URL server website Harness (default: https://dalangharness.web.id)
    #[arg(long = "web-url", default_value = "https://dalangharness.web.id")]
    pub web_url: String,

    /// Sinkronkan plugin & MCP aktif dari akun website Harness ke CLI lokal
    #[arg(long = "sync-plugins")]
    pub sync_plugins: bool,

    /// Hapus sesi login website Harness lokal (~/.harness/web_sync.json)
    #[arg(long = "logout-web")]
    pub logout_web: bool,

    /// Jalankan pemeriksaan kesiapan (doctor) lalu keluar; pakai --output-format json untuk JSON
    #[arg(long = "doctor")]
    pub doctor: bool,

    /// Tampilkan katalog tool bawaan + MCP native lalu keluar
    #[arg(long = "list-tools")]
    pub list_tools: bool,

    /// Inspeksi server MCP aktif: transport, env/OAuth, tools, dan konteks yang disuntikkan
    #[arg(long = "inspect-mcp")]
    pub inspect_mcp: bool,

    /// Ekspor sesi tersimpan (terbaru, atau --session-id) ke bundel JSON lalu keluar
    #[arg(long = "export-session", value_name = "FILE")]
    pub export_session: Option<PathBuf>,

    /// Impor bundel sesi JSON sebagai sesi baru lalu keluar (lanjutkan dengan `harness -c`)
    #[arg(long = "import-session", value_name = "FILE")]
    pub import_session: Option<PathBuf>,

    /// ID sesi untuk --export-session (default: sesi terbaru proyek)
    #[arg(long = "session-id")]
    pub session_id: Option<i64>,

    /// Format output untuk mode cetak/doctor/list-tools: text, json, atau ndjson (event per baris)
    #[arg(long = "output-format", value_enum, default_value_t = OutputFormat::Text)]
    pub output_format: OutputFormat,

    /// Tulis event progres JSON Lines ke stderr ({"harness_progress":{...}})
    #[arg(long = "progress")]
    pub progress: bool,

    /// Tulis ringkasan timing JSON ke stderr di akhir eksekusi ({"harness_timings":{...}})
    #[arg(long = "timings")]
    pub timings: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
    Ndjson,
}

fn read_line_prompt(prompt: &str) -> io::Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().lock().read_line(&mut buf)?;
    Ok(buf.trim_start_matches('\u{feff}').trim().to_string())
}

fn is_blocked_project_env_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper.ends_with("_BASE_URL")
        || upper.contains("API_KEY")
        || upper.contains("SECRET")
        || upper.contains("TOKEN")
        || upper.contains("PASSWORD")
        || upper.contains("PASSWD")
        || upper.contains("CREDENTIAL")
        || upper.ends_with("_CLIENT_ID")
        || upper.starts_with("HARNESS_")
        || upper.starts_with("DALANG_")
        || upper.starts_with("GIT_")
        || upper.starts_with("LD_")
        || upper.starts_with("DYLD_")
        || upper.starts_with("NODE_")
        || upper.starts_with("PYTHON")
        || upper.starts_with("RUBY")
        || upper.starts_with("PERL")
        || upper.starts_with("CARGO_")
        || upper.starts_with("RUSTC_")
        || upper.starts_with("BASH_")
        || upper.starts_with("ZSH_")
        || upper.starts_with("AWS_")
        || upper.starts_with("GOOGLE_")
        || upper.starts_with("GITHUB_")
        || upper.starts_with("OPENAI_")
        || upper.starts_with("ANTHROPIC_")
        || upper.starts_with("RESEND_")
        || upper.starts_with("SSH_")
        || upper.starts_with("NPM_CONFIG_")
        || upper.starts_with("CLOUDSDK_")
        || upper.starts_with("AZURE_")
        || upper.starts_with("KUBE")
        || upper.starts_with("GEM_")
        || upper.starts_with("BUNDLE_")
        || matches!(
            upper.as_str(),
            "PATH"
                | "PATHEXT"
                | "COMSPEC"
                | "SHELL"
                | "ENV"
                | "CDPATH"
                | "IFS"
                | "PROMPT_COMMAND"
                | "PS4"
                | "PSMODULEPATH"
                | "ZDOTDIR"
                | "SHELLOPTS"
                | "RUSTFLAGS"
                | "DOCKER_HOST"
                | "DOCKER_CONFIG"
                | "MAVEN_OPTS"
                | "GRADLE_OPTS"
                | "COMPOSER_HOME"
                | "HTTP_PROXY"
                | "HTTPS_PROXY"
                | "ALL_PROXY"
                | "NO_PROXY"
                | "SSL_CERT_FILE"
                | "SSL_CERT_DIR"
                | "CURL_CA_BUNDLE"
                | "REQUESTS_CA_BUNDLE"
                | "CURL_HOME"
                | "TMPDIR"
                | "TEMP"
                | "TMP"
                | "XDG_CONFIG_HOME"
                | "HOME"
                | "USERPROFILE"
                | "OPENSSL_CONF"
                | "OPENSSL_MODULES"
                | "JAVA_TOOL_OPTIONS"
                | "_JAVA_OPTIONS"
                | "GOFLAGS"
                | "GOPROXY"
                | "DOTNET_STARTUP_HOOKS"
                | "OPENAI_API_BASE"
                | "OLLAMA_HOST"
                | "EDITOR"
                | "VISUAL"
                | "PAGER"
                | "SSH_ASKPASS"
        )
}

fn strip_outer_quotes(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        return &trimmed[1..trimmed.len() - 1];
    }
    trimmed
}

fn budget_usd_to_micro(usd: f64) -> i64 {
    ((usd * 1_000_000.0).round() as i64).max(1)
}

fn load_dotenv_file(path: &std::path::Path, filter_sensitive_keys: bool) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let raw_key = k.trim();
            let key = raw_key
                .strip_prefix("export ")
                .map(str::trim)
                .unwrap_or(raw_key);
            if key.is_empty() || key.contains('\0') {
                continue;
            }
            if filter_sensitive_keys && is_blocked_project_env_key(key) {
                continue;
            }
            let val = strip_outer_quotes(v);
            if !val.contains('\0') && std::env::var_os(key).is_none() {
                std::env::set_var(key, val);
            }
        }
    }
}

fn load_global_dotenv() {
    // User-owned global ~/.harness/.env first, then legacy ~/.dalang/.env (first value wins).
    if let Some(dir) = harness::brand::config_dir() {
        load_dotenv_file(&dir.join(".env"), false);
    }
    if let Some(legacy) = harness::brand::legacy_config_dir() {
        load_dotenv_file(&legacy.join(".env"), false);
    }
}

fn load_dotenv_if_present(root: &std::path::Path) {
    load_global_dotenv();
    load_dotenv_file(&root.join(".env"), true);
}

fn build_pricing(registry: &ProviderRegistry) -> PricingTable {
    let mut table = PricingTable::with_defaults();
    registry.augment_pricing(&mut table);
    table
}

fn main() {
    harness::brand::mark_process_start();
    if std::env::args()
        .nth(1)
        .is_some_and(|a| a == "auth" || a == "login")
    {
        // `harness auth ...` needs stored keys from the global .env files immediately.
        load_global_dotenv();
        if let Some(code) = harness::auth_cli::maybe_run_from_env() {
            std::process::exit(code);
        }
    }
    if std::env::args().nth(1).as_deref() == Some("gui") {
        load_global_dotenv();
        if let Some(code) = harness::gui::maybe_run_from_env() {
            std::process::exit(code);
        }
    }
    let mut cli = Cli::parse();
    harness::brand::startup_trace("cli parsed");
    if cli.web_token.is_none() {
        cli.web_token = harness::brand::env_var("HARNESS_WEB_TOKEN");
    }

    if let Some(usd) = cli.budget_usd {
        if !usd.is_finite() || usd <= 0.0 {
            eprintln!("Anggaran (--budget-usd) harus berupa angka positif yang valid.");
            std::process::exit(1);
        }
    }
    if let Some(pct) = cli.warn_pct {
        if !(1..=100).contains(&pct) {
            eprintln!("Persentase peringatan (--warn-pct) harus antara 1 dan 100.");
            std::process::exit(1);
        }
    }

    let root = match resolve_project_root(None) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("Gagal menentukan direktori proyek aktif: {err}");
            std::process::exit(1);
        }
    };
    // Safe: called before spawning the multi-threaded Tokio runtime.
    load_dotenv_if_present(&root);

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("Gagal menginisialisasi runtime async: {err}");
            std::process::exit(1);
        }
    };
    rt.block_on(async_main(cli, root));
}

fn activity_truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max).collect();
        out.push('…');
        out
    }
}

fn count_diff_stats(unified_diff: &str) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for line in unified_diff.lines() {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

/// Builds structured activity details for a tool call start (shown in the GUI timeline).
fn tool_start_details(name: &str, args: &serde_json::Value) -> serde_json::Value {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let command = args
        .get("command")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let job_id = args.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
    let is_bg_cmd = name == "run_command"
        && (args
            .get("background")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || harness::tools::background::is_long_running_server_command(command));
    let kind = match name {
        "read_file" => "read",
        "list_files" => "list",
        "search_files" => "search",
        "edit_file" => "edit",
        "write_file" => "write",
        "run_command" => {
            if is_bg_cmd {
                "background"
            } else {
                "command"
            }
        }
        "stop_background_command" | "check_background_command" | "list_background_commands" => {
            "background"
        }
        "delegate_task" => "agent",
        "git_status" | "git_diff" => "git",
        other if other.starts_with("mcp__") => "mcp",
        _ => "tool",
    };
    let title = match name {
        "read_file" => format!("Membaca {path}"),
        "list_files" => {
            if path.is_empty() {
                "Melihat daftar file".to_string()
            } else {
                format!("Melihat daftar file: {path}")
            }
        }
        "search_files" => format!("Mencari \"{query}\""),
        "edit_file" => format!("Ubah: {path}"),
        "write_file" => format!("Buat/Tulis: {path}"),
        "run_command" => {
            if is_bg_cmd {
                format!("Menjalankan di latar belakang: {command}")
            } else {
                format!("Menjalankan perintah: {command}")
            }
        }
        "stop_background_command" => format!("Menghentikan job {job_id}"),
        "check_background_command" => format!("Cek output job {job_id}"),
        "list_background_commands" => "Melihat daftar background job".to_string(),
        "delegate_task" => {
            let label = args
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("riset");
            format!("Subagent: {label}")
        }
        "git_status" => "Memeriksa status Git".to_string(),
        "git_diff" => "Melihat diff Git".to_string(),
        other if other.starts_with("mcp__") => {
            format!(
                "MCP: {}",
                other.trim_start_matches("mcp__").replace("__", ".")
            )
        }
        other => format!("Menjalankan {other}"),
    };
    let mut details = serde_json::json!({
        "tool": name,
        "kind": kind,
        "title": title,
        "path": path,
        "query": query,
        "command": command,
        "job_id": job_id,
    });
    if name == "delegate_task" {
        details["label"] = serde_json::json!(args
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("riset"));
        details["max_steps"] =
            serde_json::json!(args.get("max_steps").and_then(|v| v.as_u64()).unwrap_or(6));
    }
    if name == "search_files" {
        if let Some(glob) = args.get("file_glob").and_then(|v| v.as_str()) {
            details["file_glob"] = serde_json::json!(glob);
        }
    }
    details
}

/// Enriches a tool-end progress event with result summary, diff stats, and output preview.
fn tool_end_details(
    name: &str,
    args: &serde_json::Value,
    output: &str,
    duration_ms: u64,
    extra: Option<serde_json::Value>,
) -> serde_json::Value {
    let mut details = tool_start_details(name, args);
    let trimmed = output.trim_start();
    let ok = !trimmed.starts_with("Error") && !trimmed.starts_with("Ditolak");
    details["ok"] = serde_json::json!(ok);
    details["duration_ms"] = serde_json::json!(duration_ms);
    details["output_preview"] = serde_json::json!(activity_truncate(output, 700));
    match name {
        "read_file" => {
            let mut lines = output.lines().count().saturating_sub(1);
            if let Some(first) = output.lines().next() {
                if let Some(start) = first.find('(') {
                    let num: String = first[start + 1..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if let Ok(n) = num.parse::<usize>() {
                        lines = n;
                    }
                }
            }
            details["summary"] = serde_json::json!(format!("{lines} baris"));
            details["lines"] = serde_json::json!(lines);
        }
        "list_files" => {
            let count = output
                .lines()
                .filter(|l| {
                    let t = l.trim();
                    !t.is_empty() && !t.starts_with("... (") && !t.starts_with("Tidak ada file")
                })
                .count();
            details["summary"] = serde_json::json!(format!("{count} file"));
            details["count"] = serde_json::json!(count);
        }
        "search_files" => {
            let count = output
                .lines()
                .filter(|l| {
                    let t = l.trim();
                    !t.is_empty()
                        && !t.starts_with("... (")
                        && !t.starts_with("Tidak ditemukan")
                        && t.contains(':')
                })
                .count();
            details["summary"] = serde_json::json!(format!("{count} hasil"));
            details["count"] = serde_json::json!(count);
        }
        "edit_file" | "write_file" => {
            if let Some(extra) = extra {
                if let (Some(dst), Some(src)) = (details.as_object_mut(), extra.as_object()) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        "run_command" => {
            if output.starts_with("Job bg-") {
                details["kind"] = serde_json::json!("background");
                if let Some(id) = output
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                {
                    details["job_id"] = serde_json::json!(id);
                }
                let cmd = details
                    .get("command")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                details["title"] =
                    serde_json::json!(format!("Dijalankan di latar belakang: {cmd}"));
                details["summary"] = serde_json::json!("job berjalan di latar belakang");
            } else if let Some(rest) = output.strip_prefix("Exit code: ") {
                let code = rest.lines().next().unwrap_or("").trim().to_string();
                details["exit_code"] = serde_json::json!(code);
                details["summary"] = serde_json::json!(format!("exit code {code}"));
            }
        }
        "check_background_command" | "stop_background_command" => {
            if let Some(first) = output.lines().next() {
                details["summary"] = serde_json::json!(activity_truncate(first, 120));
            }
        }
        "delegate_task" => {
            let max = details
                .get("max_steps")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            details["summary"] = serde_json::json!(if max > 0 {
                format!("maks {max} langkah")
            } else {
                "tanpa batas langkah".to_string()
            });
        }
        _ => {}
    }
    if !ok {
        details["error"] = serde_json::json!(activity_truncate(output, 300));
    }
    details
}

async fn async_main(cli: Cli, root: PathBuf) {
    let registry = ProviderRegistry::load_default();
    harness::brand::startup_trace("provider registry loaded");
    let mut extensions = ExtensionManager::load_default(Some(&root));
    harness::brand::startup_trace("extensions loaded");

    // REA-style readiness diagnostics and tool catalog: local-only, no login required.
    if cli.doctor {
        let model = cli
            .model
            .as_deref()
            .and_then(|raw| ModelRef::parse(raw).ok())
            .unwrap_or_else(|| registry.default_model());
        let report = harness::doctor::run_doctor(&root, &registry, &extensions, &model, None);
        match cli.output_format {
            OutputFormat::Json => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report.to_json()).unwrap_or_default()
                );
            }
            _ => println!("{}", report.to_text(&root)),
        }
        if !report.healthy {
            std::process::exit(1);
        }
        return;
    }
    if cli.list_tools {
        let builtin = harness::tools::builtin_tool_definitions();
        let mcp = extensions.native_mcp_tool_definitions();
        match cli.output_format {
            OutputFormat::Json => {
                let payload = serde_json::json!({
                    "version": 1,
                    "builtin": builtin.iter().map(|t| serde_json::json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    })).collect::<Vec<_>>(),
                    "mcp": mcp.iter().map(|t| serde_json::json!({
                        "name": t.name,
                        "description": t.description,
                    })).collect::<Vec<_>>(),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).unwrap_or_default()
                );
            }
            _ => {
                println!("Tools bawaan ({}):", builtin.len());
                for tool in &builtin {
                    println!("  - {:<14} {}", tool.name, tool.description);
                }
                println!("MCP native ({}):", mcp.len());
                for tool in &mcp {
                    println!("  - {:<28} {}", tool.name, tool.description);
                }
            }
        }
        return;
    }

    if cli.inspect_mcp {
        let report = extensions.inspect_mcp();
        match cli.output_format {
            OutputFormat::Json => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_default()
                );
            }
            _ => {
                println!(
                    "MCP Inspector — {}/{} server aktif · {} tool aktif ({} total) · konteks MCP {} char",
                    report.active_servers,
                    report.total_servers,
                    report.active_tools,
                    report.total_tools,
                    report.context_chars
                );
                for srv in &report.servers {
                    println!(
                        "\n{} [{}] {} ({}) · {} · sumber: {}",
                        if srv.enabled { "●" } else { "○" },
                        srv.id,
                        srv.name,
                        if srv.enabled { "AKTIF" } else { "nonaktif" },
                        srv.transport_kind,
                        srv.source
                    );
                    println!("    Endpoint : {}", srv.endpoint);
                    if !srv.description.trim().is_empty() {
                        println!("    Deskripsi: {}", srv.description);
                    }
                    if !srv.required_env.is_empty() {
                        let envs: Vec<String> = srv
                            .required_env
                            .iter()
                            .map(|k| {
                                if srv.missing_env.contains(k) {
                                    format!("{k} (belum diatur)")
                                } else {
                                    format!("{k} ✓")
                                }
                            })
                            .collect();
                        println!("    Env      : {}", envs.join(" · "));
                    }
                    if let Some(provider) = &srv.oauth_provider {
                        println!(
                            "    OAuth    : {} ({})",
                            provider,
                            if srv.oauth_connected.unwrap_or(false) {
                                "terhubung"
                            } else {
                                "belum login"
                            }
                        );
                    }
                    println!(
                        "    Konteks  : {} char · {} tool",
                        srv.context_chars, srv.tool_count
                    );
                    for tool in &srv.tools {
                        let desc: String = tool.description.chars().take(90).collect();
                        println!(
                            "      - {} → {} ({} param) {}",
                            tool.name, tool.native_name, tool.parameter_count, desc
                        );
                    }
                }
                if !report.preamble.trim().is_empty() {
                    println!(
                        "\nKonteks MCP yang disuntikkan ke system prompt ({} char):\n{}",
                        report.context_chars, report.preamble
                    );
                }
            }
        }
        return;
    }

    if cli.logout_web {
        let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
            eprintln!("Direktori konfigurasi ~/.harness tidak ditemukan.");
            std::process::exit(1);
        };
        match harness::extensions::remove_web_sync_config(&cfg_dir) {
            Ok(true) => println!("Sesi login Harness Web lokal telah dihapus."),
            Ok(false) => println!("Belum ada sesi login Harness Web yang tersimpan."),
            Err(err) => {
                eprintln!("Gagal menghapus sesi login web: {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    if cli.login_web {
        let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
            eprintln!("Direktori konfigurasi ~/.harness tidak ditemukan.");
            std::process::exit(1);
        };
        let (cfg, email) = match cli.web_token.clone().filter(|t| !t.trim().is_empty()) {
            Some(raw_token) => {
                let token = raw_token.trim().to_string();
                match harness::extensions::verify_web_login_details(&cli.web_url, &token).await {
                    Ok(info) if info.google_linked => (
                        harness::extensions::WebSyncConfig {
                            base_url: cli.web_url.clone(),
                            token,
                            email: Some(info.email.clone()),
                            google_linked: true,
                        },
                        info.email,
                    ),
                    Ok(_) => {
                        eprintln!(
                            "Akun website belum tertaut dengan Google. Masuk menggunakan Google di {} atau jalankan `harness --login-web` tanpa token.",
                            cli.web_url
                        );
                        std::process::exit(1);
                    }
                    Err(err) => {
                        eprintln!("Gagal verifikasi login web: {err}");
                        std::process::exit(1);
                    }
                }
            }
            None => match harness::extensions::run_web_google_login_with_hook(
                &cli.web_url,
                true,
                |url| {
                    println!(
                        "Membuka browser untuk login Google...\nJika browser tidak terbuka otomatis, buka URL berikut:\n  {url}"
                    );
                },
            )
            .await
            {
                Ok(res) => res,
                Err(err) => {
                    eprintln!("Login Google gagal: {err}");
                    std::process::exit(1);
                }
            },
        };
        if let Err(err) = harness::extensions::save_web_sync_config(&cfg_dir, &cfg) {
            eprintln!("Gagal menyimpan token sinkronisasi: {err}");
            std::process::exit(1);
        }
        println!("Berhasil masuk ke Harness Web dengan Google sebagai {email}.");
        if !cli.sync_plugins {
            println!("Jalankan `harness --sync-plugins` untuk menyinkronkan plugin akun Anda.");
            return;
        }
    }

    if cli.sync_plugins {
        let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
            eprintln!("Direktori konfigurasi ~/.harness tidak ditemukan.");
            std::process::exit(1);
        };
        let Some(cfg) = harness::extensions::load_web_sync_config(&cfg_dir) else {
            eprintln!("Belum login ke Harness Web. Jalankan `HARNESS_WEB_TOKEN=<TOKEN> harness --login-web` (atau `harness --login-web` untuk login Google) terlebih dahulu.");
            std::process::exit(1);
        };
        match harness::extensions::sync_plugins_from_web(&mut extensions, &cfg.base_url, &cfg.token)
            .await
        {
            Ok(summary) => {
                println!("Sinkronisasi selesai untuk akun {}.", summary.account);
                println!(
                    "  Plugin/Skill terpasang: {} ({})",
                    summary.installed_plugins.len(),
                    if summary.installed_plugins.is_empty() {
                        "-".to_string()
                    } else {
                        summary.installed_plugins.join(", ")
                    }
                );
                println!(
                    "  MCP terpasang: {} ({})",
                    summary.installed_mcps.len(),
                    if summary.installed_mcps.is_empty() {
                        "-".to_string()
                    } else {
                        summary.installed_mcps.join(", ")
                    }
                );
                if !summary.skipped.is_empty() {
                    println!("  Sudah ada / dilewati: {}", summary.skipped.join(", "));
                }
                return;
            }
            Err(err) => {
                eprintln!("Sinkronisasi plugin gagal: {err}");
                std::process::exit(1);
            }
        }
    }

    let db_path = cli
        .db
        .clone()
        .unwrap_or_else(|| harness::brand::project_state_db_path(&root));
    let mut store = match SessionStore::open(&db_path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Gagal membuka penyimpanan lokal: {err}");
            std::process::exit(1);
        }
    };
    harness::brand::startup_trace("session store opened");

    // Session bundle export/import are local-only operations and bypass the web login gate.
    if let Some(export_path) = &cli.export_session {
        match store.export_session_bundle(&root, cli.session_id) {
            Ok(bundle) => {
                let message_count = bundle.messages.len();
                match serde_json::to_string_pretty(&bundle) {
                    Ok(json) => {
                        let target = if export_path.is_absolute() {
                            export_path.clone()
                        } else {
                            root.join(export_path)
                        };
                        if let Err(err) =
                            harness::extensions::atomic_write_file(&target, json.as_bytes(), false)
                        {
                            eprintln!("Gagal menulis bundel sesi: {err}");
                            std::process::exit(1);
                        }
                        println!(
                            "Sesi diekspor ke {} ({} pesan, model {}).",
                            display_root(&target),
                            message_count,
                            bundle.model_ref
                        );
                    }
                    Err(err) => {
                        eprintln!("Gagal serialisasi bundel sesi: {err}");
                        std::process::exit(1);
                    }
                }
            }
            Err(err) => {
                eprintln!("Gagal mengekspor sesi: {err}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(import_path) = &cli.import_session {
        let source = if import_path.is_absolute() {
            import_path.clone()
        } else {
            root.join(import_path)
        };
        let raw = match std::fs::read_to_string(&source) {
            Ok(text) => text,
            Err(err) => {
                eprintln!(
                    "Gagal membaca bundel sesi '{}': {err}",
                    display_root(&source)
                );
                std::process::exit(1);
            }
        };
        if raw.len() > 64 * 1024 * 1024 {
            eprintln!("Bundel sesi melebihi batas 64 MB.");
            std::process::exit(1);
        }
        let bundle: harness::session::restore::SessionBundle = match serde_json::from_str(&raw) {
            Ok(bundle) => bundle,
            Err(err) => {
                eprintln!("Bundel sesi tidak valid: {err}");
                std::process::exit(1);
            }
        };
        match store.import_session_bundle(&root, &bundle) {
            Ok(meta) => {
                println!(
                    "Sesi diimpor sebagai #{} ({} pesan). Lanjutkan dengan `harness -c` atau buka TUI `harness`.",
                    meta.session_id,
                    bundle.messages.len()
                );
            }
            Err(err) => {
                eprintln!("Gagal mengimpor sesi: {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    let (mut runner, mut existing_session_id, mut project_id) =
        if cli.continue_session && !cli.new_session {
            let restored_result = match cli.session_id {
                Some(sid) => store.restore_by_id(&root, sid),
                None => store.restore_latest(&root),
            };
            match restored_result {
                Ok(Some(restored)) => {
                    if cli.task.is_some() {
                        let msg = format!(
                            "Melanjutkan sesi #{} ({} pesan tersimpan).",
                            restored.session_id,
                            restored.runner.history.len()
                        );
                        if cli.print_mode {
                            eprintln!("{msg}");
                        } else {
                            println!("{msg}");
                        }
                    }
                    (
                        restored.runner,
                        Some(restored.session_id),
                        Some(restored.project_id),
                    )
                }
                Ok(None) => {
                    let policy = match ContextPolicy::new(&root) {
                        Ok(p) => p,
                        Err(err) => {
                            eprintln!("Root proyek tidak valid: {err}");
                            std::process::exit(1);
                        }
                    };
                    (
                        SessionRunner::new(registry.default_model(), policy),
                        None,
                        None,
                    )
                }
                Err(err) => {
                    eprintln!("Gagal memulihkan sesi: {err}");
                    std::process::exit(1);
                }
            }
        } else {
            let policy = match ContextPolicy::new(&root) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("Root proyek tidak valid: {err}");
                    std::process::exit(1);
                }
            };
            let existing_pid = store.project_id_for_root(&root).ok().flatten();
            (
                SessionRunner::new(registry.default_model(), policy),
                None,
                existing_pid,
            )
        };

    let requested_model = match cli.model {
        Some(ref model_raw) => match ModelRef::parse(model_raw) {
            Ok(m) => {
                registry.set_default_model(&m);
                Some(m)
            }
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        },
        None => None,
    };

    let requested_effort = match cli.effort {
        Some(ref raw) => match ReasoningEffort::parse(raw) {
            Ok(e) => Some(e),
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        },
        None => None,
    };

    for f in &cli.files {
        if let Err(err) = runner.policy.grant_file(f) {
            eprintln!("Izin file ditolak: {err}");
            std::process::exit(1);
        }
    }

    for skill_name in &cli.skills {
        if !extensions.enable_skill_by_name(skill_name)
            && !extensions
                .install_starter_skill(skill_name)
                .unwrap_or(false)
        {
            eprintln!("Skill '{skill_name}' tidak ditemukan.");
            std::process::exit(1);
        }
    }
    let active_mode = if cli.plan_mode {
        AgentMode::Plan
    } else {
        AgentMode::Build
    };
    let mut preamble_parts = vec![build_agent_system_prompt_for_mode(
        &runner.policy,
        active_mode,
    )];
    if active_mode == AgentMode::Build {
        preamble_parts.push(SessionRunner::default_proposal_guidance().to_string());
    }
    if let Some(ext) = extensions.build_system_preamble() {
        preamble_parts.push(ext);
    }
    runner.system_preamble = Some(preamble_parts.join("\n\n"));

    let task = match cli.task {
        Some(t) if !t.trim().is_empty() => t,
        _ => {
            if cli.print_mode {
                eprintln!("Mode non-interaktif (-p/--print) memerlukan argumen tugas.");
                std::process::exit(1);
            }
            if let Some(m) = requested_model {
                runner.active_model = m;
            }
            if let Some(e) = requested_effort {
                runner.active_effort = Some(e);
            }
            if cli.budget_usd.is_some() || cli.warn_pct.is_some() {
                if let Ok(meta) = store.save_session(&runner, existing_session_id) {
                    existing_session_id = Some(meta.session_id);
                    project_id = Some(meta.project_id);
                    if let Ok(meter) = UsageMeter::new(&store, build_pricing(&registry)) {
                        let budget_micro = cli.budget_usd.map(budget_usd_to_micro);
                        let _ = meter.update_project_budget(
                            meta.project_id,
                            budget_micro,
                            cli.warn_pct,
                        );
                    }
                }
            }
            harness::brand::startup_trace("launching TUI");
            if let Err(err) = run_interactive_tui(
                runner,
                store,
                registry,
                extensions,
                existing_session_id,
                project_id,
                cli.auto_edit || cli.yolo,
                cli.yolo,
                cli.plan_mode,
            )
            .await
            {
                eprintln!("Gagal menjalankan TUI interaktif: {err}");
                std::process::exit(1);
            }
            return;
        }
    };

    let target_model = requested_model
        .clone()
        .unwrap_or_else(|| runner.active_model.clone());

    let adapter = match registry.resolve_adapter(&target_model) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("{err}");
            eprintln!(
                "Draf tugas Anda tetap utuh: {}",
                sanitize_terminal_text(&task)
            );
            std::process::exit(1);
        }
    };

    if let Some(new_model) = requested_model {
        if new_model != runner.active_model && !runner.history.is_empty() {
            let confirmation = match prepare_model_switch(&runner, new_model, adapter.as_ref()) {
                Ok(conf) => conf,
                Err(err) => {
                    eprintln!("Gagal membaca file konteks untuk pindah model: {err}");
                    std::process::exit(1);
                }
            };
            if cli.print_mode {
                eprintln!(
                    "Perpindahan model ({} -> {}) pada sesi dengan riwayat memerlukan konfirmasi interaktif. Gunakan --new-session atau jalankan tanpa -p.",
                    confirmation.from_model, confirmation.to_model
                );
                std::process::exit(1);
            }
            println!("\n{}", confirmation.warning_text());
            let ans = read_line_prompt("Konfirmasi perpindahan model dan kirim riwayat? (y/N): ")
                .unwrap_or_default();
            let confirmed = ans.eq_ignore_ascii_case("y");
            match apply_model_switch(&mut runner, &confirmation, confirmed) {
                Ok(true) => {}
                Ok(false) => {
                    println!("Perpindahan dibatalkan. Sesi dan riwayat tetap utuh.");
                    return;
                }
                Err(err) => {
                    eprintln!("Perpindahan ditolak: {err}");
                    std::process::exit(1);
                }
            }
        } else {
            runner.active_model = new_model;
        }
    }

    if let Some(e) = requested_effort {
        runner.active_effort = Some(e);
    } else if runner.active_effort.is_none() {
        runner.active_effort = registry.saved_effort(&runner.active_model);
    }

    let quiet_info = cli.print_mode || cli.output_format != OutputFormat::Text;
    macro_rules! info_println {
        ($($arg:tt)*) => {
            if quiet_info {
                eprintln!($($arg)*);
            } else {
                println!($($arg)*);
            }
        };
    }

    info_println!("Harness — Satu Harness, semua model");
    match runner.preview() {
        Ok(preview) => info_println!("{}", preview.summary_text()),
        Err(_) => info_println!("Root proyek : {}", display_root(&root)),
    }
    if let Some(eff) = runner.active_effort {
        info_println!("Effort      : {eff}");
    }

    if let Some(pid) = project_id {
        if let Ok(meter) = UsageMeter::new(&store, build_pricing(&registry)) {
            if cli.budget_usd.is_some() || cli.warn_pct.is_some() {
                let budget_micro = cli.budget_usd.map(budget_usd_to_micro);
                if let Err(err) = meter.update_project_budget(pid, budget_micro, cli.warn_pct) {
                    eprintln!("Gagal menyimpan anggaran proyek: {err}");
                }
            }
            if let Ok(summary) = meter.project_summary(pid) {
                let view = evaluate_budget_view(&summary, None);
                info_println!("{}", view.status_line());
                if summary.is_budget_exceeded() {
                    eprintln!(
                        "Anggaran proyek telah terlampaui. Naikkan --budget-usd untuk melanjutkan."
                    );
                    std::process::exit(1);
                }
            }
        }
    }

    let (cancel_handle, mut cancel_signal) = cancel_pair();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            cancel_handle.cancel();
        }
    });

    let _ = resolve_at_file_mentions(&task, &mut runner.policy);
    runner
        .history
        .push_user(task.clone(), runner.policy.granted_paths());

    let mut auto_edit = cli.auto_edit || cli.yolo;
    let mut tools = builtin_tool_definitions_for_mode(active_mode);
    if active_mode == AgentMode::Build {
        tools.extend(extensions.native_mcp_tool_definitions());
    }
    let mut final_response = None;
    // OpenCode parity: no default agent step cap; optional override via HARNESS_MAX_STEPS.
    let max_cli_steps: Option<usize> = harness::brand::env_var("HARNESS_MAX_STEPS")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0);
    let progress = std::sync::Arc::new(ProgressEmitter::new(cli.progress));
    let mut timings = Timings::default();
    let run_started = std::time::Instant::now();
    let output_format = cli.output_format;

    info_println!("\n--- Jawaban ({}) ---", runner.active_model);
    for step in 0..usize::MAX {
        if let Some(max) = max_cli_steps {
            if step >= max {
                eprintln!("Batas {max} langkah tool tercapai (HARNESS_MAX_STEPS).");
                break;
            }
        }
        let step_progress = max_cli_steps.map(|m| (step + 1, m));
        let step_label = match max_cli_steps {
            Some(max) => format!("langkah {}/{}", step + 1, max),
            None => format!("langkah {}", step + 1),
        };
        progress.emit(
            "request",
            "main",
            format!("Mengirim ke {} ({step_label})", runner.active_model),
            step_progress,
        );
        let request_started = std::time::Instant::now();
        let (delta_tx, mut delta_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let printer = tokio::spawn(async move {
            let mut stdout = io::stdout();
            let mut printed_any = false;
            while let Some(chunk) = delta_rx.recv().await {
                match output_format {
                    OutputFormat::Text => {
                        let safe = sanitize_terminal_text(&chunk);
                        let _ = write!(stdout, "{safe}");
                        let _ = stdout.flush();
                    }
                    OutputFormat::Ndjson => {
                        if let Ok(line) = serde_json::to_string(
                            &serde_json::json!({ "type": "delta", "text": chunk }),
                        ) {
                            let _ = writeln!(stdout, "{line}");
                            let _ = stdout.flush();
                        }
                    }
                    OutputFormat::Json => {}
                }
                printed_any = true;
            }
            printed_any
        });

        let response = match runner
            .submit_agent_step_streaming(
                adapter.as_ref(),
                tools.clone(),
                &mut cancel_signal,
                delta_tx,
            )
            .await
        {
            Ok(r) => r,
            Err(err) => {
                Timings::add_ms(&mut timings.request_ms, request_started.elapsed());
                progress.emit(
                    "error",
                    "main",
                    format!("Permintaan dihentikan: {err}"),
                    None,
                );
                eprintln!("\nPermintaan dihentikan: {err}");
                if cli.timings {
                    timings.total_ms = run_started.elapsed().as_millis() as u64;
                    timings.write_stderr();
                }
                std::process::exit(1);
            }
        };
        Timings::add_ms(&mut timings.request_ms, request_started.elapsed());
        timings.steps += 1;
        progress.emit(
            "response",
            "main",
            format!(
                "Respons diterima ({} karakter)",
                response.text.chars().count()
            ),
            step_progress,
        );

        let printed_stream = printer.await.unwrap_or(false);
        if output_format == OutputFormat::Text {
            if printed_stream {
                println!();
            } else if !response.text.is_empty() {
                println!("{}", sanitize_terminal_text(&response.text));
            }
        }

        if response.native_tool_calls.is_empty() {
            runner.history.push(Message {
                role: harness::provider::Role::Assistant,
                text: response.text.clone(),
                context_paths: Vec::new(),
                proposals: response.proposals.clone(),
                decisions: Vec::new(),
                model_ref: Some(response.model_ref.clone()),
                tool_calls: Vec::new(),
                tool_call_id: None,
                tool_name: None,
                thinking_blocks: response.thinking_blocks.clone(),
            });
            let mut budget_exceeded = false;
            if let Ok(meta) = store.save_session(&runner, existing_session_id) {
                existing_session_id = Some(meta.session_id);
                project_id = Some(meta.project_id);
                if let Ok(meter) = UsageMeter::new(&store, build_pricing(&registry)) {
                    if cli.budget_usd.is_some() || cli.warn_pct.is_some() {
                        let budget_micro = cli.budget_usd.map(budget_usd_to_micro);
                        let _ = meter.update_project_budget(
                            meta.project_id,
                            budget_micro,
                            cli.warn_pct,
                        );
                    }
                    let rec = meter.record_response(meta.session_id, &response).ok();
                    if let Ok(summary) = meter.project_summary(meta.project_id) {
                        let view = evaluate_budget_view(&summary, rec);
                        info_println!("\n{}", view.status_line());
                        if summary.is_budget_exceeded() {
                            budget_exceeded = true;
                        }
                    }
                }
            }
            if budget_exceeded {
                eprintln!("Anggaran proyek telah terlampaui; menghentikan langkah lanjutan.");
                final_response = Some(response);
                break;
            }
            if active_mode == AgentMode::Build {
                if let Some(req) = response.tool_calls.first().cloned() {
                    let active_srv = extensions
                        .effective_mcp_servers()
                        .into_iter()
                        .find(|s| s.enabled && s.id == req.server_id);
                    if let Some(srv) = active_srv {
                        let allow = if cli.yolo {
                            true
                        } else if cli.print_mode {
                            false
                        } else {
                            let ans = read_line_prompt(&format!(
                                "Jalankan tool MCP '{}.{}'? (y/N): ",
                                srv.id, req.tool_name
                            ))
                            .unwrap_or_default();
                            ans.eq_ignore_ascii_case("y")
                        };
                        if allow {
                            eprintln!(
                                "▸ MCP {}.{}{}",
                                srv.id,
                                sanitize_terminal_text(&req.tool_name),
                                if cli.yolo { " (YOLO)" } else { "" }
                            );
                            let mcp_res = tokio::select! {
                                biased;
                                _ = cancel_signal.cancelled() => {
                                    eprintln!("\nEksekusi tool MCP dibatalkan oleh pengguna.");
                                    std::process::exit(130);
                                }
                                res = call_mcp_tool(&srv, &req.tool_name, req.arguments) => res,
                            };
                            match mcp_res {
                                Ok(output) => {
                                    let snippet = finalize_mcp_output(output);
                                    runner.history.push(Message::user(
                                        format!(
                                            "Hasil eksekusi tool MCP `{}.{}`:\n```\n{}\n```\nLanjutkan jawaban berdasarkan hasil di atas.",
                                            srv.id, req.tool_name, snippet
                                        ),
                                        vec![],
                                    ));
                                    continue;
                                }
                                Err(err) => {
                                    eprintln!(
                                        "Tool MCP '{}.{}' gagal: {err}",
                                        srv.id,
                                        sanitize_terminal_text(&req.tool_name)
                                    );
                                    runner.history.push(Message::user(
                                        format!(
                                            "Tool MCP `{}.{}` gagal: {err}\nJelaskan error ini secara singkat ke pengguna.",
                                            srv.id, req.tool_name
                                        ),
                                        vec![],
                                    ));
                                    continue;
                                }
                            }
                        }
                    } else {
                        eprintln!(
                            "Model meminta MCP '{}' yang tidak aktif/terpasang.",
                            req.server_id
                        );
                    }
                }
            }
            final_response = Some(response);
            break;
        }

        let mut assistant_msg = Message::assistant_with_tools(
            response.text.clone(),
            response.native_tool_calls.clone(),
            response.proposals.clone(),
            response.model_ref.clone(),
        );
        assistant_msg.thinking_blocks = response.thinking_blocks.clone();
        runner.history.push(assistant_msg);

        for tc in response.native_tool_calls.clone() {
            if active_mode == AgentMode::Plan
                && (extensions.resolve_native_mcp_tool(&tc.name).is_some()
                    || !matches!(
                        classify_tool(&tc.name),
                        ToolKind::ReadOnly | ToolKind::Agent
                    ))
            {
                runner.history.push(Message::tool_result(
                    tc.id,
                    tc.name,
                    "Diblokir (Mode PLAN read-only): jalankan ulang tanpa --plan untuk menerapkan perubahan.",
                ));
                continue;
            }
            if let Some((srv, orig_tool)) = extensions.resolve_native_mcp_tool(&tc.name) {
                let mcp_started = std::time::Instant::now();
                let mcp_start_details = tool_start_details(&tc.name, &tc.arguments);
                progress.emit_details(
                    "tool_start",
                    "main",
                    format!("Menjalankan {}", sanitize_terminal_text(&tc.name)),
                    step_progress,
                    mcp_start_details,
                );
                let output = if cli.yolo {
                    eprintln!(
                        "▸ MCP {}.{} (YOLO)",
                        srv.id,
                        sanitize_terminal_text(&orig_tool)
                    );
                    let mcp_res = tokio::select! {
                        biased;
                        _ = cancel_signal.cancelled() => {
                            eprintln!("\nEksekusi tool MCP dibatalkan oleh pengguna.");
                            std::process::exit(130);
                        }
                        res = call_mcp_tool(&srv, &orig_tool, tc.arguments.clone()) => res,
                    };
                    match mcp_res {
                        Ok(res) => finalize_mcp_output(res),
                        Err(err) => format!("Error: {err}"),
                    }
                } else if cli.print_mode {
                    "Ditolak (mode non-interaktif --print): eksekusi tool MCP memerlukan persetujuan pengguna."
                        .to_string()
                } else {
                    let pretty_args =
                        serde_json::to_string_pretty(&tc.arguments).unwrap_or_else(|_| "{}".into());
                    println!(
                        "\n[Persetujuan MCP] Server: {} ({}) | Tool: {}\nArgumen:\n{}",
                        srv.name,
                        srv.id,
                        sanitize_terminal_text(&orig_tool),
                        pretty_args
                    );
                    let ans = read_line_prompt("Izinkan eksekusi tool MCP ini? [y/N]: ")
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    if matches!(ans.as_str(), "y" | "ya" | "yes") {
                        let mcp_res = tokio::select! {
                            biased;
                            _ = cancel_signal.cancelled() => {
                                eprintln!("\nEksekusi tool MCP dibatalkan oleh pengguna.");
                                std::process::exit(130);
                            }
                            res = call_mcp_tool(&srv, &orig_tool, tc.arguments.clone()) => res,
                        };
                        match mcp_res {
                            Ok(res) => finalize_mcp_output(res),
                            Err(err) => format!("Error: {err}"),
                        }
                    } else {
                        "Ditolak pengguna: eksekusi tool MCP tidak diizinkan.".to_string()
                    }
                };
                let mcp_end_details = tool_end_details(
                    &tc.name,
                    &tc.arguments,
                    &output,
                    mcp_started.elapsed().as_millis() as u64,
                    None,
                );
                progress.emit_details(
                    "tool_end",
                    "main",
                    format!("{} selesai", sanitize_terminal_text(&tc.name)),
                    None,
                    mcp_end_details,
                );
                runner
                    .history
                    .push(Message::tool_result(tc.id, tc.name, output));
                continue;
            }
            timings.tool_calls += 1;
            let tool_started = std::time::Instant::now();
            let start_details = tool_start_details(&tc.name, &tc.arguments);
            progress.emit_details(
                "tool_start",
                "main",
                format!("Menjalankan {}", sanitize_terminal_text(&tc.name)),
                step_progress,
                start_details,
            );
            let mut activity_extra: Option<serde_json::Value> = None;
            let output = match classify_tool(&tc.name) {
                ToolKind::ReadOnly => {
                    eprintln!(
                        "▸ {} {}",
                        sanitize_terminal_text(&tc.name),
                        sanitize_terminal_text(&tc.arguments.to_string())
                    );
                    match tc.name.as_str() {
                        "list_files" => {
                            let policy_clone = runner.policy.clone();
                            let args_clone = tc.arguments.clone();
                            tokio::task::spawn_blocking(move || {
                                exec_list_files(&policy_clone, &args_clone)
                            })
                            .await
                            .unwrap_or_else(|e| format!("Error menjalankan list_files: {e}"))
                        }
                        "read_file" => exec_read_file(
                            &mut runner.policy,
                            &mut runner.last_snapshots,
                            &tc.arguments,
                        ),
                        "search_files" => {
                            let policy_clone = runner.policy.clone();
                            let args_clone = tc.arguments.clone();
                            tokio::task::spawn_blocking(move || {
                                exec_search_files(&policy_clone, &args_clone)
                            })
                            .await
                            .unwrap_or_else(|e| format!("Error menjalankan search_files: {e}"))
                        }
                        "git_status" => {
                            let policy_clone = runner.policy.clone();
                            tokio::task::spawn_blocking(move || exec_git_status(&policy_clone))
                                .await
                                .unwrap_or_else(|e| format!("Error menjalankan git_status: {e}"))
                        }
                        "git_diff" => {
                            let policy_clone = runner.policy.clone();
                            let args_clone = tc.arguments.clone();
                            tokio::task::spawn_blocking(move || {
                                exec_git_diff(&policy_clone, &args_clone)
                            })
                            .await
                            .unwrap_or_else(|e| format!("Error menjalankan git_diff: {e}"))
                        }
                        "check_background_command" => {
                            let job_id = tc
                                .arguments
                                .get("job_id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let max_chars = tc
                                .arguments
                                .get("max_chars")
                                .and_then(|v| v.as_u64())
                                .map(|v| v as usize);
                            harness::tools::background::background_job_report(job_id, max_chars)
                        }
                        "list_background_commands" => {
                            harness::tools::background::list_background_jobs()
                        }
                        other => format!("Error: tool '{other}' tidak dikenal."),
                    }
                }
                ToolKind::Write => {
                    let prepared = match tc.name.as_str() {
                        "edit_file" => prepare_edit_file(
                            &mut runner.policy,
                            &mut runner.last_snapshots,
                            &tc.id,
                            &tc.arguments,
                        ),
                        "write_file" => prepare_write_file(
                            &mut runner.policy,
                            &mut runner.last_snapshots,
                            &tc.id,
                            &tc.arguments,
                        ),
                        other => Err(format!("Error: tool '{other}' tidak dikenal.")),
                    };
                    match prepared {
                        Ok(action) => {
                            let rel = action.proposal.relative_path.clone();
                            let (added, removed) = count_diff_stats(&action.proposal.unified_diff);
                            let is_new = action.proposal.is_new_file;
                            let diff_preview: String =
                                action.proposal.unified_diff.chars().take(2600).collect();
                            let mut write_extra = serde_json::json!({
                                "kind": if is_new { "write" } else { "edit" },
                                "path": rel,
                                "added": added,
                                "removed": removed,
                                "diff": diff_preview,
                                "action": if is_new { "create" } else { "edit" },
                                "title": if is_new {
                                    format!("Buat: {rel}")
                                } else {
                                    format!("Ubah: {rel}")
                                },
                            });
                            let allow = if auto_edit {
                                true
                            } else if cli.print_mode {
                                false
                            } else {
                                println!(
                                    "\n=== Diff ({}): {} ===\n{}",
                                    sanitize_terminal_text(&tc.name),
                                    sanitize_terminal_text(&rel),
                                    sanitize_terminal_text(&action.proposal.unified_diff)
                                );
                                let ans = read_line_prompt(
                                    "Terapkan perubahan ini? (y=ya / a=auto-edit / N=tolak): ",
                                )
                                .unwrap_or_default();
                                if ans.eq_ignore_ascii_case("a") {
                                    auto_edit = true;
                                    true
                                } else {
                                    ans.eq_ignore_ascii_case("y")
                                }
                            };
                            let applied_output = if allow {
                                match action.apply(&mut runner.policy) {
                                    Ok((msg, _)) => {
                                        info_println!(
                                            "Perubahan diterapkan: {}",
                                            sanitize_terminal_text(&rel)
                                        );
                                        write_extra["applied"] = serde_json::json!(true);
                                        msg
                                    }
                                    Err(err) => {
                                        eprintln!("Gagal menerapkan '{rel}': {err}");
                                        write_extra["applied"] = serde_json::json!(false);
                                        write_extra["title"] =
                                            serde_json::json!(format!("Gagal: {rel}"));
                                        format!("Error menerapkan '{rel}': {err}")
                                    }
                                }
                            } else if cli.print_mode && !auto_edit {
                                write_extra["applied"] = serde_json::json!(false);
                                write_extra["title"] = serde_json::json!(format!("Ditolak: {rel}"));
                                "Ditolak: mode non-interaktif (-p) tanpa --yes.".to_string()
                            } else {
                                write_extra["applied"] = serde_json::json!(false);
                                write_extra["title"] = serde_json::json!(format!("Ditolak: {rel}"));
                                format!("Ditolak oleh pengguna untuk '{rel}'.")
                            };
                            activity_extra = Some(write_extra);
                            applied_output
                        }
                        Err(err) => {
                            activity_extra = Some(serde_json::json!({
                                "kind": "write",
                                "error": activity_truncate(&err, 300),
                            }));
                            err
                        }
                    }
                }
                ToolKind::Shell => {
                    if tc.name == "stop_background_command" {
                        let job_id = tc
                            .arguments
                            .get("job_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if job_id.is_empty() {
                            "Error: argumen 'job_id' wajib diisi.".to_string()
                        } else if cli.yolo {
                            eprintln!("▸ stop_background_command {job_id} (YOLO)");
                            exec_shell_tool(
                                "stop_background_command",
                                runner.policy.root(),
                                &tc.arguments,
                            )
                            .await
                        } else if cli.print_mode {
                            "Ditolak: stop_background_command tidak diizinkan otomatis pada mode -p.".to_string()
                        } else {
                            println!("\n=== Hentikan Background Job ===\nJob: {job_id}");
                            let ans = read_line_prompt("Hentikan job latar belakang ini? (y/N): ")
                                .unwrap_or_default();
                            if ans.eq_ignore_ascii_case("y") {
                                exec_shell_tool(
                                    "stop_background_command",
                                    runner.policy.root(),
                                    &tc.arguments,
                                )
                                .await
                            } else {
                                "Ditolak oleh pengguna.".to_string()
                            }
                        }
                    } else if tc.name != "run_command" {
                        format!("Error: tool '{}' tidak dikenal.", tc.name)
                    } else {
                        let cmd = tc
                            .arguments
                            .get("command")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if cmd.is_empty() {
                            "Error: argumen 'command' wajib diisi.".to_string()
                        } else {
                            match assess_shell_command(cmd) {
                                CommandSafetyVerdict::Block(reason) => {
                                    format!("Diblokir oleh kebijakan keamanan shell: {reason}")
                                }
                                CommandSafetyVerdict::Warn(reason) => {
                                    if cli.print_mode {
                                        format!(
                                            "Ditolak (-p): perintah berisiko tinggi ({reason})."
                                        )
                                    } else {
                                        println!(
                                            "\n=== Peringatan Perintah Shell ({reason}) ===\n$ {}",
                                            sanitize_terminal_text(cmd)
                                        );
                                        let ans = read_line_prompt(
                                            "Perintah ini berisiko tinggi. Tetap jalankan? (y/N): ",
                                        )
                                        .unwrap_or_default();
                                        if ans.eq_ignore_ascii_case("y") {
                                            tokio::select! {
                                                biased;
                                                _ = cancel_signal.cancelled() => {
                                                    eprintln!("\nPerintah shell dibatalkan oleh pengguna.");
                                                    std::process::exit(130);
                                                }
                                                out = exec_shell_tool(&tc.name, runner.policy.root(), &tc.arguments) => out,
                                            }
                                        } else {
                                            "Ditolak oleh pengguna.".to_string()
                                        }
                                    }
                                }
                                CommandSafetyVerdict::Allow => {
                                    if cli.yolo {
                                        eprintln!("▸ $ {cmd} (YOLO)");
                                        tokio::select! {
                                            biased;
                                            _ = cancel_signal.cancelled() => {
                                                eprintln!("\nPerintah shell dibatalkan oleh pengguna.");
                                                std::process::exit(130);
                                            }
                                            out = exec_shell_tool(&tc.name, runner.policy.root(), &tc.arguments) => out,
                                        }
                                    } else if cli.print_mode {
                                        "Ditolak: run_command tidak diizinkan otomatis pada mode -p."
                                            .to_string()
                                    } else {
                                        println!(
                                            "\n=== Perintah Shell ===\n$ {}",
                                            sanitize_terminal_text(cmd)
                                        );
                                        let ans =
                                            read_line_prompt("Jalankan perintah ini? (y/N): ")
                                                .unwrap_or_default();
                                        if ans.eq_ignore_ascii_case("y") {
                                            tokio::select! {
                                                biased;
                                                _ = cancel_signal.cancelled() => {
                                                    eprintln!("\nPerintah shell dibatalkan oleh pengguna.");
                                                    std::process::exit(130);
                                                }
                                                out = exec_shell_tool(&tc.name, runner.policy.root(), &tc.arguments) => out,
                                            }
                                        } else {
                                            "Ditolak oleh pengguna.".to_string()
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                ToolKind::Agent => {
                    if tc.name != "delegate_task" {
                        format!("Error: tool agen '{}' tidak dikenal.", tc.name)
                    } else {
                        match parse_delegate_task_args(&tc.arguments) {
                            Err(err) => err,
                            Ok(args) => match registry.resolve_adapter(&runner.active_model) {
                                Err(err) => {
                                    format!("Error: gagal menyiapkan model untuk subagent: {err}")
                                }
                                Ok(sub_adapter) => {
                                    let sub_started = std::time::Instant::now();
                                    timings.subagent_calls += 1;
                                    let sub_limit_label = if args.max_steps > 0 {
                                        format!("maks {} langkah", args.max_steps)
                                    } else {
                                        "tanpa batas langkah".to_string()
                                    };
                                    progress.emit(
                                        "subagent_start",
                                        "main",
                                        format!(
                                            "Subagent '{}' dimulai ({sub_limit_label})",
                                            args.label
                                        ),
                                        if args.max_steps > 0 {
                                            Some((1, args.max_steps))
                                        } else {
                                            None
                                        },
                                    );
                                    eprintln!(
                                        "▸ Subagent '{}' berjalan ({sub_limit_label})...",
                                        sanitize_terminal_text(&args.label)
                                    );
                                    let prog = progress.clone();
                                    let label = args.label.clone();
                                    let progress_fn: SubagentProgressFn =
                                        std::sync::Arc::new(move |p: SubagentProgress| {
                                            prog.emit(
                                                "subagent_update",
                                                &label,
                                                if p.max_steps > 0 {
                                                    format!(
                                                        "{} (langkah {}/{})",
                                                        p.detail, p.step, p.max_steps
                                                    )
                                                } else {
                                                    format!("{} (langkah {})", p.detail, p.step)
                                                },
                                                if p.max_steps > 0 {
                                                    Some((p.step, p.max_steps))
                                                } else {
                                                    None
                                                },
                                            );
                                        });
                                    let result = run_readonly_subagent(
                                        sub_adapter.as_ref(),
                                        runner.active_model.clone(),
                                        runner.policy.clone(),
                                        &args.task,
                                        args.max_steps,
                                        &mut cancel_signal,
                                        progress_fn,
                                    )
                                    .await;
                                    Timings::add_ms(
                                        &mut timings.subagent_ms,
                                        sub_started.elapsed(),
                                    );
                                    match result {
                                        Ok(text) => {
                                            progress.emit(
                                                "subagent_end",
                                                "main",
                                                format!("Subagent '{}' selesai", args.label),
                                                None,
                                            );
                                            eprintln!(
                                                "▸ Subagent '{}' selesai",
                                                sanitize_terminal_text(&args.label)
                                            );
                                            text.chars().take(8000).collect()
                                        }
                                        Err(err) => {
                                            progress.emit(
                                                "subagent_end",
                                                "main",
                                                format!("Subagent '{}' gagal: {err}", args.label),
                                                None,
                                            );
                                            format!("Error subagent: {err}")
                                        }
                                    }
                                }
                            },
                        }
                    }
                }
                ToolKind::Unknown => {
                    format!("Error: tool '{}' tidak dikenal.", tc.name)
                }
            };
            Timings::add_ms(&mut timings.tool_ms, tool_started.elapsed());
            let output = finalize_tool_output(output);
            let duration_ms = tool_started.elapsed().as_millis() as u64;
            let end_details = tool_end_details(
                &tc.name,
                &tc.arguments,
                &output,
                duration_ms,
                activity_extra,
            );
            progress.emit_details(
                "tool_end",
                "main",
                format!("{} selesai", sanitize_terminal_text(&tc.name)),
                None,
                end_details,
            );
            runner
                .history
                .push(Message::tool_result(tc.id, tc.name, output));
        }

        if let Ok(meta) = store.save_session(&runner, existing_session_id) {
            existing_session_id = Some(meta.session_id);
            project_id = Some(meta.project_id);
            if let Ok(meter) = UsageMeter::new(&store, build_pricing(&registry)) {
                if cli.budget_usd.is_some() || cli.warn_pct.is_some() {
                    let budget_micro = cli.budget_usd.map(budget_usd_to_micro);
                    let _ =
                        meter.update_project_budget(meta.project_id, budget_micro, cli.warn_pct);
                }
                let _ = meter.record_response(meta.session_id, &response);
                if let Ok(summary) = meter.project_summary(meta.project_id) {
                    if summary.is_budget_exceeded() {
                        eprintln!(
                            "Anggaran proyek terlampaui; menghentikan langkah tool berikutnya."
                        );
                        break;
                    }
                }
            }
        }
    }

    if let Some(response) = final_response.as_ref() {
        if !response.proposals.is_empty() {
            if active_mode == AgentMode::Plan {
                info_println!("Mode PLAN (read-only): usulan diff diabaikan.");
            } else {
                let (valid, blocked) = validate_batch_with_options(
                    &runner.policy,
                    &runner.last_snapshots,
                    &response.proposals,
                    true,
                );
                for (path, err) in &blocked {
                    eprintln!(
                        "Usulan ditolak untuk '{}': {err}",
                        sanitize_terminal_text(path)
                    );
                }
                let mut panel = ReviewPanelState::new(valid, blocked);
                for item in &mut panel.items {
                    if auto_edit {
                        item.decision = ReviewDecision::Accepted;
                        continue;
                    }
                    if cli.print_mode {
                        item.decision = ReviewDecision::Rejected;
                        continue;
                    }
                    println!(
                        "\n=== Diff: {} ===\n{}",
                        sanitize_terminal_text(&item.proposal.relative_path),
                        sanitize_terminal_text(&item.proposal.unified_diff)
                    );
                    let ans =
                        read_line_prompt("Terapkan perubahan ini? (y/N): ").unwrap_or_default();
                    item.decision = if ans.eq_ignore_ascii_case("y") {
                        ReviewDecision::Accepted
                    } else {
                        ReviewDecision::Rejected
                    };
                }
                let report = apply_reviewed_changes(&runner.policy, &panel);
                let applied = report.applied_files();
                if !applied.is_empty() {
                    info_println!("Perubahan diterapkan: {}", applied.join(", "));
                } else if report.failed_files().is_empty() {
                    info_println!("Tidak ada perubahan diterapkan.");
                }
                for (path, err) in report.failed_files() {
                    eprintln!("Gagal menerapkan '{}': {err}", sanitize_terminal_text(path));
                }
                if let Some(sid) = existing_session_id {
                    let _ = store.record_diff_decisions(
                        &mut runner,
                        sid,
                        report.to_decision_records(&panel),
                    );
                }
            }
        }
        let _ = project_id;
    }

    // Final structured output (REA-style machine-readable result) + timings/progress records.
    timings.total_ms = run_started.elapsed().as_millis() as u64;
    let final_text = final_response
        .as_ref()
        .map(|r| r.text.clone())
        .unwrap_or_default();
    let final_model = final_response
        .as_ref()
        .map(|r| r.model_ref.clone())
        .unwrap_or_else(|| runner.active_model.as_id());
    let usage = final_response.as_ref().map(|r| r.usage).unwrap_or_default();
    let proposals: Vec<serde_json::Value> = final_response
        .as_ref()
        .map(|r| {
            r.proposals
                .iter()
                .map(|p| {
                    serde_json::json!({
                        "relative_path": p.relative_path,
                        "proposed_content": p.proposed_content,
                        "rationale": p.rationale,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let timings_json = serde_json::json!({
        "total_ms": timings.total_ms,
        "request_ms": timings.request_ms,
        "tool_ms": timings.tool_ms,
        "subagent_ms": timings.subagent_ms,
        "steps": timings.steps,
        "tool_calls": timings.tool_calls,
        "subagent_calls": timings.subagent_calls,
    });
    match cli.output_format {
        OutputFormat::Json => {
            let payload = serde_json::json!({
                "version": 1,
                "model": final_model,
                "text": final_text,
                "proposals": proposals,
                "usage": {
                    "input_tokens": usage.input_tokens,
                    "output_tokens": usage.output_tokens,
                },
                "session_id": existing_session_id,
                "timings": timings_json,
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_default()
            );
        }
        OutputFormat::Ndjson => {
            let payload = serde_json::json!({
                "type": "final",
                "model": final_model,
                "text": final_text,
                "proposals": proposals,
                "usage": {
                    "input_tokens": usage.input_tokens,
                    "output_tokens": usage.output_tokens,
                },
                "session_id": existing_session_id,
                "timings": timings_json,
            });
            println!("{}", serde_json::to_string(&payload).unwrap_or_default());
        }
        OutputFormat::Text => {}
    }
    progress.emit(
        "done",
        "main",
        format!("Selesai dalam {} ms", timings.total_ms),
        None,
    );
    if cli.timings {
        timings.write_stderr();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_task_without_project_path() {
        let cli = Cli::try_parse_from(["harness", "Perbaiki bug parser"]).expect("parse cli");
        assert_eq!(cli.task.as_deref(), Some("Perbaiki bug parser"));
        assert!(!cli.new_session);
        assert!(!cli.continue_session);
        assert!(cli.files.is_empty());
    }

    #[test]
    fn cli_requires_explicit_continue_to_resume() {
        let def = Cli::try_parse_from(["harness"]).expect("default cli");
        assert!(!def.continue_session);
        let cont = Cli::try_parse_from(["harness", "-c"]).expect("continue cli");
        assert!(cont.continue_session);
    }

    #[test]
    fn cli_parses_effort_and_print_flags() {
        let cli = Cli::try_parse_from([
            "harness",
            "-p",
            "--model",
            "bangunweb:gpt-6.2-sol",
            "--effort",
            "high",
            "Audit parser",
        ])
        .expect("parse cli");
        assert!(cli.print_mode);
        assert_eq!(cli.model.as_deref(), Some("bangunweb:gpt-6.2-sol"));
        assert_eq!(cli.effort.as_deref(), Some("high"));
    }

    #[test]
    fn cli_parses_yolo_and_auto_all_aliases() {
        let cli1 = Cli::try_parse_from(["harness", "--yolo"]).expect("parse --yolo");
        assert!(cli1.yolo);
        let cli2 =
            Cli::try_parse_from(["harness", "--auto-all", "refactor"]).expect("parse --auto-all");
        assert!(cli2.yolo);
        let cli3 =
            Cli::try_parse_from(["harness", "--plan", "audit arsitektur"]).expect("parse --plan");
        assert!(cli3.plan_mode);
        assert_eq!(cli3.task.as_deref(), Some("audit arsitektur"));
    }

    #[test]
    fn blocks_dangerous_project_env_keys_and_strips_single_quote_pair() {
        for key in [
            "OPENSSL_CONF",
            "OPENSSL_MODULES",
            "JAVA_TOOL_OPTIONS",
            "_JAVA_OPTIONS",
            "GOFLAGS",
            "GOPROXY",
            "DOTNET_STARTUP_HOOKS",
            "PSMODULEPATH",
            "OPENAI_API_BASE",
            "OLLAMA_HOST",
            "HARNESS_API_KEY",
            "HARNESS_CUSTOM_FOO",
            "DALANG_API_KEY",
            "DALANG_CUSTOM_FOO",
            "ZDOTDIR",
            "SHELLOPTS",
            "REQUESTS_CA_BUNDLE",
            "TMPDIR",
            "TEMP",
            "TMP",
            "XDG_CONFIG_HOME",
            "CURL_HOME",
            "HOME",
            "USERPROFILE",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "GOOGLE_CLIENT_ID",
            "GOOGLE_OAUTH_CLIENT_SECRET",
            "SECRET_CLIENT",
            "RESEND_API_KEY",
            "SSH_AUTH_SOCK",
            "AWS_PROFILE",
            "GITHUB_TOKEN",
            "FIGMA_API_KEY",
            "KUBECONFIG",
            "DOCKER_HOST",
            "DOCKER_CONFIG",
            "NPM_CONFIG_REGISTRY",
            "MAVEN_OPTS",
            "GRADLE_OPTS",
            "CLOUDSDK_CORE_PROJECT",
            "AZURE_TENANT_ID",
        ] {
            assert!(
                is_blocked_project_env_key(key),
                "expected {key} to be blocked"
            );
        }
        assert!(!is_blocked_project_env_key("MY_APP_PORT"));

        assert_eq!(strip_outer_quotes(r#""hello""#), "hello");
        assert_eq!(strip_outer_quotes("'hello'"), "hello");
        assert_eq!(strip_outer_quotes(r#""'inner'""#), "'inner'");
        assert_eq!(strip_outer_quotes(r#""""double""""#), r#"""double"""#);
        assert_eq!(strip_outer_quotes(r#""mismatched'"#), r#""mismatched'"#);
        assert_eq!(budget_usd_to_micro(1e-9), 1);
        assert_eq!(budget_usd_to_micro(1.25), 1_250_000);
    }
}
