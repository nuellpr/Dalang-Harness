//! `harness auth` CLI — opencode-style credential management.
//!
//! Commands:
//!   harness auth list [--all] [--json]
//!   harness auth login [provider] [--base-url URL]
//!   harness auth logout <provider>
//!
//! Keys are stored in `~/.harness/.env` (mode 0600 on Unix, atomic write) and
//! also injected into the in-memory overlay for the current process.

use std::io::{self, BufRead, IsTerminal, Write};
use std::time::Duration;

use crate::provider::catalog;
use crate::provider::registry::{
    api_key_env_candidates, discover_openai_models, normalize_provider_name, ProviderRegistry,
};

const POPULAR_COUNT: usize = 24;

fn print_help() {
    println!(
        "Harness auth — kelola API key provider (gaya opencode)\n\n\
         Penggunaan:\n  \
           harness auth list [--all] [--json]   Daftar provider & status API key\n  \
           harness auth login [provider]        Pilih provider lalu tempel API key\n  \
           harness auth logout <provider>       Hapus API key tersimpan\n  \
           harness login [provider]             Alias untuk `harness auth login`\n\n\
         Opsi login:\n  \
           --base-url <URL>   Daftarkan provider OpenAI-compatible kustom\n  \
           --key <KEY>        Berikan API key langsung (atau lewat stdin pipe)\n\n\
         Contoh:\n  \
           harness auth login deepseek\n  \
           harness auth login openrouter\n  \
           harness auth login 9router\n  \
           echo $KEY | harness auth login groq\n  \
           harness auth login gateway --base-url https://gateway.example/v1"
    );
}

/// Intercepts `harness auth ...` / `harness login ...` before clap parses the
/// positional task argument. Returns `Some(exit_code)` when handled.
pub fn maybe_run_from_env() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first()?.as_str();
    if first == "auth" || first == "login" {
        return Some(run(&args));
    }
    None
}

pub fn run(args: &[String]) -> i32 {
    let mut rest: Vec<String> = args.to_vec();
    if rest.first().map(String::as_str) == Some("login") {
        rest.insert(0, "auth".into());
        rest.insert(1, "login".into());
    }
    // rest[0] == "auth"
    let sub = rest.get(1).map(String::as_str).unwrap_or("help");
    match sub {
        "list" | "ls" => cmd_list(&rest[2..]),
        "login" | "add" => cmd_login(&rest[2..]),
        "logout" | "remove" | "rm" => cmd_logout(&rest[2..]),
        "help" | "-h" | "--help" => {
            print_help();
            0
        }
        other => {
            eprintln!("Perintah auth tidak dikenal: '{other}'\n");
            print_help();
            2
        }
    }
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

fn positional_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--base-url" || a == "--key" {
            i += 2;
            continue;
        }
        if a.starts_with("--") {
            i += 1;
            continue;
        }
        out.push(a.clone());
        i += 1;
    }
    out
}

fn cmd_list(args: &[String]) -> i32 {
    let show_all = args.iter().any(|a| a == "--all" || a == "-a");
    let json = args.iter().any(|a| a == "--json");
    let registry = ProviderRegistry::load_default();

    let mut rows: Vec<(String, String, String, String, usize, bool, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for entry in registry.entries() {
        let configured = registry.has_api_key(&entry.name);
        if !configured && !show_all {
            continue;
        }
        rows.push((
            entry.name.clone(),
            entry.name.clone(),
            entry.base_url.clone(),
            "openai".to_string(),
            entry.models.len(),
            configured,
            entry.env_key_var.clone(),
        ));
        seen.insert(entry.name.clone());
    }
    for provider in catalog::index().providers() {
        if seen.contains(&provider.id) {
            continue;
        }
        let configured = registry.has_api_key(&provider.id);
        if !configured && !show_all {
            continue;
        }
        let protocol = match provider.protocol {
            catalog::ProviderProtocol::Openai => "openai",
            catalog::ProviderProtocol::Anthropic => "anthropic",
        };
        let env_hint = provider
            .env
            .first()
            .cloned()
            .unwrap_or_else(|| crate::provider::registry::env_var_for_provider(&provider.id));
        rows.push((
            provider.id.clone(),
            provider.name.clone(),
            provider.api.clone(),
            protocol.to_string(),
            provider.models,
            configured,
            env_hint,
        ));
    }

    if json {
        let payload: Vec<serde_json::Value> = rows
            .iter()
            .map(|(id, name, api, protocol, models, configured, env_hint)| {
                serde_json::json!({
                    "id": id,
                    "name": name,
                    "base_url": api,
                    "protocol": protocol,
                    "models": models,
                    "configured": configured,
                    "env": env_hint,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "[]".into())
        );
        return 0;
    }

    if rows.is_empty() {
        println!("Belum ada API key tersimpan.");
        println!("Jalankan `harness auth login` untuk memilih provider lalu menempel API key.");
        println!("Atau `harness auth list --all` untuk melihat semua provider bawaan.");
        return 0;
    }

    let id_w = rows.iter().map(|r| r.0.len()).max().unwrap_or(8).max(8);
    println!(
        "{:<id_w$}  {:<10}  {:<8}  BASE URL",
        "PROVIDER", "STATUS", "MODEL"
    );
    for (id, _name, api, _protocol, models, configured, env_hint) in &rows {
        let status = if *configured { "key OK" } else { "belum" };
        println!("{id:<id_w$}  {status:<10}  {models:<8}  {api}");
        if *configured {
            let _ = env_hint;
        }
    }
    println!(
        "\nTotal: {} provider ({} terkonfigurasi)",
        rows.len(),
        rows.iter().filter(|r| r.5).count()
    );
    println!("Kunci disimpan di ~/.harness/.env (atau env var masing-masing provider).");
    0
}

fn cmd_logout(args: &[String]) -> i32 {
    let positional = positional_args(args);
    let Some(raw) = positional.first() else {
        eprintln!("Penggunaan: harness auth logout <provider>");
        return 2;
    };
    let Ok(name) = normalize_provider_name(raw) else {
        eprintln!("Nama provider tidak valid: '{raw}'");
        return 2;
    };
    let mut registry = ProviderRegistry::load_default();
    match registry.remove_api_key(&name) {
        Ok(true) => {
            println!("API key '{name}' dihapus dari ~/.harness/.env.");
            0
        }
        Ok(false) => {
            println!("Tidak ada API key tersimpan untuk '{name}'.");
            0
        }
        Err(err) => {
            eprintln!("Gagal menghapus API key: {err}");
            1
        }
    }
}

fn read_secret_line(prompt: &str) -> io::Result<String> {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        let mut line = String::new();
        stdin.lock().read_line(&mut line)?;
        return Ok(line.trim().trim_start_matches('\u{feff}').to_string());
    }
    print!("{prompt}");
    io::stdout().flush()?;
    crossterm::terminal::enable_raw_mode()?;
    let result = (|| -> io::Result<String> {
        let mut buf = String::new();
        loop {
            let ev = crossterm::event::read()?;
            let crossterm::event::Event::Key(key) = ev else {
                continue;
            };
            if key.kind != crossterm::event::KeyEventKind::Press {
                continue;
            }
            match key.code {
                crossterm::event::KeyCode::Enter => break,
                crossterm::event::KeyCode::Esc => {
                    buf.clear();
                    break;
                }
                crossterm::event::KeyCode::Char('c')
                    if key
                        .modifiers
                        .contains(crossterm::event::KeyModifiers::CONTROL) =>
                {
                    buf.clear();
                    break;
                }
                crossterm::event::KeyCode::Char('u')
                    if key
                        .modifiers
                        .contains(crossterm::event::KeyModifiers::CONTROL) =>
                {
                    buf.clear();
                    print!("\r{prompt}\x1b[K");
                    io::stdout().flush()?;
                }
                crossterm::event::KeyCode::Backspace => {
                    if buf.pop().is_some() {
                        print!("\x08 \x08");
                        io::stdout().flush()?;
                    }
                }
                crossterm::event::KeyCode::Char(c)
                    if !key.modifiers.intersects(
                        crossterm::event::KeyModifiers::CONTROL
                            | crossterm::event::KeyModifiers::ALT,
                    ) =>
                {
                    buf.push(c);
                    print!("*");
                    io::stdout().flush()?;
                }
                _ => {}
            }
        }
        Ok(buf)
    })();
    let _ = crossterm::terminal::disable_raw_mode();
    println!();
    result
}

fn is_known_provider(registry: &ProviderRegistry, name: &str) -> bool {
    registry.get(name).is_some()
        || catalog::find_provider(name).is_some()
        || matches!(name, "openai" | "anthropic")
}

fn pick_provider_interactive() -> Option<String> {
    let cat = catalog::index();
    let providers: Vec<&catalog::ProviderSummary> =
        cat.providers().iter().take(POPULAR_COUNT).collect();
    println!("Pilih provider (ketik nomor atau id/nama, kosongkan untuk batal):\n");
    for (idx, p) in providers.iter().enumerate() {
        let key_tag = if crate::extensions::resolve_secret_env(
            &crate::provider::registry::env_var_for_provider(&p.id),
        )
        .is_some()
            || p.env
                .iter()
                .any(|e| crate::extensions::resolve_secret_env(e).is_some())
        {
            "  ✓"
        } else {
            ""
        };
        println!(
            "  {:>2}. {:<20} {:<26} {}{}",
            idx + 1,
            p.id,
            p.name,
            p.api,
            key_tag
        );
    }
    println!(
        "\n  Total {} provider bawaan. Ketik id apa pun (mis. `deepseek`) atau cari nama.",
        cat.providers().len()
    );

    let stdin = io::stdin();
    for _ in 0..5 {
        print!("\n> ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        if stdin.lock().read_line(&mut line).unwrap_or(0) == 0 {
            return None;
        }
        let input = line.trim();
        if input.is_empty() {
            return None;
        }
        if let Ok(n) = input.parse::<usize>() {
            if n >= 1 && n <= providers.len() {
                return Some(providers[n - 1].id.clone());
            }
            println!("Nomor di luar daftar (1-{}).", providers.len());
            continue;
        }
        let normalized = input.to_ascii_lowercase();
        if cat.get(&normalized).is_some() {
            return Some(normalized);
        }
        let matches = cat.search(&normalized);
        if matches.len() == 1 {
            return Some(matches[0].id.clone());
        }
        if matches.len() > 1 {
            let exact = matches
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(input))
                .or_else(|| {
                    matches
                        .iter()
                        .find(|p| p.id.eq_ignore_ascii_case(&normalized))
                });
            if let Some(p) = exact {
                return Some(p.id.clone());
            }
            println!("Beberapa provider cocok:");
            for p in matches.iter().take(10) {
                println!("  - {} ({})", p.id, p.name);
            }
            println!("Ketik id yang lebih spesifik.");
            continue;
        }
        println!("Provider '{input}' tidak ditemukan. Coba id lain atau kosongkan untuk batal.");
    }
    None
}

fn cmd_login(args: &[String]) -> i32 {
    let positional = positional_args(args);
    let base_url_arg = flag_value(args, "--base-url");
    let key_arg = flag_value(args, "--key");
    let mut registry = ProviderRegistry::load_default();

    let provider = match positional.first() {
        Some(raw) => match normalize_provider_name(raw) {
            Ok(n) => n,
            Err(err) => {
                eprintln!("{err}");
                return 2;
            }
        },
        None => match pick_provider_interactive() {
            Some(p) => p,
            None => {
                println!("Dibatalkan.");
                return 0;
            }
        },
    };

    let is_custom = !is_known_provider(&registry, &provider);
    if is_custom && base_url_arg.is_none() {
        let matches = catalog::index().search(&provider);
        eprintln!("Provider '{provider}' tidak ada di katalog bawaan.");
        if !matches.is_empty() {
            eprintln!(
                "Mungkin maksud Anda: {}",
                matches
                    .iter()
                    .take(5)
                    .map(|p| p.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        eprintln!(
            "Untuk provider kustom OpenAI-compatible, jalankan:\n  harness auth login {provider} --base-url https://contoh.com/v1"
        );
        return 2;
    }
    if let Some(url) = &base_url_arg {
        let clean = url.trim().trim_end_matches('/');
        if !crate::provider::is_allowed_provider_base_url(clean) {
            eprintln!(
                "Base URL tidak valid: '{url}'. Wajib https:// (http:// hanya untuk localhost/127.0.0.1)."
            );
            return 2;
        }
    }

    let display_name = if is_custom {
        provider.clone()
    } else {
        registry.provider_display_name(&provider)
    };
    let base_url = base_url_arg
        .as_deref()
        .map(|u| u.trim().trim_end_matches('/').to_string())
        .or_else(|| registry.provider_base_url(&provider));

    if let Some(url) = &base_url {
        println!("Provider : {display_name} ({provider})");
        println!("Base URL : {url}");
    }
    if !is_custom {
        let env_candidates = api_key_env_candidates(&provider);
        println!("Env key  : {}", env_candidates.join(" / "));
        if let Some(p) = catalog::find_provider(&provider) {
            println!("Model    : {} model tersedia di katalog", p.models);
        }
    }

    let api_key = match key_arg {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => match read_secret_line("Tempel API key (tidak ditampilkan): ") {
            Ok(k) if !k.trim().is_empty() => k.trim().to_string(),
            Ok(_) => {
                eprintln!("API key kosong — dibatalkan.");
                return 1;
            }
            Err(err) => {
                eprintln!("Gagal membaca API key: {err}");
                return 1;
            }
        },
    };

    if is_custom {
        let base_url = base_url.clone().expect("validated above");
        println!("Menyimpan provider kustom & mencoba memuat daftar model dari /models ...");
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(err) => {
                eprintln!("Gagal menyiapkan runtime: {err}");
                return 1;
            }
        };
        let result = rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(25),
                discover_openai_models(&base_url, &api_key),
            )
            .await
        });
        match result {
            Ok(Ok((effective_base, models))) => {
                let count = models.len();
                let default_model = models.first().map(|m| m.id.clone());
                if let Err(err) =
                    registry.upsert_provider(&provider, &effective_base, Some(&api_key), models)
                {
                    eprintln!("Gagal menyimpan provider: {err}");
                    return 1;
                }
                println!("✓ Provider '{provider}' tersimpan ({count} model).");
                if let Some(mid) = default_model {
                    let model_ref = format!("{provider}:{mid}");
                    registry
                        .set_default_model(&crate::provider::ModelRef::new(provider.clone(), mid));
                    println!("  Model default : {model_ref}");
                    println!("  Coba          : harness --model {model_ref} \"halo\"");
                }
                0
            }
            Ok(Err(err)) => {
                eprintln!("Peringatan: discovery /models gagal ({err}).");
                match registry.upsert_provider(&provider, &base_url, Some(&api_key), Vec::new()) {
                    Ok(_) => {
                        println!("✓ API key & base URL '{provider}' tetap disimpan.");
                        println!(
                            "  Gunakan langsung: harness --model {provider}:<nama-model> \"...\""
                        );
                        0
                    }
                    Err(save_err) => {
                        eprintln!("Gagal menyimpan provider: {save_err}");
                        1
                    }
                }
            }
            Err(_) => {
                eprintln!("Peringatan: discovery /models timeout.");
                match registry.upsert_provider(&provider, &base_url, Some(&api_key), Vec::new()) {
                    Ok(_) => {
                        println!("✓ API key & base URL '{provider}' tetap disimpan.");
                        0
                    }
                    Err(save_err) => {
                        eprintln!("Gagal menyimpan provider: {save_err}");
                        1
                    }
                }
            }
        }
    } else {
        match registry.save_api_key(&provider, &api_key) {
            Ok(env_key) => {
                println!("✓ API key '{provider}' tersimpan di ~/.harness/.env ({env_key}).");
                if let Some(model_id) = catalog::default_model_for(&provider) {
                    let model_ref = format!("{provider}:{model_id}");
                    println!("  Model contoh  : {model_ref}");
                    println!("  Coba          : harness --model {model_ref} \"halo\"");
                }
                println!("  Ganti model   : harness  →  tekan F6 (/models)");
                0
            }
            Err(err) => {
                eprintln!("Gagal menyimpan API key: {err}");
                1
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_and_positional_parsing() {
        let args = vec![
            "deepseek".to_string(),
            "--base-url".to_string(),
            "https://example.com/v1".to_string(),
            "--key=sk-test".to_string(),
        ];
        assert_eq!(
            flag_value(&args, "--base-url").as_deref(),
            Some("https://example.com/v1")
        );
        assert_eq!(flag_value(&args, "--key").as_deref(), Some("sk-test"));
        assert_eq!(positional_args(&args), vec!["deepseek".to_string()]);
    }
}
