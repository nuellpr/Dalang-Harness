//! Harness Desktop GUI backend (`harness gui`).
//!
//! Serves a local single-page desktop UI (`~/.harness/gui` or `./gui`) and
//! exposes a small JSON API over 127.0.0.1 that wraps the Harness engine:
//! streaming chat (`harness -p --output-format ndjson --progress`), sessions,
//! providers/API keys, model catalog, context breakdown, MCP inspector/probe,
//! background jobs, workspace files and preferences.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::brand;
use crate::context::policy::{is_sensitive_rel_path, ContextPolicy};
use crate::extensions::mcp::probe_mcp_server;
use crate::extensions::ExtensionManager;
use crate::provider::catalog;
use crate::provider::registry::ProviderRegistry;
use crate::provider::ModelRef;
use crate::session::restore::SessionStore;
use crate::tools::background;
use crate::tools::{
    assess_shell_command, build_agent_system_prompt_for_mode, builtin_tool_definitions_for_mode,
    load_project_instructions, AgentMode, CommandSafetyVerdict,
};

static LAST_PING_MS: AtomicU64 = AtomicU64::new(0);

struct GuiState {
    root: Mutex<PathBuf>,
    gui_dir: Option<PathBuf>,
    active_chat: Mutex<Option<u32>>,
    chat_stopped: AtomicBool,
}

impl GuiState {
    fn root(&self) -> PathBuf {
        self.root
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| PathBuf::from("."))
    }
}

fn strip_unc_prefix(path: PathBuf) -> PathBuf {
    match path.to_string_lossy().strip_prefix(r"\\?\") {
        Some(stripped) => PathBuf::from(stripped),
        None => path,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag {
            return args.get(i + 1).cloned();
        }
        if let Some(v) = args[i].strip_prefix(&format!("{flag}=")) {
            return Some(v.to_string());
        }
        i += 1;
    }
    None
}

/// Intercepts `harness gui ...` before clap parses the task argument.
pub fn maybe_run_from_env() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("gui") {
        return None;
    }
    Some(run(&args[1..]))
}

pub fn run(args: &[String]) -> i32 {
    let no_open = args.iter().any(|a| a == "--no-open");
    let requested_port = flag_value(args, "--port").and_then(|v| v.parse::<u16>().ok());
    let root = flag_value(args, "--root")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let root = strip_unc_prefix(fs::canonicalize(&root).unwrap_or(root));

    let listener = match requested_port {
        Some(port) => TcpListener::bind(("127.0.0.1", port)),
        None => TcpListener::bind(("127.0.0.1", 0)),
    }
    .or_else(|_| TcpListener::bind(("127.0.0.1", 0)));
    let listener = match listener {
        Ok(l) => l,
        Err(err) => {
            eprintln!("Gagal membuka server GUI lokal: {err}");
            return 1;
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let url = format!("http://127.0.0.1:{port}/");
    let gui_dir = resolve_gui_dir();
    if gui_dir.is_none() {
        eprintln!(
            "Peringatan: folder UI tidak ditemukan (~/.harness/gui atau ./gui). Jalankan dari repo atau salin folder gui/ ke ~/.harness/gui."
        );
    }
    println!("Harness Desktop GUI berjalan di {url}");
    println!("Workspace: {}", root.display());
    println!("Tekan Ctrl+C untuk menghentikan server.");

    let state = Arc::new(GuiState {
        root: Mutex::new(root),
        gui_dir,
        active_chat: Mutex::new(None),
        chat_stopped: AtomicBool::new(false),
    });

    if !no_open {
        open_app_window(&url);
    }

    // Watchdog: exit when the browser window has been gone for ~30 seconds.
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(5));
        let last = LAST_PING_MS.load(Ordering::Relaxed);
        if last > 0 && now_ms().saturating_sub(last) > 60_000 {
            std::process::exit(0);
        }
    });

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let st = state.clone();
                std::thread::spawn(move || {
                    let _ = handle_connection(stream, st);
                });
            }
            Err(_) => continue,
        }
    }
    0
}

fn resolve_gui_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("HARNESS_GUI_DIR") {
        let p = PathBuf::from(dir);
        if p.join("index.html").is_file() {
            return Some(p);
        }
    }
    if let Some(cfg) = brand::config_dir() {
        let p = cfg.join("gui");
        if p.join("index.html").is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("gui");
            if p.join("index.html").is_file() {
                return Some(p);
            }
        }
    }
    let p = PathBuf::from("gui");
    if p.join("index.html").is_file() {
        return Some(p);
    }
    None
}

fn open_app_window(url: &str) {
    #[cfg(windows)]
    {
        const EDGE_PATHS: [&str; 2] = [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        ];
        for edge in EDGE_PATHS {
            if Path::new(edge).is_file() {
                let spawned = Command::new(edge)
                    .arg(format!("--app={url}"))
                    .arg("--window-size=1360,900")
                    .arg("--no-first-run")
                    .arg("--no-default-browser-check")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                if spawned.is_ok() {
                    return;
                }
            }
        }
        let _ = Command::new("cmd")
            .args(["/C", "start", "", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

// ---------------------------------------------------------------------------
// HTTP plumbing
// ---------------------------------------------------------------------------

type HttpRequest = (String, String, HashMap<String, String>, Vec<u8>);

fn read_http_request(stream: &mut TcpStream) -> io::Result<HttpRequest> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "empty request",
        ));
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(4 * 1024 * 1024);
    let mut body = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut body)?;
    }
    Ok((method, target, headers, body))
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn respond_json(stream: &mut TcpStream, status: &str, value: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    write_response(stream, status, "application/json; charset=utf-8", &body)
}

fn respond_error(stream: &mut TcpStream, status: &str, message: &str) -> io::Result<()> {
    respond_json(stream, status, &json!({ "ok": false, "error": message }))
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(k) == key {
            return Some(percent_decode(v));
        }
    }
    None
}

fn handle_connection(mut stream: TcpStream, state: Arc<GuiState>) -> io::Result<()> {
    let (method, target, _headers, body) = read_http_request(&mut stream)?;
    let (route, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    match (method.as_str(), route) {
        ("GET", "/api/ping") => {
            LAST_PING_MS.store(now_ms(), Ordering::Relaxed);
            respond_json(&mut stream, "200 OK", &json!({ "ok": true }))
        }
        ("GET", "/api/bootstrap") => handle_bootstrap(&mut stream, &state),
        ("GET", "/api/models") => {
            let provider = query_param(query, "provider").unwrap_or_default();
            handle_models(&mut stream, &provider)
        }
        ("GET", "/api/sessions") => handle_sessions(&mut stream, &state),
        ("GET", r) if r.starts_with("/api/sessions/") => {
            let id = r.trim_start_matches("/api/sessions/").parse::<i64>().ok();
            handle_session_detail(&mut stream, &state, id)
        }
        ("GET", "/api/context") => {
            let model = query_param(query, "model");
            let mode = query_param(query, "mode").unwrap_or_else(|| "build".into());
            let session_id = query_param(query, "session_id").and_then(|v| v.parse::<i64>().ok());
            handle_context(&mut stream, &state, model.as_deref(), &mode, session_id)
        }
        ("GET", "/api/mcp") => {
            let root = state.root();
            let extensions = ExtensionManager::load_default(Some(&root));
            respond_json(&mut stream, "200 OK", &json!(extensions.inspect_mcp()))
        }
        ("GET", "/api/projects") => handle_projects_list(&mut stream, &state),
        ("POST", "/api/project/open") => handle_project_open(&mut stream, &state, &body),
        ("POST", "/api/project/pick") => handle_project_pick(&mut stream),
        ("POST", "/api/project/create") => handle_project_create(&mut stream, &state, &body),
        ("POST", "/api/mcp/probe") => handle_mcp_probe(&mut stream, &state, &body),
        ("GET", "/api/jobs") => {
            let jobs: Vec<Value> = background::background_jobs_snapshot()
                .iter()
                .map(job_json)
                .collect();
            respond_json(&mut stream, "200 OK", &json!({ "jobs": jobs }))
        }
        ("POST", "/api/jobs/start") => handle_job_start(&mut stream, &state, &body),
        ("POST", "/api/jobs/stop") => {
            let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let id = v.get("job_id").and_then(Value::as_str).unwrap_or("");
            let msg = background::stop_background_command(id);
            let ok = !msg.trim_start().starts_with("Error");
            respond_json(&mut stream, "200 OK", &json!({ "ok": ok, "message": msg }))
        }
        ("GET", "/api/files") => handle_files(&mut stream, &state),
        ("GET", "/api/file") => {
            let rel = query_param(query, "path").unwrap_or_default();
            handle_file_read(&mut stream, &state, &rel)
        }
        ("POST", "/api/chat") => handle_chat(&mut stream, &state, &body),
        ("POST", "/api/chat/stop") => {
            state.chat_stopped.store(true, Ordering::SeqCst);
            let pid = state.active_chat.lock().ok().and_then(|g| *g);
            if let Some(pid) = pid {
                background::terminate_pid(pid);
            }
            respond_json(&mut stream, "200 OK", &json!({ "ok": true }))
        }
        ("POST", "/api/provider/key") => handle_provider_key(&mut stream, &body),
        ("POST", "/api/provider/logout") => handle_provider_logout(&mut stream, &body),
        ("POST", "/api/model/default") => handle_model_default(&mut stream, &body),
        ("GET", "/api/preferences") => respond_json(&mut stream, "200 OK", &load_preferences()),
        ("POST", "/api/preferences") => handle_preferences(&mut stream, &body),
        ("GET", "/api/settings") => handle_settings_get(&mut stream),
        ("POST", "/api/settings") => handle_settings_patch(&mut stream, &body),
        ("GET", _) => serve_static(&mut stream, &state, route),
        _ => respond_error(&mut stream, "404 Not Found", "route tidak ditemukan"),
    }
}

// ---------------------------------------------------------------------------
// Static files
// ---------------------------------------------------------------------------

fn serve_static(stream: &mut TcpStream, state: &GuiState, route: &str) -> io::Result<()> {
    let Some(dir) = &state.gui_dir else {
        return respond_error(stream, "404 Not Found", "folder UI belum terpasang");
    };
    let name = if route == "/" || route.is_empty() {
        "index.html"
    } else {
        route.trim_start_matches('/')
    };
    if name.contains("..") || name.contains('\\') || name.contains('/') {
        return respond_error(stream, "400 Bad Request", "path tidak valid");
    }
    let path = dir.join(name);
    let Ok(bytes) = fs::read(&path) else {
        // SPA fallback for unknown non-asset routes.
        if !name.contains('.') {
            if let Ok(index) = fs::read(dir.join("index.html")) {
                return write_response(stream, "200 OK", "text/html; charset=utf-8", &index);
            }
        }
        return respond_error(stream, "404 Not Found", "file tidak ditemukan");
    };
    let content_type = match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    };
    write_response(stream, "200 OK", content_type, &bytes)
}

// ---------------------------------------------------------------------------
// Preferences
// ---------------------------------------------------------------------------

fn prefs_path() -> Option<PathBuf> {
    brand::config_dir().map(|d| d.join("gui_prefs.json"))
}

fn load_preferences() -> Value {
    let defaults = json!({
        "auto_accept": true,
        "mode": "build",
        "language": "id",
        "layout": "tab",
        "show_agents": true,
        "default_model": null
    });
    let mut merged = defaults;
    if let Some(path) = prefs_path() {
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(saved) = serde_json::from_str::<Value>(&raw) {
                if let (Some(dst), Some(src)) = (merged.as_object_mut(), saved.as_object()) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }
    // Unified settings (`~/.harness/settings.json`) is the canonical store; migrate legacy
    // gui_prefs.json into it on first run, then mirror the behavior-driving keys back.
    let settings_exists = crate::settings::settings_path()
        .map(|p| p.exists())
        .unwrap_or(false);
    if settings_exists {
        let settings = crate::settings::load_settings();
        crate::settings::sync_legacy_from_settings(&settings, &mut merged);
    } else {
        let mut settings = crate::settings::default_settings();
        crate::settings::apply_legacy_prefs_to_settings(&merged, &mut settings);
        crate::settings::write_settings_if_missing(&settings);
    }
    merged
}

fn handle_preferences(stream: &mut TcpStream, body: &[u8]) -> io::Result<()> {
    let incoming: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if !incoming.is_object() {
        return respond_error(stream, "400 Bad Request", "preferences harus objek JSON");
    }
    for (key, val) in incoming.as_object().into_iter().flatten() {
        let ok = match key.as_str() {
            "auto_accept" | "show_agents" => val.is_boolean(),
            "language" | "layout" | "mode" => val.is_string(),
            "default_model" | "last_project" => val.is_string() || val.is_null(),
            "recent_projects" => val.is_array(),
            _ => true,
        };
        if !ok {
            return respond_error(
                stream,
                "400 Bad Request",
                &format!("preferensi '{key}' memiliki tipe yang tidak valid."),
            );
        }
    }
    let mut merged = load_preferences();
    if let (Some(dst), Some(src)) = (merged.as_object_mut(), incoming.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    // Mirror legacy behavior keys into the unified settings structure.
    let mut settings = crate::settings::load_settings();
    crate::settings::apply_legacy_prefs_to_settings(&merged, &mut settings);
    crate::settings::write_settings(&settings);
    write_preferences(&merged);
    respond_json(
        stream,
        "200 OK",
        &json!({ "ok": true, "preferences": merged, "settings": settings }),
    )
}

fn handle_settings_get(stream: &mut TcpStream) -> io::Result<()> {
    let settings = crate::settings::load_settings();
    crate::settings::write_settings_if_missing(&settings);
    let path = crate::settings::settings_path()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    respond_json(
        stream,
        "200 OK",
        &json!({ "ok": true, "path": path, "settings": settings }),
    )
}

fn handle_settings_patch(stream: &mut TcpStream, body: &[u8]) -> io::Result<()> {
    let incoming: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if !incoming.is_object() {
        return respond_error(stream, "400 Bad Request", "settings harus objek JSON");
    }
    if let Err(err) = crate::settings::validate_settings_patch(&incoming) {
        return respond_error(stream, "400 Bad Request", &err);
    }
    let updated = crate::settings::apply_settings_patch(&incoming);
    let mut prefs = load_preferences();
    crate::settings::sync_legacy_from_settings(&updated, &mut prefs);
    write_preferences(&prefs);
    respond_json(
        stream,
        "200 OK",
        &json!({ "ok": true, "settings": updated, "preferences": prefs }),
    )
}

fn write_preferences(merged: &Value) {
    if let Some(path) = prefs_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(
            path,
            serde_json::to_string_pretty(merged).unwrap_or_default(),
        );
    }
}

fn recent_projects() -> Vec<String> {
    let prefs = load_preferences();
    let mut out: Vec<String> = Vec::new();
    if let Some(arr) = prefs.get("recent_projects").and_then(Value::as_array) {
        for v in arr {
            if let Some(p) = v.as_str() {
                if Path::new(p).is_dir() && !out.iter().any(|x| x == p) {
                    out.push(p.to_string());
                }
            }
        }
    }
    out
}

fn remember_project(path: &Path) {
    let p = path.to_string_lossy().to_string();
    let mut prefs = load_preferences();
    let mut list = vec![p.clone()];
    if let Some(arr) = prefs.get("recent_projects").and_then(Value::as_array) {
        for v in arr {
            if let Some(existing) = v.as_str() {
                if existing != p
                    && !list.iter().any(|x| x == existing)
                    && Path::new(existing).is_dir()
                {
                    list.push(existing.to_string());
                }
            }
        }
    }
    list.truncate(12);
    if let Some(obj) = prefs.as_object_mut() {
        obj.insert("recent_projects".into(), json!(list));
        obj.insert("last_project".into(), json!(p));
    }
    write_preferences(&prefs);
}

fn normalize_project_dir(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("Path project wajib diisi.".into());
    }
    let expanded = if trimmed == "~" {
        brand::home_dir().unwrap_or_else(|| PathBuf::from(trimmed))
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        brand::home_dir()
            .map(|h| h.join(rest))
            .unwrap_or_else(|| PathBuf::from(trimmed))
    } else {
        PathBuf::from(trimmed)
    };
    if !expanded.exists() {
        return Err(format!("Folder tidak ditemukan: {}", expanded.display()));
    }
    if !expanded.is_dir() {
        return Err(format!("Bukan sebuah folder: {}", expanded.display()));
    }
    Ok(strip_unc_prefix(
        fs::canonicalize(&expanded).unwrap_or(expanded),
    ))
}

fn switch_project(state: &GuiState, path: PathBuf) {
    if let Ok(mut slot) = state.root.lock() {
        *slot = path.clone();
    }
    remember_project(&path);
}

fn handle_projects_list(stream: &mut TcpStream, state: &GuiState) -> io::Result<()> {
    let current = state.root();
    let mut recent = recent_projects();
    let cur = current.to_string_lossy().to_string();
    recent.retain(|p| p != &cur);
    respond_json(
        stream,
        "200 OK",
        &json!({
            "current": cur,
            "current_name": current.file_name().and_then(|n| n.to_str()).unwrap_or("proyek"),
            "recent": recent,
            "home": brand::home_dir().map(|h| h.to_string_lossy().to_string()).unwrap_or_default(),
        }),
    )
}

fn handle_project_open(stream: &mut TcpStream, state: &GuiState, body: &[u8]) -> io::Result<()> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let raw = v.get("path").and_then(Value::as_str).unwrap_or("");
    match normalize_project_dir(raw) {
        Ok(path) => {
            switch_project(state, path.clone());
            respond_json(
                stream,
                "200 OK",
                &json!({
                    "ok": true,
                    "workspace": path.to_string_lossy(),
                    "workspace_name": path.file_name().and_then(|n| n.to_str()).unwrap_or("proyek"),
                    "recent_projects": recent_projects(),
                }),
            )
        }
        Err(err) => respond_error(stream, "400 Bad Request", &err),
    }
}

fn handle_project_create(stream: &mut TcpStream, state: &GuiState, body: &[u8]) -> io::Result<()> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let name = v.get("name").and_then(Value::as_str).unwrap_or("").trim();
    let parent_raw = v.get("parent").and_then(Value::as_str).unwrap_or("").trim();
    if name.is_empty() {
        return respond_error(stream, "400 Bad Request", "Nama project wajib diisi.");
    }
    if name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name
            .chars()
            .any(|c| matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return respond_error(
            stream,
            "400 Bad Request",
            "Nama project mengandung karakter yang tidak valid.",
        );
    }
    let parent = if parent_raw.is_empty() {
        brand::home_dir().unwrap_or_else(|| PathBuf::from("."))
    } else {
        match normalize_project_dir(parent_raw) {
            Ok(p) => p,
            Err(err) => return respond_error(stream, "400 Bad Request", &err),
        }
    };
    let new_dir = parent.join(name);
    if new_dir.exists() {
        return respond_error(
            stream,
            "400 Bad Request",
            &format!("Folder sudah ada: {}", new_dir.display()),
        );
    }
    if let Err(err) = fs::create_dir_all(&new_dir) {
        return respond_error(
            stream,
            "500 Internal Server Error",
            &format!("Gagal membuat folder: {err}"),
        );
    }
    let path = strip_unc_prefix(fs::canonicalize(&new_dir).unwrap_or(new_dir));
    switch_project(state, path.clone());
    respond_json(
        stream,
        "200 OK",
        &json!({
            "ok": true,
            "workspace": path.to_string_lossy(),
            "workspace_name": path.file_name().and_then(|n| n.to_str()).unwrap_or("proyek"),
            "recent_projects": recent_projects(),
        }),
    )
}

fn handle_project_pick(stream: &mut TcpStream) -> io::Result<()> {
    #[cfg(windows)]
    {
        let script = r#"Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = 'Pilih folder project Harness'; $d.ShowNewFolderButton = $true; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Write-Output $d.SelectedPath }"#;
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-STA",
                "-WindowStyle",
                "Hidden",
                "-Command",
                script,
            ])
            .stdin(Stdio::null())
            .output();
        match out {
            Ok(o) => {
                let path = String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .trim_start_matches('\u{feff}')
                    .to_string();
                if path.is_empty() {
                    return respond_json(
                        stream,
                        "200 OK",
                        &json!({ "ok": false, "cancelled": true }),
                    );
                }
                match normalize_project_dir(&path) {
                    Ok(p) => respond_json(
                        stream,
                        "200 OK",
                        &json!({ "ok": true, "path": p.to_string_lossy() }),
                    ),
                    Err(err) => respond_error(stream, "400 Bad Request", &err),
                }
            }
            Err(err) => respond_error(
                stream,
                "500 Internal Server Error",
                &format!("Gagal membuka dialog folder: {err}"),
            ),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = stream;
        respond_error(
            stream,
            "501 Not Implemented",
            "Dialog folder hanya tersedia di Windows; ketik path manual.",
        )
    }
}

// ---------------------------------------------------------------------------
// Providers, models & keys
// ---------------------------------------------------------------------------

fn protocol_label(p: catalog::ProviderProtocol) -> &'static str {
    match p {
        catalog::ProviderProtocol::Openai => "openai",
        catalog::ProviderProtocol::Anthropic => "anthropic",
    }
}

fn handle_bootstrap(stream: &mut TcpStream, state: &GuiState) -> io::Result<()> {
    let root = state.root();
    let root = &root;
    let registry = ProviderRegistry::load_default();
    let extensions = ExtensionManager::load_default(Some(root));
    let model = registry.default_model();
    let db_path = brand::project_state_db_path(root);
    let sessions = SessionStore::open(&db_path)
        .ok()
        .and_then(|s| s.list_sessions(root).ok())
        .unwrap_or_default();
    let sessions_json: Vec<Value> = sessions
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "updated_at": s.updated_at,
                "message_count": s.message_count,
                "preview": s.preview,
            })
        })
        .collect();

    let idx = catalog::index();
    let mut providers_json: Vec<Value> = Vec::new();
    for p in idx.providers() {
        let custom = registry.get(&p.id);
        providers_json.push(json!({
            "id": p.id,
            "name": p.name,
            "api": custom.map(|c| c.base_url.clone()).unwrap_or_else(|| p.api.clone()),
            "protocol": protocol_label(p.protocol),
            "configured": registry.has_api_key(&p.id),
            "models": custom.map(|c| c.models.len()).filter(|n| *n > 0).unwrap_or(p.models),
            "custom": custom.is_some(),
            "env": p.env,
        }));
    }
    for entry in registry.entries() {
        if idx.get(&entry.name).is_none() {
            providers_json.push(json!({
                "id": entry.name,
                "name": entry.name,
                "api": entry.base_url,
                "protocol": if entry.name == "anthropic" { "anthropic" } else { "openai" },
                "configured": registry.has_api_key(&entry.name),
                "models": entry.models.len(),
                "custom": true,
                "env": [entry.env_key_var],
            }));
        }
    }

    let mcp = extensions.inspect_mcp();
    let jobs: Vec<Value> = background::background_jobs_snapshot()
        .iter()
        .map(job_json)
        .collect();
    let prefs = load_preferences();
    let settings_value = crate::settings::load_settings();
    crate::settings::write_settings_if_missing(&settings_value);
    let mode = prefs
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("build")
        .to_string();
    let context = context_report(root, &registry, &extensions, &model, &mode, None);
    let (mcp_cnt, plug_cnt, skill_cnt) = extensions.active_counts();
    let skills: Vec<Value> = extensions
        .skills
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "name": s.name,
                "description": s.description,
                "enabled": s.enabled,
                "origin": s.origin.label(),
            })
        })
        .collect();
    let plugins: Vec<Value> = extensions
        .plugins
        .iter()
        .map(|p| {
            json!({
                "id": p.manifest.id,
                "name": p.manifest.name,
                "description": p.manifest.description,
                "enabled": p.enabled,
            })
        })
        .collect();

    let payload = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "workspace": root.to_string_lossy(),
        "home": brand::home_dir().map(|h| h.to_string_lossy().to_string()).unwrap_or_default(),
        "recent_projects": recent_projects(),
        "workspace_name": root.file_name().and_then(|n| n.to_str()).unwrap_or("proyek"),
        "model": model.as_id(),
        "providers": providers_json,
        "sessions": sessions_json,
        "mcp": mcp,
        "jobs": jobs,
        "context": context,
        "preferences": prefs,
        "settings": settings_value,
        "settings_path": crate::settings::settings_path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        "extensions": {
            "mcp": mcp_cnt,
            "plugins": plug_cnt,
            "skills": skill_cnt,
            "oauth": extensions.connected_oauth_count(),
        },
        "skills": skills,
        "plugins": plugins,
    });
    respond_json(stream, "200 OK", &payload)
}

fn handle_models(stream: &mut TcpStream, provider: &str) -> io::Result<()> {
    if provider.trim().is_empty() {
        return respond_error(stream, "400 Bad Request", "parameter 'provider' wajib");
    }
    let registry = ProviderRegistry::load_default();
    let models: Vec<Value> = registry
        .known_models(provider)
        .into_iter()
        .map(|m| {
            json!({
                "id": m.id,
                "name": m.display_name,
                "context": m.context_length,
                "reasoning": m.effort.supports_selectable_effort(),
                "effort_levels": m.effort.supported_levels.iter().map(|l| l.as_str()).collect::<Vec<_>>(),
                "default_effort": m.effort.default_level.map(|l| l.as_str().to_string()),
                "cost_in": m.input_micro_usd_per_million,
                "cost_out": m.output_micro_usd_per_million,
            })
        })
        .collect();
    respond_json(
        stream,
        "200 OK",
        &json!({ "provider": provider, "models": models }),
    )
}

fn handle_provider_key(stream: &mut TcpStream, body: &[u8]) -> io::Result<()> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let provider = v
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let api_key = v
        .get("api_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if provider.is_empty() || api_key.is_empty() {
        return respond_error(
            stream,
            "400 Bad Request",
            "provider dan api_key wajib diisi",
        );
    }
    let mut registry = ProviderRegistry::load_default();
    match registry.save_api_key(provider, api_key) {
        Ok(env_key) => respond_json(
            stream,
            "200 OK",
            &json!({ "ok": true, "provider": provider, "env_key": env_key }),
        ),
        Err(err) => respond_error(stream, "400 Bad Request", &err.to_string()),
    }
}

fn handle_provider_logout(stream: &mut TcpStream, body: &[u8]) -> io::Result<()> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let provider = v
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if provider.is_empty() {
        return respond_error(stream, "400 Bad Request", "provider wajib diisi");
    }
    let mut registry = ProviderRegistry::load_default();
    match registry.remove_api_key(provider) {
        Ok(removed) => respond_json(stream, "200 OK", &json!({ "ok": true, "removed": removed })),
        Err(err) => respond_error(stream, "400 Bad Request", &err.to_string()),
    }
}

fn handle_model_default(stream: &mut TcpStream, body: &[u8]) -> io::Result<()> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let raw = v.get("model").and_then(Value::as_str).unwrap_or("").trim();
    match ModelRef::parse(raw) {
        Ok(m) => {
            let registry = ProviderRegistry::load_default();
            registry.set_default_model(&m);
            let updated = crate::settings::apply_settings_patch(&json!({
                "workbuddy": { "preferences": { "defaultModelId": m.as_id() } }
            }));
            let mut prefs = load_preferences();
            crate::settings::sync_legacy_from_settings(&updated, &mut prefs);
            write_preferences(&prefs);
            respond_json(
                stream,
                "200 OK",
                &json!({ "ok": true, "model": m.as_id(), "settings": updated }),
            )
        }
        Err(err) => respond_error(stream, "400 Bad Request", &err.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

fn handle_sessions(stream: &mut TcpStream, state: &GuiState) -> io::Result<()> {
    let root = state.root();
    let db_path = brand::project_state_db_path(&root);
    let sessions = SessionStore::open(&db_path)
        .ok()
        .and_then(|s| s.list_sessions(&root).ok())
        .unwrap_or_default();
    let list: Vec<Value> = sessions
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "updated_at": s.updated_at,
                "message_count": s.message_count,
                "preview": s.preview,
            })
        })
        .collect();
    respond_json(stream, "200 OK", &json!({ "sessions": list }))
}

fn handle_session_detail(
    stream: &mut TcpStream,
    state: &GuiState,
    session_id: Option<i64>,
) -> io::Result<()> {
    let Some(sid) = session_id else {
        return respond_error(stream, "400 Bad Request", "id sesi tidak valid");
    };
    let root = state.root();
    let db_path = brand::project_state_db_path(&root);
    let store = match SessionStore::open(&db_path) {
        Ok(s) => s,
        Err(err) => return respond_error(stream, "500 Internal Server Error", &err.to_string()),
    };
    match store.restore_by_id(&root, sid) {
        Ok(Some(restored)) => {
            let messages: Vec<Value> = restored
                .runner
                .history
                .messages()
                .iter()
                .filter(|m| m.role.as_str() != "system")
                .map(|m| {
                    json!({
                        "role": m.role.as_str(),
                        "text": m.text,
                        "model": m.model_ref,
                        "tool_name": m.tool_name,
                        "tool_calls": m.tool_calls.iter().map(|tc| json!({
                            "id": tc.id, "name": tc.name, "arguments": tc.arguments
                        })).collect::<Vec<_>>(),
                        "proposals": m.proposals.iter().map(|p| json!({
                            "relative_path": p.relative_path,
                            "rationale": p.rationale,
                            "proposed_content": p.proposed_content,
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            respond_json(
                stream,
                "200 OK",
                &json!({
                    "ok": true,
                    "id": restored.session_id,
                    "project_id": restored.project_id,
                    "model": restored.runner.active_model.as_id(),
                    "messages": messages,
                }),
            )
        }
        Ok(None) => respond_error(
            stream,
            "404 Not Found",
            "sesi tidak ditemukan untuk proyek ini",
        ),
        Err(err) => respond_error(stream, "500 Internal Server Error", &err.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Context breakdown
// ---------------------------------------------------------------------------

fn context_report(
    root: &Path,
    registry: &ProviderRegistry,
    extensions: &ExtensionManager,
    model: &ModelRef,
    mode: &str,
    session_id: Option<i64>,
) -> Value {
    let agent_mode = if mode == "plan" {
        AgentMode::Plan
    } else {
        AgentMode::Build
    };
    let policy = ContextPolicy::new(root).ok();
    let base_prompt = policy
        .as_ref()
        .map(|p| build_agent_system_prompt_for_mode(p, agent_mode))
        .unwrap_or_default();
    let project_instr = load_project_instructions(root).unwrap_or_default();
    let preamble = extensions.build_system_preamble().unwrap_or_default();
    let mcp_preamble = extensions.inspect_mcp().preamble;
    let mcp_chars = mcp_preamble.chars().count();
    let skills_chars = preamble.chars().count().saturating_sub(mcp_chars);
    let tools = builtin_tool_definitions_for_mode(agent_mode);
    let mcp_tools = extensions.native_mcp_tool_definitions();
    let tools_chars = serde_json::to_string(&tools)
        .map(|s| s.chars().count())
        .unwrap_or(0)
        + serde_json::to_string(&mcp_tools)
            .map(|s| s.chars().count())
            .unwrap_or(0);
    let system_chars = base_prompt
        .chars()
        .count()
        .saturating_sub(project_instr.chars().count());

    let mut session_chars = 0usize;
    let mut message_count = 0usize;
    if let Some(sid) = session_id {
        let db_path = brand::project_state_db_path(root);
        if let Ok(store) = SessionStore::open(&db_path) {
            if let Ok(Some(restored)) = store.restore_by_id(root, sid) {
                session_chars = restored.runner.history.estimated_chars();
                message_count = restored.runner.history.messages().len();
            }
        }
    }

    let items_src: [(&str, &str, usize); 6] = [
        ("system", "Sistem", system_chars),
        ("agents", "AGENTS.md", project_instr.chars().count()),
        ("skills", "Keahlian", skills_chars),
        ("mcp", "Instruksi MCP", mcp_chars),
        ("tools", "Katalog alat", tools_chars),
        ("session", "Sesi & pesan", session_chars),
    ];
    let total_chars: usize = items_src.iter().map(|(_, _, c)| *c).sum();
    let limit_tokens = registry
        .find_model(model)
        .and_then(|m| m.context_length)
        .unwrap_or(128_000)
        .max(1);
    let total_tokens = total_chars / 4;
    let pct_limit = (total_tokens as f64 * 100.0 / limit_tokens as f64).min(999.0);
    let items: Vec<Value> = items_src
        .iter()
        .map(|(key, label, chars)| {
            let tokens = chars / 4;
            let pct_total = if total_chars > 0 {
                *chars as f64 * 100.0 / total_chars as f64
            } else {
                0.0
            };
            json!({
                "key": key,
                "label": label,
                "chars": chars,
                "tokens": tokens,
                "pct_total": pct_total,
                "pct_limit": tokens as f64 * 100.0 / limit_tokens as f64,
            })
        })
        .collect();
    json!({
        "model": model.as_id(),
        "mode": if mode == "plan" { "plan" } else { "build" },
        "total_chars": total_chars,
        "total_tokens": total_tokens,
        "limit_tokens": limit_tokens,
        "pct_limit": pct_limit,
        "message_count": message_count,
        "items": items,
    })
}

fn handle_context(
    stream: &mut TcpStream,
    state: &GuiState,
    model: Option<&str>,
    mode: &str,
    session_id: Option<i64>,
) -> io::Result<()> {
    let registry = ProviderRegistry::load_default();
    let model_ref = model
        .and_then(|m| ModelRef::parse(m).ok())
        .unwrap_or_else(|| registry.default_model());
    let root = state.root();
    let extensions = ExtensionManager::load_default(Some(&root));
    let report = context_report(&root, &registry, &extensions, &model_ref, mode, session_id);
    respond_json(stream, "200 OK", &report)
}

// ---------------------------------------------------------------------------
// MCP
// ---------------------------------------------------------------------------

fn handle_mcp_probe(stream: &mut TcpStream, state: &GuiState, body: &[u8]) -> io::Result<()> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let server_id = v
        .get("server_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if server_id.is_empty() {
        return respond_error(stream, "400 Bad Request", "server_id wajib diisi");
    }
    let root = state.root();
    let mut extensions = ExtensionManager::load_default(Some(&root));
    let Some(server) = extensions
        .effective_mcp_servers()
        .into_iter()
        .find(|s| s.id == server_id)
    else {
        return respond_error(stream, "404 Not Found", "server MCP tidak ditemukan");
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => return respond_error(stream, "500 Internal Server Error", &err.to_string()),
    };
    let result = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(45), probe_mcp_server(&server)).await
    });
    let (ok, message) = match result {
        Ok(Ok(tools)) => {
            let count = tools.len();
            extensions.update_mcp_tools(&server_id, tools);
            (true, format!("{count} tool ditemukan dari '{server_id}'."))
        }
        Ok(Err(err)) => (false, format!("Probe gagal: {err}")),
        Err(_) => (false, "Probe timeout (45 detik).".to_string()),
    };
    let report = extensions.inspect_mcp();
    respond_json(
        stream,
        "200 OK",
        &json!({ "ok": ok, "message": message, "mcp": report }),
    )
}

// ---------------------------------------------------------------------------
// Background jobs & files
// ---------------------------------------------------------------------------

fn job_json(job: &background::BackgroundJobInfo) -> Value {
    json!({
        "id": job.id,
        "command": job.command,
        "status": job.status,
        "running": job.running,
        "pid": job.pid,
        "elapsed_secs": job.elapsed_secs,
        "output_tail": job.output_tail,
        "total_bytes": job.total_bytes,
        "truncated": job.truncated,
    })
}

fn handle_job_start(stream: &mut TcpStream, state: &GuiState, body: &[u8]) -> io::Result<()> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let command = v
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if command.is_empty() {
        return respond_error(stream, "400 Bad Request", "command wajib diisi");
    }
    match assess_shell_command(command) {
        CommandSafetyVerdict::Block(reason) => {
            return respond_json(
                stream,
                "200 OK",
                &json!({ "ok": false, "error": format!("Perintah diblokir kebijakan keamanan shell: {reason}") }),
            );
        }
        CommandSafetyVerdict::Warn(reason) => {
            return respond_json(
                stream,
                "200 OK",
                &json!({ "ok": false, "error": format!("Perintah berisiko tinggi ({reason}) ditolak dari GUI.") }),
            );
        }
        CommandSafetyVerdict::Allow => {}
    }
    let root = state.root();
    match background::start_background_command(&root, command, None) {
        Ok(msg) => respond_json(
            stream,
            "200 OK",
            &json!({ "ok": true, "message": msg, "jobs": background::background_jobs_snapshot().iter().map(job_json).collect::<Vec<_>>() }),
        ),
        Err(err) => respond_json(stream, "200 OK", &json!({ "ok": false, "error": err })),
    }
}

fn handle_files(stream: &mut TcpStream, state: &GuiState) -> io::Result<()> {
    let root = state.root();
    let files = ContextPolicy::new(&root)
        .map(|p| p.discover_project_files())
        .unwrap_or_default();
    let total = files.len();
    let list: Vec<String> = files.into_iter().take(600).collect();
    respond_json(
        stream,
        "200 OK",
        &json!({ "files": list, "total": total, "truncated": total > 600 }),
    )
}

fn handle_file_read(stream: &mut TcpStream, state: &GuiState, rel: &str) -> io::Result<()> {
    if rel.trim().is_empty() {
        return respond_error(stream, "400 Bad Request", "parameter 'path' wajib");
    }
    if is_sensitive_rel_path(rel) {
        return respond_error(stream, "403 Forbidden", "file sensitif ditolak");
    }
    let root = state.root();
    let policy = match ContextPolicy::new(&root) {
        Ok(p) => p,
        Err(err) => return respond_error(stream, "500 Internal Server Error", &err.to_string()),
    };
    match policy.validate_candidate(Path::new(rel)) {
        Ok((canonical, rel_norm)) => {
            if is_sensitive_rel_path(&rel_norm) {
                return respond_error(stream, "403 Forbidden", "file sensitif ditolak");
            }
            match fs::read_to_string(&canonical) {
                Ok(content) => {
                    let clipped: String = content.chars().take(200_000).collect();
                    respond_json(
                        stream,
                        "200 OK",
                        &json!({
                            "ok": true,
                            "path": rel_norm,
                            "content": clipped,
                            "truncated": content.chars().count() > 200_000,
                        }),
                    )
                }
                Err(err) => respond_error(
                    stream,
                    "400 Bad Request",
                    &format!("Gagal membaca file: {err}"),
                ),
            }
        }
        Err(err) => respond_error(stream, "400 Bad Request", &err.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Chat streaming
// ---------------------------------------------------------------------------

fn handle_chat(stream: &mut TcpStream, state: &GuiState, body: &[u8]) -> io::Result<()> {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let prompt = v.get("prompt").and_then(Value::as_str).unwrap_or("").trim();
    if prompt.is_empty() {
        return respond_error(stream, "400 Bad Request", "prompt wajib diisi");
    }
    let registry = ProviderRegistry::load_default();
    let model_raw = v
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| registry.default_model().as_id());
    let model = match ModelRef::parse(&model_raw) {
        Ok(m) => m,
        Err(err) => return respond_error(stream, "400 Bad Request", &err.to_string()),
    };
    let mode = v.get("mode").and_then(Value::as_str).unwrap_or("build");
    let auto_accept = v
        .get("auto_accept")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let session_id = v.get("session_id").and_then(Value::as_i64);
    let effort = v
        .get("effort")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|e| !e.is_empty() && !e.eq_ignore_ascii_case("auto"))
        .map(str::to_string);

    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(err) => return respond_error(stream, "500 Internal Server Error", &err.to_string()),
    };
    let mut cmd = Command::new(&exe);
    cmd.arg("-p")
        .arg("--output-format")
        .arg("ndjson")
        .arg("--progress")
        .arg("--model")
        .arg(model.as_id());
    if mode == "plan" {
        cmd.arg("--plan");
    } else if auto_accept {
        cmd.arg("--yolo");
    } else {
        cmd.arg("-y");
    }
    if let Some(effort) = &effort {
        cmd.arg("--effort").arg(effort);
    }
    if let Some(sid) = session_id {
        cmd.arg("-c").arg("--session-id").arg(sid.to_string());
    } else {
        cmd.arg("--new-session");
    }
    let root = state.root();
    cmd.arg(prompt)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            return respond_error(
                stream,
                "500 Internal Server Error",
                &format!("Gagal menjalankan harness: {err}"),
            )
        }
    };
    state.chat_stopped.store(false, Ordering::SeqCst);
    let pid = child.id();
    if let Ok(mut slot) = state.active_chat.lock() {
        *slot = Some(pid);
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<String>();
    let stderr_tail: Arc<Mutex<std::collections::VecDeque<String>>> =
        Arc::new(Mutex::new(std::collections::VecDeque::new()));

    if let Some(out) = stdout {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    let _ = tx.send(format!("{trimmed}\n"));
                }
            }
        });
    }
    if let Some(err) = stderr {
        let tx = tx.clone();
        let tail_buf = stderr_tail.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
                    if let Some(p) = v.get("harness_progress") {
                        let mut event = p.clone();
                        if let Some(obj) = event.as_object_mut() {
                            obj.insert("type".into(), json!("progress"));
                        }
                        let _ = tx.send(format!("{event}\n"));
                    }
                    continue;
                }
                let banner = trimmed.starts_with("Harness —")
                    || trimmed.starts_with("Root proyek")
                    || trimmed.starts_with("Tujuan model")
                    || trimmed.starts_with("File terpilih")
                    || trimmed.starts_with("(tidak ada file konteks")
                    || trimmed.starts_with("Catatan:")
                    || trimmed.starts_with("Total estimasi")
                    || trimmed.starts_with("--- Jawaban")
                    || trimmed.starts_with("Melanjutkan sesi");
                if !banner {
                    if let Ok(mut tail) = tail_buf.lock() {
                        if tail.len() >= 6 {
                            tail.pop_front();
                        }
                        tail.push_back(trimmed.to_string());
                    }
                }
                let lower = trimmed.to_ascii_lowercase();
                if lower.starts_with("error")
                    || lower.contains("gagal")
                    || lower.contains("ditolak")
                {
                    let event = json!({ "type": "log", "text": trimmed });
                    let _ = tx.send(format!("{event}\n"));
                }
            }
        });
    }
    drop(tx);

    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
    )?;
    stream.flush()?;

    let mut saw_final = false;
    let mut write_failed = false;
    for msg in rx {
        if msg.contains("\"type\":\"final\"") {
            saw_final = true;
        }
        if stream.write_all(msg.as_bytes()).is_err() || stream.flush().is_err() {
            write_failed = true;
            break;
        }
    }
    if write_failed {
        let _ = child.kill();
    }
    let status = child.wait();
    if let Ok(mut slot) = state.active_chat.lock() {
        if *slot == Some(pid) {
            *slot = None;
        }
    }
    if !write_failed && !saw_final {
        if state.chat_stopped.load(Ordering::SeqCst) {
            let event = json!({
                "type": "stopped",
                "message": "Permintaan dihentikan oleh pengguna."
            });
            let _ = stream.write_all(format!("{event}\n").as_bytes());
            let _ = stream.flush();
        } else {
            let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
            let tail_text = stderr_tail
                .lock()
                .ok()
                .map(|t| t.iter().cloned().collect::<Vec<_>>().join(" | "))
                .unwrap_or_default();
            let detail = if tail_text.is_empty() {
                String::new()
            } else {
                format!(
                    " Detail: {}",
                    tail_text.chars().take(400).collect::<String>()
                )
            };
            let event = json!({
                "type": "error",
                "message": format!("harness selesai tanpa hasil akhir (exit code {code}). Periksa konfigurasi provider/API key atau coba lagi.{detail}")
            });
            let _ = stream.write_all(format!("{event}\n").as_bytes());
            let _ = stream.flush();
        }
    }
    Ok(())
}
