//! Readiness diagnostics (`harness --doctor` / TUI `/doctor`), inspired by REA's Doctor: every
//! check reports status, evidence, and a concrete remediation when something is missing.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::context::policy::{is_sensitive_rel_path, ContextPolicy};
use crate::extensions::ExtensionManager;
use crate::provider::registry::{env_var_for_provider, ProviderRegistry};
use crate::provider::{is_allowed_provider_base_url, ModelRef, ReasoningEffort};
use crate::session::restore::SessionStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

impl CheckStatus {
    pub fn label(self) -> &'static str {
        match self {
            CheckStatus::Ok => "OK",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorCheck {
    pub id: String,
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remediation: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DoctorSummary {
    pub ok: usize,
    pub warn: usize,
    pub fail: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub version: u32,
    pub healthy: bool,
    pub summary: DoctorSummary,
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    /// Human-readable report with one line per check and remediation hints.
    pub fn to_text(&self, root: &Path) -> String {
        let mut out = format!("Harness Doctor — {}\n", crate::display_root(root));
        for check in &self.checks {
            out.push_str(&format!(
                "[{:<4}] {:<18}: {}",
                check.status.label(),
                check.name,
                check.detail
            ));
            if let Some(rem) = &check.remediation {
                out.push_str(&format!("\n       ↳ {rem}"));
            }
            out.push('\n');
        }
        out.push_str(&format!(
            "Ringkasan: {} OK · {} WARN · {} FAIL{}",
            self.summary.ok,
            self.summary.warn,
            self.summary.fail,
            if self.healthy {
                ""
            } else {
                " — perbaiki item FAIL sebelum melanjutkan"
            }
        ));
        out
    }

    /// Single-line summary for the TUI callout.
    pub fn to_compact(&self) -> String {
        let items: Vec<String> = self
            .checks
            .iter()
            .map(|c| format!("{}={}", c.id, c.status.label()))
            .collect();
        format!(
            "Doctor: {} OK · {} WARN · {} FAIL | {}",
            self.summary.ok,
            self.summary.warn,
            self.summary.fail,
            items.join(" · ")
        )
    }
}

fn push_check(
    checks: &mut Vec<DoctorCheck>,
    id: &str,
    name: &str,
    status: CheckStatus,
    detail: impl Into<String>,
    remediation: Option<String>,
) {
    checks.push(DoctorCheck {
        id: id.to_string(),
        name: name.to_string(),
        status,
        detail: detail.into(),
        remediation,
    });
}

/// Runs all readiness checks. Never panics and performs no network requests.
pub fn run_doctor(
    root: &Path,
    registry: &ProviderRegistry,
    extensions: &ExtensionManager,
    model: &ModelRef,
    _effort: Option<ReasoningEffort>,
) -> DoctorReport {
    let mut checks = Vec::new();

    // 1. Workspace root & indexed files.
    match ContextPolicy::new(root) {
        Ok(policy) => {
            let files = policy.discover_project_files();
            push_check(
                &mut checks,
                "workspace",
                "Workspace",
                CheckStatus::Ok,
                format!(
                    "{} · {} file terindeks",
                    crate::display_root(policy.root()),
                    files.len()
                ),
                None,
            );
        }
        Err(err) => push_check(
            &mut checks,
            "workspace",
            "Workspace",
            CheckStatus::Fail,
            format!("root tidak valid: {err}"),
            Some("Jalankan harness di dalam direktori proyek yang ada.".into()),
        ),
    }

    // 2. Config directory (the one backing the provided ExtensionManager).
    let config_dir = extensions.config_dir().to_path_buf();
    if config_dir.as_os_str().is_empty() {
        push_check(
            &mut checks,
            "config_dir",
            "Direktori config",
            CheckStatus::Warn,
            "belum ditentukan (HOME/USERPROFILE kosong)",
            Some("Set env HOME (Unix) atau USERPROFILE (Windows).".into()),
        );
    } else if config_dir.is_dir() {
        push_check(
            &mut checks,
            "config_dir",
            "Direktori config",
            CheckStatus::Ok,
            crate::display_root(&config_dir).to_string(),
            None,
        );
    } else {
        push_check(
            &mut checks,
            "config_dir",
            "Direktori config",
            CheckStatus::Warn,
            format!("{} belum ada", crate::display_root(&config_dir)),
            Some(
                "Akan dibuat otomatis saat `harness auth login` pertama atau F5 /connect di TUI."
                    .into(),
            ),
        );
    }

    // 3. Local state database.
    let db_path = crate::brand::project_state_db_path(root);
    if db_path.is_file() {
        let sessions = SessionStore::open(&db_path)
            .ok()
            .and_then(|store| store.list_sessions(root).ok())
            .map(|list| list.len());
        match sessions {
            Some(count) => push_check(
                &mut checks,
                "state_db",
                "State DB",
                CheckStatus::Ok,
                format!("{} · {count} sesi tersimpan", crate::display_root(&db_path)),
                None,
            ),
            None => push_check(
                &mut checks,
                "state_db",
                "State DB",
                CheckStatus::Warn,
                format!("{} ada tetapi gagal dibaca", crate::display_root(&db_path)),
                Some("Periksa izin file atau hapus .harness/state.db jika rusak (riwayat sesi akan hilang).".into()),
            ),
        }
    } else {
        push_check(
            &mut checks,
            "state_db",
            "State DB",
            CheckStatus::Warn,
            "belum ada (dibuat otomatis saat sesi pertama)",
            None,
        );
    }

    // 4. Provider base URL.
    let provider = model.provider.as_str();
    let env_var = env_var_for_provider(provider);
    match registry.provider_base_url(provider) {
        Some(base_url) if is_allowed_provider_base_url(&base_url) => push_check(
            &mut checks,
            "provider_url",
            "Provider URL",
            CheckStatus::Ok,
            format!("{provider} → {base_url}"),
            None,
        ),
        Some(base_url) => push_check(
            &mut checks,
            "provider_url",
            "Provider URL",
            CheckStatus::Fail,
            format!("{provider} → {base_url} (tidak valid: wajib https:// atau http:// loopback)"),
            Some("Perbaiki base URL lewat F5 /connect atau daftarkan provider kustom.".into()),
        ),
        None => push_check(
            &mut checks,
            "provider_url",
            "Provider URL",
            CheckStatus::Fail,
            format!("provider '{provider}' belum terdaftar"),
            Some(
                "Pilih provider bawaan lewat `harness auth login` atau F5 /connect di TUI.".into(),
            ),
        ),
    }

    // 5. Provider credentials (never prints the secret).
    if registry.has_api_key(provider) {
        push_check(
            &mut checks,
            "provider_auth",
            "Provider auth",
            CheckStatus::Ok,
            format!("API key tersedia [REDACTED] ({env_var} / ~/.harness/.env)"),
            None,
        );
    } else {
        push_check(
            &mut checks,
            "provider_auth",
            "Provider auth",
            CheckStatus::Fail,
            format!("API key untuk '{provider}' belum diatur"),
            Some(format!(
                "Jalankan `harness auth login {provider}` (atau set env {env_var})."
            )),
        );
    }

    // 6. Active model metadata.
    match registry.find_model(model) {
        Some(entry) => push_check(
            &mut checks,
            "model",
            "Model aktif",
            CheckStatus::Ok,
            format!(
                "{} · {} · effort: {}",
                entry.id,
                entry.context_summary(),
                entry.effort.compact_badge()
            ),
            None,
        ),
        None if registry.get(provider).is_some()
            || provider == "openai"
            || provider == "anthropic" =>
        {
            push_check(
                &mut checks,
                "model",
                "Model aktif",
                CheckStatus::Warn,
                format!("{} belum dimuat metadatanya", model.as_id()),
                Some("Jalankan /models (F6) untuk memuat daftar model & effort asli.".into()),
            )
        }
        None => push_check(
            &mut checks,
            "model",
            "Model aktif",
            CheckStatus::Fail,
            format!("{} tidak dapat di-resolve", model.as_id()),
            Some("Pilih model dari provider terdaftar lewat /models (F6).".into()),
        ),
    }

    // 7. Website login/session gate.
    let web_cfg = if config_dir.as_os_str().is_empty() {
        None
    } else {
        crate::extensions::load_web_sync_config(&config_dir)
    };
    match web_cfg {
        Some(cfg) if cfg.google_linked => push_check(
            &mut checks,
            "web_login",
            "Login web",
            CheckStatus::Ok,
            format!(
                "aktif{}",
                cfg.email
                    .as_deref()
                    .map(|e| format!(" ({e})"))
                    .unwrap_or_default()
            ),
            None,
        ),
        Some(_) => push_check(
            &mut checks,
            "web_login",
            "Login web",
            CheckStatus::Warn,
            "sesi web ada tetapi akun belum tertaut Google",
            Some("Jalankan `harness --login-web` bila ingin sinkronisasi plugin.".into()),
        ),
        None => push_check(
            &mut checks,
            "web_login",
            "Login web (opsional)",
            CheckStatus::Ok,
            "tidak login — tidak diperlukan; API key cukup lewat `harness auth login`",
            Some("Opsional: `harness --login-web` untuk sinkronisasi plugin dari website.".into()),
        ),
    }

    // 8. Extensions summary.
    let (mcp_cnt, plug_cnt, skill_cnt) = extensions.active_counts();
    let oauth_cnt = extensions.connected_oauth_count();
    push_check(
        &mut checks,
        "extensions",
        "Ekstensi",
        CheckStatus::Ok,
        format!(
            "{mcp_cnt} MCP aktif · {plug_cnt} plugin · {skill_cnt} skill · {oauth_cnt} OAuth terhubung"
        ),
        None,
    );

    // 9. Path/secret policy sanity.
    if is_sensitive_rel_path(".env") && is_sensitive_rel_path(".git/config") {
        push_check(
            &mut checks,
            "policy",
            "Kebijakan path",
            CheckStatus::Ok,
            "proteksi .env/.git/.harness/.dalang & file sensitif aktif",
            None,
        );
    } else {
        push_check(
            &mut checks,
            "policy",
            "Kebijakan path",
            CheckStatus::Fail,
            "kebijakan file sensitif tidak aktif",
            Some("Laporkan sebagai bug keamanan.".into()),
        );
    }

    // 10. Git availability (affects git_status/git_diff tools).
    match std::process::Command::new("git").arg("--version").output() {
        Ok(out) if out.status.success() => {
            let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
            push_check(
                &mut checks,
                "git",
                "Git",
                CheckStatus::Ok,
                if version.is_empty() {
                    "git tersedia".into()
                } else {
                    version
                },
                None,
            );
        }
        _ => push_check(
            &mut checks,
            "git",
            "Git",
            CheckStatus::Warn,
            "git tidak ditemukan di PATH",
            Some("Pasang git agar tool git_status/git_diff berfungsi.".into()),
        ),
    }

    let mut summary = DoctorSummary::default();
    for check in &checks {
        match check.status {
            CheckStatus::Ok => summary.ok += 1,
            CheckStatus::Warn => summary.warn += 1,
            CheckStatus::Fail => summary.fail += 1,
        }
    }
    DoctorReport {
        version: 1,
        healthy: summary.fail == 0,
        summary,
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_reports_structured_checks_and_json() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let mut registry = ProviderRegistry::load_from(cfg.clone());
        registry
            .upsert_provider(
                "doctorprov",
                "https://api.example.com/v1",
                Some("test-key"),
                vec![],
            )
            .unwrap();
        let extensions = ExtensionManager::load_from(cfg, None, vec![]);
        let model = ModelRef::new("doctorprov", "m1");
        let report = run_doctor(dir.path(), &registry, &extensions, &model, None);
        assert_eq!(report.version, 1);
        assert!(report.healthy, "expected healthy report: {report:?}");
        let auth = report
            .checks
            .iter()
            .find(|c| c.id == "provider_auth")
            .unwrap();
        assert_eq!(auth.status, CheckStatus::Ok);
        assert!(!auth.detail.contains("test-key"), "secret must be redacted");
        let json = report.to_json();
        assert_eq!(json["version"], 1);
        assert_eq!(json["healthy"], true);
        assert!(json["checks"].as_array().unwrap().len() >= 9);
        let text = report.to_text(dir.path());
        assert!(text.contains("[OK"));
        assert!(text.contains("Ringkasan:"));
        assert!(report.to_compact().contains("provider_auth=OK"));
    }

    #[test]
    fn doctor_flags_missing_credentials_and_bad_provider() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let registry = ProviderRegistry::load_from(cfg.clone());
        let extensions = ExtensionManager::load_from(cfg, None, vec![]);
        // Unknown provider -> provider_url + model fail; web login warns.
        let report = run_doctor(
            dir.path(),
            &registry,
            &extensions,
            &ModelRef::new("tidak-ada", "x"),
            None,
        );
        assert!(!report.healthy);
        let by_id = |id: &str| report.checks.iter().find(|c| c.id == id).unwrap();
        assert_eq!(by_id("provider_url").status, CheckStatus::Fail);
        assert!(by_id("provider_url").remediation.is_some());
        assert_eq!(by_id("model").status, CheckStatus::Fail);
        assert_eq!(by_id("web_login").status, CheckStatus::Ok);
    }
}
