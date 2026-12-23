# Bedah OpenCode v2.6.7 dengan REA

Dokumen ini merangkum hasil *reverse engineering analysis* (REA) terhadap binary
OpenCode lokal untuk mengambil pola terbaiknya (startup cepat, `auth login`,
katalog provider + base URL) lalu diterapkan ke Harness.

## Target & bukti REA

| Item | Nilai |
| :--- | :--- |
| Target | `C:\Users\Nuel\.opencode\bin\opencode.exe` (OpenCode v2.6.7) |
| SHA-256 | `0cdf1fac4df2697fee155a193063796b4c5fa95ab52afa68599c948c88f3482e` |
| Format | `bun-standalone` (`bun-1.3.9`, carrier `pe-section`) |
| Payload | offset `115271176`, panjang `158113906` byte |
| Modul | 786 modul Bun, 1.464 entri file, 1.463 edge |
| Compile argv | `--smol --user-agent=opencode/latest/2.6.7/cli --use-system-ca --no-warnings --` |
| Entry point | `B:/~BUN/root/opencode` (`bun-modules/63`) |
| Evidence `inspect_artifact` | `ev_f617f81382dd5c4d25822270ad6c2c77697f7824f1710638376879ce270a54fc` |
| Evidence `extract_artifact` | `ev_a731faf634050b7339fd2d83c86c0a303b4d0f929b62de7ab217fb1e43e2aee7` |

Alat yang dipakai: REA 7.1.0 (`rea inspect-artifact` → `rea extract-artifact`,
MCP `open_binary` tidak tersedia karena tidak ada engine native Ghidra/IDA di
mesin ini, tetapi jalur Bun standalone tidak memerlukan engine native).

```bash
rea inspect-artifact C:/Users/Nuel/.opencode/bin/opencode.exe \
  --detail summary --evidence_output oc_evidence.json --format json
rea extract-artifact C:/Users/Nuel/.opencode/bin/opencode.exe \
  --output-root oc_extract --format json
```

## Temuan 1 — Perintah `auth` (modul 45)

OpenCode v2 memakai satu pintu kredensial:

- `opencode auth list` — daftar integrasi + kredensial tersimpan
- `opencode auth login` — hubungkan integrasi (pilih provider → tempel API key / OAuth)
- `opencode auth logout <target>`
- `opencode auth export` / `opencode auth import` — ekspor/impor kredensial
- `opencode auth switch` — ganti akun aktif
- alias tersembunyi `opencode login`

## Temuan 2 — Penyimpanan kredensial (modul 387 & 663)

- v2 menyimpan kredensial di tabel SQLite `credential`:
  `(id, integration_id, label, value, time_created, time_updated)` dengan
  `value` JSON `{"type":"api","key":"…"}` atau `{"type":"oauth",…}`.
- Ada migrasi `20260805200742_import_legacy_credentials` yang mengimpor
  `auth.json` lama:
  `$XDG_DATA_HOME/opencode/auth.json` atau `~/.opencode/auth.json`.
- Kredensial API key lama berbentuk `{"<provider>":{"type":"api","key":"…"}}`.
- Lingkungan tetap menjadi fallback: pesan error OpenCode menyebut
  `pass it as the 'apiKey' parameter, set the <ENV> environment variable, or
  authenticate with 'opencode auth login <id>'`.

**Adopsi Harness:** `harness auth login` menyimpan API key ke
`~/.harness/.env` (mode `0600` di Unix, atomic write) + overlay memori, dengan
urutan resolusi: overlay → `HARNESS_PROVIDER_<ID>_API_KEY` → env var katalog
(mis. `DEEPSEEK_API_KEY`) → env lama `DALANG_*` → `~/.dalang/.env`.

## Temuan 3 — Katalog provider & base URL (modul 406, 447)

- OpenCode mengambil katalog dari
  `https://models.opencode.ai/experimental/v2.0/api.json?type=…&include=…`
  (fallback `/api.json`) dan menyimpannya di cache; bentuk datanya identik
  dengan `https://models.dev/api.json`.
- `https://models.opencode.ai/api.json` dan `https://models.dev/api.json` yang
  diambil saat bedah berukuran sama (7.433.176 byte): 330 provider.
- Sebaran `npm` SDK di katalog: 289 `@ai-sdk/openai-compatible`,
  9 `@ai-sdk/anthropic`, 7 `@ai-sdk/openai`, sisanya SDK khusus.
- Setiap entri provider memuat `id`, `name`, `api` (base URL), `env` (nama env
  var), `npm`, `doc`, dan `models{ id, name, reasoning, reasoning_options,
  tool_call, modalities, limit, cost }`.

**Adopsi Harness:** katalog di-embed dalam dua lapis (dihasilkan
`scripts/gen_provider_catalog.py`): `assets/providers_index.json` (70 KB: id,
nama, base URL, env, protokol, jumlah model, model default) yang di-parse saat
startup, dan `assets/providers_catalog.json` (318 provider, 9.108 model chat,
1,28 MB) yang baru di-parse saat daftar model benar-benar dibuka. Provider inti yang `api`-nya kosong di models.dev diisi base URL
resminya (OpenAI, Anthropic, Google OpenAI-compat, Groq, Mistral, xAI,
Together, Perplexity, Cohere compat, Cerebras, DeepInfra, Venice, AIHubMix,
Vercel AI Gateway). Provider yang butuh URL/akun khusus (Azure, Bedrock,
Vertex, WatsonX, GitLab, SAP AI Core, Cloudflare Gateway) dilewati. Ditambah
provider lokal dari config OpenCode pengguna: `9router`, `chatbai`, `genspark`,
`xkiro`, `aiytcliporg`, `dlh`, `bangunweb` (plus `tokenharbor` yang sudah ada di
models.dev).

## Temuan 4 — Kenapa startup terasa cepat

- Binary tunggal hasil `bun build --compile` dengan flag `--smol`; TUI tidak
  memanggil jaringan saat start.
- Daftar model diambil dari katalog tersimpan, bukan round-trip `/models` ke
  tiap provider saat memilih provider.
- Tidak ada gate login web eksternal: pengguna cukup menempel API key.

**Adopsi Harness:**
1. Gate login Google wajib dihapus dari jalur utama (`--login-web` tetap ada
   sebagai fitur opsional sinkronisasi plugin).
2. `harness auth login` / TUI `/connect` langsung menyimpan key dan memakai
   model dari katalog tanpa `GET /models`.
3. Pekerjaan berat TUI (deteksi branch git, scan file workspace) dipindah ke
   latar belakang; katalog di-parse lazily saat pertama dibutuhkan.

## Perbandingan singkat

| Aspek | OpenCode v2.6.7 | Harness |
| :--- | :--- | :--- |
| Bahasa / binary | Bun standalone (`--compile`, `--smol`) | Rust native (Ratatui + Tokio) |
| Katalog provider | models.dev via `models.opencode.ai` + cache | `assets/providers_catalog.json` di-embed (318 provider) |
| Simpan API key | SQLite `credential` / `auth.json` lama | `~/.harness/.env` (0600/atomic) + overlay, fallback `~/.dalang` |
| Perintah auth | `opencode auth list/login/logout/export/import/switch` | `harness auth list/login/logout` |
| Setup key | pilih provider → tempel key | `harness auth login [provider]` atau `/connect` (F5) di TUI |
| Model discovery | katalog + endpoint provider | katalog bawaan; `/models` hanya fallback/kustom |

## Hasil pengukuran startup Harness (release, Windows)

Dengan `HARNESS_TRACE_STARTUP=1` pada binary release v0.1.2:

| Tahap | Waktu kumulatif |
| :--- | ---: |
| CLI selesai di-parse | ~0,5 ms |
| Provider registry dimuat | ~6 ms |
| Ekstensi (katalog MCP, OAuth, plugin, skill) dimuat | ~41 ms |
| Session store SQLite dibuka | ~55 ms |
| Provider index (70 KB) di-parse | ~10 ms |
| Frame TUI pertama digambar | ~98–120 ms |

Tidak ada panggilan jaringan pada jalur startup (gate login Google wajib sudah
dihapus; login web hanya opsional untuk sinkronisasi plugin).
