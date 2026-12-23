# Changelog

Semua perubahan penting pada Dalang Harness dicatat di file ini. Format mengikuti
[Keep a Changelog](https://keepachangelog.com/id/1.1.0/) dan proyek memakai
[Semantic Versioning](https://semver.org/lang/id/).

## [0.1.2] - 2026-12-23

Rilis gabungan: rebrand **Dalang → Harness** dengan fallback migrasi, alur API
key gaya opencode + katalog 318+ provider bawaan, ikon & animasi tahap kerja,
splash "Dalang" batik/wayang, inspeksi MCP aktif, dan background jobs.

### Ditambahkan

- **Konfigurasi pengaturan selaras OpenCode v2.6.7 & WorkBuddy 5.12.5**
  (`src/settings.rs`, `docs/SETTINGS.md`, `~/.harness/settings.json`): struktur
  OpenCode desktop `settings.v3` + `rune.settings` + `language`/`model` dan
  WorkBuddy `preferences` (`theme`, `language`, `fontSize`, `fontSizeLevel`,
  `defaultModelId`, `localTaskPermissionMode`, `sandboxSafetyEnabled`) +
  `appConfig` (`locale`, `disableAgentTeams`, `personalization`, browser/computer
  use, sandbox, local skills memory, prewarm pool). Opsi & default identik dengan
  referensi; preferensi lama `gui_prefs.json` dipetakan dua arah. UI Pengaturan
  dirombak mengikuti section OpenCode/WorkBuddy (Umum, Tampilan, Notifikasi &
  Suara, Navigasi, Izin & Keamanan, Personalisasi, Memori, Model, Penyedia,
  Ekstensi, Ruang kerja, Pintasan, Canggih, Konfigurasi JSON, Tentang) dengan
  endpoint `/api/settings` dan editor JSON final.
- **Penyelarasan batas dengan OpenCode v2.6.7 & WorkBuddy 5.12.5** (`docs/LIMITS.md`):
  langkah agen & subagent tanpa batas default (override `HARNESS_MAX_STEPS`), output tool
  2000 baris / 51200 byte + simpan output lengkap 7 hari, output MCP 200000 karakter
  (WorkBuddy `maxOutputLength`), `read_file` 2000 baris / 51200 byte & file maks 20 MB,
  `search_files`/grep 100 hasil & timeout 30s, `list_files`/glob 100 file, shell default
  120s / maks 600s dengan timeout foreground yang memindahkan perintah ke background
  (tidak dibunuh), auto-compaction OpenCode (ambang `limit − max(15%, 16000 token)`,
  keep 15000 token), retry SDK 2× pada 408/409/429/5xx dengan backoff 1s→2s dan
  `Retry-After` maks 15s.
- **Harness Desktop GUI (`harness gui`)** (`src/gui.rs` + `gui/`): aplikasi desktop
  ala opencode dengan identitas batik/wayang — tab sesi, layar sambutan wordmark
  HARNESS, composer terpusat + pemilih 318+ penyedia/model, streaming NDJSON +
  aktivitas live (`✻ Berpikir`, `✎ Menulis`, `⬇ Install`, `◐ Membaca`, `✓ Dibaca`,
  `◎ Inspect`, `⌕ Mencari`, `▶ Menjalankan`, `◈ MCP`), panel **Konteks** (rincian
  token nyata per kategori), **MCP Inspector** + tombol probe tools, **Terminal /
  Background Jobs**, **Berkas** (preview + sisipkan `@file`), **Tinjauan** usulan
  perubahan, pengaturan **Penyedia** (simpan/hapus API key), **Model**, **Ekstensi**,
  **Keahlian**, **Pintasan**, serta menu & submenu ala desktop. **Timeline aktivitas
  lengkap** seperti WorkBuddy/opencode: baris "Berpikir", "Membaca file (N baris)",
  "Mencari ... (N hasil)", "Buat/Ubah: file +N -M" dengan preview diff berwarna,
  "Menjalankan perintah" + output/exit code, "Dijalankan di latar belakang (job)",
  subagent — semua dapat dibuka/tutup (collapsible), tersimpan di riwayat sesi.
  Progress CLI (`--progress`) kini membawa `details` terstruktur (kind, tool, path,
  added/removed, diff, command, output_preview, duration_ms, ok). Backend HTTP lokal
  127.0.0.1 tanpa dependensi baru; jendela dibuka lewat Edge `--app`.
- **Launcher desktop** (`~/.harness/launcher/`): tombol utama **Buka Harness Desktop
  (GUI)** + TUI/Auth/Doctor/MCP Inspector/pemilih folder; entri Desktop & Start Menu.
- **Background job tahan keluar proses**: output job ditulis ke file log
  (`~/.harness/jobs/`) sehingga dev server yang dijalankan agen tetap hidup dan
  outputnya tidak hilang saat proses `harness -p` selesai.
- **Ikon & animasi tahap kerja** (`src/ui/icons.rs`): `WorkStage` untuk berpikir,
  menulis, install, membaca, dibaca, inspect, search, running, MCP, selesai,
  gagal — masing-masing dengan ikon + frame animasi (sparkle berputar, pena
  menulis, unduh bertingkat, setengah lingkaran berputar, pulse inspect, scanner
  search, play berdenyut, MCP pulse). Dipakai di transkrip, status bar live,
  panel monitor, dan bar progress batik. Detail aktivitas live kini menampilkan
  nama file/query/perintah + durasi (mis. `◐ Membaca · read_file(src/main.rs) (1.2s)`).
- **Splash screen "Dalang" batik/wayang** (`src/ui/splash.rs`): animasi loading
  singkat saat TUI dibuka — gunungan wayang, wordmark DALANG bermotif batik
  berkilau, border kawung, progress bar motif; bisa dilewati dengan tombol apa
  saja (`HARNESS_NO_SPLASH=1`, `HARNESS_SPLASH_MS=<ms>`).
- **Inspeksi MCP aktif**: `harness --inspect-mcp [--output-format json]`,
  TUI `F12` / `/mcp-inspect` (juga tampil di layar sambutan) — server
  aktif/nonaktif, transport & endpoint teredaksi, env/OAuth, tools + nama native
  + jumlah parameter, statistik pemakaian per tool/sesi, dan konteks persis yang
  disuntikkan ke system prompt.
- **Background jobs**: `run_command` dengan `background: true` mengembalikan
  `bg-N`; perintah dev/server panjang (`npm run dev`, `npm start`, `pnpm dev`,
  `vite`, `next dev`, `uvicorn`, `docker compose up`, dll.) otomatis dipindah ke
  latar belakang agar project tetap jalan dan sesi tidak terblokir; tool baru
  `check_background_command`, `list_background_commands`,
  `stop_background_command`; TUI `/bg <cmd>`, `/jobs`, `/jobs kill <id>`;
  indikator `bg:N` di footer; worker bg tampil di `/monitor`; guard shell & env
  scrubbing tetap berlaku; output tail 64 KB, maksimal 8 job berjalan.
- **Katalog provider bawaan** (`assets/providers_index.json` + `assets/providers_catalog.json`,
  di-embed di binary): 318 provider dan 9.108 model chat dari models.dev + provider
  lokal (`9router`, `chatbai`, `genspark`, `xkiro`, `aiytcliporg`, `dlh`,
  `bangunweb`, `tokenharbor`), lengkap dengan base URL, env var, protokol,
  konteks, tarif, dan level reasoning effort. Dibuat ulang dengan
  `python scripts/gen_provider_catalog.py`.
- **`harness auth` CLI** — `auth list [--all] [--json]`, `auth login [provider]`
  (pilih dari daftar / tempel API key masked / pipe stdin / `--key`),
  `auth logout <provider>`, dan `--base-url` untuk provider kustom.
  Alias `harness login [provider]`.
- **TUI `/connect` (F5)** — picker 318+ provider dengan pencarian, input API key
  satu kolom, lalu pemilihan model + effort langsung dari katalog (tanpa
  `GET /models`). Provider kustom tetap lewat `Ctrl+N`.
- **Dokumen bedah opencode** — `docs/OPENCODE_REA.md` (REA `inspect_artifact` +
  `extract_artifact` terhadap binary opencode v2.6.7).
- **Tracing startup opsional** — `HARNESS_TRACE_STARTUP=1` menulis waktu tiap
  tahap startup ke stderr.

### Diperbaiki

- Validasi input `POST /api/settings` (tipe, rentang, enum) dan `POST /api/preferences`
  (tipe kunci legacy) mengembalikan HTTP 400 dengan pesan jelas.
- `harness auth logout` / GUI logout kini menghapus kunci juga dari environment proses
  yang dimuat dari `~/.harness/.env`, sehingga status `configured` langsung false.
- Stop chat (`POST /api/chat/stop` / tombol ■) mengirim event `stopped` yang jelas dan
  menandai pesan parsial sebagai dihentikan pengguna; error tak terduga tidak lagi
  menyertakan detail debug environment.

### Diubah

- **Rebrand penuh**: crate/binary `harness`, config global `~/.harness`, state
  proyek `.harness/`, env `HARNESS_*`, UI/CLI/docs/website/installer/CI.
- **Fallback kompatibilitas**: `~/.dalang`, `.dalang/state.db`,
  `DALANG_*`, `DALANG.md`, fence `dalang-proposal`/`dalang-mcp`, dan skema
  bundel `dalang.session.bundle.v1` tetap dibaca.
- **Startup lebih cepat**: gate login Google wajib dihapus dari jalur utama
  (login web kini opsional untuk sinkronisasi plugin), katalog di-parse lazily,
  dan wizard provider tidak lagi memuat data saat TUI dimulai.
- **Kunci output berubah**: `harness_progress` / `harness_timings`; skema bundel
  sesi baru `harness.session.bundle.v1`.
- `PricingTable` memakai tarif dari katalog sebagai fallback untuk semua model.

## [0.1.1] - 2026-12-20

Rilis ini membawa pola observabilitas dan otomasi yang diadopsi dari riset
[REA](https://github.com/morluto/rea), ditambah pemantauan agen real-time dan
transkrip yang dapat di-scroll saat agen bekerja.

### Ditambahkan

- **TUI — scroll transkrip saat agen berjalan**: `PgUp`/`PgDn` (10 baris),
  `Shift+↑`/`Shift+↓` (3 baris), `Ctrl+Home`/`Ctrl+End`, dan roda mouse.
  Mode ikuti-otomatis berhenti saat pengguna menggulir ke atas dan kembali aktif
  saat mencapai dasar; badge "N baris baru di bawah" menampilkan posisi dan
  jumlah baris baru.
- **TUI — Panel Pemantauan Agen real-time** (`F11` / `/monitor`): kartu status
  setiap agen (idle, berpikir, streaming, tool, menunggu persetujuan,
  selesai/gagal/dibatalkan), langkah, karakter ter-stream, jumlah tool, waktu
  berjalan, daftar worker aktif (tool, shell, MCP, sinkronisasi web, discovery
  provider, OAuth, pemuatan ekstensi), dan linimasa aktivitas.
- **Subagent read-only `delegate_task`**: agen utama dapat mendelegasikan riset
  terbatas (maks. 12 langkah, default 6, hanya tool baca, tanpa rekursi) dengan
  progres yang mengalir ke panel pemantauan dan dapat dibatalkan.
- **Pemulihan hasil parsial**: `Esc`/`Ctrl+C` saat streaming menyimpan teks yang
  sudah diterima sebagai pesan parsial bertanda "_(respons dibatalkan — sebagian)_".
- **CLI — `--doctor [--output-format json]`**: pemeriksaan terstruktur workspace,
  direktori config, database state, URL & auth provider (ter-redaksi), model,
  login web, ekstensi, kebijakan konteks, dan Git, lengkap dengan langkah
  perbaikan; exit code `1` bila ada pemeriksaan `FAIL`.
- **CLI — `--list-tools`**: katalog tool bawaan dan tool MCP native dalam teks
  atau JSON.
- **CLI — `--output-format text|json|ndjson`**, **`--progress`**, **`--timings`**:
  keluaran mesin, event progres `{"dalang_progress":…}` JSON Lines di stderr, dan
  ringkasan waktu `{"dalang_timings":…}` (total, request, tool, subagent, langkah,
  tool call).
- **Ekspor/impor bundel sesi**: `--export-session <FILE>` / `--import-session
  <FILE>` serta `/export <path>` / `/import <path>` di TUI, dengan skema
  `dalang.session.bundle.v1`, batas 10.000 pesan, dan validasi ulang izin file
  terhadap root proyek tujuan.
- **CLI — `--session-id <ID>`**: memilih sesi tertentu untuk diekspor atau
  dilanjutkan.
- **TUI — `/monitor`, `/tools`, `/export`, `/import`** dan pembaruan overlay
  bantuan untuk pintasan scroll serta `F11`.

### Diubah

- Tool PLAN mode kini mencakup `delegate_task` (tetap read-only) selain lima tool
  baca yang sudah ada; mode BUILD memiliki 9 tool bawaan.
- `exec_git_diff` memperluas daftar pengecualian sensitif (`.pem`, `.key`,
  `id_rsa*`, `.npmrc`, `.netrc`, dan lainnya).
- `search_files` menghindari alokasi lowercase per baris.
- `/undo` mencabut izin file baru dan memangkas izin yang tidak lagi berlaku.
- `/sync` dicegah berjalan ganda saat sinkronisasi masih berlangsung.
- Daftar sesi menampilkan waktu lokal.
- Versi dinaikkan ke `0.1.1` pada crate, README, dan website.

### Keamanan

- Bundel sesi yang diimpor memvalidasi ulang setiap izin file; path sensitif
  (mis. `*.pem`) dan path di luar root proyek dibuang.
- `--web-token` menyembunyikan nilai env di bantuan CLI (`hide_env_values`).
- Input pengguna dan keluaran tool tetap melewati `sanitize_terminal_text`.

### Pengujian

- 180 unit test library, 5 test binary, dan 11 test integrasi lulus; `cargo
  clippy --all-targets -- -D warnings` bersih.

## [0.1.0] - 2026-12-20

Rilis awal publik.

### Ditambahkan

- CLI & TUI Ratatui multi-provider (OpenAI-compatible dan Anthropic Messages API)
  dengan streaming SSE, reasoning effort, dan perpindahan model dalam satu sesi.
- Mode PLAN (read-only) ⇄ BUILD, konteks file eksplisit `.gitignore`-aware,
  persetujuan diff atomik + SHA-256, `/undo`, dan two-stage shell guard.
- Memori proyek SQLite WAL, meter anggaran USD, MCP Marketplace, Plugin Suite,
  Skills, OAuth 2.0 + PKCE, dan sinkronisasi plugin dengan website.
- Website direktori plugin dengan login Google + OTP email, CI lint/test/audit/
  CodeQL, standar review kode, dan rencana peningkatan kapabilitas tim.
