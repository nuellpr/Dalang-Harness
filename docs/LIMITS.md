# Batas & Batasan Harness — Selaras OpenCode v2.6.7 / WorkBuddy 5.12.5

Dokumen ini mencatat setiap limit/constraint yang dipakai Harness, sumber referensi
nyata yang dipakai sebagai acuan, dan lokasi implementasinya. Tidak ada angka yang
ditebak: angka berasal dari modul JavaScript OpenCode yang diekstrak dengan REA
(lihat `docs/OPENCODE_REA.md`) dan bundle `app.asar` WorkBuddy 5.12.5 yang diinstal
di mesin ini.

## Sumber referensi

| Referensi | Lokasi | Bukti |
| :--- | :--- | :--- |
| OpenCode CLI v2.6.7 | `C:\Users\Nuel\.opencode\bin\opencode.exe` (SHA-256 `0cdf1fac…f3482e`) | `rea extract-artifact` → 786 modul Bun di `oc_extract/bun-modules/<n>` |
| OpenCode Desktop v2.6.7 | `C:\Users\Nuel\AppData\Local\Programs\@opencode-aidesktop` | `opencode-cli.exe` (sama dengan CLI) |
| WorkBuddy 5.12.5 | `C:\Program Files\WorkBuddyAI\versions\5.12.5\resources\app.asar` | diekstrak ke `wb_extract/`, `wb_ah/`, `wb_main/` (read-only) |

## Tabel limit

| Area | OpenCode v2.6.7 | WorkBuddy 5.12.5 | Harness sebelum | Harness sekarang | Lokasi kode |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Langkah agen utama | `steps` opsional per agent; agent bawaan (build/plan/general/explore) tidak mengisi `steps` → **tanpa batas**; jika diisi, langkah terakhir memaksa jawaban teks saja (`modul 392, 443`: `at.agent.info.steps !== undefined && Je >= at.agent.info.steps`) | Protokol ACP punya stopReason `max_turn_requests`; angka default tidak ada di bundle lokal (runtime remote) | 12 langkah (Build) / 48 (YOLO) lalu prompt lanjut | **Tanpa batas** secara default; override opsional `HARNESS_MAX_STEPS=<n>` | `src/main.rs`, `src/ui/app/mod.rs`, `src/ui/app/tools.rs` |
| Langkah subagent (`delegate_task`) | Agent `general`/`explore` mode subagent tanpa `steps` default → tanpa batas; batas hanya jika dikonfigurasi | — | default 6, maks 12 | **Tanpa batas** default (`max_steps` opsional, tanpa clamp atas) | `src/session/subagent.rs`, `src/tools/mod.rs` |
| Output tool (global) | **2000 baris / 51200 byte**; output lengkap disimpan ke file `tool_<hash>`, cleanup **7 hari**; dapat diubah via `tool_output.max_lines` / `max_bytes` (`modul 401`: `zTH=2000, srH=51200, Mm=dM(7)`; `modul 443`) | Artefak tool dipotong pada **262144 byte** (`cli_6470.*.mjs` / `302.cjs`) | 8000 karakter (shell), 6000 karakter (MCP), 32 KB read | **2000 baris / 51200 byte** untuk semua tool bawaan, head+tail + notice, output lengkap di `~/.harness/tool-output/tool_<hash>`, cleanup 7 hari | `src/tools/mod.rs` (`finalize_tool_output`, `save_full_tool_output`) |
| Output tool MCP | Ikut batas tool-output global (2000 baris / 51200 byte) | Parameter `maxOutputLength` default **200000** karakter (`控制工具输出的最大长度，默认 200000`) di `cli/dist/codebuddy-lite-wb.mjs` & `agent-harness/cli/dist-server/302.cjs` | 6000 karakter | **200000 karakter** (WorkBuddy), output lengkap disimpan jika terpotong | `src/tools/mod.rs` (`finalize_mcp_output`), `src/main.rs`, `src/ui/app/tools.rs` |
| Baca file (`read_file`) | **2000 baris** default & maksimum per halaman, **51200 byte** per halaman, media/ingest maks **20 MB** (`modul 405`: `sN=2000, X_=51200, Nu=20971520`; `QbH.fields.limit`) | — | 400 baris, 32 KB; file >512 KB ditolak | **2000 baris / 51200 byte** per panggilan; ukuran file maks **20 MB** | `src/tools/mod.rs`, `src/context/policy.rs` (`DEFAULT_MAX_FILE_BYTES`) |
| Cari teks (`search_files`/grep) | Limit default **100** hasil, timeout **30000 ms**, output dipotong **51200 byte** (`modul 405`: `NtH=100, CTH=30000`; `modul 443`) | — | 50 hasil, tanpa timeout, output 8000 karakter | **100** hasil default, timeout **30 detik**, output 51200 byte, file hingga 20 MB | `src/tools/mod.rs` (`exec_search_files`, `SEARCH_TIMEOUT`) |
| Daftar file (`list_files`/glob) | Limit default **100** file, timeout **30000 ms** (`modul 405, 443`) | — | 200 file | **100 file** default | `src/tools/mod.rs` (`MAX_LIST_FILES`) |
| Shell (`run_command`) | Tunggu default **120000 ms (2 menit)**, maks **600000 ms (10 menit)**; jika batas tunggu tercapai perintah **pindah ke latar belakang dan tetap berjalan (tidak dihentikan)**; `background:true` langsung kembali; `background:true` + `timeout` eksplisit menghentikan perintah (`modul 406`: `_i=120000, $i=600000`) | — | default 30 detik, clamp 1..120 detik, dibunuh saat timeout | default **120 detik**, clamp **1..600 detik**; timeout foreground → **adopsi ke background job** (proses tetap hidup); `background:true` + timeout → dihentikan | `src/tools/mod.rs` (`exec_run_command`), `src/tools/background.rs` (`adopt_tokio_child`) |
| Output background job | Output tool dipotong 2000 baris / 51200 byte | — | tail 64 KB, laporan default 4000 / maks 16000 karakter | tail & laporan **51200 byte/karakter** (lalu finalize tool-output) | `src/tools/background.rs` |
| Auto-compaction | `auto: true`, `keep: 15000 token`, `background: true`; ambang = `limit − max(floor(limit × 15%), 16000 token jika limit ≥ 32000)` (`modul 406`: `{auto:!0,keep:15000,background:!0}`, `Lo=16000, Vp=0.15`, fungsi `jq`) | Env override persentase: `CODEBUDDY_PRE_MESSAGE_COMPACT_PCT`, `CODEBUDDY_AUTOCOMPACT_PCT_OVERRIDE`, `CODEBUDDY_ENGINEERING_COMPACT_SUFFICIENCY_PCT` (`/main/sidecar-manager.js`); angka default tidak ada di bundle lokal | Tidak ada auto-compaction; hanya `/compact` manual; kelebihan konteks = error | **Auto-compaction** saat estimasi melewati ambang OpenCode; mempertahankan ekor ≤ **15000 token**, meringkas pesan lama | `src/session/run.rs` (`auto_compact_threshold_chars`, `compact_history_to_token_budget`, `maybe_auto_compact`) |
| Retry penyedia | SDK provider default `maxRetries = 2` (`modul 663`: `maxRetries ?? 2`); backoff reconnect `initialDelayMs=1000`, `maxDelayMs=15000`, `backoffFactor=2` (`modul 50`) | — | Maks 2 retry; hanya 429/502–504; Retry-After clamp 1–10 detik | **Maks 2 retry** (3 percobaan); retry pada **408/409/429/5xx**; backoff 1s → 2s; `Retry-After` clamp 1–15 detik | `src/provider/primary.rs`, `src/provider/secondary.rs` |

## Catatan implementasi

- **Auto-compaction Harness** memakai peringkasan deterministik (bukan panggilan model
  tambahan seperti agen compaction OpenCode), tetapi memakai ambang, `keep` 15000 token,
  dan batas ringkasan yang sama; pemisahan tidak pernah memotong pasangan
  `assistant(tool_calls) → tool_result`.
- **`HARNESS_MAX_STEPS`** adalah satu-satunya batas langkah agen opsional; default kosong
  = tanpa batas (OpenCode parity). Subagent menerima `max_steps` opsional tanpa batas atas.
- **Batas internal Harness yang dipertahankan** (tidak bertentangan dengan referensi):
  - MCP stdio line 2 MiB, body HTTP MCP 4 MiB (`src/extensions/mcp.rs`)
  - Preamble skill 16.000 karakter total / 4.000 per skill; preamble MCP 4.000 karakter
  - Plugin manifest 256 KB; skill file 128 KB
  - Bundel sesi 10.000 pesan / 64 MB
  - Registry background job: 8 berjalan / 32 total per proses (proses tetap hidup karena log file)
- Semua angka di atas dapat diverifikasi ulang dengan mengekstrak ulang artefak memakai
  perintah REA di `docs/OPENCODE_REA.md` dan membaca `app.asar` WorkBuddy di path di atas.
