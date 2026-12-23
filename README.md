<p align="center">
  <img src="logo.jpeg" width="170" alt="Logo Harness" />
</p>

<h1 align="center">Harness</h1>

<p align="center">
  <strong>Satu Harness, semua model.</strong><br />
  CLI &amp; TUI multi-provider AI coding harness berbasis Rust untuk bekerja langsung di folder proyek lokal — dengan kontrol konteks eksplisit, persetujuan diff atomik, dan pemantauan biaya.
</p>

<p align="center">
  <a href="https://github.com/nuellpr/Dalang-Harness/actions/workflows/ci.yml"><img src="https://github.com/nuellpr/Dalang-Harness/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/lisensi-MIT-3da639?style=flat-square" alt="Lisensi: MIT" /></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-edition%202021-DEA584?logo=rust&logoColor=black&style=flat-square" alt="Rust edition 2021" /></a>
  <img src="https://img.shields.io/badge/versi-0.1.2-F0A35E?style=flat-square" alt="Versi 0.1.2" />
</p>

<p align="center">
  <a href="https://dalangharness.web.id"><strong>Website</strong></a> ·
  <a href="https://dalangharness.web.id/docs"><strong>Dokumentasi</strong></a> ·
  <a href="https://dalangharness.web.id/plugins"><strong>Plugins &amp; MCP</strong></a> ·
  <a href="https://github.com/nuellpr/Dalang-Harness/releases"><strong>Releases</strong></a> ·
  <a href="SECURITY.md"><strong>Keamanan</strong></a>
</p>

---

**Harness** adalah harness terminal untuk mengerjakan tugas coding dengan model AI apa pun. Anda memilih file konteks secara eksplisit, meninjau setiap perubahan file sebagai diff dengan verifikasi SHA-256, dan memantau biaya token — semuanya dari folder proyek lokal tanpa upload repositori ke mana pun.

- **Binary native ringan** (±6 MB) — Rust, Ratatui, Tokio, SQLite WAL.
- **Multi-provider ala opencode** — 318+ provider bawaan (models.dev + gateway lokal) lengkap dengan base URL; cukup `harness auth login` lalu tempel API key. OpenAI-compatible & Anthropic Messages API dalam satu sesi.
- **Kendali penuh** — mode PLAN read-only, persetujuan diff atomik, `/undo`, shell guard dua tahap, dan scrubbing kredensial.

## Daftar Isi

- [Fitur Utama](#fitur-utama)
- [Mode PLAN vs BUILD](#mode-plan-vs-build)
- [Instalasi](#instalasi)
- [Mulai Cepat](#mulai-cepat)
- [Pintasan TUI & Slash Commands](#pintasan-tui--slash-commands)
- [CLI Flags Penting](#cli-flags-penting)
- [Konfigurasi & Lokasi File](#konfigurasi--lokasi-file)
- [Override Tarif Model](#override-tarif-model)
- [Ekstensi: MCP, Plugins, Skills & OAuth](#ekstensi-mcp-plugins-skills--oauth)
- [Keamanan](#keamanan)
- [Pengembangan & Pengujian](#pengembangan--pengujian)
- [Struktur Proyek](#struktur-proyek)
- [Lisensi](#lisensi)

---

## Fitur Utama

### Model & Sesi
- **Multi-provider dalam satu sesi** — OpenAI-compatible (`/provider`) dan Anthropic Messages API, lengkap dengan SSE streaming dan level reasoning effort (`low`–`max`).
- **Pindah model tanpa kehilangan konteks** — riwayat diteruskan ke model tujuan dengan ringkasan kapasitas dan peringatan privasi.
- **Memori proyek SQLite WAL** — riwayat sesi, izin baca file, dan pemakaian biaya tersimpan lokal di `.harness/state.db` per root proyek.
- **Meter anggaran** — batas USD per proyek, peringatan persentase, deduplikasi `request_ref`, dan penanda jujur bila biaya tidak diketahui.

### Konteks & Perubahan File
- **Konteks eksplisit & `.gitignore`-aware** — hanya file yang Anda pilih yang dikirim; menghormati `.gitignore` root maupun nested, melewati `target`, `node_modules`, `.venv`, `.env*`, dan menolak symlink keluar root.
- **Auto-load instruksi proyek** — `HARNESS.md`, `AGENTS.md`, `CLAUDE.md`, dan `.harness/AGENTS.md` (plus legacy `DALANG.md` / `.dalang/AGENTS.md`) dari root proyek otomatis masuk system prompt.
- **Persetujuan diff atomik & `/undo`** — setiap `edit_file`/`write_file` terikat hash SHA-256 snapshot awal, ditulis atomik via `NamedTempFile`, dan bisa dibatalkan dengan `/undo`.
- **Native workspace & Git tools** — `list_files`, `read_file`, `search_files`, `git_status`, `git_diff` berjalan otomatis; aksi tulis dan `run_command` selalu meminta izin.
- **Ikon & animasi tahap kerja** — setiap fase punya ikon + animasi sendiri (gaya opencode): `✻ Berpikir`, `⬇ Install`, `◐ Membaca`, `✓ Dibaca`, `◎ Inspect`, `⌕ Mencari`, `▶ Menjalankan`, `◈ MCP` — tampil di transkrip, status bar, dan panel pemantauan.
- **Konfigurasi pengaturan selaras OpenCode/WorkBuddy** (`~/.harness/settings.json`): struktur `settings.v3` (`general`, `appearance`, `keybinds`, `permissions`, `workspaces`, `notifications`, `sounds`, `navigation`), `rune.settings` (`rune.*`), `language`, `model`, plus `workbuddy.preferences` & `workbuddy.appConfig` — nama opsi & nilai default identik dengan referensi; preferensi lama (`gui_prefs.json`) dipetakan dua arah tanpa mengubah perilaku. Lihat [`docs/SETTINGS.md`](docs/SETTINGS.md) dan menu Pengaturan → Konfigurasi.
- **Batas selaras OpenCode/WorkBuddy** — tanpa batas langkah agen/subagent default (override `HARNESS_MAX_STEPS`), output tool 2000 baris / 51200 byte (full output disimpan 7 hari), MCP 200000 karakter, read 2000 baris / 51200 byte, grep/glob 100 hasil & timeout 30s, shell default 120s (maks 600s) yang otomatis pindah ke background saat timeout, auto-compaction keep 15000 token, retry 2× dengan backoff 1s→2s. Rincian bukti & tabel: [`docs/LIMITS.md`](docs/LIMITS.md).
- **Harness Desktop GUI (`harness gui`)** — aplikasi desktop ala opencode: tab sesi, composer terpusat, streaming + aktivitas live, panel Konteks, MCP Inspector + probe, Terminal/Background Jobs, Berkas, Tinjauan, pengaturan Penyedia/Model/Ekstensi. Dibuka lewat Edge app mode (`--app`), backend lokal 127.0.0.1.
- **Splash screen "Dalang" batik/wayang** — animasi loading singkat saat TUI dibuka (gunungan wayang + wordmark DALANG bermotif batik berkilau + progress bar kawung); tekan tombol apa saja untuk melewati, matikan dengan `HARNESS_NO_SPLASH=1` atau atur dengan `HARNESS_SPLASH_MS`.
- **Inspeksi MCP aktif (`F12` / `/mcp-inspect` / `harness --inspect-mcp`)** — melihat server MCP aktif/nonaktif, transport & endpoint teredaksi, status env/OAuth, daftar tools + nama native, jumlah pemakaian per tool/sesi, dan konteks persis yang disuntikkan ke system prompt.
- **Perintah latar belakang (background jobs)** — `run_command` dengan `background: true` langsung mengembalikan `bg-N`; agen memantau lewat `check_background_command`, `list_background_commands`, dan menghentikan lewat `stop_background_command`. Di TUI: `/bg <perintah>`, `/jobs`, `/jobs kill <id>`, dan worker bg tampil di `/monitor`.
- **Subagent read-only (`delegate_task`)** — agen utama dapat mendelegasikan riset terbatas (maks. 12 langkah, hanya tool baca, tanpa rekursi) ke subagent terpisah yang progresnya terlihat real-time di panel pemantauan.
- **Transkrip yang dapat di-scroll saat agen berjalan** — gulir ke atas dengan `PgUp`/`PgDn`/`Shift+↑↓`/roda mouse/`Ctrl+Home`/`Ctrl+End`; mode ikuti-otomatis berhenti saat Anda menggulir dan kembali aktif ketika mencapai dasar transkrip (indikator "N baris baru di bawah").
- **Panel Pemantauan Agen real-time (`F11` / `/monitor`)** — menampilkan status setiap agen (idle, berpikir, streaming, memanggil tool, menunggu persetujuan, selesai/gagal/dibatalkan), langkah, jumlah karakter, tool, waktu berjalan, worker aktif (tool, shell, MCP, sinkronisasi web), serta linimasa aktivitas.
- **Ekspor/impor bundel sesi** — `--export-session <file>` / `/export <path>` dan `--import-session <file>` / `/import <path>` memindahkan percakapan antar mesin sebagai JSON portabel dengan validasi ulang izin file.
- **Pemulihan hasil parsial** — `Esc` atau `Ctrl+C` saat streaming menyimpan teks yang sudah diterima sebagai pesan parsial, bukan membuangnya.

### Keamanan
- **Mode PLAN read-only** — hanya tool baca yang tersedia; tidak ada edit maupun shell.
- **Two-stage shell guard & env scrubbing** — perintah destruktif diblokir sebelum spawn; variabel sensitif (`*_API_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, `PRIVATE_KEY`, `HARNESS_*`) dihapus dari proses anak.
- **Isolasi secret** — API key di `~/.harness/.env` dan token OAuth di `~/.harness/oauth_tokens.json` (izin `0600` di Unix, Windows DPAPI di Windows), terpisah dari `providers.json`, `mcp.json`, dan SQLite.

### Ekstensi & Integrasi
- **MCP Marketplace** — katalog kurasi provider besar (GitHub, Google Workspace, Figma, Linear, Notion, Atlassian, Slack, Supabase, Vercel, Cloudflare, Stripe, dan lainnya) + pencarian Official MCP Registry.
- **Plugins & Skills** — bundle MCP + `SKILL.md` lokal/global yang bisa diaktifkan per sesi.
- **OAuth 2.0 + PKCE** — alur browser `S256`, discovery RFC 9728 / RFC 8414, Dynamic Client Registration RFC 7591, auto-refresh token, dan token hanya dikirim ke endpoint katalog tepercaya.
- **Sinkronisasi CLI ↔ Website** — kelola plugin di [dalangharness.web.id/plugins](https://dalangharness.web.id/plugins), lalu tarik ke CLI lewat `--login-web` dan `--sync-plugins`.

### Otomasi & Diagnostik
- **Doctor siap-pakai** — `harness --doctor` (atau `--doctor --output-format json`) memeriksa workspace, konfigurasi, database state, URL & auth provider, model, login web, ekstensi, kebijakan konteks, dan Git — lengkap dengan langkah perbaikan; exit code `1` bila ada yang gagal.
- **Katalog tool** — `harness --list-tools` (teks/JSON) menampilkan seluruh tool bawaan dan tool MCP native yang tersedia.
- **Output terstruktur** — `--output-format text|json|ndjson` untuk pipeline; `--progress` menulis rekaman `{"harness_progress":…}` JSON Lines ke stderr; `--timings` menulis `{"harness_timings":…}` berisi total, request, tool, subagent, jumlah langkah, dan tool call.
- **Pilih sesi eksplisit** — `--session-id <ID>` untuk mengekspor sesi tertentu atau melanjutkannya.

---

## Mode PLAN vs BUILD

| | **PLAN** (read-only) | **BUILD** |
| :--- | :--- | :--- |
| Tool | `list_files`, `read_file`, `search_files`, `git_status`, `git_diff`, `delegate_task` (subagent read-only) | Semua tool + edit/write + `run_command` + MCP |
| Edit file | Ditolak | Diff per file + persetujuan |
| Shell | Tidak tersedia | Two-stage shell guard |
| Cocok untuk | Audit, arsitektur, eksplorasi codebase | Implementasi perubahan |

Beralih dengan **`Tab`** di TUI, `/plan` · `/build`, atau `harness --plan`.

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

### Dari source (Rust toolchain)

```bash
git clone https://github.com/nuellpr/Dalang-Harness.git
cd Dalang-Harness
cargo install --path .
```

Binary prebuilt (`.zip` / `.tar.gz`) beserta `SHA256SUMS.txt` tersedia di **[GitHub Releases](https://github.com/nuellpr/Dalang-Harness/releases)**. Verifikasi checksum sebelum menjalankan binary unduhan.

---

## Mulai Cepat

```bash
# Buka TUI interaktif di folder proyek aktif
harness

# Satu tugas langsung lewat CLI
harness "jelaskan alur autentikasi proyek ini"

# Mode PLAN (read-only: audit & rencana tanpa edit/shell)
harness --plan "audit keamanan endpoint auth"

# Mode non-interaktif (print) untuk skrip/pipeline
harness -p -m openai:gpt-4o-mini "ringkas README"

# Mode full-auto: edit, shell aman, & MCP otomatis
harness --yolo --new-session

# Diagnostik & otomasi
harness --doctor
harness --doctor --output-format json
harness --list-tools
harness --output-format ndjson --progress --timings -p "ringkas README"
harness --export-session sesi.json --session-id 3
harness --import-session sesi.json

# Sinkronisasi plugin dari akun https://dalangharness.web.id/plugins
# (token lewat env agar tidak muncul di daftar proses/riwayat shell)
HARNESS_WEB_TOKEN=<TOKEN_CLI> harness --login-web
harness --sync-plugins
harness --logout-web
```

### Harness Desktop (GUI ala opencode)

Selain TUI terminal, Harness punya **aplikasi desktop** bergaya opencode dengan identitas
batik/wayang sendiri (tema gelap, aksen emas & terakota):

```bash
harness gui                 # buka jendela Harness Desktop (Microsoft Edge app mode)
harness gui --no-open       # hanya jalankan server lokal, buka URL manual
harness gui --port 8790     # port khusus
```

Fitur GUI: tab sesi, layar sambutan dengan wordmark HARNESS batik + composer terpusat,
pemilih 318+ penyedia & model, streaming jawaban + aktivitas live (`✻ Berpikir`,
`✎ Menulis`, `◐ Membaca`, `◎ Inspect`, `⌕ Mencari`, `▶ Menjalankan`, `◈ MCP`),
panel **Konteks** (rincian token sistem/AGENTS.md/Keahlian/MCP/Katalog alat/Sesi), **timeline aktivitas lengkap** (baris "Berpikir", baca/cari/tulis/ubah file dengan diff berwarna `+N -M`, jalankan perintah + output, subagent — bisa diklik untuk buka/tutup detail),
**MCP Inspector** dengan tombol probe tools, **Terminal / Background Jobs**,
**Berkas** (preview + sisipkan `@file`), **Tinjauan** usulan perubahan, pengaturan
Penyedia (pasang/hapus API key langsung dari GUI), Model, Ekstensi, dan pintasan keyboard.

Dari Desktop: klik dua kali **Harness** (`Harness.cmd` → launcher) lalu tekan
**Buka Harness Desktop (GUI)**. Launcher WinForms juga menyediakan tombol TUI, Auth Login,
Doctor, MCP Inspector, dan pemilih folder proyek.

### Pasang API key (gaya opencode)

```bash
# Pilih provider dari daftar interaktif, lalu tempel API key (masked)
harness auth login

# Atau langsung sebut provider — cukup tempel API key, base URL sudah bawaan
harness auth login deepseek
harness auth login openrouter
harness auth login 9router          # gateway lokal dari config opencode

# Lihat provider terkonfigurasi / semua provider bawaan
harness auth list
harness auth list --all

# Hapus API key tersimpan
harness auth logout deepseek
```

Di TUI, tekan **`F5` / `/connect`**: pilih provider (bisa diketik untuk mencari dari 318+
provider), tempel API key, lalu pilih model — daftar model & effort langsung diambil dari
katalog bawaan tanpa round-trip `GET /models`. API key disimpan di `~/.harness/.env`
(`0600` di Unix, atomic write) atau bisa juga lewat env var standar provider
(`DEEPSEEK_API_KEY`, `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, …) maupun env lama `DALANG_*`.

Provider kustom OpenAI-compatible tetap didukung:

```bash
harness auth login gateway --base-url https://gateway.example/v1
```

**Konfigurasi lama otomatis terbaca:** `~/.dalang/.env`, `~/.dalang/providers.json`,
`DALANG_*`, dan `.dalang/state.db` tetap dibaca sebagai fallback migrasi; tulisan baru
selalu ke `~/.harness` / `.harness/`.

---

## Pintasan TUI & Slash Commands

| Pintasan | Fungsi |
| :--- | :--- |
| `Tab` · `/plan` · `/build` | Toggle mode `BUILD ⇄ PLAN (read-only)` |
| `F1` · `?` | Buka overlay bantuan: keymap, slash commands, perintah kustom |
| `Ctrl+P` | Command palette — cari & jalankan perintah |
| `F2` · `/files` | Pilih file konteks & pratinjau payload |
| `F3` · `/review` | Tinjau dan terapkan diff per file |
| `F4` · `/budget <usd> <warn%>` | Atur anggaran & peringatan proyek |
| `F5` · `/connect` · `/provider` | Pilih provider bawaan / kustom & pasang API key ala opencode |
| `F6` · `/models` | Pilih model & level reasoning effort |
| `F7`–`F9` · `/market` `/plugins` `/skills` `/oauth` | Kelola ekstensi & login OAuth (`Ctrl+L` login, `Ctrl+X` putus) |
| `F10` · `/sessions` | Lanjutkan, pilih, atau hapus riwayat sesi |
| `F11` · `/monitor` | Panel Pemantauan Agen real-time: status tiap agen, worker aktif (termasuk background job), linimasa aktivitas |
| `F12` · `/mcp-inspect` | Inspeksi MCP aktif: server, tools, pemakaian & konteks yang disuntikkan |
| `PgUp` · `PgDn` · `Shift+↑`/`Shift+↓` | Gulir transkrip 10 baris / 3 baris — tetap bekerja saat agen sedang berjalan |
| `Ctrl+Home` · `Ctrl+End` | Lompat ke awal transkrip atau kembali ke bawah (ikuti-otomatis) |
| Roda mouse | Gulir transkrip 3 baris per notch di tampilan chat |
| `Ctrl+C` · `Esc` | Batalkan tool/permintaan berjalan tanpa keluar; teks yang sudah ter-stream disimpan sebagai pesan parsial |
| `Ctrl+W` | Hapus satu kata sebelum kursor di input chat |
| `Esc` | Tutup panel/overlay yang terbuka |

**Slash commands lengkap:**
`/plan` · `/build` · `/connect` · `/provider` · `/models` · `/mcp-inspect` · `/bg <cmd>` · `/jobs` · `/model <provider:model>` · `/effort <level>` · `/auto` · `/yolo` · `/market` · `/mcp` · `/plugins` · `/skills` · `/skill <id>` · `/oauth` · `/sync` · `/files` · `/review` · `/undo` · `/sessions` · `/prune <n>` · `/budget <usd> <warn%>` · `/compact` · `/doctor` · `/monitor` · `/tools` · `/export <path>` · `/import <path>` · `/init` · `/copy` · `/help` · `/new` · `/exit`

**Perintah kustom:** buat file Markdown di `.harness/commands/<nama>.md` (proyek) atau `~/.harness/commands/<nama>.md` (global) dengan frontmatter `description:` opsional, lalu gunakan `$ARGUMENTS` di isi prompt. Panggil dengan `/<nama> <argumen>` — otomatis muncul di autocomplete dan command palette (`Ctrl+P`).

**Logo & bantuan:** logo Gunungan tampil di layar selamat datang TUI dan banner `harness --help`; tekan `F1` atau `?` kapan pun untuk overlay bantuan.

---

## CLI Flags Penting

| Flag | Fungsi |
| :--- | :--- |
| `[TASK]` | Tugas satu kali; tanpa argumen membuka TUI |
| `-m, --model <MODEL>` | Pilih model `provider:model` |
| `-e, --effort <LEVEL>` | Reasoning effort: `low` · `medium` · `high` · `xhigh` · `max` |
| `-f, --file <FILE>` | File konteks relatif terhadap root proyek (boleh diulang) |
| `--skill <SKILL>` | Aktifkan skill `SKILL.md` (boleh diulang) |
| `-c, --continue` | Lanjutkan sesi terakhir proyek |
| `--new-session` | Mulai sesi baru secara eksplisit |
| `-p, --print` | Mode non-interaktif (cetak jawaban lalu keluar) |
| `--plan` | Mulai dalam mode PLAN read-only |
| `-y, --yes` | Auto-approve `edit_file`/`write_file` |
| `--yolo` | Full-auto: edit, shell aman, MCP, lanjut langkah |
| `--db <PATH>` | Lokasi SQLite (default `.harness/state.db`) |
| `--doctor` | Jalankan pemeriksaan kesiapan (workspace, config, DB, provider, auth, model, ekstensi, policy, git) lalu keluar; `--output-format json` untuk keluaran mesin |
| `--list-tools` | Tampilkan katalog tool bawaan + MCP native (teks/JSON) lalu keluar |
| `--inspect-mcp` | Inspeksi server MCP aktif: transport, env/OAuth, tools, konteks (teks/JSON) lalu keluar |
| `--export-session <FILE>` · `--import-session <FILE>` | Ekspor/impor bundel sesi JSON portabel (lokal saja, tanpa login web) |
| `--session-id <ID>` | Pilih sesi tertentu untuk diekspor atau dilanjutkan |
| `--output-format <text\|json\|ndjson>` | Format keluaran CLI: teks, satu objek JSON final, atau JSON Lines per delta + `final` |
| `--progress` | Tulis event progres `{"harness_progress":…}` JSON Lines ke stderr |
| `--timings` | Tulis ringkasan waktu `{"harness_timings":…}` ke stderr di akhir tugas |
| `--budget-usd <USD>` · `--warn-pct <PCT>` | Anggaran kumulatif proyek & ambang peringatan |
| `--login-web` · `--web-token <TOKEN>` (atau env `HARNESS_WEB_TOKEN`) · `--sync-plugins` · `--logout-web` | Sinkronisasi akun website (opsional, tidak wajib) |

Referensi lengkap: **[dalangharness.web.id/docs#cli](https://dalangharness.web.id/docs#cli)**.

---

## Konfigurasi & Lokasi File

| Path | Isi |
| :--- | :--- |
| `~/.harness/.env` | API key provider (rahasia; `0600` / DPAPI) |
| `~/.harness/providers.json` | Konfigurasi provider non-rahasia (base URL, model aktif) |
| `~/.harness/mcp.json` | Server MCP terpasang & kustom |
| `~/.harness/oauth_tokens.json` | Token OAuth 2.0 (rahasia; `0600` / DPAPI) |
| `~/.harness/web_sync.json` | Sesi login website untuk sinkronisasi plugin |
| `~/.harness/pricing.json` | Override tarif harga model per juta token |
| `~/.harness/skills/<slug>/SKILL.md` | Skill global |
| `.harness/state.db` | State proyek: riwayat sesi, izin file, pemakaian biaya (SQLite WAL) |
| `.harness/skills/` | Skill khusus proyek |
| `.harness/commands/<nama>.md` | Perintah slash kustom proyek (`$ARGUMENTS` didukung) |
| `.harness/AGENTS.md` | Instruksi proyek tambahan |

> `.harness/state.db` bersifat lokal, plaintext, dan dapat memuat kutipan file dari sesi — jangan bagikan folder `.harness/` secara publik.

---

## Override Tarif Model

Tarif default bisa ditimpa di `~/.harness/pricing.json`:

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

## Ekstensi: MCP, Plugins, Skills & OAuth

- **MCP Marketplace (`F7` / `/market`)** — katalog kurasi + pencarian Official MCP Registry; server stdio/HTTP otomatis diekspor sebagai tool native `mcp__<server>__<tool>`.
- **Plugins (`F8` / `/plugins`)** — bundle MCP + skill yang bisa diaktifkan sekaligus; sinkronkan dari [direktori plugin](https://dalangharness.web.id/plugins) dengan `/sync`.
- **Skills (`F9` / `/skills`)** — berkas `SKILL.md` proyek atau global dengan dukungan frontmatter OAuth.
- **OAuth 2.0 + PKCE** — `Ctrl+L` untuk login browser, `Ctrl+X` untuk memutus koneksi; token di-refresh otomatis dan hanya dikirim ke endpoint yang cocok dengan katalog tepercaya.

Panduan detail ada di **[dalangharness.web.id/docs](https://dalangharness.web.id/docs)**.

---

## Keamanan

- Batas workspace ketat: path kanonis, symlink keluar root ditolak, `.git/`, `.harness/`, dan `.env*` diblokir.
- Persetujuan manusia untuk setiap perubahan file dan perintah shell; verdict berisiko tetap meminta konfirmasi walau mode YOLO aktif.
- Scrubbing variabel rahasia dari proses anak (`run_command`, `git`, MCP stdio).
- Token OAuth tidak pernah ditempelkan ke endpoint sembarangan; MCP hasil `/sync` tidak aktif otomatis.
- Detail model keamanan & cara melaporkan kerentanan: **[SECURITY.md](SECURITY.md)**.

---

## Pengembangan & Pengujian

```bash
# Gerbang kualitas lokal (mirror CI: fmt, clippy, tes Rust, test_server, node --check, bash -n)
bash scripts/quality_gate.sh

# Format, lint, dan tes Rust
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked --all-targets

# Audit dependensi (RustSec)
cargo audit

# Tes self-check Web API (OTP, Google OAuth, plugins)
python3 website/backend/test_server.py

# Metrik efektivitas review (butuh GITHUB_TOKEN; lihat CODE_REVIEW.md §9)
python3 scripts/review_metrics.py --repo nuellpr/Dalang-Harness --since 2026-12-01

# Build release
cargo build --locked --release
```

CI di GitHub Actions menjalankan seluruh pemeriksaan di atas pada Linux, Windows, dan macOS, ditambah CodeQL. Branch `main` dilindungi ruleset: wajib PR, check hijau, riwayat linear, tanpa force-push.

**Standar & proses code review:** lihat **[CODE_REVIEW.md](CODE_REVIEW.md)** — cakupan & pemicu review, peran & tanggung jawab, checklist (correctness, readability, maintainability, security, performance), kriteria persetujuan, alur feedback & eskalasi, serta metrik efektivitas review (`scripts/review_metrics.py`, baseline di `docs/review-metrics-baseline.md`). Setiap PR otomatis memakai template `.github/pull_request_template.md` dan rute reviewer `.github/CODEOWNERS`.

**Rencana kapabilitas & mentoring tim:** lihat **[docs/CAPABILITY_PLAN.md](docs/CAPABILITY_PLAN.md)** — peta kesenjangan skill, struktur review senior & mentoring (Code Clinic mingguan, 1:1, shadow review, pairing), standar & workflow kualitas, roadmap 30/60/90 hari, serta target terukur (`docs/capability-scorecard.csv`).

---

## Struktur Proyek

```text
.
├── src/
│   ├── main.rs            # Entry point CLI & argumen
│   ├── change/            # Proposal diff, validasi, apply atomik, undo
│   ├── context/           # ContextPolicy, .gitignore nested, batas workspace
│   ├── extensions/        # MCP, plugins, skills, OAuth 2.0 + PKCE, sync web
│   ├── provider/          # Adapter OpenAI-compatible & Anthropic
│   ├── session/           # Runner sesi, SQLite store, switch model
│   ├── tools/             # Tool built-in & shell guard
│   ├── ui/                # TUI Ratatui (app, markdown, provider, review, ...)
│   └── usage/             # Meter biaya & pricing table
├── tests/                 # Integration tests
├── migrations/            # Skema SQLite
├── website/               # Landing page, /docs, direktori plugin, Web API
├── scripts/               # Utilitas repo (review_metrics.py)
├── docs/                  # Baseline metrik review
├── .github/               # CI, CodeQL, Dependabot, template PR, CODEOWNERS
├── install.ps1 / install.sh
└── CODE_REVIEW.md · SECURITY.md · SECURITY_AUDIT.md · LICENSE
```

---

## Lisensi

Dilisensikan di bawah **[MIT License](LICENSE)**.
