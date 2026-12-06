# Dalang

**"Satu Dalang, semua model."** — CLI & TUI multi-provider AI coding harness berbasis Rust untuk bekerja langsung di folder proyek lokal dengan kontrol konteks eksplisit, persetujuan diff atomik, dan pemantauan biaya.

## Fitur Utama

- **Multi-Provider dalam Satu Sesi**: Dukung OpenAI-compatible (`/provider`) dan Anthropic Messages API dengan perpindahan model di tengah sesi tanpa mengulang penjelasan.
- **Konteks File Terpilih & `.gitignore`-Aware**: Pemindaian workspace menghormati `.gitignore` serta melewati direktori build/rahasia (`.git`, `target`, `node_modules`, `.venv`, `.env`, dll.) dan menolak symlink keluar root.
- **Native Workspace & Git Tools**:
  - Read-only (otomatis, non-blocking): `list_files`, `read_file`, `search_files` (dengan `file_glob` & `context_lines`), `git_status`, `git_diff`.
  - Write (persetujuan diff per file + cek hash SHA-256 + `/undo`): `edit_file` (mendukung fallback normalisasi CRLF/LF & trailing whitespace) dan `write_file`.
  - Shell (persetujuan eksplisit + two-stage command guard + scrubbing API key): `run_command`.
- **Integrasi MCP, Plugins, & Skills**: Server MCP aktif otomatis diekspor ke native `tools` schema (`mcp__<server>__<tool>`) dengan persetujuan per eksekusi.
- **Memori Proyek & Anggaran**: Penyimpanan sesi SQLite lokal (`WAL` mode) per root proyek serta pelacakan token dan peringatan ambang anggaran.

## Instalasi

```bash
cargo install --path .
```

## Penggunaan

```bash
# Jalankan TUI interaktif di folder proyek aktif
dalang

# Jalankan satu tugas lewat CLI
dalang "jelaskan alur autentikasi proyek ini"

# Mode non-interaktif (print)
dalang -p -m openai:gpt-4o-mini "ringkas README"

# Mode full-auto / YOLO (tanpa tekan y/Enter untuk edit, shell aman, & MCP)
dalang --yolo

# Mulai sesi baru tanpa melanjutkan sesi terakhir
dalang --new-session
```

### Pintasan & Slash Commands (TUI)

- `F2` / `/files` — Pilih file konteks & pratinjau payload
- `F3` / `/review` — Tinjau dan terapkan diff per file
- `F4` / `/budget <usd> <warn_pct>` — Atur anggaran & peringatan proyek
- `F5` / `/provider` — Konfigurasi provider OpenAI-compatible
- `F6` / `/models` — Pilih model & level reasoning effort
- `F7` / `/market`, `/mcp`, `F8` / `/plugins`, `F9` / `/skills` — Kelola ekstensi
- `F10` / `/sessions` — Lanjutkan atau kelola sesi proyek
- `/auto`, `/yolo`, `/undo`, `/compact`, `/doctor`, `/new`, `/exit`

## Pengujian

```bash
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```
