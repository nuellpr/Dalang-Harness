# Laporan Audit Keamanan & Kualitas — Dalang Harness

Tanggal audit: 16 Desember 2026
Cakupan: CLI/TUI Rust (`src/`), website statis (`website/*.js`, `*.html`), Web API Python (`website/backend/server.py`), installer, CI/CD, konfigurasi deploy.
Metode: review kode manual menyeluruh (tanpa dynamic pentest), `python3 website/backend/test_server.py` dijalankan dan lulus (`ALL_AUTH_OTP_GOOGLE_TESTS_PASSED`).

---

## Ringkasan Eksekutif

Tidak ditemukan celah RCE langsung tanpa interaksi pengguna, SQL injection, atau XSS di frontend. Fondasi keamanan cukup baik: path canonicalization + symlink containment, hash SHA-256 untuk konflik edit, atomik `NamedTempFile`, PKCE `S256` + validasi `state`, DPAPI di Windows, `0600` di Unix, scrypt + OTP + lockout, CSP ketat, query SQLite berparameter.

Namun terdapat **1 temuan High**, **5 temuan Medium**, dan sekumpulan **Low/hardening** yang perlu ditutup. Temuan paling penting: (1) token OAuth dapat dikirim ke endpoint sembarang lewat plugin sinkronisasi web, (2) mode YOLO di TUI menjalankan perintah shell berisiko (`Warn`) tanpa konfirmasi, (3) guard shell berbasis denylist mudah di-bypass, (4) deteksi konflik edit di TUI bisa terlewati, (5) beberapa kelemahan di backend auth.

---

## Status Perbaikan (16 Desember 2026)

**Sudah diperbaiki & terverifikasi (`cargo test --locked --all-targets` 136 lib + semua integration lulus, `cargo clippy -D warnings` bersih, `test_server.py` lulus):**

| ID | Perbaikan |
| :--- | :--- |
| H-1 | `sync_plugins_from_web` tidak lagi mewarisi `oauth_provider` dari payload, MCP personal hasil sync disimpan `oauth: None` + `enabled: false`; `resolve_http_bearer` hanya menempelkan token OAuth bila `(provider_id, origin URL)` cocok dengan katalog marketplace tepercaya (`is_curated_oauth_endpoint`). |
| M-1 | TUI YOLO kini meminta konfirmasi manual untuk verdict `Warn` (setara CLI). |
| M-2 | `is_dangerous_delete_target` dinormalisasi (`${HOME}`, `$HOME`, `~`, `%USERPROFILE%`, `..`, `*`, `./*`, drive root, trailing `/./`); ditambah inspeksi rekursif `eval`/`xargs` dan blokir/warn `find -delete`. |
| M-3 | Refresh `last_snapshots` pasca-respons di TUI dihapus; proposal divalidasi terhadap snapshot sebelum request. |
| M-4 | Blocklist `.env` proyek diperluas (`*API_KEY*`, `*SECRET*`, `*TOKEN*`, `*PASSWORD*`, `*_CLIENT_ID`, `AWS_*`, `GOOGLE_*`, `GITHUB_*`, `OPENAI_*`, `ANTHROPIC_*`, `RESEND_*`, `SSH_*`, dll). |
| M-5 | `is_allowed_provider_base_url`: wajib `https://`, `http://` hanya loopback; ditegakkan di adapter primary/secondary, discovery `/models`, dan form `/provider`. |
| L-1 | `sanitize_terminal_text` menghapus kontrol C0/C1/DEL; dipakai pada streaming CLI, cetak jawaban/diff CLI, `render_markdown_lines` TUI, dan panel review diff. |
| L-2 | `state.db` + `-wal`/`-shm` di-set `0600` dan direktori `.dalang` `0700` di Unix. |
| L-5 | Iterasi env memakai `vars_os()` (aman terhadap nilai non-UTF-8) di `tools/mod.rs` dan `mcp.rs`. |
| W-1 | Enumerasi user ditutup: register selalu memicu OTP (duplikat baru ketahuan setelah verifikasi), login memakai pesan seragam + scrypt dummy untuk menyamakan timing, forgot-password mengembalikan respons generik (frontend menampilkan pesan netral). |
| W-2 | `log_message` meredaksi query string (kode OAuth, state, ID OTP) dari log. |
| W-3 | Hash OTP memakai pepper server-side `OTP_PEPPER` (`DALANG_OTP_PEPPER`; fallback acak per-proses). Set `DALANG_OTP_PEPPER` di `/etc/dalang-web/api.env` agar OTP tetap valid melewati restart. |

**Batch 2 (16 Des 2026, juga terverifikasi lulus tes + clippy):**

| ID | Perbaikan |
| :--- | :--- |
| L-3 | `check_web_login()` merevalidasi token tersimpan ke `/api/auth/me` (timeout 5 dtk) setiap startup: token dicabut/401 → sesi dihapus & login ulang; server tak terjangkau → grace offline memakai sesi cache. Catatan: tetap bukan batas keamanan kriptografis (lihat `SECURITY.md`). |
| L-4 | Approval TUI di-"arm" selama 350 ms (`approval_armed_at`) sehingga ketikan type-ahead tidak bisa menyetujui aksi; input paste dibatasi 32.000 karakter. |
| L-6 | `probe_mcp_http`/`call_mcp_tool_http` menolak URL non-HTTPS/non-loopback; modal MCP kustom TUI memvalidasi URL yang sama. |
| W-4 | Lockout reset di-scope per `reset:{email}:{ip}` sehingga pihak ketiga tidak bisa mengunci reset korban dari IP-nya sendiri; pembersihan akun menghapus semua varian kunci. |
| W-5 | UI web mengganti status "OAuth ✓ / Akun Terkait" menjadi "Label Akun" dan menjelaskan bahwa login OAuth penuh tetap di CLI; respons API menandai `label_only: true`. |
| W-6 | Request state-changing ber-cookie tanpa header `Origin` ditolak 403; klien Bearer/CLI tanpa cookie tetap jalan. Helper tes diperbarui mengirim `Origin` seperti browser. |
| W-7 | `/api/plugins/custom` mewajibkan `https://` (atau `http://` loopback) untuk transport HTTP, selaras dengan CLI. |
| W-8 | `BoundedSemaphore` membatasi scrypt konkuren (default 4, env `DALANG_SCRYPT_MAX_CONCURRENCY`); nginx mendapat `limit_req_zone dalang_api` (30 r/m, burst 20) di `nginx-dalang.conf` dan `deploy-vps.sh`. |
| Produk | Ditambah `SECURITY.md` (kebijakan pelaporan + model keamanan), `.github/dependabot.yml` (cargo + actions), langkah `cargo audit` di CI, `fmt --check` + `clippy` di release workflow, klaim `/doctor` soal `state.db` dikoreksi. |

**Batch 3 (16 Des 2026, terverifikasi lulus tes + clippy):**

| ID | Perbaikan |
| :--- | :--- |
| Dedup katalog | `website/backend/curated_catalog.json` menjadi single source of truth: Rust meng-embed file yang sama via `include_str!` (15 plugin + 51 MCP marketplace), Web API memuatnya saat runtime dan menurunkan `transport`/`endpoint`/OAuth dari entri kanonik. Drift yang ikut terkoreksi: endpoint/transport 9 MCP (mis. Atlassian `/v1/sse` → `/v1/mcp`, Stripe/GitHub/Supabase jadi Stdio sesuai CLI) dan scope OAuth 5 provider. Tes konsistensi ditambahkan di `test_server.py`; `deploy-vps.sh` ikut menyalin JSON. |
| Refactor TUI | `src/ui/app.rs` (4.545 baris) dipecah menjadi `src/ui/app/{mod,tools,submit,keys,render,tests}.rs` (terbesar 1.006 baris) tanpa perubahan perilaku. |
| Refactor Web API | `server.py` turun dari 2.633 → 1.941 baris (literal katalog 745 baris diganti loader). Kelas handler rute masih satu kelas `DalangAPIHandler`; pemecahan lebih lanjut sengaja ditahan karena harness tes melakukan monkeypatch variabel global modul (`GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`) dan memerlukan refactor konfigurasi terpisah. |
| Produk | `LICENSE` (MIT) + field `license` di `Cargo.toml`, `.github/workflows/codeql.yml` (JS/TS + Python, action di-pin SHA), `.gitignore` nested di `ContextPolicy` (`load_gitignore_rules` per direktori + negasi), `.workbuddy-ai/` masuk `.gitignore`. |
| W-9 | Didokumentasikan di `SECURITY.md` sebagai perilaku yang disengaja (auto-link email Google terverifikasi; belum ada putus tautan mandiri). |

**Belum diperbaiki (masih terbuka):** hanya L-7 (rotasi `RESEND_API_KEY`/`SECRET_CLIENT` di `.env` dan set `DALANG_OTP_PEPPER` di `/etc/dalang-web/api.env`) yang merupakan tindakan operator di server.

---

## Temuan Keamanan (urut prioritas)

### [HIGH] H-1. OAuth access token dapat dieksfiltrasi ke endpoint pihak ketiga lewat `/sync`
- **Lokasi:** `src/extensions/mod.rs:1222-1259`, `src/extensions/mcp.rs:1402-1420`, `src/extensions/mcp.rs:1863-1940`
- **Masalah:** `sync_plugins_from_web()` membuat `McpServerConfig` dari data server dengan `oauth.provider_id = item.oauth_provider` (nilai bebas dari respons `/api/plugins/export`), `transport.url = item.endpoint` (host HTTPS mana pun), dan `enabled: true`. Saat probe/call, `resolve_http_bearer()` mengambil token OAuth milik `provider_id` tersebut dari `~/.dalang/oauth_tokens.json` tanpa memeriksa apakah origin endpoint cocok dengan provider/resource token. Token lalu dikirim sebagai `Authorization: Bearer` ke URL tersebut.
- **Dampak:** Jika akun web dikompromikan (atau plugin kustom disisipkan), pengguna yang sudah login OAuth (mis. GitHub/Google/Stripe) cukup menjalankan `/sync` → token akses dikirim ke server penyerang. Token juga otomatis di-refresh.
- **Perbaikan:**
  1. Ikat token ke origin/resource: simpan `token_origin` saat OAuth dan tolak pengiriman bila origin URL ≠ origin token (kecuali loopback untuk pengujian).
  2. Whitelist `oauth_provider` yang diizinkan per endpoint, atau jangan pernah menerima `oauth_provider` dari payload sync.
  3. Jangan set `enabled: true` otomatis untuk MCP hasil sync; minta konfirmasi pengguna.

### [MEDIUM] M-1. Mode YOLO di TUI mengabaikan verdict `Warn` (berbeda dari CLI)
- **Lokasi:** `src/ui/app.rs:1130-1155` vs `src/main.rs:1059-1088`
- **Masalah:** Di TUI, `process_next_queued_tool()` hanya memeriksa `CommandSafetyVerdict::Block`. Jika `auto_approve_all` aktif (tombol `--yolo`/`/yolo`), perintah dengan verdict `Warn` (`git push --force`, `git reset --hard`, `git clean -f`, `chmod 777`) langsung dieksekusi tanpa prompt. Di CLI, verdict `Warn` selalu meminta konfirmasi meskipun `--yolo`.
- **Dampak:** Kehilangan data/riwayat git atau perubahan izin tanpa persetujuan pengguna.
- **Perbaikan:** Samakan logika: di TUI, `Warn` harus meminta konfirmasi eksplisit walaupun YOLO (atau minimal butuh konfirmasi terpisah).

### [MEDIUM] M-2. Guard shell berbasis denylist mudah di-bypass
- **Lokasi:** `src/tools/mod.rs:282-310`, `src/tools/mod.rs:514-640`
- **Masalah:** `is_dangerous_delete_target()` hanya mencocokkan literal terbatas (`/`, `/*`, `~`, `$home`, `$env:systemdrive`). Tidak menangkap `${HOME}`, `~root`, `..`, `./*`, `*`, `$HOME/.`, maupun `Remove-Item -Recurse -Force $HOME\*`. `eval` tidak ada di daftar shell yang diinspeksi rekursif (`src/tools/mod.rs:576-580`), sehingga `eval "rm -rf /"` lolos. `find / -delete`, `xargs rm -rf`, `cd / && rm -rf *` juga lolos. Selain itu tidak ada pembatasan redirect (`> ~/.bashrc`, `> /etc/...`) dan tidak ada allowlist perintah.
- **Dampak:** Pada `--yolo`/`/yolo`, guard ini adalah satu-satunya lapisan pertahanan; bypass berarti perintah destruktif dapat berjalan otomatis.
- **Perbaikan:** Ubah ke model allowlist per binary + argumen, normalisasi variabel (`${HOME}`, `$HOME`) sebelum evaluasi, blokir redirect ke luar workspace, inspeksi `eval`/`xargs`/`find -delete`, dan perlakukan `Warn` sebagai butuh konfirmasi.

### [MEDIUM] M-3. Deteksi konflik edit (SHA-256) di TUI dapat terlewati
- **Lokasi:** `src/ui/app.rs:1571-1572`, `src/ui/app.rs:1591-1602`, `src/change/proposal.rs:37-67`
- **Masalah:** Setelah respons model tiba, TUI menimpa `last_snapshots` dengan `read_all_granted()` **setelah** model selesai menjawab. `validate_batch_with_options()` memakai snapshot baru itu sebagai `snapshot_sha256`. Akibatnya, bila file berubah di disk saat model masih generating, proposal berbasis konten lama tetap lolos validasi dan menimpa perubahan eksternal tanpa `Conflict`.
- **Dampak:** Perubahan manual pengguna/editor lain bisa hilang diam-diam.
- **Perbaikan:** Jangan refresh `last_snapshots` setelah respons; gunakan snapshot yang diambil `submit_agent_step_streaming()` sebelum request (seperti jalur CLI), dan tambahkan verifikasi ulang terhadap snapshot asli saat validasi.

### [MEDIUM] M-4. Injeksi environment lewat `.env` proyek (blocklist tidak lengkap)
- **Lokasi:** `src/main.rs:118-177`, `src/main.rs:219-225`
- **Masalah:** `.env` di root proyek (tidak dipercaya) dimuat ke environment proses dengan blocklist. Blocklist tidak mencakup `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GOOGLE_CLIENT_ID`, `GOOGLE_OAUTH_CLIENT_SECRET`, `RESEND_API_KEY`, `SSH_AUTH_SOCK`, `AWS_PROFILE`, `FIGMA_API_KEY`, dsb. Nilai hanya diisi jika env belum ada.
- **Dampak:** Repositori jahat dapat mengubah kredensial/provider yang dipakai CLI (mis. mengarahkan panggilan model memakai API key penyerang, memengaruhi OAuth client, atau menyuntik env ke proses anak yang tidak tersaring).
- **Perbaikan:** Gunakan allowlist key yang aman untuk `.env` proyek (mis. hanya variabel aplikasi non-rahasia), atau tolak semua key yang mengandung `KEY/SECRET/TOKEN/PASSWORD/CLIENT_ID`.

### [MEDIUM] M-5. Base URL provider menerima `http://` arbitrer → API key dikirim plaintext
- **Lokasi:** `src/provider/registry.rs:565-572`, `src/ui/provider.rs:352-356`
- **Masalah:** Validasi hanya mengecek prefix `http://` atau `https://` tanpa membatasi host. `discover_openai_models()` dan adapter mengirim `Authorization: Bearer <api_key>` ke URL tersebut. Typo atau URL yang disosialisasikan dapat mengirim kredensial tanpa enkripsi.
- **Perbaikan:** Wajibkan HTTPS (kecuali loopback `localhost`/`127.0.0.1`), beri peringatan eksplisit bila pengguna memaksa HTTP.

### [LOW] L-1. Injeksi escape sequence terminal lewat output streaming
- **Lokasi:** `src/main.rs:738-746` (CLI `write!(stdout, "{chunk}")`), render TUI di `src/ui/markdown.rs`
- **Masalah:** Output model (yang bisa mengutip isi file repo berisi `ESC`/OSC) ditulis mentah ke stdout. Di TUI, teks tidak disaring karakter kontrolnya. Escape sequence seperti OSC 52 dapat menulis clipboard, mengubah judul, atau memalsukan output terminal.
- **Perbaikan:** Strip/escape byte kontrol (`< 0x20` selain `\n`/`\t`, dan `0x7f`–`0x9f`) sebelum ditulis ke terminal.

### [LOW] L-2. `.dalang/state.db` menyimpan riwayat & isi file dalam plaintext
- **Lokasi:** `src/session/restore.rs:86-94`, `src/change/proposal.rs`
- **Masalah:** Seluruh percakapan, proposal (isi file lengkap), dan thinking block disimpan di SQLite tanpa enkripsi dan tanpa `0600` eksplisit (mengikuti umask, umumnya `0644` di Unix). Klaim `/doctor` "state.db bebas secret" tidak akurat karena isi file yang dibaca model dapat memuat secret.
- **Perbaikan:** Set permission `0600` untuk DB/WAL, dokumentasikan bahwa DB memuat data sensitif, dan pertimbangkan opsi retensi/redaksi.

### [LOW] L-3. Gerbang "wajib login Google" bersifat client-side dan bisa dilewati di Unix
- **Lokasi:** `src/main.rs:272-316`, `src/extensions/mod.rs:915-935`
- **Masalah:** `web_sync.json` di Unix berupa JSON biasa (`0600`) tanpa integritas; siapa pun pemilik akun OS dapat menulis `{"base_url": "...", "token": "x", "google_linked": true}` untuk melewati gerbang. Di Windows DPAPI mencegah edit trivial. Selain itu, login pertama bergantung pada ketersediaan website eksternal (single point of failure; `-p` gagal total bila belum login).
- **Perbaikan:** Jika gerbang ini dimaksudkan sebagai kontrol akses, verifikasi ulang ke server selalu (atau gunakan signature); jika hanya onboarding, jangan blokir mode offline/print.

### [LOW] L-4. TUI: tombol persetujuan menangkap ketikan yang sedang berjalan
- **Lokasi:** `src/ui/app.rs:2241-2375`
- **Masalah:** Saat `pending_tool_approval` aktif, seluruh keypress diarahkan ke dialog; mengetik pesan yang diawali `y` akan langsung menyetujui shell/write. Pengguna yang sedang mengetik cepat bisa tidak sadar menyetujui.
- **Perbaikan:** Gunakan konfirmasi eksplisit (mis. `Ctrl+Y` / Enter pada tombol terpilih) atau buffer input terpisah.

### [LOW] L-5. `std::env::vars()` dapat panic pada nilai env non-UTF-8
- **Lokasi:** `src/tools/mod.rs:1578`, `src/tools/mod.rs:1734`, `src/extensions/mcp.rs:1211`
- **Masalah:** `vars()` panic bila ada variabel environment dengan byte non-UTF-8 (umum di Unix). Sebaiknya `vars_os()` + `to_string_lossy`.
- **Perbaikan:** Iterasi `std::env::vars_os()`.

### [LOW] L-6. `mcp.json` kustom menerima URL `http://` dan probe/call tidak memvalidasi origin
- **Lokasi:** `src/ui/extensions.rs:961-994`, `src/extensions/mcp.rs:1459-1494`, `src/extensions/mcp.rs:1850-1885`
- **Masalah:** URL HTTP kustom tanpa validasi skema; `probe_mcp_http`/`call_mcp_tool_http` mengirim request ke URL apa pun (bearer hanya dicegah, request tetap jalan) → potensi SSRF lokal bila config dimanipulasi.
- **Perbaikan:** Validasi `is_safe_bearer_url` untuk semua request MCP HTTP; tolak skema selain https/loopback.

### [LOW] L-7. `.env` workspace berisi kredensial nyata (tidak ter-track git)
- **Lokasi:** `D:/Dalang Harness/.env`
- **Isi:** `RESEND_API_KEY=re_...`, `SECRET_CLIENT=GOCSPX-...` (Google OAuth client secret).
- **Status:** Tidak pernah di-commit (dicek via `git log -- .env`), sudah masuk `.gitignore`.
- **Rekomendasi:** Rotasi kredensial bila folder ini pernah dibagikan/di-zip; jangan andalkan `.gitignore` saja.

---

## Temuan Web API (`website/backend/server.py`)

### [MEDIUM] W-1. User enumeration di endpoint auth
- **Lokasi:** `server.py:1801-1804` (register → 409 "Email sudah terdaftar"), `server.py:1830-1832` (login → pesan khusus akun Google), `server.py:2068-2070` (forgot-password → 404 "Email tidak terdaftar").
- **Dampak:** Penyerang dapat memetakan email terdaftar dan tipe akun.
- **Perbaikan:** Respons seragam ("Jika email terdaftar, kode OTP telah dikirim") dan selalu jalankan alur yang sama.

### [LOW] W-2. Kode OTP & authorization code Google bocor ke log
- **Lokasi:** `server.py:1118-1119`
- **Masalah:** `log_message()` mencetak `self.path` lengkap termasuk query string: `code=`, `state=`, `id=` challenge OTP.
- **Perbaikan:** Redaksi query string pada log (atau log path saja tanpa query).

### [LOW] W-3. Hash OTP memakai `challenge_id` publik sebagai kunci HMAC
- **Lokasi:** `server.py:865-866`
- **Masalah:** `HMAC(key=challenge_id, msg=code)` dengan `challenge_id` tersimpan di DB dan tampil di URL. Jika DB bocor, tebakan 6 digit dapat di-brute-force offline dengan sangat cepat (ruang 10^6).
- **Perbaikan:** Gunakan secret server-side (HMAC key acak di env) + pepper, atau argon2 untuk OTP.

### [LOW] W-4. Lockout reset password dapat dipicu penyerang (DoS)
- **Lokasi:** `server.py:2071-2077`, `server.py:2129-2146`
- **Masalah:** Penyerang cukup memanggil `forgot-password` untuk email korban lalu 5x `reset-password` salah → `reset:{email}` terkunci 24 jam. Lockout berbasis email tanpa faktor pembeda per perangkat.
- **Perbaikan:** Batasi lockout per kombinasi IP+email atau gunakan exponential backoff, bukan lockout global 24 jam.

### [LOW] W-5. Status "OAuth terhubung" di website hanya label kosmetik
- **Lokasi:** `server.py:2373-2407`
- **Masalah:** `/api/plugins/connect` langsung menandai `oauth_connected=1` dengan `account_label` bebas tanpa alur OAuth. UI menampilkan "OAuth ✓" padahal tidak ada token/otorisasi nyata.
- **Dampak:** Menyesatkan pengguna dan bisa disalahartikan sebagai bukti koneksi.
- **Perbaikan:** Ganti nama menjadi "label akun" atau jalankan alur OAuth sesungguhnya.

### [LOW] W-6. Proteksi CSRF hanya berbasis Origin dan meloloskan request tanpa Origin
- **Lokasi:** `server.py:1140-1147`
- **Masalah:** `if not origin: return True`. Non-browser client atau browser lama tanpa Origin lolos. Cookie `SameSite=Lax` mengurangi risiko, tetapi endpoint `DELETE`/`POST` sebaiknya tetap mewajibkan token CSRF atau Origin/Referer.
- **Perbaikan:** Tolak request state-changing tanpa Origin (kecuali klien API dengan Bearer token).

### [LOW] W-7. Custom plugin HTTP menerima `http://` di server, tetapi ditolak CLI
- **Lokasi:** `server.py:2446-2450` vs `src/extensions/mod.rs:937-950`
- **Masalah:** Inkonsistensi validasi: server mengizinkan `http://`, CLI hanya menerima HTTPS/loopback sehingga plugin terlihat valid di web tapi dilewati saat sync (masuk `skipped`).
- **Perbaikan:** Samakan aturan (server wajib HTTPS untuk endpoint HTTP).

### [LOW] W-8. Kanal side-channel & DoS ringan
- `scrypt` (n=16384, r=8) dijalankan di thread request tanpa batas konkurensi; 25 login/menit/IP dapat memakan CPU/memori signifikan (`ThreadingHTTPServer` tanpa connection limit).
- `verify-otp`/`reset-password` memakai `BEGIN IMMEDIATE` di SQLite tunggal; beban tulis tinggi bisa memicu `database is locked`.
- `_public_origin()` mempercayai header `Host` (saat ini tidak dieksploitasi karena `GOOGLE_REDIRECT_URI` selalu terisi default).
- **Perbaikan:** Semaphore global untuk scrypt, `limit_req` di nginx, worker pool terbatas.

### [INFO] W-9. Akun Google menautkan otomatis ke akun email yang sama
- **Lokasi:** `server.py:1591-1601`
- **Catatan:** Perilaku standar "Sign in with Google", tetapi pengambilalihan email (mis. daur ulang alamat/domain) akan memberi akses ke akun password. Pertimbangkan verifikasi tambahan bila email sudah terdaftar dengan password.

---

## Yang Sudah Baik (tidak perlu diubah)

- Context policy: canonicalization, penolakan symlink keluar root, blokir `.git/.dalang/.env*`, proteksi NTFS ADS (`:`), cek ukuran sebelum baca (`src/context/policy.rs`).
- Edit atomik: `NamedTempFile` + `persist`, verifikasi SHA-256 sebelum apply, undo pre-validasi semua entri sebelum mutasi (`src/change/apply.rs`).
- OAuth: PKCE `S256`, `state` acak 128-bit, validasi URL HTTPS/loopback, DCR, refresh lock per provider, redaksi token di `Debug` (`src/extensions/oauth.rs`).
- MCP stdio: validasi metachar shell, scrub env rahasia, `process_group` + kill tree (`src/extensions/mcp.rs`).
- Git tools: `--no-ext-diff --no-textconv`, `core.fsmonitor=false`, pathspec exclude `.env*/.dalang`, scrub env `GIT_*`.
- Web API: SQLite berparameter (tidak ada SQLi), scrypt + `compare_digest`, cookie `HttpOnly` + `SameSite=Lax` + `Secure` di HTTPS, `BEGIN IMMEDIATE` untuk konsumsi OTP (anti-replay), lockout 5x/24 jam, CSP ketat + `frame-ancestors 'none'`, semua interpolasi DOM di `auth.js`/`plugins.js` di-escape (tidak ditemukan XSS), service systemd ter-hardening (`ProtectSystem=strict`, user non-root).
- Installer memverifikasi SHA-256; GitHub Actions di-pin ke commit SHA.

---

## Kekurangan Produk / Arsitektur / Proses

1. **Ketergantungan wajib ke website eksternal**: semua pemakaian normal CLI (termasuk `-p`) diblokir sampai login Google ke `dalangharness.web.id` (`src/main.rs:272-316, 442-445`). Offline/air-gapped tidak bisa; jika website down pada first-run, tool tidak bisa dipakai. Gate ini juga bukan kontrol keamanan nyata (lihat L-3).
2. **Duplikasi katalog di dua bahasa**: `CURATED_CATALOG` di `server.py` (~740 baris) dan katalog di `src/extensions/plugins.rs` + `mcp.rs` + `plugins.js` harus sinkron manual — rawan drift (sudah terlihat beda penamaan/isi).
3. **Monolit & ukuran file**: `src/ui/app.rs` 4.500 baris, `server.py` 2.567 baris (satu file berisi katalog + seluruh routing), `extensions/mod.rs` 1.753 baris. Sulit diuji dan di-maintain; disarankan split per modul/router.
4. **Tidak ada LICENSE** di repo (tidak ada file `LICENSE`), padahal publik dan installer mempromosikan pemakaian luas.
5. **CI belum mencakup**: `cargo audit` / dependency scanning, SAST (CodeQL), Dependabot, tes frontend/E2E, dan release workflow tidak menjalankan `fmt --check`/`clippy`. Tidak ada penandatanganan binary (minisign/cosign) — checksum diunduh dari kanal yang sama (TOFU).
6. **Observability & operasional**: `server.py` hanya `print()` ke stdout (tanpa rotasi/level/structured log), tanpa healthcheck mendalam (DB), tanpa backup DB otomatis, tanpa rate limit di nginx.
7. **Nginx default masih HTTP**: `website/backend/nginx-dalang.conf` blok port 80 aktif tanpa redirect 301 sampai HTTPS di-uncomment manual (`deploy-vps.sh` menangani ini hanya jika sertifikat sudah ada).
8. **Keamanan default UI**: YOLO/auto-approve dapat diaktifkan hanya dengan `/yolo` tanpa konfirmasi ulang; status notice panjang mudah terlewat.
9. **Fungsional kecil**:
   - `.gitignore` discovery hanya membaca root `.gitignore`, tidak nested; semantik `**` disederhanakan (`src/context/policy.rs:389-476`).
   - Paste TUI tanpa batas ukuran (`src/ui/app.rs:2113-2135`) → clipboard sangat besar bisa membekukan UI.
   - `--doctor` mengklaim "state.db bebas secret" (tidak akurat, lihat L-2).
   - `sync_plugins_from_web` tidak melaporkan plugin personal yang dilewati karena URL non-HTTPS secara eksplisit (masuk `skipped` bersama item lain).
10. **Dokumentasi keamanan**: README menyebut token OAuth/web sync dienkripsi DPAPI di Windows, tetapi API key provider di `~/.dalang/.env` tetap plaintext di semua OS; belum ada dokumen threat model / SECURITY.md.

---

## Prioritas Perbaikan (urutan eksekusi)

1. **H-1** — Ikat OAuth token ke origin/resource sebelum mengirim bearer; hentikan auto-enable MCP dari sync.
2. **M-1 & M-2** — Samakan penanganan `Warn` di TUI/CLI dan perkuat guard shell (normalisasi `${HOME}`, `eval`, redirect, allowlist).
3. **M-3** — Hapus refresh `last_snapshots` pasca-respons di TUI.
4. **M-4 & M-5** — Allowlist `.env` proyek; wajibkan HTTPS untuk base URL provider non-loopback.
5. **W-1..W-4** — Seragamkan respons auth, redaksi log, HMAC key server-side untuk OTP, batasi lockout per IP+email.
6. **L-1..L-6** — Sanitasi escape terminal, permission `0600` state DB, `vars_os()`, validasi URL MCP HTTP, konfirmasi eksplisit TUI.
7. Tambahkan `LICENSE`, `SECURITY.md`, `cargo audit` + CodeQL di CI, dan `limit_req` di nginx.
