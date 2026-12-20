# Rencana Kapabilitas & Mentoring Engineering — Dalang Harness

| Field | Nilai |
| :--- | :--- |
| Pemilik | Maintainer / Tech Lead (`@nuellpr`) |
| Versi | 1.1 (2026-12-20) — terjemahan Bahasa Indonesia |
| Horizon | Rollout 90 hari, lalu ditinjau tiap kuartal |
| Berlaku untuk | Semua yang menulis atau meninjau kode di `nuellpr/Dalang-Harness` (Rust CLI/TUI, Python Web API, website statis, CI/CD) |
| Dokumen terkait | `CODE_REVIEW.md` (standar review), `SECURITY.md`, `AUDIT_2026-12-20.md`, `docs/review-metrics-baseline.md`, `docs/capability-scorecard.csv`, `scripts/review_metrics.py`, `scripts/quality_gate.sh` |

---

## 0. Cara memakai rencana ini

Rencana ini menghubungkan tiga hal yang biasanya berjalan terpisah: **skill**, **review senior**, dan **quality gate**. Sengaja dibuat kecil dan rendah seremoni: setiap ritual menghasilkan artefak (komentar review, catatan clinic, metrik, tes, otomasi) dan setiap bulan punya satu tema fokus.

**Asumsi yang divalidasi di kalibrasi Minggu 1** (sesuaikan angkanya, bukan strukturnya):

- Ukuran tim 2–5 engineer; saat ini satu maintainer praktis menjadi satu-satunya reviewer senior (bus factor = 1).
- Profil campuran: Rust core/TUI, Python Web API, frontend/JS, CI/ops — orang bisa merangkap beberapa area.
- Anggaran waktu mentoring: ~4–5 jam/minggu waktu senior dan ~1–2 jam/minggu per engineer, diambil dari pekerjaan PR normal, bukan ditambahkan di atasnya.
- Data baseline di bawah berasal dari audit 16–20 Des 2026 dan run pertama `scripts/review_metrics.py`; level skill adalah **hipotesis awal** yang dikonfirmasi di sesi kalibrasi Minggu 1.

---

## 1. Posisi kita saat ini (baseline)

| Sinyal | Baseline (20 Des 2026) | Artinya |
| :--- | :--- | :--- |
| Audit keamanan/kualitas #1 (16 Des) | 1 High, 5 Medium, banyak Low | Batas keamanan sudah diterapkan di beberapa tempat, tetapi belum diverifikasi sistematis |
| Audit #2 (20 Des) | 5 Medium, 15 Low, 2 catatan performa — semua diperbaiki dengan tes regresi | Pola bug berulang: cleanup state, paritas CLI⇄TUI, sanitasi sebagian, denylist bolong, kegagalan parsial yang senyap |
| Alert CodeQL | 4 ditemukan → 0 terbuka (semua `fixed`) | SAST berguna di sini; JS/Python tercakup, Rust hanya lewat clippy/tes/audit |
| Review coverage (PR human) | **0%** | Belum ada PR dengan approval non-author sebelum merge |
| Review depth | **0,0** komentar per 100 baris berubah | Review praktis belum ada — kualitas bergantung pada penulis saja |
| Ukuran PR | median **1.260** baris; **75,0%** PR > 400 baris | PR terlalu besar untuk direview dengan baik; mendorong rubber-stamping |
| Security review compliance | **0%** (7 PR sensitif) | Path sensitif di-merge tanpa sign-off keamanan tercatat |
| CI green saat merge | **100%** | Baseline otomasi sudah kuat — pertahankan |
| Tes | 180 Rust lib + 5 binary + 11 integrasi (1 ignored live) + suite self-check Python | Cakupan bagus, tetapi coverage belum diukur dan negative test keamanan ditambahkan belakangan |
| Ruleset / CI | PR wajib, linear history, 5 check wajib, Dependabot, `cargo audit` | Gerbang mekanis kuat; yang kurang adalah lapisan manusia/pembelajaran |

**Kesimpulan:** lapisan tooling lebih maju daripada lapisan manusia. Tuas tercepat bukan menambah tool — melainkan **review senior terstruktur yang mengajarkan**, **PR kecil**, **testing regression-first**, dan **dua–tiga otomasi** yang menghilangkan kesalahan paling sering berulang.

---

## 2. Kesenjangan skill utama (berurutan prioritas)

Level: **1 Aware · 2 Guided · 3 Independent · 4 Proficient (mereview orang lain) · 5 Expert (melatih)**. Rubrik lengkap di Lampiran A.

| ID | Gap | Bukti di repositori ini | Perilaku target | Prioritas |
| :--- | :--- | :--- | :--- | :---: |
| **G1** | **Disiplin state-lifecycle & error path** | `/undo` meninggalkan read grant → sesi macet; panel review menyisakan `review = Some` yang memblokir antrean; desync overlay vs F-key; `/api/auth/profile` me-rollback update nama secara diam-diam; error MCP legacy membuat turn menggantung; batch tool paralel bisa menghilangkan `tool_result` | Setiap transisi state punya jalur cleanup eksplisit dan tes; tidak ada `let _ =` senyap pada kegagalan yang terlihat pengguna; kegagalan parsial dilaporkan | **P0** |
| **G2** | **Security mindset & threat modelling** | Denylist file sensitif melewatkan private key/credential store; discovery OAuth bisa diarahkan ke loopback; sanitasi diterapkan di satu jalur output tapi tidak di saudaranya; timing/enumeration di auth; ReDoS + header splitting ditemukan CodeQL | Setiap PR menyatakan trust boundary dan ancaman yang dipertimbangkan; negative test untuk kasus penyalahgunaan; checklist Security dipakai dengan paham, bukan formalitas | **P0** |
| **G3** | **Desain tes (regression-first, negatif, deterministik)** | Banyak perbaikan awal dikirim tanpa tes regresi yang gagal-dulu-lalu-lulus; tes terpusat di happy path; coverage belum pernah diukur | PR bug fix dimulai dengan tes reproduksi; setiap batas keamanan punya negative test; tidak ada sleep/live network di tes CI; diff coverage diukur | **P1** |
| **G4** | **Review craft (memberi dan menerima)** | Coverage 0%, 0 komentar/100 baris, median PR 1.260 baris, 75,0% > 400 baris | Reviewer memberi feedback spesifik, bertag severity, dan mengajarkan; penulis memecah PR dan menyertakan bukti tes; review depth ≥ 1,0/100 baris | **P0** |
| **G5** | **Penalaran async/performa & pengukuran** | Scan blocking di async runtime, rebuild TUI per frame, buffer tak terbatas, alokasi per baris; optimasi ditemukan dengan membaca kode, bukan profiling | "Ukur → batasi → optimasi → ukur ulang"; catatan benchmark/profiling di PR perf; setiap buffer/cache punya batas | **P1** |
| **G6** | **Ketangguhan Web/API (Python stdlib)** | Regex email backtracking (ReDoS), nilai header belum di-strip di sink, `IntegrityError` tak tertangani, race lock per-email, logging hanya `print()` | Validator linear-time, validasi-sebelum-mutasi, batas transaksi eksplisit, log terstruktur, abuse test di `test_server.py` | **P1** |
| **G7** | **Desain modular & disiplin refactor** | `server.py` ~2k baris dalam satu kelas handler; state machine TUI dulu satu file 4,5k baris (sudah dipecah); refactor tercampur perubahan perilaku | Logika baru masuk ke modul yang tepat; PR refactor behaviour-preserving dengan tes tidak berubah; design note untuk perubahan besar/modul baru | **P2** |
| **G8** | **CI/CD, supply chain & operabilitas** | PR Dependabot #14 ditutup dan #17 di-merge (0 PR dependensi terbuka); belum ada otomasi coverage atau metrik review; binary rilis belum ditandatangani (checksum TOFU); belum ada structured logging/health detail | Otomasi metrik bulanan, coverage terlihat di CI, 0 PR dependensi usang, evaluasi signing/SBOM rilis, runbook deploy/rollback | **P2** |

### 2.1 Skills matrix (hipotesis — konfirmasi di Minggu 1)

Rating adalah **minimum tim untuk peran tersebut**, bukan skor performa individu. `Skr → target 90 hari`.

| Skill | Core Rust engineer | Web/API engineer | Frontend / generalist | Maintainer / reviewer |
| :--- | :---: | :---: | :---: | :---: |
| Rust ownership, error, disiplin async (G1, G5) | 2 → 3 | 1 → 2 | 1 → 2 | 4 → 4 |
| Security & threat modelling (G2, G6) | 2 → 3 | 2 → 3 | 2 → 3 | 4 → 4 |
| Desain tes (G3) | 2 → 3 | 2 → 3 | 2 → 3 | 4 → 4 |
| Review craft (G4) | 2 → 3 | 2 → 3 | 2 → 3 | 4 → 4 |
| Penalaran performa (G5) | 2 → 3 | 2 → 2 | 2 → 2 | 4 → 4 |
| Desain modular (G7) | 2 → 3 | 2 → 2 | 2 → 2 | 4 → 4 |
| Web backend / Python (G6) | 1 → 2 | 3 → 4 | 2 → 2 | 4 → 4 |
| CI/CD & supply chain (G8) | 2 → 2 | 2 → 2 | 2 → 2 | 3 → 4 |

**Rule of two:** setiap modul sensitif keamanan di `.github/CODEOWNERS` harus punya **minimal dua orang di level ≥ 3** pada akhir Q1 — ini menghilangkan bus factor 1.

---

## 3. Struktur review senior & mentoring

Tiga kanal, masing-masing punya slot tetap dan artefak. Jika sebuah sesi tidak menghasilkan artefak (komentar, catatan, tes, otomasi, keputusan), sesi dibatalkan.

### 3.1 Kanal 1 — Review PR sebagai mentoring harian (setiap PR)

Pakai review 3-pass dari `CODE_REVIEW.md` §5, ditambah **lapisan mengajar**:

1. **Pass 1 — intent & scope (≤ 5 menit):** apakah PR melakukan apa yang diklaim, tidak lebih, dan cukup kecil?
2. **Pass 2 — risiko (correctness, security, edge case):** jalankan checklist §5; beri tag tiap komentar `[blocker]` / `[major]` / `[minor]` / `[nit]` / `[question]` / `[praise]`.
3. **Pass 3 — craft (readability, maintainability, performance, tes):** tambahkan **satu komentar `[teach]`** di PR non-trivial: *mengapa* di balik komentar, pola umumnya, dan rujukan (doc, RFC, potongan kode) — mis. "flag state harus dibersihkan di `reset_transient_session_state`; ini kasus saudaranya di `keys.rs`". `[teach]` selalu non-blocking.
4. **Ringkasan akhir review** (wajib di PR non-trivial): *1 kekuatan · 1 area tumbuh · 1 aksi sistemik* (tambah tes, lint, item checklist, atau otomasi). Aksi sistemik menjadi issue berlabel `quality` dan ditinjau di pertemuan metrik bulanan.

**Template komentar**

```
[severity] file:line — <observasi>
Why: <risiko atau prinsip>
Suggestion: <arahan konkret atau pertanyaan>
[teach] Pattern: <aturan umum> · Reference: <doc/tes/kode saudara>
```

**Bimbingan progresif (mode menyesuaikan level penulis di area tersebut):**

| Level penulis | Mode | Yang dilakukan senior | Yang **tidak** dilakukan senior |
| :---: | :--- | :--- | :--- |
| 1–2 | **Directive** | Pairing atau memberi arah perbaikan, menelusuri kode bersama, menautkan pola persisnya | Membiarkan penulis menebak perbaikan keamanan sendirian |
| 2–3 | **Guided** | Bertanya "apa yang terjadi kalau file dihapus di sini?", menunjuk item checklist | Memberikan patch sebelum penulis mencoba |
| 3–4 | **Collaborative** | Mendiskusikan trade-off, menantang asumsi, mereview perbaikan usulan penulis | Menulis ulang desain |
| 4–5 | **Delegated** | Hanya mereview hasil dan risiko; meminta penulis me-mentor orang lain pada pola yang sama | Nitpick gaya |

**Aturan keras:** komentar `[blocker]` keamanan/data-loss selalu directive; feedback pertumbuhan yang tidak terkait baris kode masuk ke 1:1, bukan thread PR publik.

### 3.2 Kanal 2 — Code Clinic mingguan (45 menit, slot tetap)

| Segmen | Waktu | Isi |
| :--- | :---: | :--- |
| Walkthrough PR | 15 menit | Satu PR nyata (penulis bergiliran) — penulis menjelaskan keputusan, senior bertanya 3 pertanyaan ("apa yang rusak jika…?"), kelompok menemukan satu tes yang hilang |
| Mini-lesson pola | 15 menit | Satu tema dari §2 (lihat katalog workshop, Lampiran D), memakai kode dari repositori ini |
| Open floor | 15 menit | Blocker, pertanyaan desain, "perlukah saya refactor ini?" — keputusan dicatat di notulen |

Artefak: catatan 5 baris di log clinic (keputusan + satu action item dengan pemilik). Tidak perlu slide.

### 3.3 Kanal 3 — 1:1 & growth check-in dua-mingguan (30 menit)

Template di Lampiran B. Agenda tetap: kemenangan sejak terakhir → blocker → satu fokus skill (dari matrix) → feedback dua arah → satu action item. Senior juga meminta feedback atas review-nya sendiri ("apakah komentar saya jelas? apakah saya terlalu cepat memberi jawaban?").

### 3.4 Workshop bulanan & architecture review kuartalan

- **Workshop bulanan (60–90 menit):** praktik langsung, satu tema, kode repositori nyata; output berupa perbaikan yang di-merge (tes, refactor, doc, atau otomasi), bukan sekadar catatan.
- **Architecture review kuartalan (90 menit):** telusuri satu modul ujung-ke-ujung (mis. alur OAuth/MCP, session store, state machine TUI), perbarui daftar risiko, skor ulang skills matrix, dan segarkan rencana ini.

### 3.5 Program shadow review & pairing (cara mencetak reviewer)

1. **Shadow review:** mentee menulis review lebih dulu (komentar di dokumen coretan), senior mereview independen, lalu compare-and-debrief 20 menit: apa yang masing-masing tangkap, apa yang terlewat, mengapa. Mentee memposting review gabungan atas namanya sendiri.
2. Setelah **3 shadow review** sukses di suatu area, mentee menjadi **backup reviewer** area tersebut dan ditambahkan ke `.github/CODEOWNERS`.
3. **Rotasi pairing:** setiap engineer berpasangan dengan senior pada satu PR sensitif/kompleks per bulan (tukar driver/navigator di tengah). Junior yang memegang keyboard; senior bertanya, bukan mengambil alih.

### 3.6 Peran, anggaran waktu & menghindari bottleneck mentor

| Peran | Tanggung jawab | Waktu / minggu |
| :--- | :--- | :--- |
| Tech Lead / Maintainer | Pemilik rencana ini, menjalankan clinic & 1:1, eskalasi akhir, review metrik bulanan | ~4–5 jam |
| Reviewer of the week (bergiliran) | Responden pertama PR baru (≤ 4 jam kerja), menerapkan checklist §5, memberi tag `[teach]` | ~2–3 jam |
| Senior reviewer bench | Reviewer kedua untuk PR sensitif keamanan; debrief shadow review | ~1–2 jam |
| Penulis / mentee | PR kecil, self-review, tes regresi, membalas semua komentar, membawa satu pertanyaan ke clinic | ~1–2 jam |

Guardrail: maksimal 2 review/hari per senior (deep review lebih baik daripada volume); jika senior tidak tersedia > 1 hari kerja, `CODE_REVIEW.md` §8.3 berlaku; begitu dua orang mencapai level ≥ 3 di suatu area, rotasi reviewer utama agar pengetahuan menyebar.

---

## 4. Standar kualitas kode & workflow yang diadopsi

`CODE_REVIEW.md` tetap menjadi **sumber kebenaran** untuk cakupan review, peran, checklist, severity, kriteria persetujuan, dan eskalasi. Bagian ini menambahkan standar coding minimum dan workflow harian yang membuat standar tersebut bisa diajarkan.

### 4.1 Lapisan standar

| Lapisan | Artefak | Ditegakkan oleh |
| :--- | :--- | :--- |
| Proses review | `CODE_REVIEW.md`, `.github/pull_request_template.md`, `.github/CODEOWNERS` | Ruleset + review manusia |
| Model keamanan | `SECURITY.md`, laporan audit | Checklist Security + `security:hold` |
| Rust | `cargo fmt`, `clippy -D warnings`, tes, `cargo audit` | CI (3 OS) |
| Python Web API | `website/backend/test_server.py`, CodeQL | CI |
| Frontend | `node --check`, CSP, aturan escaping | CI + review |
| Gerbang lokal | `scripts/quality_gate.sh` | Penulis jalankan sebelum minta review |
| Metrik | `scripts/review_metrics.py`, `docs/review-metrics-baseline.md` | Review bulanan |

### 4.2 Aturan coding non-negosiasi (daftar "selalu")

**Rust (`src/`)**
1. `cargo fmt --check`, `clippy --locked --all-targets -- -D warnings`, dan semua tes lulus lokal (`scripts/quality_gate.sh`).
2. Error terstruktur (`thiserror`); tidak ada `unwrap`/`expect`/panic pada data yang dikendalikan user, model, atau file.
3. Tidak ada kegagalan senyap pada operasi yang mengubah state (`let _ =` wajib komentar mengapa aman diabaikan).
4. Setiap flag/queue/modal/approval state baru dibersihkan di jalur reset (`reset_transient_session_state` atau saudaranya) dan ditutup tes.
5. Aturan bersama (approval, budget, plan mode, antrean tool) diimplementasikan sekali atau diuji paritas CLI ⇄ TUI-nya.
6. I/O blocking atau CPU berat berjalan di `spawn_blocking`/thread blocking, tidak pernah di async runtime atau UI thread.
7. Setiap buffer, channel, cache, dan riwayat punya batas eksplisit; setiap panggilan jaringan punya timeout dan batas body.
8. Teks dari model/file disanitasi (`sanitize_terminal_text`) sebelum mencapai terminal.
9. Path divalidasi lewat `ContextPolicy` (`validate_candidate`, `validate_new_file_target`, `is_sensitive_rel_path`) — jangan pernah di-join manual.
10. Bug fix disertai tes regresi yang gagal sebelum perbaikan.

**Python Web API (`website/backend/`)**
1. SQL hanya berparameter; validasi semua field **sebelum** `UPDATE`/`INSERT` apa pun; commit atau rollback eksplisit.
2. Validasi input linear-time — tidak ada regex backtracking pada data request (`is_valid_email` adalah pola yang dicontoh).
3. Nilai apa pun yang masuk ke header HTTP di-strip CR/LF di sink (`_send_redirect`), meskipun pemanggil sudah menyanitasi.
4. Respons autentikasi seragam dalam body dan timing; rahasia tidak pernah muncul di log, error, atau redirect.
5. Setiap endpoint/cabang baru punya tes di `test_server.py` memakai fake OTP sender / Google exchanger (tanpa jaringan live).
6. Utamakan stdlib; tidak ada dependensi runtime baru tanpa keputusan maintainer yang dicatat di PR.

**JavaScript / HTML (`website/`)**
1. Semua konten DOM dinamis lewat `escapeHtml` / `textContent`; tidak ada inline event handler (CSP `script-src 'self'`).
2. Tautan eksternal mendapat `rel="noopener noreferrer"`; input pengguna tidak pernah dikonkatenasi ke `innerHTML`.
3. `node --check` lulus untuk setiap file yang diubah (CI memeriksa kelima bundle).

**Tes & docs**
1. Tes deterministik saja: temp dir, SQLite in-memory, wiremock/fake server; tes jaringan live di-`#[ignore]`.
2. Nama tes mendeskripsikan perilaku; batas keamanan mendapat minimal satu negative test.
3. Perubahan perilaku, flag, env var, endpoint, atau postur keamanan yang terlihat pengguna → perbarui README / `website/docs.html` / `SECURITY.md` di PR yang sama.

### 4.3 Quality gate (ujung-ke-ujung)

```
Lokal:   scripts/quality_gate.sh  (fmt · clippy · tes · test_server · node --check · py_compile · bash -n)
   │
PR:      template terisi · self-review · CI hijau (ubuntu/windows/macos) · CodeQL · 1 approval non-author
         · sign-off keamanan untuk path sensitif · tidak ada [blocker]/[major] terbuka
   │
Merge:   hanya squash/rebase · linear history · branch dihapus
   │
Post:    CodeQL di main · cargo audit (CI) · review_metrics.py bulanan · review kapabilitas kuartalan
   │
Rilis:   tag v* → build 4 target + SHA256SUMS → release checklist (smoke test, catatan rilis, rencana rollback)
```

### 4.4 Workflow

| Workflow | Pemicu | Langkah | Bukti selesai |
| :--- | :--- | :--- | :--- |
| **Bug fix** | Defect atau temuan audit | Reproduksi → tulis tes regresi yang gagal → perbaiki akar masalah → `quality_gate.sh` → PR merujuk ID temuan → review → squash | Tes gagal sebelum / lulus sesudah; PR menautkan ID temuan |
| **Perubahan sensitif keamanan** | Path sensitif per `CODE_REVIEW.md` §2.2 | Tulis threat note (batas, ancaman, mengapa aman) → implementasi + negative test → sign-off security reviewer → `security:hold` jika ragu | Threat note di PR + abuse test + sign-off |
| **Refactor** | Code smell atau utang desain | Tambah/konfirmasi tes dulu → commit behaviour-preserving → tanpa perbaikan tak terkait → PR menyatakan "tanpa perubahan perilaku" | Tes tidak berubah dan hijau; diff mekanis atau terfokus |
| **Design-first** | > 400 baris, modul/endpoint baru, perubahan skema, dependensi baru | Design note 1 halaman (Lampiran E) di issue → design review 15 menit di clinic → implementasi dalam PR kecil | Issue berisi keputusan + PR tertaut |
| **Dependency bump** | PR Dependabot | CI hijau + baca changelog untuk minor/major → merge ≤ 3 hari kerja; tutup PR usang | Tidak ada PR Dependabot > 3 hari kerja |
| **Insiden / hotfix** | Masalah produksi | PR fix minimal berlabel `hotfix` → review maintainer ≤ 2 jam → merge/deploy → post-merge review ≤ 2 hari kerja → issue lanjutan jika ada gap yang lolos | Komentar post-merge review + issue lanjutan |

---

## 5. Langkah konkret — 30 / 60 / 90 hari

### Minggu 1 — Kalibrasi (hari 1–7)

| # | Aksi | Pemilik | Output |
| :---: | :--- | :--- | :--- |
| 1 | Jalankan `scripts/quality_gate.sh` di `main`; perbaiki drift lokal agar semua engineer punya baseline hijau | Maintainer | Gerbang lokal hijau |
| 2 | Ukur baseline coverage tes (`cargo llvm-cov --workspace --summary-only` atau `cargo tarpaulin`), catat di scorecard | Maintainer | Angka baseline coverage |
| 3 | Self-assessment + percakapan kalibrasi 20 menit per engineer memakai Lampiran A; sepakati 2 skill fokus masing-masing | Maintainer + tiap engineer | Skills matrix terisi + fokus individu |
| 4 | Umumkan dua tema tim untuk kuartal: **G1 disiplin state/error** dan **G2 security mindset** (G4 review craft berjalan kontinu) | Maintainer | Rencana ini diperbarui dengan rating terkonfirmasi |
| 5 | Jadwalkan slot berulang: clinic mingguan (45 menit), 1:1 dua-mingguan (30 menit), workshop bulanan (90 menit); pilih rotasi reviewer-of-the-week | Maintainer | Undangan kalender |
| 6 | Buat label `quality`, `teach`, `design-note`, `mentor` di GitHub; aktifkan private vulnerability reporting bila belum | Maintainer | Label tersedia |

### Hari 8–30 — Fondasi

- Jalankan clinic mingguan dua kali; setiap sesi menghasilkan satu action item dan satu perbaikan yang di-merge.
- Setiap PR human mendapat **review 3-pass dengan minimal satu komentar `[teach]`** dan ringkasan akhir review.
- Mulai **shadow review**: setiap engineer membayangi satu PR per dua minggu.
- **Sesi pairing** pertama pada PR sensitif keamanan (OAuth/MCP atau auth Web API).
- Tambahkan dua otomasi dari komentar review yang berulang (kandidat: cek diff coverage di CI; penyebutan `quality_gate.sh` di template PR; lint atau tes untuk pola berulang).
- **Milestone check (hari 30):** review coverage ≥ 50%, median PR ≤ 600 baris, security review compliance 100%, laporan metrik bulanan pertama terbit.

### Hari 31–60 — Praktik & penguatan

- Workshop bulanan #1: *State machine & jalur cleanup* (Lampiran D).
- Setiap engineer memposting **minimal satu review independen** (setelah debrief shadow) dan menyelesaikan satu shadow review.
- Rotasi pairing kedua; tema clinic: *Threat modelling sebuah endpoint / batas tool*.
- Tambahkan laporan coverage ke CI (informatif, non-blocking) dan target diff-coverage untuk baris berubah.
- Bereskan backlog Dependabot; jaga latency ≤ 3 hari kerja.
- **Milestone check (hari 60):** review coverage ≥ 80%, median PR ≤ 400 baris, porsi > 400 baris ≤ 20%, review depth ≥ 0,8/100 baris, rubber-stamp ≤ 20%, satu engineer menjadi backup reviewer di area kedua.

### Hari 61–90 — Kemandirian & konsolidasi

- Workshop bulanan #2: *Menguji batas keamanan & bug fixing regression-first* (Lampiran D).
- Setiap engineer **mereview dua PR secara independen** dengan senior hanya spot-check; perbarui `.github/CODEOWNERS` untuk area yang kini punya dua reviewer mumpuni.
- Jalankan **architecture review kuartalan**: skor ulang skills matrix, tinjau scorecard, tetapkan dua tema kuartal berikutnya.
- Terbitkan goal Q1: pertahankan target P0, pilih dua tema baru dari gap tersisa (G3/G5/G6).
- **Milestone check (hari 90):** review coverage 100% (di luar PR solo-mode terdokumentasi), median PR ≤ 250 baris, review depth ≥ 1,0, security review compliance 100%, nol temuan audit High/Medium terbuka > 30 hari, setiap modul sensitif punya ≥ 2 orang di level ≥ 3.

### Kadensi berkelanjutan

| Kadensi | Ritual | Durasi | Artefak |
| :--- | :--- | :---: | :--- |
| Per PR | Review 3-pass + `[teach]` + ringkasan | 30–45 menit | Review PR |
| Mingguan | Code Clinic + triage PR | 45 + 15 menit | Catatan clinic + action item |
| Dua-mingguan | 1:1 growth check-in | 30 menit | Action item di catatan 1:1 |
| Bulanan | Review metrik + workshop | 30 + 60–90 menit | Laporan metrik + perbaikan yang di-merge |
| Kuartalan | Architecture review + retro + update rencana | 90 menit | Rencana, skills matrix, scorecard terbaru |

---

## 6. Target terukur & pelacakan

Semua metrik adalah indikator proses tingkat tim, bukan penilaian performa individu. Kumpulkan bulanan dengan metode yang sama; catat nilainya di `docs/capability-scorecard.csv` dan catatan review bulanan.

### 6.1 Metrik kualitas kode & review (sumber: `scripts/review_metrics.py`)

| Metrik | Baseline (20 Des) | Hari 30 | Hari 60 | Hari 90 | Hari 180 |
| :--- | :---: | :---: | :---: | :---: | :---: |
| Review coverage (PR human dengan approval non-author) | 0% | ≥ 50% | ≥ 80% | 100%* | 100%* |
| Ukuran PR — median baris berubah | 1260 | ≤ 600 | ≤ 400 | ≤ 250 | ≤ 250 |
| PR > 400 baris | 75,0% | ≤ 40% | ≤ 20% | ≤ 15% | ≤ 10% |
| Review depth (komentar human / 100 baris) | 0,0 | ≥ 0,5 | ≥ 0,8 | ≥ 1,0 | ≥ 1,0 |
| Security review compliance | 0% | 100% | 100% | 100% | 100% |
| Rubber-stamp rate | n/a | diukur | ≤ 20% | ≤ 20% | ≤ 10% |
| First response (median) | n/a | ≤ 8 jam kerja | ≤ 8 jam kerja | ≤ 4 jam kerja | ≤ 4 jam kerja |
| Review dwell (median / p90) | 0,2 j / 0,3 j | ≤ 24 j / ≤ 48 j | ≤ 24 j / ≤ 48 j | ≤ 24 j / ≤ 48 j | ≤ 16 j / ≤ 32 j |
| CI green saat merge | 100% | 100% | ≥ 85% | ≥ 85% | ≥ 90% |
| Latency merge Dependabot (median) | 0,0 hari | ≤ 3 hari | ≤ 3 hari | ≤ 3 hari | ≤ 3 hari |
| Checklist compliance (sampling kuartalan) | belum diukur | baseline | ≥ 90% | ≥ 95% | ≥ 95% |

\* PR yang memakai fallback solo-maintainer terdokumentasi (`review:solo`) dilaporkan terpisah dan dibatasi maksimal 20% dari PR human mulai hari 90.

### 6.2 Metrik defect & keamanan

| Metrik | Baseline | Hari 30 | Hari 60 | Hari 90 | Sumber |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Alert CodeQL terbuka (High/Medium) | 0 | 0 | 0 | 0 | GitHub code scanning |
| Advisory `cargo audit` | 0 | 0 | 0 | 0 | CI |
| Escaped defect (bug post-merge per 10 PR human) | tetapkan baseline | baseline ditetapkan | −25% vs baseline | −50% vs baseline | Issue berlabel `bug` + `escaped` |
| Escaped critical/security | 0 | 0 | 0 | 0 | Issue / audit |
| Temuan audit Medium+ terbuka > 30 hari | 0 | 0 | 0 | 0 | `AUDIT_*.md` / issue |
| PR bug fix dengan tes regresi | belum diukur | ≥ 80% | 100% | 100% | Sampel PR |
| Line coverage (workspace) | diukur Minggu 1 | +5 poin | +10 poin | +15 poin atau ≥ 70% | `cargo llvm-cov` |
| Diff coverage baris berubah (Rust + Python) | belum diukur | informatif | ≥ 60% | ≥ 70% | Laporan CI |
| PR Dependabot usang (> 3 hari kerja) | 2 | 0 | 0 | 0 | Daftar PR GitHub |

### 6.3 Metrik kapabilitas & mentoring

| Metrik | Baseline | Hari 30 | Hari 60 | Hari 90 |
| :--- | :--- | :--- | :--- | :--- |
| Kehadiran clinic | n/a | ≥ 80% | ≥ 80% | ≥ 80% |
| Penyelesaian 1:1 (dua-mingguan) | n/a | 100% | ≥ 90% | ≥ 90% |
| PR non-trivial dengan ≥ 1 komentar `[teach]` | 0% | ≥ 50% | ≥ 80% | ≥ 80% |
| Shadow review selesai | 0 | 1 per engineer | 2 per engineer | 2 + 2 review independen masing-masing |
| Sesi pairing | 0 | 1 | 2 | 3 |
| Backup reviewer mumpuni per area sensitif | 0–1 | 1 | 1–2 | ≥ 2 |
| Skills matrix: skill fokus mencapai target | 0 dari 2 | — | 1 dari 2 | 2 dari 2 per engineer |
| Design note untuk perubahan besar (> 400 baris / modul baru) | 0% | ≥ 50% | 100% | 100% |
| Laporan metrik bulanan terbit | 0 | 1 | 2 | 3 |

### 6.4 Cara mengukur (prosedur berulang)

1. **Bulanan (30 menit, Jumat terakhir):** jalankan
   ```bash
   GITHUB_TOKEN=<token> python3 scripts/review_metrics.py \
     --repo nuellpr/Dalang-Harness --since <hari pertama bulan ini> \
     --escaped-bugs <jumlah issue bug/keamanan yang terkait PR merge bulan ini> \
     --output docs/review-metrics-<YYYY-MM>.md
   ```
   Salin nilainya ke `docs/capability-scorecard.csv`; bandingkan dengan target; tulis satu aksi untuk setiap target yang meleset.
2. **Kuartalan (sampling):** skor 10 PR yang sudah di-merge (atau semua jika kurang) terhadap checklist `CODE_REVIEW.md` §5; hitung checklist compliance; catat contoh review yang baik.
3. **Kuartalan (skills):** skor ulang skills matrix di architecture review memakai bukti (PR yang direview, shadow review selesai, defect yang lolos) — bukan self-report semata.
4. **Guardrail:** jangan pernah menukar sign-off keamanan dengan kecepatan; jika review depth naik tetapi escaped defect tidak turun, selidiki *kualitas* review (apakah komentarnya menangkap risiko atau sekadar gaya?); jika dwell time naik sementara coverage stagnan, kurangi WIP atau pecah PR; metrik ditinjau tim, tidak pernah dipakai untuk meranking individu.

---

## 7. Risiko & mitigasi

| Risiko | Tanda awal | Mitigasi |
| :--- | :--- | :--- |
| **Bottleneck mentor** (satu senior) | First-response time > 8 jam; clinic terlewat | Rotasi reviewer-of-the-week, tangga shadow review, batas 2 deep review/hari, fallback solo-maintainer di `CODE_REVIEW.md` §3.2 |
| **Metrik sebagai teater** | Komentar membengkak dengan nit; rubber-stamp tidak berubah | Pasangkan depth dengan escaped-defect rate; `[nit]`/`[teach]` dihitung terpisah; sampling checklist kuartalan |
| **Review memperlambat delivery** | Dwell time naik, PR menumpuk | PR kecil (≤ 250 baris), design-first untuk perubahan besar, auto-merge setelah approval, jalur hotfix |
| **Rapat menggerus waktu kerja** | Clinic/workshop tanpa artefak | "Tanpa artefak → batalkan"; batas keras 45/30/90 menit; notulen async |
| **Bias penilaian skill** | Rating menumpuk di 3 tanpa bukti | Rubrik level wajib bukti observabel; kalibrasi antar reviewer; skor ulang kuartalan |
| **Pengetahuan tetap terpusat** | Orang yang sama mereview semua PR sensitif | Rule of two; rotasi reviewer utama; pairing di setiap perubahan sensitif |
| **Standar membusuk** | Item checklist diulang 3+ kali, docs usang | "Otomatiskan pengulangan ketiga"; rencana dan `CODE_REVIEW.md` diberi versi dan diperbarui kuartalan |

---

## 8. Lampiran

### A. Rubrik level skill

| Level | Label | Bukti observabel |
| :---: | :--- | :--- |
| 1 | Aware | Paham konsepnya; butuh bimbingan untuk menerapkan; belum pernah mengirim perubahan yang memakainya |
| 2 | Guided | Menerapkannya dengan checklist atau arahan reviewer; butuh bantuan di edge case |
| 3 | Independent | Mengirim perubahan di area itu tanpa bantuan; menulis tes untuk edge case; menjelaskan keputusan di PR |
| 4 | Proficient | Mereview perubahan orang lain di area itu; menemukan edge case/abuse case yang hilang; me-mentor level 1–2; pernah menyelesaikan insiden atau temuan audit di area ini |
| 5 | Expert | Menetapkan standar area; merancang pola baru; melatih level 4; menjadi rujukan tim |

Bukti untuk tiap level berasal dari PR, review, tes, design note, dan insiden — bukan lama pengalaman.

### B. Template 1:1 / growth check-in (30 menit)

```
Tanggal:         Engineer:            Senior:
1. Kemenangan sejak 1:1 terakhir (2–3 item):
2. Blocker / gesekan (apa yang memperlambat Anda?):
3. Fokus skill: <skill dari matrix> — bukti sejak terakhir:
4. Feedback untuk engineer (spesifik, behavioural, ≤ 2 item):
5. Feedback untuk senior / tim (apa yang perlu kita ubah?):
6. Satu action item (pemilik + tenggat):
1:1 berikutnya:
```

### C. Contoh komentar review yang mengajar

```
[major] src/ui/app/keys.rs:648 — Keluar dari view Review dengan Esc membersihkan `self.view` tapi
membiarkan `self.review = Some`, sehingga `try_dequeue_next_prompt()` terblokir selamanya.
Why: prompt antrean digerbangi `review.is_none()`; state apa pun yang menggerbangi antrean harus
dibersihkan di setiap jalur keluar (apply, reject, Esc, pindah sesi).
Suggestion: bersihkan `self.review` saat keluar view dan tambahkan tes regresi yang mengantrekan
prompt, membuka review, menekan Esc, lalu memastikan prompt dikirim.
[teach] Pattern: pasangkan setiap "masuk state" dengan "keluar state"-nya di fungsi yang sama atau
di `reset_transient_session_state`. Reference: `src/ui/app/tests.rs` (closing_review_panel…).
```

### D. Katalog workshop (satu per bulan, bergiliran)

| # | Tema | Gap | Latihan di repo ini | Output |
| :---: | :--- | :---: | :--- | :--- |
| 1 | State machine & jalur cleanup | G1 | Petakan setiap flag di `AppState`; daftar tempat di-set/dibersihkan; temukan satu reset yang hilang dan tambahkan tes | Tabel transisi state + tes |
| 2 | Threat modelling endpoint / batas tool | G2 | Threat-model `/api/auth/forgot-password` atau `read_file` dengan STRIDE; identifikasi trust boundary dan abuse test | Threat note + 2 negative test |
| 3 | Menguji batas keamanan & perbaikan regression-first | G3 | Ambil temuan audit lama, tulis tes gagal lebih dulu, lalu terapkan ulang perbaikannya | Tes regresi |
| 4 | Error handling Rust & disiplin async | G1, G5 | Audit `let _ =` dan panggilan blocking di `src/`; konversi dua di antaranya ke penanganan eksplisit / `spawn_blocking` | PR berisi cleanup |
| 5 | Mengukur sebelum mengoptimasi | G5 | Profil render TUI dan `search_files` di repo besar; usulkan perubahan batas/caching dengan angka sebelum-sesudah | Catatan benchmark |
| 6 | Refactor dengan aman | G7 | Ekstrak satu modul kohesif dari `server.py` dengan tes tidak berubah; PR behaviour-preserving | PR refactor |

### E. Template design note satu halaman (untuk perubahan > 400 baris atau modul baru)

```
Judul:            Penulis:            Tanggal:
Masalah / konteks (3–5 baris):
Pendekatan usulan (poin-poin, sertakan alternatif yang dipertimbangkan dan alasan ditolak):
Trust boundary & pertimbangan keamanan:
Dampak data / skema / kompatibilitas:
Rencana tes (unit, integrasi, negatif, manual):
Rencana rollout / rollback:
Perkiraan ukuran (file, baris) dan pemecahan PR:
Keputusan (dicatat di clinic):            Tanggal:
```

### F. Referensi cepat quality gate

```bash
# Jalankan semua yang dijalankan CI (lokal)
bash scripts/quality_gate.sh

# Pemeriksaan individual
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
python3 website/backend/test_server.py
node --check website/app.js website/auth.js website/plugins.js website/site.js website/theme.js
python3 -m py_compile scripts/review_metrics.py website/backend/server.py website/backend/test_server.py
bash -n install.sh website/deploy-vps.sh
```

### G. Change log

| Versi | Tanggal | Perubahan |
| :--- | :--- | :--- |
| 1.0 | 2026-12-20 | Rencana kapabilitas & mentoring awal, scorecard, quality gate lokal, tag review `[teach]`. |
| 1.1 | 2026-12-20 | Diterjemahkan ke Bahasa Indonesia; isi dan target tidak berubah. |
