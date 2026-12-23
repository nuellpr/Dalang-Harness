//! Background shell command manager (opencode-style background jobs).
//!
//! Commands start immediately, stream stdout/stderr into a bounded tail buffer
//! (64 KB) and keep running while the agent continues. Jobs can be inspected,
//! listed and stopped via dedicated tools, TUI `/bg` + `/jobs`, or monitor view.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{assess_shell_command, CommandSafetyVerdict, SCRUBBED_PROVIDER_ENV_VARS};

const MAX_BG_JOBS: usize = 8;
const MAX_BG_TOTAL_JOBS: usize = 32;
const MAX_BG_OUTPUT_BYTES: usize = 51_200;
const DEFAULT_REPORT_CHARS: usize = 51_200;
const MAX_REPORT_CHARS: usize = 51_200;

#[derive(Debug, Clone, PartialEq, Eq)]
enum JobStatus {
    Running,
    Exited(i32),
    Killed,
    Failed(String),
}

impl JobStatus {
    fn label(&self) -> String {
        match self {
            JobStatus::Running => "RUNNING".to_string(),
            JobStatus::Exited(0) => "EXITED (0)".to_string(),
            JobStatus::Exited(code) => format!("EXITED ({code})"),
            JobStatus::Killed => "KILLED".to_string(),
            JobStatus::Failed(err) => format!("FAILED ({err})"),
        }
    }

    fn is_running(&self) -> bool {
        matches!(self, JobStatus::Running)
    }
}

pub(crate) fn jobs_dir() -> PathBuf {
    crate::brand::config_dir()
        .map(|d| d.join("jobs"))
        .unwrap_or_else(|| std::env::temp_dir().join("harness-jobs"))
}

pub(crate) fn read_log_tail(path: &Path) -> (String, u64, bool) {
    let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let Ok(mut file) = File::open(path) else {
        return (String::new(), len, false);
    };
    let truncated = len > MAX_BG_OUTPUT_BYTES as u64;
    if truncated {
        let _ = file.seek(SeekFrom::Start(len - MAX_BG_OUTPUT_BYTES as u64));
    }
    let mut buf = Vec::new();
    let _ = file.read_to_end(&mut buf);
    (String::from_utf8_lossy(&buf).to_string(), len, truncated)
}

struct BackgroundJob {
    id: String,
    command: String,
    pid: Option<u32>,
    started_at: Instant,
    status: Mutex<JobStatus>,
    log_path: PathBuf,
}

impl BackgroundJob {
    fn elapsed_secs(&self) -> f32 {
        self.started_at.elapsed().as_secs_f32()
    }

    fn status_snapshot(&self) -> JobStatus {
        self.status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| JobStatus::Failed("status lock poisoned".into()))
    }
}

#[derive(Default)]
struct Registry {
    next_id: u64,
    jobs: Vec<Arc<BackgroundJob>>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

#[derive(Debug, Clone)]
pub struct BackgroundJobInfo {
    pub id: String,
    pub command: String,
    pub status: String,
    pub running: bool,
    pub pid: Option<u32>,
    pub elapsed_secs: f32,
    pub output_tail: String,
    pub total_bytes: u64,
    pub truncated: bool,
}

fn find_job(id: &str) -> Option<Arc<BackgroundJob>> {
    let key = id.trim();
    registry()
        .lock()
        .ok()?
        .jobs
        .iter()
        .find(|j| j.id == key)
        .cloned()
}

/// Terminates a process tree by PID (used by GUI stop-chat and background jobs).
pub fn terminate_pid(pid: u32) {
    kill_pid_tree(pid);
}

fn kill_pid_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn build_background_command(cmd_str: &str, root: &Path) -> Command {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("powershell");
        c.arg("-NoProfile").arg("-Command").arg(cmd_str);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd_str);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        c
    };
    for key in SCRUBBED_PROVIDER_ENV_VARS {
        cmd.env_remove(key);
    }
    for (k, _) in std::env::vars_os() {
        let lossy = k.to_string_lossy();
        let upper = lossy.to_ascii_uppercase();
        if super::is_scrubbed_dynamic_env(&lossy) || upper.starts_with("GIT_") {
            cmd.env_remove(&k);
        }
    }
    cmd.current_dir(super::normalize_windows_cwd(root))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

/// Detects long-running dev-server / watcher commands that must not block the
/// agent turn. They are automatically promoted to background jobs.
pub fn is_long_running_server_command(cmd_str: &str) -> bool {
    let lower = cmd_str.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    const MARKERS: [&str; 36] = [
        "npm run dev",
        "npm run start",
        "npm run serve",
        "npm run watch",
        "npm start",
        "pnpm dev",
        "pnpm start",
        "pnpm run dev",
        "yarn dev",
        "yarn start",
        "yarn serve",
        "bun dev",
        "bun run dev",
        "bun start",
        "next dev",
        "nuxt dev",
        "astro dev",
        "remix vite:dev",
        "ng serve",
        "uvicorn",
        "gunicorn",
        "flask run",
        "python -m http.server",
        "python3 -m http.server",
        "php artisan serve",
        "rails server",
        "rails s",
        "docker compose up",
        "docker-compose up",
        "cargo watch",
        "nodemon",
        "hugo server",
        "jekyll serve",
        "mkdocs serve",
        "expo start",
        "http-server",
    ];
    if MARKERS.iter().any(|m| lower.contains(m)) {
        return true;
    }
    if lower.contains("vite") && !lower.contains("build") {
        return true;
    }
    if lower.contains("live-server")
        || lower.contains("webpack serve")
        || lower.contains("webpack-dev-server")
    {
        return true;
    }
    false
}

/// Starts a shell command in the background and returns a job id immediately.
pub fn start_background_command(
    root: &Path,
    cmd_str: &str,
    timeout_secs: Option<u64>,
) -> Result<String, String> {
    let cmd_str = cmd_str.trim();
    if cmd_str.is_empty() {
        return Err("argumen 'command' wajib diisi.".to_string());
    }
    if let CommandSafetyVerdict::Block(reason) = assess_shell_command(cmd_str) {
        return Err(format!(
            "perintah diblokir oleh kebijakan keamanan shell ({reason})."
        ));
    }

    let job_id = {
        let mut reg = registry()
            .lock()
            .map_err(|_| "gagal mengunci registry background job".to_string())?;
        let running = reg
            .jobs
            .iter()
            .filter(|j| j.status_snapshot().is_running())
            .count();
        if running >= MAX_BG_JOBS {
            return Err(format!(
                "batas maksimal {MAX_BG_JOBS} job latar belakang yang berjalan tercapai; hentikan salah satu dengan stop_background_command."
            ));
        }
        if reg.jobs.len() >= MAX_BG_TOTAL_JOBS {
            let mut kept: Vec<Arc<BackgroundJob>> = reg
                .jobs
                .iter()
                .filter(|j| j.status_snapshot().is_running())
                .cloned()
                .collect();
            let finished: Vec<Arc<BackgroundJob>> = reg
                .jobs
                .iter()
                .filter(|j| !j.status_snapshot().is_running())
                .cloned()
                .collect();
            let keep_finished = MAX_BG_TOTAL_JOBS.saturating_sub(kept.len() + 8);
            if finished.len() > keep_finished {
                kept.extend(finished[finished.len() - keep_finished..].iter().cloned());
            } else {
                kept.extend(finished);
            }
            reg.jobs = kept;
        }
        reg.next_id += 1;
        format!("bg-{}", reg.next_id)
    };

    let dir = jobs_dir();
    let _ = fs::create_dir_all(&dir);
    let log_path = dir.join(format!("{job_id}-{}.log", std::process::id()));
    let log_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log_path)
        .map_err(|e| format!("gagal membuat file log job: {e}"))?;
    let log_err = log_file
        .try_clone()
        .map_err(|e| format!("gagal menggandakan handle log job: {e}"))?;

    let mut cmd = build_background_command(cmd_str, root);
    cmd.stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            return Err(format!("gagal menjalankan perintah latar belakang: {err}"));
        }
    };
    let pid = child.id();
    let job = Arc::new(BackgroundJob {
        id: job_id.clone(),
        command: cmd_str.to_string(),
        pid: Some(pid),
        started_at: Instant::now(),
        status: Mutex::new(JobStatus::Running),
        log_path,
    });
    if let Ok(mut reg) = registry().lock() {
        reg.jobs.push(job.clone());
    }

    let waiter_job = job.clone();
    std::thread::Builder::new()
        .name(format!("harness-bg-wait-{job_id}"))
        .spawn(move || {
            let result = child.wait();
            if let Ok(mut st) = waiter_job.status.lock() {
                if st.is_running() {
                    *st = match result {
                        Ok(status) => JobStatus::Exited(status.code().unwrap_or(-1)),
                        Err(err) => JobStatus::Failed(err.to_string()),
                    };
                }
            }
        })
        .map_err(|e| format!("gagal membuat thread waiter: {e}"))?;

    if let Some(secs) = timeout_secs {
        let secs = secs.clamp(1, 3600);
        let timeout_job = job.clone();
        std::thread::Builder::new()
            .name(format!("harness-bg-timeout-{job_id}"))
            .spawn(move || {
                std::thread::sleep(Duration::from_secs(secs));
                if timeout_job.status_snapshot().is_running() {
                    if let Some(pid) = timeout_job.pid {
                        kill_pid_tree(pid);
                    }
                    if let Ok(mut st) = timeout_job.status.lock() {
                        if st.is_running() {
                            *st = JobStatus::Failed(format!("melewati batas waktu {secs} detik"));
                        }
                    }
                }
            })
            .ok();
    }

    Ok(format!(
        "Job {job_id} dimulai di latar belakang (PID {pid}).\nCommand: {cmd_str}\nGunakan check_background_command {{\"job_id\":\"{job_id}\"}} untuk membaca output/status, list_background_commands untuk daftar, atau stop_background_command untuk menghentikan."
    ))
}

/// Creates a log file for a foreground command (opencode-compatible: stdout+stderr combined).
pub(crate) fn create_foreground_log() -> std::io::Result<(PathBuf, File)> {
    let dir = jobs_dir();
    fs::create_dir_all(&dir)?;
    let name = format!(
        "fg-{}-{}.log",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let path = dir.join(name);
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)?;
    Ok((path, file))
}

/// Adopts a still-running foreground process as a background job (opencode behavior: a command
/// that exceeds its wait timeout moves to the background and keeps running, never killed).
pub(crate) fn adopt_tokio_child(
    mut child: tokio::process::Child,
    command: String,
    pid: u32,
    log_path: PathBuf,
    started_at: Instant,
) -> String {
    let job = {
        let mut reg = match registry().lock() {
            Ok(r) => r,
            Err(_) => {
                return format!(
                    "Perintah masih berjalan di latar belakang (PID {pid}), tetapi registry job gagal dikunci."
                )
            }
        };
        reg.next_id += 1;
        let id = format!("bg-{}", reg.next_id);
        let job = Arc::new(BackgroundJob {
            id: id.clone(),
            command,
            pid: Some(pid),
            started_at,
            status: Mutex::new(JobStatus::Running),
            log_path,
        });
        reg.jobs.push(job.clone());
        job
    };
    let waiter_job = job.clone();
    tokio::spawn(async move {
        let result = child.wait().await;
        if let Ok(mut st) = waiter_job.status.lock() {
            if st.is_running() {
                *st = match result {
                    Ok(status) => JobStatus::Exited(status.code().unwrap_or(-1)),
                    Err(err) => JobStatus::Failed(err.to_string()),
                };
            }
        }
    });
    format!(
        "Job {} berjalan di latar belakang (PID {pid}) — perintah tidak dihentikan setelah batas tunggu.",
        job.id
    )
}

/// Stops a running background job (kills its process tree).
pub fn stop_background_command(job_id: &str) -> String {
    let id = job_id.trim();
    if id.is_empty() {
        return "Error: argumen 'job_id' wajib diisi.".to_string();
    }
    let Some(job) = find_job(id) else {
        return format!(
            "Error: job latar belakang '{id}' tidak ditemukan. {}",
            list_background_jobs()
        );
    };
    let status = job.status_snapshot();
    if !status.is_running() {
        return format!("Job {id} sudah selesai (status: {}).", status.label());
    }
    if let Some(pid) = job.pid {
        kill_pid_tree(pid);
    }
    if let Ok(mut st) = job.status.lock() {
        if st.is_running() {
            *st = JobStatus::Killed;
        }
    }
    format!(
        "Job {id} dihentikan (status: KILLED, PID {}).",
        job.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into())
    )
}

/// Formats a status/output report for one background job.
pub fn background_job_report(job_id: &str, max_chars: Option<usize>) -> String {
    let id = job_id.trim();
    if id.is_empty() {
        return "Error: argumen 'job_id' wajib diisi.".to_string();
    }
    let Some(job) = find_job(id) else {
        return format!(
            "Error: job latar belakang '{id}' tidak ditemukan. {}",
            list_background_jobs()
        );
    };
    let max_chars = max_chars
        .unwrap_or(DEFAULT_REPORT_CHARS)
        .clamp(200, MAX_REPORT_CHARS);
    let status = job.status_snapshot();
    let (tail, total_bytes, truncated) = read_log_tail(&job.log_path);
    let mut out = format!(
        "Job {} — {}\nCommand: {}\nPID: {}\nElapsed: {:.1}s\n",
        job.id,
        status.label(),
        crate::sanitize_terminal_text(&job.command),
        job.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
        job.elapsed_secs()
    );
    if status.is_running() {
        out.push_str(
            "Status: masih berjalan di latar belakang (panggil lagi nanti untuk update).\n",
        );
    }
    if total_bytes > 0 {
        out.push_str(&format!(
            "Output ({} byte{}):\n",
            total_bytes,
            if truncated { ", tail 64 KB" } else { "" }
        ));
        let clean = crate::sanitize_terminal_text(&tail);
        let clean = clean.trim_end();
        if clean.is_empty() {
            out.push_str("(kosong)\n");
        } else {
            out.push_str(clean);
            out.push('\n');
        }
    } else {
        out.push_str("Output: (belum ada output)\n");
    }
    if out.chars().count() > max_chars {
        let clipped: String = out.chars().take(max_chars).collect();
        format!("{clipped}\n... (laporan dipotong di {max_chars} karakter)")
    } else {
        out
    }
}

/// Returns a snapshot of all known background jobs (running and finished).
pub fn background_jobs_snapshot() -> Vec<BackgroundJobInfo> {
    let jobs: Vec<Arc<BackgroundJob>> = registry()
        .lock()
        .map(|reg| reg.jobs.clone())
        .unwrap_or_default();
    jobs.into_iter()
        .map(|job| {
            let status = job.status_snapshot();
            let (tail, total_bytes, truncated) = read_log_tail(&job.log_path);
            BackgroundJobInfo {
                id: job.id.clone(),
                command: job.command.clone(),
                running: status.is_running(),
                status: status.label(),
                pid: job.pid,
                elapsed_secs: job.elapsed_secs(),
                output_tail: tail,
                total_bytes,
                truncated,
            }
        })
        .collect()
}

/// Human-readable list of background jobs.
pub fn list_background_jobs() -> String {
    let jobs = background_jobs_snapshot();
    if jobs.is_empty() {
        return "Belum ada job latar belakang pada proses ini.".to_string();
    }
    let mut out = format!("Background jobs ({}):\n", jobs.len());
    for j in jobs {
        let cmd: String = j.command.chars().take(100).collect();
        out.push_str(&format!(
            "- {} [{}] {:.1}s · pid {} · {} byte{} · {}\n",
            j.id,
            j.status,
            j.elapsed_secs,
            j.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
            j.total_bytes,
            if j.truncated { " (tail)" } else { "" },
            cmd
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for_exit(id: &str, timeout: Duration) -> String {
        let deadline = Instant::now() + timeout;
        loop {
            let report = background_job_report(id, Some(8_000));
            if !report.contains("RUNNING") || Instant::now() >= deadline {
                return report;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    #[test]
    fn starts_background_command_captures_output_and_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let cmd = "Write-Output 'bg-hello-123'";
        #[cfg(not(windows))]
        let cmd = "echo bg-hello-123";
        let msg = start_background_command(dir.path(), cmd, None).expect("start bg");
        assert!(msg.contains("Job bg-"));
        let id = msg
            .split_whitespace()
            .nth(1)
            .expect("job id token")
            .to_string();
        let report = wait_for_exit(&id, Duration::from_secs(8));
        assert!(report.contains("bg-hello-123"), "report: {report}");
        assert!(report.contains("EXITED (0)"), "report: {report}");
        let list = list_background_jobs();
        assert!(list.contains(&id));
        assert!(background_jobs_snapshot().iter().any(|j| j.id == id));
    }

    #[test]
    fn stop_background_command_kills_long_running_job() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let cmd = "Start-Sleep -Seconds 30";
        #[cfg(not(windows))]
        let cmd = "sleep 30";
        let msg = start_background_command(dir.path(), cmd, None).expect("start bg");
        let id = msg
            .split_whitespace()
            .nth(1)
            .expect("job id token")
            .to_string();
        std::thread::sleep(Duration::from_millis(250));
        let stop = stop_background_command(&id);
        assert!(
            stop.contains("KILLED") || stop.contains("dihentikan"),
            "stop: {stop}"
        );
        let report = background_job_report(&id, None);
        assert!(
            report.contains("KILLED") || report.contains("EXITED"),
            "report: {report}"
        );
    }

    #[test]
    fn detects_dev_server_commands_for_auto_background() {
        for cmd in [
            "npm run dev",
            "npm start",
            "pnpm dev",
            "yarn dev",
            "bun run dev",
            "npx vite",
            "next dev",
            "uvicorn app:app --reload",
            "python -m http.server 8000",
            "docker compose up",
            "php artisan serve",
            "cargo watch -x run",
        ] {
            assert!(is_long_running_server_command(cmd), "should auto-bg: {cmd}");
        }
        for cmd in [
            "npm test",
            "npm run build",
            "vite build",
            "cargo test",
            "git status",
            "echo hello",
        ] {
            assert!(
                !is_long_running_server_command(cmd),
                "should stay foreground: {cmd}"
            );
        }
    }

    #[test]
    fn background_command_guard_blocks_destructive_and_unknown_job_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let err = start_background_command(dir.path(), "rm -rf /", None).unwrap_err();
        assert!(err.to_lowercase().contains("diblokir") || err.to_lowercase().contains("keamanan"));
        assert!(background_job_report("bg-does-not-exist", None).contains("tidak ditemukan"));
        assert!(stop_background_command("").contains("wajib diisi"));
    }
}
