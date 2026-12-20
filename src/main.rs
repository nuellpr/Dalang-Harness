use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use clap::Parser;
use dalang::activity::{ProgressEmitter, Timings};
use dalang::change::apply::apply_reviewed_changes;
use dalang::change::proposal::validate_batch_with_options;
use dalang::context::policy::ContextPolicy;
use dalang::extensions::mcp::call_mcp_tool;
use dalang::extensions::ExtensionManager;
use dalang::provider::registry::ProviderRegistry;
use dalang::provider::{Message, ModelRef, ReasoningEffort};
use dalang::session::restore::SessionStore;
use dalang::session::run::{cancel_pair, SessionRunner};
use dalang::session::subagent::{
    parse_delegate_task_args, run_readonly_subagent, SubagentProgress, SubagentProgressFn,
};
use dalang::session::switch::{apply_model_switch, prepare_model_switch};
use dalang::tools::{
    assess_shell_command, build_agent_system_prompt_for_mode, builtin_tool_definitions_for_mode,
    classify_tool, exec_git_diff, exec_git_status, exec_list_files, exec_read_file,
    exec_run_command, exec_search_files, prepare_edit_file, prepare_write_file,
    resolve_at_file_mentions, AgentMode, CommandSafetyVerdict, ToolKind,
};
use dalang::ui::app::run_interactive_tui;
use dalang::ui::budget::evaluate_budget_view;
use dalang::ui::review::{ReviewDecision, ReviewPanelState};
use dalang::usage::meter::{PricingTable, UsageMeter};
use dalang::{display_root, resolve_project_root, sanitize_terminal_text};

#[derive(Debug, Parser)]
#[command(
    name = "dalang",
    version,
    about = "Satu Dalang, semua model — jalankan tugas AI di folder proyek aktif",
    before_help = dalang::ui::logo::CLI_LOGO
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

    /// Lokasi database lokal SQLite (default: .dalang/state.db di root proyek)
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

    /// Simpan token login dari website Dalang (https://dalangharness.web.id/plugins -> Ekspor Config)
    #[arg(long = "login-web")]
    pub login_web: bool,

    /// Token sesi CLI dari website Dalang untuk --login-web (atau env DALANG_WEB_TOKEN;
    /// lebih aman karena tidak muncul di daftar proses maupun riwayat shell)
    #[arg(long = "web-token", env = "DALANG_WEB_TOKEN", hide_env_values = true)]
    pub web_token: Option<String>,

    /// URL server website Dalang (default: https://dalangharness.web.id)
    #[arg(long = "web-url", default_value = "https://dalangharness.web.id")]
    pub web_url: String,

    /// Sinkronkan plugin & MCP aktif dari akun website Dalang ke CLI lokal
    #[arg(long = "sync-plugins")]
    pub sync_plugins: bool,

    /// Hapus sesi login website Dalang lokal (~/.dalang/web_sync.json)
    #[arg(long = "logout-web")]
    pub logout_web: bool,

    /// Jalankan pemeriksaan kesiapan (doctor) lalu keluar; pakai --output-format json untuk JSON
    #[arg(long = "doctor")]
    pub doctor: bool,

    /// Tampilkan katalog tool bawaan + MCP native lalu keluar
    #[arg(long = "list-tools")]
    pub list_tools: bool,

    /// Ekspor sesi tersimpan (terbaru, atau --session-id) ke bundel JSON lalu keluar
    #[arg(long = "export-session", value_name = "FILE")]
    pub export_session: Option<PathBuf>,

    /// Impor bundel sesi JSON sebagai sesi baru lalu keluar (lanjutkan dengan `dalang -c`)
    #[arg(long = "import-session", value_name = "FILE")]
    pub import_session: Option<PathBuf>,

    /// ID sesi untuk --export-session (default: sesi terbaru proyek)
    #[arg(long = "session-id")]
    pub session_id: Option<i64>,

    /// Format output untuk mode cetak/doctor/list-tools: text, json, atau ndjson (event per baris)
    #[arg(long = "output-format", value_enum, default_value_t = OutputFormat::Text)]
    pub output_format: OutputFormat,

    /// Tulis event progres JSON Lines ke stderr ({"dalang_progress":{...}})
    #[arg(long = "progress")]
    pub progress: bool,

    /// Tulis ringkasan timing JSON ke stderr di akhir eksekusi ({"dalang_timings":{...}})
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

fn load_dotenv_if_present(root: &std::path::Path) {
    // Load user-owned global ~/.dalang/.env FIRST, then project .env with blocklist.
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        load_dotenv_file(&PathBuf::from(home).join(".dalang").join(".env"), false);
    }
    load_dotenv_file(&root.join(".env"), true);
}

fn build_pricing(registry: &ProviderRegistry) -> PricingTable {
    let mut table = PricingTable::with_defaults();
    registry.augment_pricing(&mut table);
    table
}

fn main() {
    let cli = Cli::parse();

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

async fn ensure_google_web_login(cli: &Cli) -> Result<(), String> {
    let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
        return Err("Direktori konfigurasi ~/.dalang tidak ditemukan.".into());
    };
    if let Some(mut cfg) = dalang::extensions::load_web_sync_config(&cfg_dir) {
        if cfg.google_linked {
            // Revalidate the cached session with the server so revoked/logged-out tokens stop
            // working; fall back to the cached session only when the server is unreachable.
            match dalang::extensions::check_web_login(&cfg.base_url, &cfg.token).await {
                dalang::extensions::WebLoginCheck::Valid(info) if info.google_linked => {
                    return Ok(());
                }
                dalang::extensions::WebLoginCheck::Valid(_) => {
                    let _ = dalang::extensions::remove_web_sync_config(&cfg_dir);
                }
                dalang::extensions::WebLoginCheck::Rejected(reason) => {
                    eprintln!("Sesi login web tidak lagi valid ({reason}). Silakan login ulang.");
                    let _ = dalang::extensions::remove_web_sync_config(&cfg_dir);
                }
                dalang::extensions::WebLoginCheck::Unreachable(_) => {
                    // Offline grace: server unreachable, keep using cached Google-linked session.
                    return Ok(());
                }
            }
        } else if let Ok(info) =
            dalang::extensions::verify_web_login_details(&cfg.base_url, &cfg.token).await
        {
            if info.google_linked {
                cfg.google_linked = true;
                cfg.email = Some(info.email);
                let _ = dalang::extensions::save_web_sync_config(&cfg_dir, &cfg);
                return Ok(());
            }
        }
    }
    if cli.print_mode {
        return Err(
            "Masuk pertama kali ke Dalang Harness wajib login menggunakan akun Google yang terkait dengan website. Jalankan `dalang --login-web` terlebih dahulu."
                .into(),
        );
    }
    println!("\n=== Login Google Wajib (Pertama Kali) ===");
    println!(
        "Masuk ke Dalang Harness memerlukan akun Google yang terhubung dengan {}.",
        cli.web_url
    );
    let (cfg, email) = dalang::extensions::run_web_google_login_with_hook(
        &cli.web_url,
        true,
        |url| {
            println!(
                "Membuka browser untuk login Google...\nJika browser tidak terbuka otomatis, buka URL berikut:\n  {url}\nMenunggu konfirmasi login Google..."
            );
        },
    )
    .await?;
    dalang::extensions::save_web_sync_config(&cfg_dir, &cfg)
        .map_err(|e| format!("Gagal menyimpan sesi login Google: {e}"))?;
    println!("Berhasil masuk dengan Google sebagai {email}.\n");
    Ok(())
}

async fn async_main(cli: Cli, root: PathBuf) {
    let registry = ProviderRegistry::load_default();
    let mut extensions = ExtensionManager::load_default(Some(&root));

    // REA-style readiness diagnostics and tool catalog: local-only, no login required.
    if cli.doctor {
        let model = cli
            .model
            .as_deref()
            .and_then(|raw| ModelRef::parse(raw).ok())
            .unwrap_or_else(|| registry.default_model());
        let report = dalang::doctor::run_doctor(&root, &registry, &extensions, &model, None);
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
        let builtin = dalang::tools::builtin_tool_definitions();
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

    if cli.logout_web {
        let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
            eprintln!("Direktori konfigurasi ~/.dalang tidak ditemukan.");
            std::process::exit(1);
        };
        match dalang::extensions::remove_web_sync_config(&cfg_dir) {
            Ok(true) => println!("Sesi login Dalang Web lokal telah dihapus."),
            Ok(false) => println!("Belum ada sesi login Dalang Web yang tersimpan."),
            Err(err) => {
                eprintln!("Gagal menghapus sesi login web: {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    if cli.login_web {
        let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
            eprintln!("Direktori konfigurasi ~/.dalang tidak ditemukan.");
            std::process::exit(1);
        };
        let (cfg, email) = match cli.web_token.clone().filter(|t| !t.trim().is_empty()) {
            Some(raw_token) => {
                let token = raw_token.trim().to_string();
                match dalang::extensions::verify_web_login_details(&cli.web_url, &token).await {
                    Ok(info) if info.google_linked => (
                        dalang::extensions::WebSyncConfig {
                            base_url: cli.web_url.clone(),
                            token,
                            email: Some(info.email.clone()),
                            google_linked: true,
                        },
                        info.email,
                    ),
                    Ok(_) => {
                        eprintln!(
                            "Akun website belum tertaut dengan Google. Masuk menggunakan Google di {} atau jalankan `dalang --login-web` tanpa token.",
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
            None => match dalang::extensions::run_web_google_login_with_hook(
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
        if let Err(err) = dalang::extensions::save_web_sync_config(&cfg_dir, &cfg) {
            eprintln!("Gagal menyimpan token sinkronisasi: {err}");
            std::process::exit(1);
        }
        println!("Berhasil masuk ke Dalang Web dengan Google sebagai {email}.");
        if !cli.sync_plugins {
            println!("Jalankan `dalang --sync-plugins` untuk menyinkronkan plugin akun Anda.");
            return;
        }
    }

    if cli.sync_plugins {
        let Some(cfg_dir) = ExtensionManager::default_config_dir() else {
            eprintln!("Direktori konfigurasi ~/.dalang tidak ditemukan.");
            std::process::exit(1);
        };
        let Some(cfg) = dalang::extensions::load_web_sync_config(&cfg_dir) else {
            eprintln!("Belum login ke Dalang Web. Jalankan `DALANG_WEB_TOKEN=<TOKEN> dalang --login-web` (atau `dalang --login-web` untuk login Google) terlebih dahulu.");
            std::process::exit(1);
        };
        match dalang::extensions::sync_plugins_from_web(&mut extensions, &cfg.base_url, &cfg.token)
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
        .unwrap_or_else(|| root.join(".dalang").join("state.db"));
    let mut store = match SessionStore::open(&db_path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Gagal membuka penyimpanan lokal: {err}");
            std::process::exit(1);
        }
    };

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
                            dalang::extensions::atomic_write_file(&target, json.as_bytes(), false)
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
        let bundle: dalang::session::restore::SessionBundle = match serde_json::from_str(&raw) {
            Ok(bundle) => bundle,
            Err(err) => {
                eprintln!("Bundel sesi tidak valid: {err}");
                std::process::exit(1);
            }
        };
        match store.import_session_bundle(&root, &bundle) {
            Ok(meta) => {
                println!(
                    "Sesi diimpor sebagai #{} ({} pesan). Lanjutkan dengan `dalang -c` atau buka TUI `dalang`.",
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

    if let Err(err) = ensure_google_web_login(&cli).await {
        eprintln!("{err}");
        std::process::exit(1);
    }

    let (mut runner, mut existing_session_id, mut project_id) =
        if cli.continue_session && !cli.new_session {
            match store.restore_latest(&root) {
                Ok(Some(restored)) => {
                    if cli.task.is_some() {
                        let msg = format!(
                            "Melanjutkan sesi terakhir proyek ({} pesan tersimpan).",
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

    info_println!("Dalang — Satu Dalang, semua model");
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
    let max_cli_steps: usize = if cli.yolo { 48 } else { 12 };
    let progress = std::sync::Arc::new(ProgressEmitter::new(cli.progress));
    let mut timings = Timings::default();
    let run_started = std::time::Instant::now();
    let output_format = cli.output_format;

    info_println!("\n--- Jawaban ({}) ---", runner.active_model);
    for step in 0..max_cli_steps {
        progress.emit(
            "request",
            "main",
            format!(
                "Mengirim ke {} (langkah {}/{})",
                runner.active_model,
                step + 1,
                max_cli_steps
            ),
            Some((step + 1, max_cli_steps)),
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
            Some((step + 1, max_cli_steps)),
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
                role: dalang::provider::Role::Assistant,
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
                                    let snippet: String = output.chars().take(6000).collect();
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
                        res = call_mcp_tool(&srv, &orig_tool, tc.arguments) => res,
                    };
                    match mcp_res {
                        Ok(res) => res.chars().take(6000).collect(),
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
                            res = call_mcp_tool(&srv, &orig_tool, tc.arguments) => res,
                        };
                        match mcp_res {
                            Ok(res) => res.chars().take(6000).collect(),
                            Err(err) => format!("Error: {err}"),
                        }
                    } else {
                        "Ditolak pengguna: eksekusi tool MCP tidak diizinkan.".to_string()
                    }
                };
                runner
                    .history
                    .push(Message::tool_result(tc.id, tc.name, output));
                continue;
            }
            timings.tool_calls += 1;
            let tool_started = std::time::Instant::now();
            progress.emit(
                "tool_start",
                "main",
                format!("Menjalankan {}", sanitize_terminal_text(&tc.name)),
                Some((step + 1, max_cli_steps)),
            );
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
                            if allow {
                                match action.apply(&mut runner.policy) {
                                    Ok((msg, _)) => {
                                        info_println!(
                                            "Perubahan diterapkan: {}",
                                            sanitize_terminal_text(&rel)
                                        );
                                        msg
                                    }
                                    Err(err) => {
                                        eprintln!("Gagal menerapkan '{rel}': {err}");
                                        format!("Error menerapkan '{rel}': {err}")
                                    }
                                }
                            } else if cli.print_mode && !auto_edit {
                                "Ditolak: mode non-interaktif (-p) tanpa --yes.".to_string()
                            } else {
                                format!("Ditolak oleh pengguna untuk '{rel}'.")
                            }
                        }
                        Err(err) => err,
                    }
                }
                ToolKind::Shell => {
                    if tc.name != "run_command" {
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
                                                out = exec_run_command(runner.policy.root(), &tc.arguments) => out,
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
                                            out = exec_run_command(runner.policy.root(), &tc.arguments) => out,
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
                                                out = exec_run_command(runner.policy.root(), &tc.arguments) => out,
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
                                    progress.emit(
                                        "subagent_start",
                                        "main",
                                        format!(
                                            "Subagent '{}' dimulai (maks {} langkah)",
                                            args.label, args.max_steps
                                        ),
                                        Some((1, args.max_steps)),
                                    );
                                    eprintln!(
                                        "▸ Subagent '{}' berjalan (maks {} langkah)...",
                                        sanitize_terminal_text(&args.label),
                                        args.max_steps
                                    );
                                    let prog = progress.clone();
                                    let label = args.label.clone();
                                    let progress_fn: SubagentProgressFn =
                                        std::sync::Arc::new(move |p: SubagentProgress| {
                                            prog.emit(
                                                "subagent_update",
                                                &label,
                                                format!(
                                                    "{} (langkah {}/{})",
                                                    p.detail, p.step, p.max_steps
                                                ),
                                                Some((p.step, p.max_steps)),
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
            progress.emit(
                "tool_end",
                "main",
                format!("{} selesai", sanitize_terminal_text(&tc.name)),
                None,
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

        if step + 1 == max_cli_steps {
            eprintln!("Batas {max_cli_steps} langkah tool tercapai.");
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
        let cli = Cli::try_parse_from(["dalang", "Perbaiki bug parser"]).expect("parse cli");
        assert_eq!(cli.task.as_deref(), Some("Perbaiki bug parser"));
        assert!(!cli.new_session);
        assert!(!cli.continue_session);
        assert!(cli.files.is_empty());
    }

    #[test]
    fn cli_requires_explicit_continue_to_resume() {
        let def = Cli::try_parse_from(["dalang"]).expect("default cli");
        assert!(!def.continue_session);
        let cont = Cli::try_parse_from(["dalang", "-c"]).expect("continue cli");
        assert!(cont.continue_session);
    }

    #[test]
    fn cli_parses_effort_and_print_flags() {
        let cli = Cli::try_parse_from([
            "dalang",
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
        let cli1 = Cli::try_parse_from(["dalang", "--yolo"]).expect("parse --yolo");
        assert!(cli1.yolo);
        let cli2 =
            Cli::try_parse_from(["dalang", "--auto-all", "refactor"]).expect("parse --auto-all");
        assert!(cli2.yolo);
        let cli3 =
            Cli::try_parse_from(["dalang", "--plan", "audit arsitektur"]).expect("parse --plan");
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
