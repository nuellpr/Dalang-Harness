# Dalang Harness

**"Satu Dalang, semua model."** — CLI & TUI multi-provider AI coding harness berbasis Rust (~6 MB native binary) untuk bekerja langsung di folder proyek lokal dengan mode **Plan vs Build**, kontrol konteks eksplisit, persetujuan diff atomik, OAuth 2.0 + PKCE, dan direktori plugin web di **[dalangharness.web.id](https://dalangharness.web.id)**.

---

## Fitur Utama

- **Multi-Provider dalam Satu Sesi**: Mendukung OpenAI-compatible (`/provider`) dan Anthropic Messages API dengan perpindahan model di tengah percakapan tanpa mengulang konteks.
- **Mode `PLAN` (Read-Only) vs `BUILD`** *(gaya OpenCode & Claude Code)*: Tekan **`Tab`** di TUI (atau `/plan`, `/build`, `dalang --plan`) untuk berganti instan antara mode baca/arsitektur murni (`list_files`, `read_file`, `search_files`, `git_status`, `git_diff`) dan mode edit/shell penuh.
- **Auto-Load Instruksi Proyek**: Otomatis memuat `DALANG.md`, `AGENTS.md`, `CLAUDE.md`, dan `.dalang/AGENTS.md` dari root proyek ke system prompt (menolak symlink keluar root).
- **Konteks File Eksplisit & `.gitignore`-Aware**: Menghormati `.gitignore`, melewati `.git`, `target`, `node_modules`, `.venv`, `.env*`, dan memblokir akses path di luar canonical root.
- **Persetujuan Diff Atomik & `/undo`**: Setiap `edit_file` dan `write_file` diverifikasi dengan hash SHA-256 snapshot awal, diterapkan atomik via `NamedTempFile`, dan dapat di-`/undo`.
- **Two-Stage Shell Guard & Env Scrubbing**: `run_command` memblokir perintah destruktif dan otomatis menghapus variabel sensitif (`*_API_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, `SECRET_*`, `DALANG_*`, `PRIVATE_KEY`) dari proses anak.
- **MCP Marketplace, Plugins, Skills & OAuth 2.0 + PKCE**:
  - Katalog kurasi lengkap (GitHub, Google Workspace, Gmail, Google Calendar, Google Drive, Figma, Linear, Notion, Atlassian, Asana, Slack, Sentry, Stripe, Supabase, Vercel, Cloudflare, Playwright, Zapier, HubSpot, Intercom, Datadog, Airtable, Context7, dll.) + Official MCP Registry.
  - Alur OAuth 2.0 + PKCE (`S256`), discovery RFC 9728 / RFC 8414, Dynamic Client Registration RFC 7591, dan auto-refresh token.
  - Token OAuth & web sync dienkripsi dengan **Windows DPAPI** (`DPAPI_V1:`) di Windows dan izin `0600` di Unix.
- **Sinkronisasi CLI ↔ Website**: Kelola plugin di **[dalangharness.web.id/plugins](https://dalangharness.web.id/plugins)** (dilengkapi login Google + OTP Email 6 digit) lalu tarik ke CLI lewat `dalang --login-web` & `dalang --sync-plugins` (atau `/sync` di TUI).
- **Memori Proyek SQLite WAL & Tarif Harga Kustom**: Riwayat sesi & biaya token disimpan lokal di `.dalang/state.db` dengan dukungan override tarif di `~/.dalang/pricing.json`.

---

## Instalasi

### Windows (PowerShell)
```powershell
irm https://raw.githubusercontent.com/nuellpr/Dalang-Harness/main/install.ps1 | iex
```

### Linux & macOS
```bash
curl -fsSL https://raw.githubusercontent.com/nuellpr/Dalang-Harness/main/install.sh | sh
```

### Dari Source (Rust Toolchain)
```bash
git clone https://github.com/nuellpr/Dalang-Harness.git
cd Dalang-Harness
cargo install --path .
```

Binary prebuilt (`.zip` / `.tar.gz`) beserta `SHA256SUMS.txt` juga tersedia di **[GitHub Releases](https://github.com/nuellpr/Dalang-Harness/releases)**.

---

## Penggunaan Cepat

```bash
# Buka TUI interaktif di folder proyek aktif
dalang

# Jalankan satu tugas lewat CLI
dalang "jelaskan alur autentikasi proyek ini"

# Mode PLAN (read-only: audit & rencana tanpa edit/shell)
dalang --plan "audit keamanan endpoint auth"

# Mode non-interaktif (print)
dalang -p -m openai:gpt-4o-mini "ringkas README"

# Mode full-auto / YOLO (edit, shell aman, & MCP otomatis)
dalang --yolo --new-session

# Sinkronisasi plugin dari akun https://dalangharness.web.id/plugins
dalang --login-web --web-token <TOKEN_CLI>
dalang --sync-plugins
dalang --logout-web
```

### Pintasan & Slash Commands (TUI)

| Pintasan / Command | Fungsi |
| :--- | :--- |
| `Tab` · `/plan` · `/build` | Toggle mode `BUILD ⇄ PLAN (read-only)` |
| `F2` · `/files` | Pilih file konteks & pratinjau payload |
| `F3` · `/review` | Tinjau dan terapkan diff per file |
| `F4` · `/budget <usd> <warn%>` | Atur anggaran & peringatan proyek |
| `F5` · `/provider` | Konfigurasi provider OpenAI-compatible / Anthropic |
| `F6` · `/models` | Pilih model & level reasoning effort |
| `F7`–`F9` · `/market` `/plugins` `/skills` `/oauth` | Kelola ekstensi & login OAuth (`Ctrl+L` login, `Ctrl+X` putus) |
| `F10` · `/sessions` | Lanjutkan, pilih, atau hapus riwayat sesi |
| `/sync` · `/undo` · `/compact` · `/doctor` · `/auto` · `/yolo` · `/new` | Utilitas sesi & sinkronisasi |

---

## Override Tarif Model (`~/.dalang/pricing.json`)

```json
{
  "openai:gpt-4o-mini": {
    "input_usd_per_million": 0.15,
    "output_usd_per_million": 0.60
  },
  "custom:my-model": {
    "input_usd_per_million": 1.0,
    "output_usd_per_million": 3.0
  }
}
```

---

## Pengembangan & Pengujian

```bash
cargo fmt --check
cargo test --locked --all-targets
cargo clippy --all-targets -- -D warnings
python3 website/backend/test_server.py
```

---

## Lisensi

Proyek ini dilisensikan di bawah [MIT License](LICENSE).
