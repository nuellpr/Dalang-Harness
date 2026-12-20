# Standar & Proses Code Review — Dalang Harness

| Field | Nilai |
| :--- | :--- |
| Pemilik | Maintainer (`@nuellpr`) |
| Versi | 1.2 (2026-12-20) — terjemahan Bahasa Indonesia |
| Berlaku untuk | `nuellpr/Dalang-Harness` — Rust CLI/TUI (`src/`), Web API (`website/backend/`), website statis (`website/`), installer, CI/CD, docs |
| Dokumen terkait | `SECURITY.md`, `SECURITY_AUDIT.md`, `AUDIT_2026-12-20.md`, `docs/CAPABILITY_PLAN.md` (mentoring & pertumbuhan skill), `.github/pull_request_template.md`, `.github/CODEOWNERS`, `scripts/review_metrics.py`, `scripts/quality_gate.sh` |

---

## 1. Tujuan & Prinsip

**Tujuan:** membuat kualitas kode dapat diprediksi dan tidak bergantung pada siapa yang kebetulan menulis atau me-merge perubahan.

1. **Review perubahan, bukan orangnya.** Komentar menyasar kode, risiko, dan bukti.
2. **Otomatiskan yang mekanis, review yang semantik.** Formatting, lint, tes, audit dependensi, cek sintaks, dan SAST adalah tugas CI. Manusia fokus pada correctness, desain, batas keamanan, dan edge case yang tidak bisa dinilai mesin.
3. **Kedalaman proporsional risiko.** Perbaikan typo di file docs dan perubahan penanganan token OAuth tidak boleh mendapat scrutiny yang sama. Bagian 2.2 mendefinisikan tier pemicu.
4. **Perubahan kecil, satu tujuan.** Kualitas review runtuh di atas ~400 baris berubah. Pisahkan refactor dari perubahan perilaku.
5. **Setiap komentar blocking harus bisa ditindaklanjuti.** Sebutkan severity, mengapa penting, dan arah perbaikan yang konkret.
6. **Bukti di atas klaim.** "Tes lulus" berarti PR menunjukkan tes apa yang ditambah/dijalankan dan CI hijau.
7. **Standar ini berevolusi.** Komentar review yang berulang adalah sinyal untuk menambah lint, tes, atau item checklist (Bagian 9.4).

---

## 2. Cakupan Review

### 2.1 Dalam cakupan (wajib direview sebelum merge)

Semua yang masuk ke `main`: kode sumber, tes, migrasi, aset website, workflow CI, skrip deploy, installer, konfigurasi, dan dokumentasi.

### 2.2 Pemicu dan kedalaman review

| Pemicu | Contoh | Review minimum | Reviewer wajib |
| :--- | :--- | :--- | :--- |
| **Perubahan standar** | Fitur, bug fix, refactor, perubahan tes saja, docs | Checklist lengkap (Bagian 5) | 1 reviewer non-author |
| **Perubahan sensitif keamanan** | Apa pun di `src/context/`, `src/change/`, `src/tools/`, `src/extensions/oauth.rs`, `src/extensions/mcp.rs`, `src/extensions/mod.rs`, `src/provider/`, `src/session/restore.rs`, `website/backend/server.py`, installer, `.github/`, kode auth/OAuth/OTP/CSRF/rate-limit, penanganan rahasia, eksekusi shell, validasi path file | Checklist lengkap + **Checklist Security** (5.4) | Security reviewer **dan** maintainer |
| **Perubahan perilaku TUI/CLI** | Alur approval tool, agent loop, enforcement budget, resume sesi, pindah model | Checklist lengkap + cek paritas CLI ⇄ TUI | 1 reviewer non-author |
| **Dependency bump** | PR Dependabot (`build(deps)`) | CI hijau (`cargo test`, `cargo audit`, CodeQL) + baca release notes untuk bump major/minor | 1 reviewer non-author; bump **major** wajib maintainer |
| **Perubahan CI / release / ruleset** | `.github/workflows/*`, skrip rilis, skrip deploy | Checklist lengkap + Checklist Security | Maintainer |
| **Docs-only** | `*.md`, teks `website/docs.html` saja | Akurasi + cek tautan/perintah | 1 reviewer non-author |
| **Hotfix** | Insiden produksi, patch keamanan | CI hijau + checklist terfokus (5.1–5.4) | Maintainer; post-merge review ≤ 2 hari kerja (Bagian 8.5) |
| **Tag rilis** | Tag `v*` yang memicu `release.yml` | Verifikasi kondisi `main` yang sudah di-merge + changelog | Maintainer |

### 2.3 Di luar cakupan / jalur ringan

- Artefak hasil generate (`target/`, `Cargo.lock` di dalam PR Dependabot, `__pycache__/`) — tidak direview manual; verifikasi asalnya saja.
- Output `cargo fmt` murni tanpa perubahan semantik (label `fmt-only`, satu reviewer cukup spot-check).
- PR draft dan branch eksperimental — tidak wajib direview sampai ditandai **Ready for review**; draft tidak boleh di-merge.

### 2.4 Panduan ukuran perubahan

| Ukuran (tambahan + hapus, di luar lockfile) | Ekspektasi |
| :--- | :--- |
| ≤ 250 baris | Ideal. Kedalaman review normal. |
| 251–400 baris | Dapat diterima jika satu tujuan. |
| 401–800 baris | Pecah, atau justifikasi di deskripsi PR dan beri label `size:exception`. |
| > 800 baris | Wajib dipecah (PR bertumpuk boleh) kecuali mekanis (rename, katalog hasil generate) atau hotfix darurat. |

PR yang mencampur refactor dengan perubahan perilaku tetap dipecah meski kecil: PR refactor dulu (behaviour-preserving, tes tidak berubah), lalu PR perilaku.

### 2.5 Artefak wajib per PR

- **Tes** untuk setiap perubahan perilaku atau bug fix (tes regresi yang mereproduksi bug lebih dulu).
- **Docs** diperbarui bila flag CLI, env var, slash command, endpoint, atau perilaku yang terlihat pengguna berubah (`README.md`, `website/docs.html`, `SECURITY.md`).
- **Catatan keamanan** di deskripsi PR untuk perubahan sensitif keamanan: ancaman yang dipertimbangkan, batas yang disentuh, mengapa aman.
- **Tanpa rahasia, kredensial, isi `.env`, atau path lokal** di kode, tes, atau teks PR.

---

## 3. Peran & Tanggung Jawab

| Peran | Siapa | Tanggung jawab |
| :--- | :--- | :--- |
| **Penulis (Author)** | Siapa pun yang membuka PR | Jaga PR kecil dan satu tujuan; self-review diff sebelum minta review; pastikan CI hijau; tulis deskripsi PR lengkap (apa/mengapa/risiko/bukti); tambah tes dan docs; balas semua komentar; minta review ulang setelah perubahan substantif. |
| **Primary reviewer** | Maintainer atau kontributor terpercaya (ditugaskan via `CODEOWNERS` atau diminta) | Baca seluruh diff; terapkan checklist yang relevan; respons sesuai SLA; klasifikasikan tiap komentar dengan severity; approve hanya bila kriteria Bagian 7 terpenuhi; verifikasi klaim (tes, cek manual) alih-alih memercayai deskripsi. |
| **Security reviewer** | Maintainer (dan kontributor yang telah menyelesaikan review keamanan di area tersebut, mis. penulis audit sebelumnya) | Wajib untuk path sensitif keamanan (Bagian 2.2). Memverifikasi trust boundary, validasi input, penanganan rahasia, jalur error, dan bahwa tes mencakup kasus penyalahgunaan. Dapat memasang `security:hold`. |
| **Maintainer / Approver** | `@nuellpr` (hak merge) | Approval akhir dan merge; menyelesaikan perselisihan; pemilik ruleset, CI, dan standar ini; mengalihkan review basi; memimpin post-incident review. |
| **Otomasi (CI bot)** | GitHub Actions, CodeQL, Dependabot, `cargo audit`, `test_server.py` | Menegakkan baseline mekanis; memblokir merge saat gagal. Otomasi tidak pernah menggantikan approval manusia pada path sensitif keamanan. |

### 3.1 Penugasan reviewer

1. `CODEOWNERS` meminta pemilik path secara otomatis.
2. Penulis boleh menyarankan reviewer di deskripsi PR tetapi tidak boleh meng-approve PR sendiri.
3. Jika reviewer yang ditugaskan tidak tersedia (cuti, konflik kepentingan), maintainer mengalihkan dalam 1 hari kerja.
4. Untuk perubahan lintas area (mis. provider + TUI + tes), satu reviewer membaca seluruh diff; reviewer domain kedua boleh ditambah untuk bagian sensitifnya saja.

### 3.2 Fallback solo-maintainer

Bila tidak ada reviewer kedua yang mumpuni:

- PR standar dan docs: penulis melengkapi **self-review checklist** di badan PR dan menunggu CI hijau; beri label `review:solo`.
- PR sensitif keamanan: utamakan reviewer eksternal (maintainer kedua, kontributor terpercaya, atau pass review keamanan terdokumentasi). Jika mustahil, terapkan **cooling-off 1 hari kerja** antara pembukaan dan merge, catat alasannya di PR, dan beri label `review:solo` + `security:cooling-off`. Hotfix dikecualikan dari cooling-off tetapi wajib post-merge review ≤ 2 hari kerja.

### 3.3 Ringkasan RACI

| Aktivitas | Penulis | Reviewer | Security reviewer | Maintainer |
| :--- | :---: | :---: | :---: | :---: |
| Deskripsi PR, tes, docs | R | C | I | I |
| Code review & checklist | C | R | C (sensitif) | A |
| Sign-off keamanan | I | C | R | A |
| Approval & merge | I | C | C | R/A |
| Keputusan eskalasi | I | C | C | R/A |
| Metrik & update proses | C | C | C | R/A |

R = responsible, A = accountable, C = consulted, I = informed.

---

## 4. Alur Review & SLA

### 4.1 Status

```
Draft ──► Ready for review ──► CI hijau ──► Dalam review ──► Changes requested ──► Re-review ──► Approved ──► Squash merge ──► Branch otomatis dihapus
                                     │                         │
                                     └── CI merah: penulis     └── penulis push perbaikan + balas tiap thread
                                         memperbaiki
```

1. **Self-review sebelum minta review.** Penulis membaca `git diff main...HEAD` ujung-ke-ujung, menghapus kode debug, memeriksa template PR, memastikan CI hijau.
2. **Minta review.** Tandai ready, isi template, minta reviewer dari `CODEOWNERS`.
3. **Review.** Reviewer membaca diff dari atas ke bawah, menerapkan Bagian 5, memposting satu review terpadu (bukan setetes komentar per baris berjam-jam), lalu memilih Approve / Request changes / Comment.
4. **Penulis merespons.** Setiap komentar mendapat balasan: diperbaiki (dengan commit), atau ditolak dengan alasan. Selesaikan thread hanya setelah balasan diposting.
5. **Re-review.** Reviewer memverifikasi perbaikan dan thread yang belum selesai; approve atau minta perubahan lagi.
6. **Merge.** Approver memastikan Bagian 7 terpenuhi, lalu **Squash and merge** (atau Rebase and merge) — merge commit dinonaktifkan oleh pengaturan repo; linear history wajib.

### 4.2 Service level

| Kejadian | Target | Tindakan saat meleset |
| :--- | :--- | :--- |
| Respons manusia pertama setelah "Ready for review" | ≤ 4 jam kerja (maks 1 hari kerja) | Penulis ping; maintainer mengalihkan (Bagian 8.3) |
| Review selesai (approve / request changes) | ≤ 1 hari kerja untuk ≤ 400 baris; ≤ 2 hari kerja untuk PR lebih besar atau sensitif keamanan | Eskalasi ke maintainer |
| Re-review setelah penulis push perbaikan | ≤ 1 hari kerja | Eskalasi |
| Security review | ≤ 2 hari kerja (≤ 4 jam untuk hotfix/patch keamanan) | Eskalasi ke security reviewer / maintainer |
| Merge PR Dependabot | ≤ 3 hari kerja setelah CI hijau | Maintainer tangani batch mingguan |
| Hotfix | Review dimulai ≤ 2 jam, merge di hari yang sama bila CI hijau | Post-incident review ≤ 2 hari kerja |

### 4.3 Aturan re-review

- Setiap commit baru setelah approval wajib approval ulang **jika** mengubah logika, tes, atau file terkait keamanan.
- Tindak lanjut typo/docs boleh di-merge dengan approval yang ada bila reviewer mengonfirmasi lewat komentar.
- Force-push setelah review tidak diizinkan pada PR yang sedang direview (menyembunyikan komentar mana yang sudah ditangani); push commit baru, squash saat merge.

---

## 5. Checklist Review

Pakai bentuk singkat di `.github/pull_request_template.md`; item detail di bawah adalah rujukan. Tandai item yang tidak berlaku **N/A** dengan alasan — jangan biarkan kosong.

### 5.1 Correctness (Kebenaran)

- [ ] Perubahan melakukan apa yang diklaim PR, dan hanya itu (tanpa perubahan nyasar).
- [ ] Edge case tertangani: input kosong, `None`/`null`, nilai nol/negatif, Unicode/non-ASCII, input sangat panjang, panggilan duplikat, panggilan bersamaan/re-entrant.
- [ ] Jalur error: kegagalan dilaporkan, bukan ditelan (`let _ =`, `except` kosong, `Result` diabaikan); kegagalan parsial meninggalkan state yang konsisten.
- [ ] State machine membersihkan dirinya sendiri (flag pending, panel review, prompt antrean, approval yang di-arm, state modal) — *pola bug berulang di repo ini*.
- [ ] CLI dan TUI berperilaku konsisten untuk aturan bersama (approval, budget, plan mode, antrean tool) — *pola bug berulang*.
- [ ] Cleanup resource di semua jalur (temp file, proses anak, transaksi DB, listener, task yang di-spawn).
- [ ] Hasil async/latar dijaga terhadap kebasian (generation ID, pembatalan, hasil telat setelah pindah sesi).
- [ ] Tes: perilaku baru punya tes; bug fix punya tes regresi yang gagal sebelum perbaikan; tes menguji perilaku, bukan detail implementasi; tanpa sleep/flaky test.
- [ ] Persistensi/migrasi: perubahan skema idempoten, kompatibel dengan DB yang ada, dan ditutup tes.

### 5.2 Readability (Keterbacaan)

- [ ] Nama mendeskripsikan maksud (`is_sensitive_segment`, `prune_stale_grants`) — tanpa singkatan yang perlu didekode, tanpa nama menyesatkan (`estimated_chars` harus menghitung karakter, bukan byte).
- [ ] Fungsi melakukan satu hal dan muat dalam satu layar; rantai `match`/`if` bersarang diekstrak.
- [ ] Komentar menjelaskan **mengapa** (invarian keamanan, trade-off, workaround), bukan **apa** yang dilakukan baris berikutnya.
- [ ] String untuk pengguna jelas, konsisten bahasanya (Indonesia untuk pesan CLI/TUI, Inggris untuk identifier kode dan error API sesuai yang sudah berlaku), dan bisa ditindaklanjuti.
- [ ] Dead code, blok yang dikomentari, dan import/parameter tak terpakai dihapus.
- [ ] Deskripsi PR membuat reviewer paham perubahan tanpa harus membaca diff dulu.

### 5.3 Maintainability (Kemudahan Pemeliharaan)

- [ ] Tidak ada duplikasi logika di mana helper bersama sudah ada (mis. `sanitize_terminal_text`, `validate_oauth_url`, `is_safe_bearer_url`, `ContextPolicy`); salinan baru butuh alasan.
- [ ] Logika baru tinggal di modul yang tepat (`context/`, `change/`, `tools/`, `session/`, `provider/`, `extensions/`, `ui/app/`, `usage/`), bukan ditempel ke `main.rs` atau handler `server.py`.
- [ ] API publik dan format persisten tetap kompatibel ke belakang, atau jalur migrasi/kompatibilitasnya disertakan.
- [ ] Konstanta dan batas diberi nama dan didokumentasikan (batas ukuran, timeout, jumlah retry).
- [ ] Tipe error terstruktur (`thiserror` enum di Rust, objek error JSON di `server.py`); tanpa panic/unwrap pada data yang dikendalikan user atau model.
- [ ] Konfigurasi eksplisit (env var didokumentasikan di README/docs, default aman).
- [ ] Tes deterministik dan terisolasi (temp dir, DB in-memory, wiremock — tanpa panggilan jaringan live kecuali tes live ber-`#[ignore]`).

### 5.4 Security (Keamanan)

- [ ] **Trust boundary dihormati:** containment root workspace (`ContextPolicy::validate_candidate`, cek symlink, `validate_new_file_target`), path traversal (`..`, path absolut, drive/UNC Windows, NTFS ADS `:`), kebijakan file sensitif (`is_sensitive_segment`) tetap diterapkan pada path baru.
- [ ] **Rahasia:** tidak ada kredensial hardcode; rahasia hanya di `~/.dalang/.env`, overlay env, atau store DPAPI/`0600`; tidak pernah di-log, tidak di pesan error, tidak di URL/argumen proses; impl `Debug` meredaksi token.
- [ ] **Auth & sesi (`server.py`):** SQL hanya berparameter; flag cookie (`HttpOnly`, `SameSite`, `Secure`); cek Origin untuk write ber-cookie; OTP sekali pakai + lockout + perbandingan constant-time; invalidasi sesi saat ganti/reset password; tanpa enumerasi pengguna di respons maupun timing.
- [ ] **OAuth/MCP:** PKCE `S256`, validasi state, validasi URL HTTPS/loopback, token terikat origin endpoint kurasi (`is_curated_oauth_endpoint`), tanpa token ke URL sembarang, env stdio dibersihkan dari rahasia, batas ukuran/waktu pada body HTTP dan output anak.
- [ ] **Eksekusi shell/tool:** update denylist/guard mencakup bentuk perintah baru; verdict `Warn` tetap minta konfirmasi di mode YOLO; prompt approval tidak bisa di-auto-accept oleh ketikan type-ahead; teks dari model disanitasi sebelum output terminal (`sanitize_terminal_text`).
- [ ] **Input tidak tepercaya:** output model, instruksi repo, isi file, respons MCP, body HTTP divalidasi dan dibatasi ukurannya; tanpa `eval`, tanpa interpolasi shell dari string tak tepercaya, tanpa HTML dinamis tanpa escaping.
- [ ] **Frontend web:** semua interpolasi DOM di-escape (`escapeHtml`), tanpa inline script (CSP `script-src 'self'`), tautan eksternal `rel="noopener noreferrer"`, tanpa rahasia di `localStorage`.
- [ ] **Tes untuk kasus penyalahgunaan:** negative test ada untuk batas baru (traversal, input kebesaran, origin salah, OTP replay, state salah, URL non-HTTPS).
- [ ] Jika perubahan melemahkan/menghapus kontrol, `SECURITY.md`/dokumen audit diperbarui dan risiko diterima eksplisit oleh maintainer.

### 5.5 Performance (Performa)

- [ ] Tidak ada I/O blocking atau CPU berat di async runtime / UI thread (`spawn_blocking` untuk scan file, git, search; kerja `server.py` dibatasi).
- [ ] Tidak ada pertumbuhan tak terbatas: channel, buffer, cache, map, riwayat, log, bucket rate-limit punya batas atau eviksi.
- [ ] Hot path menghindari alokasi dan clone yang tidak perlu (render TUI per frame, lowercase per baris, clone riwayat penuh per request).
- [ ] Panggilan jaringan punya timeout connect/read/total dan retry terbatas; ukuran respons/body dibatasi.
- [ ] Database: query memakai indeks atau scan terbatas; tanpa N+1 di loop; transaksi ketat (`BEGIN IMMEDIATE` untuk read-modify-write).
- [ ] Perilaku input besar dipertimbangkan (repo besar, file 512 KB, percakapan panjang, banyak sesi) dan batas yang didokumentasikan diperbarui.
- [ ] Klaim performa menyertakan bukti (benchmark, profiling, atau catatan pengukuran di PR).

### 5.6 Tes, Docs & Kompatibilitas (semua PR)

- [ ] CI matrix hijau di Linux, Windows, macOS (`fmt --check`, `clippy -D warnings`, `cargo test --locked --all-targets`, `cargo audit`, `test_server.py`, `node --check website/*.js`, `bash -n`).
- [ ] CodeQL (JS/TS, Python) tanpa alert high-severity baru.
- [ ] Perubahan yang terlihat pengguna didokumentasikan (README, `website/docs.html`, `SECURITY.md`, help overlay / `SLASH_COMMANDS`).
- [ ] Dampak catatan rilis / changelog disebutkan di deskripsi PR.

---

## 6. Feedback & Severity

### 6.1 Taksonomi severity komentar

Awali setiap komentar review dengan salah satu tag ini:

| Tag | Arti | Wajib diselesaikan sebelum merge? |
| :--- | :--- | :--- |
| `[blocker]` | Bug, celah keamanan, kehilangan data, build rusak, perilaku salah | **Ya** — blokir keras |
| `[major]` | Cacat desain, edge case hilang, tes hilang untuk jalur kritis, regresi performa | **Ya**, atau ditunda eksplisit ke issue tertaut dengan persetujuan maintainer |
| `[minor]` | Perbaikan yang layak segera dilakukan; tidak memblokir rilis | Penulis memutuskan; balasan wajib |
| `[nit]` | Gaya/preferensi; non-blocking | Opsional; penulis boleh selesaikan tanpa perubahan |
| `[question]` | Reviewer butuh klarifikasi untuk menyelesaikan review | Wajib dijawab |
| `[praise]` | Mengapresiasi sesuatu yang dikerjakan dengan baik | Tidak |
| `[teach]` | Catatan pertumbuhan non-blocking: *mengapa*, pola umumnya, dan rujukan (doc/tes/kode saudara). Wajib minimal sekali di PR non-trivial (lihat `docs/CAPABILITY_PLAN.md` §3.1) | Tidak — tidak pernah memblokir merge |

Contoh:
- `[blocker] src/ui/app/submit.rs:170 — /undo menghapus file baru tetapi meninggalkan read grant; request berikutnya gagal di read_all_granted(). Cabut grant untuk entri was_new_file.`
- `[major] website/backend/server.py:1670 — update nama profil dijalankan sebelum validasi password dan di-rollback saat error. Validasi semua field dulu.`
- `[nit] src/ui/app/commands.rs:88 — pertimbangkan `trim_matches(['-', '_'])` daripada closure.`

### 6.2 Etiket reviewer

- Kumpulkan komentar dalam satu review; jangan memposting komentar baru per baris selama berjam-jam.
- Ajukan pertanyaan saat maksud tidak jelas (`[question]`) alih-alih mengasumsikan bug.
- Jelaskan risiko dan sarankan arah; tautkan file/baris persis dan, bila mungkin, tes atau doc yang gagal.
- Bedakan blocking dan non-blocking dengan jelas; jangan memblokir karena gaya pribadi.
- Jangan memperluas cakupan: perbaikan tak terkait menjadi `[nit]` atau issue lanjutan, bukan `[blocker]`.
- Re-review hanya delta plus thread yang belum selesai; jangan membuka lagi keputusan yang sudah selesai.
- Di PR non-trivial tambahkan satu komentar `[teach]` dan ringkasan akhir review: **1 kekuatan · 1 area tumbuh · 1 aksi sistemik** (tes, lint, item checklist, atau otomasi). Feedback pertumbuhan yang tidak terkait baris kode masuk ke 1:1, bukan thread PR publik.
- Sesuaikan mode bimbingan dengan level penulis di area tersebut (directive → guided → collaborative → delegated); lihat `docs/CAPABILITY_PLAN.md` §3.1. Komentar `[blocker]` keamanan/data-loss selalu directive.

### 6.3 Etiket penulis

- Balas **setiap** komentar: `Fixed in <commit>` / `Won't fix: <alasan>` / `Good catch — added test`.
- Push perbaikan sebagai commit baru selama review; squash saat merge.
- Jika tidak setuju, nyatakan trade-off dan eskalasi lebih awal (Bagian 8) alih-alih membiarkan thread menggantung.
- Jangan pernah menyelesaikan thread tanpa balasan; jangan pernah menandai PR sendiri sebagai approved.

---

## 7. Kriteria Persetujuan (Definition of Ready to Merge)

PR boleh di-merge hanya bila **semua** berikut terpenuhi:

1. **Approval:** minimal satu approval dari reviewer non-author (atau fallback solo-maintainer di 3.2 terdokumentasi dengan label).
2. **Sign-off keamanan:** untuk path sensitif keamanan (Bagian 2.2), approval eksplisit dari security reviewer dengan Checklist Security terisi.
3. **CI hijau:** semua check wajib lulus pada commit terbaru — `test-and-lint (ubuntu-latest)`, `test-and-lint (windows-latest)`, `test-and-lint (macos-latest)`, CodeQL `analyze`.
4. **Tidak ada blocker terbuka:** semua `[blocker]` selesai; semua `[major]` selesai atau ditunda dengan issue tertaut dan persetujuan maintainer; semua `[question]` terjawab; semua thread selesai.
5. **Tes:** perilaku baru/berubah tercakup; tes regresi ada untuk bug fix; tidak ada tes ignored baru tanpa alasan.
6. **Docs:** diperbarui bila perilaku, flag, env var, endpoint, atau postur keamanan yang terlihat pengguna berubah.
7. **Cakupan & ukuran:** satu tujuan; sesuai panduan ukuran atau berlabel `size:exception` dengan justifikasi.
8. **Kebersihan PR:** deskripsi lengkap (apa, mengapa, risiko, bukti tes), judul PR conventional commit (`feat:`, `fix:`, `docs:`, `refactor:`, `build:`, `chore:`), tanpa rahasia/artefak debug, tanpa file tak terkait.
9. **Metode merge:** **Squash and merge** (atau Rebase and merge); linear history dipertahankan; branch dihapus setelah merge.

**Kasus khusus**

- **Dependabot:** CI hijau + `cargo audit` bersih + CodeQL; bump minor/patch boleh di-approve setelah cek cepat tautan changelog; bump major wajib membaca breaking changes dan menjalankan full test suite lokal.
- **Hotfix:** approval maintainer + CI hijau; checklist terfokus boleh diringkas di badan PR tetapi wajib dilengkapi di post-merge review (Bagian 8.5).
- **Docs-only:** 1 approval + cek akurasi perintah/tautan; CI tetap wajib.
- **Break-glass (bypass ruleset):** hanya maintainer, hanya untuk insiden aktif, didokumentasikan di PR dengan alasan + tenggat post-merge review (≤ 1 hari kerja). Bypass ruleset tanpa post-merge review adalah insiden proses.

---

## 8. Prosedur Eskalasi

### 8.1 Tangga eskalasi

| Level | Situasi | Siapa yang memutuskan | Mekanisme |
| :--- | :--- | :--- | :--- |
| **L0** | Perselisihan normal atau komentar belum jelas | Penulis ↔ reviewer | Thread PR; target selesai dalam 1 hari kerja |
| **L1** | Tidak sepakat setelah 1 hari kerja; deadlock desain/pendekatan; reviewer tidak responsif | Maintainer | Komentar di PR + label `needs:decision`; maintainer memutuskan dan mencatat alasannya |
| **L2** | Perselisihan keamanan, dugaan kerentanan, kontrol melemah, rahasia terekspos | Security reviewer / maintainer | Label `security:hold`; **jangan merge**; pindahkan detail ke kanal privat di `SECURITY.md` bila belum publik |
| **L3** | Pelanggaran proses, SLA meleset berulang, masalah perilaku, tidak setuju dengan keputusan maintainer | Project owner | Pesan langsung / issue privat; hasil dicatat di review bulanan |

### 8.2 Eskalasi keamanan (jangan merge)

Jika ada peserta yang menduga kerentanan diperkenalkan atau terekspos oleh PR:

1. Tambah label `security:hold` dan hentikan merge.
2. Jangan menempel detail exploit, token, atau rahasia di PR publik; gunakan GitHub Private Vulnerability Reporting sesuai `SECURITY.md`.
3. Security reviewer menilai dalam 4 jam kerja; hasilnya berupa commit perbaikan + re-review, atau penerimaan risiko terdokumentasi di `SECURITY.md`.

### 8.3 Review basi / reviewer tidak responsif

| Waktu berlalu | Tindakan |
| :--- | :--- |
| > 1 hari kerja tanpa respons pertama | Penulis ping reviewer di PR dan via kanal langsung |
| > 2 hari kerja | Maintainer mengalihkan ke reviewer mumpuni lain; reviewer asal diberi tahu |
| Penulis tidak respons terhadap `[blocker]`/`[question]` selama 5 hari kerja | Label `stale`; setelah 10 hari kerja PR boleh ditutup (bisa dibuka lagi) |

### 8.4 Penulis tidak responsif / PR terbengkalai

Maintainer berkomentar sekali, menunggu 5 hari kerja, memberi label `stale`, menutup setelah 10 hari kerja. Branch boleh disimpan; PR baru boleh merujuknya.

### 8.5 Hotfix dan review insiden

1. Penulis membuka PR berlabel `hotfix` dengan diff minimal dan rujukan insiden.
2. Maintainer mereview dalam 2 jam; CI wajib hijau kecuali break-glass berlaku.
3. Merge, lalu deploy sesuai runbook.
4. Dalam 2 hari kerja: post-merge review (checklist lengkap) dicatat sebagai komentar PR; gap apa pun menjadi issue lanjutan.
5. Jika defect lolos karena terlewat review, tambahkan item checklist atau check otomatis (Bagian 9.4).

### 8.6 Konflik kepentingan

Reviewer yang menulis atau ikut menulis perubahan tidak boleh menjadi satu-satunya approver. Jika satu-satunya reviewer yang tersedia adalah penulis, fallback solo-maintainer (3.2) berlaku.

---

## 9. Pelacakan & Pengukuran Efektivitas Review

### 9.1 Sumber data

- **Data PR GitHub** (REST API / Insights): `created_at`, `merged_at`, `additions`, `deletions`, `changed_files`, `commits`, reviews (`state`, `submitted_at`, `user`), review comments, issue comments, label, check runs.
- **Label untuk metrik:** `hotfix`, `security`, `size:exception`, `review:solo`, `security:cooling-off`, `needs:decision`, `security:hold`, `stale`, `fmt-only`, plus penulis Dependabot (`app/dependabot`).
- **Tooling CI & keamanan:** hasil GitHub Actions, alert CodeQL, advisory `cargo audit`.
- **Defect post-merge:** issue berlabel `bug` yang merujuk PR/commit; temuan keamanan dari audit (`SECURITY_AUDIT.md`, `AUDIT_*.md`) dan laporan privat.

Kolektor siap pakai ada di `scripts/review_metrics.py` (hanya stdlib; memakai `GITHUB_TOKEN` atau fallback baca tanpa autentikasi untuk repo publik). Skrip mencetak laporan Markdown dan opsi JSON.

```bash
# Laporan bulanan untuk PR yang di-merge sejak tanggal tertentu
GITHUB_TOKEN=<token> python3 scripts/review_metrics.py \
  --repo nuellpr/Dalang-Harness --since 2026-12-01 --format md
```

### 9.2 Definisi metrik, target, kadensi

| Metrik | Definisi / formula | Target | Kadensi |
| :--- | :--- | :--- | :--- |
| **Review coverage** | PR human yang di-merge dengan ≥ 1 approval dari reviewer non-author, non-bot ÷ PR human yang di-merge | 100% (PR solo-mode berlabel `review:solo` dilaporkan terpisah) | Bulanan |
| **First-response time** | Median jam dari `created_at` PR ke review/komentar human non-author paling awal (PR human) | ≤ 8 jam kerja | Bulanan |
| **Review dwell time** | Median dan p90 jam dari `created_at` ke `merged_at` (PR human) | Median ≤ 24 j, p90 ≤ 48 j | Bulanan |
| **PR size** | Median baris berubah (tambahan + hapus; Dependabot dikecualikan); porsi PR human > 400 baris | Median ≤ 250; > 400 baris ≤ 15% | Bulanan |
| **Review depth** | Median komentar review human per 100 baris berubah (PR human dengan > 0 baris) | ≥ 1,0 untuk PR non-trivial (pantau tren; bukan kuota) | Bulanan |
| **Rubber-stamp rate** | PR human yang di-approve tanpa komentar human non-author ÷ PR human yang di-approve | ≤ 20% | Bulanan |
| **Rework rate** | PR human yang direview dengan ≥ 1 review `CHANGES_REQUESTED` ÷ PR human yang direview | Pantau; tren menurun | Bulanan |
| **CI first-pass rate** | PR yang semua check-nya sukses saat merge ÷ PR yang di-merge dengan check run | ≥ 85% | Bulanan |
| **Security review compliance** | PR human sensitif keamanan dengan approval security reviewer ÷ PR human sensitif keamanan | 100% | Bulanan |
| **Defect escape rate** | Issue `bug`/keamanan post-merge yang terkait PR merge di jendela waktu ÷ PR human di jendela itu (pakai `--escaped-bugs N`) | Tren menurun; **0** escaped critical/security | Bulanan / kuartalan |
| **Hotfix rate** | PR `hotfix` ÷ PR yang di-merge | ≤ 5% | Kuartalan |
| **Escalation rate** | PR yang mencapai L1+ ÷ PR yang di-merge | Pantau; selidiki tren naik | Kuartalan |
| **Checklist compliance** | PR sampel dengan template terisi lengkap (termasuk alasan N/A) ÷ PR sampel | ≥ 95% | Sampling kuartalan (≥ 10 PR atau semua jika kurang) |
| **Dependabot latency** | Median hari dari PR Dependabot dibuka sampai merge | ≤ 3 hari kerja | Bulanan |

### 9.3 Pelaporan & kadensi

- **Mingguan (15 menit):** triage PR terbuka — yang belum dapat respons pertama > 1 hari kerja, yang berlabel `security:hold` / `needs:decision`, backlog Dependabot.
- **Bulanan (30 menit):** jalankan `review_metrics.py`, bandingkan dengan target dan bulan sebelumnya, catat PR penting (review teladan dan escaped defect). Satu action item per target yang meleset, ditugaskan ke maintainer.
- **Kuartalan (60 menit):** deep-dive sampel 10 PR yang di-merge diskor terhadap checklist Bagian 5; tinjau escaped defect; perbarui standar ini, checklist, template PR, dan otomasi. Naikkan versi di tabel atas.

### 9.4 Menutup loop (aturan perbaikan proses)

- **Otomatiskan pengulangan ketiga:** jika komentar yang sama muncul di tiga review, tambahkan lint, tes, check CI, atau item checklist agar tertangkap mekanis.
- **Setiap defect yang lolos** mendapat catatan akar masalah di post-mortem: tes hilang? item checklist hilang? otomasi hilang? Perbarui artefak terkait di PR yang sama dengan perbaikannya.
- **Pemangkasan checklist:** hapus item yang sudah otomatis penuh atau tidak pernah menangkap apa pun; jaga checklist cukup pendek agar diisi dengan jujur.

### 9.5 Guardrail anti-gaming

- Jangan mengoptimasi jumlah komentar saja — pasangkan **review depth** dengan **defect escape rate** dan **dwell time**.
- Jangan menukar security review compliance dengan kecepatan; hotfix adalah satu-satunya bypass dan selalu diikuti post-merge review.
- Metrik menggambarkan proses, bukan individu; ditinjau maintainer, tidak dipakai untuk meranking kontributor.
- CI hijau itu perlu, bukan cukup: metrik rubber-stamp dan defect-escape ada untuk mendeteksi "approve tanpa membaca".

---

## 10. Peta Tooling & Otomasi

| Kontrol | Lokasi | Ditegakkan? |
| :--- | :--- | :--- |
| PR wajib, linear history, check wajib, tanpa bypass | Ruleset GitHub pada `main` | Ya |
| Format, clippy `-D warnings`, tes, `cargo audit`, `test_server.py`, `node --check`, `bash -n`, CodeQL | `.github/workflows/ci.yml`, `codeql.yml` | Ya (check wajib) |
| Update dependensi | `.github/dependabot.yml` | PR otomatis |
| Build rilis (4 target) + checksum | `.github/workflows/release.yml` | Saat tag |
| Routing reviewer berbasis path | `.github/CODEOWNERS` | Requested reviewer (ruleset saat ini mewajibkan 0 approval → proses mewajibkan ≥ 1 approval non-author) |
| Checklist PR & self-review | `.github/pull_request_template.md` | Konvensi (diaudit via checklist compliance) |
| Metrik review | `scripts/review_metrics.py` | Run manual bulanan |
| Gerbang lokal | `scripts/quality_gate.sh` | Dijalankan penulis sebelum minta review |
| Secret scanning / vulnerability alerts | Pengaturan keamanan repo GitHub | Disarankan aktif |

**Review manusia fokus pada yang tidak bisa dilihat CI:** intent vs implementasi, edge case, cleanup state, paritas CLI/TUI, threat modelling, kejujuran jalur error, penamaan/desain, dan kualitas tes (tes lulus yang tidak meng-assert apa pun adalah `[blocker]`).

---

## 11. Lampiran

### A. Kartu cepat reviewer

1. Baca deskripsi PR dan issue tertaut; apakah diff sesuai intent yang dinyatakan?
2. Pindai **pola kegagalan yang dikenal di repo ini**:
   - state tertinggal setelah aksi (grant, panel review, prompt antrean, approval pending);
   - aturan diimplementasikan di CLI tetapi terlupa di TUI (atau sebaliknya);
   - sanitasi/escaping diterapkan di satu jalur output tetapi tidak di saudaranya;
   - denylist diperluas untuk satu nama tetapi tidak variannya;
   - error ditelan (`let _ =`, `except Exception: pass`) atau update parsial di-commit/rollback diam-diam;
   - perbedaan timing atau respons yang membocorkan keberadaan akun;
   - buffer/cache/loop tak terbatas.
3. Verifikasi tes benar-benar gagal tanpa perbaikan (minta bukti bila belum jelas).
4. Terapkan checklist keamanan untuk path sensitif; berhenti dengan `security:hold` bila ragu.
5. Klasifikasikan tiap komentar dengan tag severity; approve hanya bila Bagian 7 terpenuhi.

### B. Contoh severity (dari audit repositori ini)

| Tag | Contoh |
| :--- | :--- |
| `[blocker]` | `/undo` menghapus file yang baru dibuat tetapi meninggalkan read grant → semua request berikutnya gagal. |
| `[blocker]` | Token bearer OAuth bisa ditempel ke endpoint sembarang lewat config plugin hasil sync. |
| `[major]` | TUI tidak menegakkan budget proyek sementara CLI menegakkannya. |
| `[major]` | Kebijakan file sensitif melewatkan `*.pem` / `id_rsa`, dan tool read-only berjalan tanpa approval. |
| `[minor]` | `estimated_chars()` menghitung byte, bukan karakter Unicode, sehingga compaction terpicu lebih awal. |
| `[nit]` | Utamakan `trim_matches(['-', '_'])` daripada closure. |
| `[question]` | Apakah state `pending_session_delete` dibersihkan saat keluar dari view Sessions? |

### C. Kolektor metrik (baseline)

Jalankan kolektor setiap bulan dan tempel/lampirkan outputnya ke catatan review bulanan. Baseline pertama disimpan di `docs/review-metrics-baseline.md` (diperbarui 2026-12-20, PR merged sejak 2026-12-01: 20 total — 9 human, 11 Dependabot).

Sorotan baseline dan implikasinya:

| Sinyal | Baseline | Implikasi |
| :--- | :---: | :--- |
| Review coverage (PR human) | 0% | Belum ada PR dengan approval non-author sebelum merge → adopsi aturan approval + routing `CODEOWNERS`. |
| Review depth (komentar / 100 baris) | 0,0 | Nol komentar review human tercatat → checklist dan tag severity dibutuhkan agar review substantif. |
| Security review compliance | 0% (7 PR sensitif) | Perubahan sensitif keamanan di-merge tanpa sign-off tercatat → tegakkan `security:hold` dan Checklist Security. |
| PR size (median / porsi > 400 baris) | 1.260 baris / 75,0% | PR terlalu besar untuk review efektif → pecah pekerjaan; pakai `size:exception` hanya bila terjustifikasi. |
| CI green saat merge | 100% | Baseline otomasi solid; review manusia bisa fokus pada semantik. |
| Dependabot latency | 0,0 hari | PR dependensi di-merge cepat; pertahankan ≤ 3 hari kerja. |

Jalankan ulang bulanan dengan `--escaped-bugs <jumlah>` setelah label defect post-merge dipakai untuk mengisi defect escape rate. Jangan perlakukan bulan-bulan pertama sebagai penilaian performa — itu adalah titik awal tempat target diukur.

### D. Change log standar

| Versi | Tanggal | Perubahan |
| :--- | :--- | :--- |
| 1.0 | 2026-12-20 | Standar awal, template PR, CODEOWNERS, kolektor metrik. |
| 1.1 | 2026-12-20 | Tambah tag severity `[teach]`, ringkasan review mentoring, mode bimbingan progresif; tautkan `docs/CAPABILITY_PLAN.md` dan `scripts/quality_gate.sh`. |
| 1.2 | 2026-12-20 | Diterjemahkan ke Bahasa Indonesia; isi dan target tidak berubah. |
