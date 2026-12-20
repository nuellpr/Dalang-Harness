# Changelog

Semua perubahan penting pada Dalang Harness dicatat di file ini. Format mengikuti
[Keep a Changelog](https://keepachangelog.com/id/1.1.0/) dan proyek memakai
[Semantic Versioning](https://semver.org/lang/id/).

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
