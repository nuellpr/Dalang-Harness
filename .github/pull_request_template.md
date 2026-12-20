## Apa & Mengapa

<!-- Apa yang diubah PR ini dan mengapa? Tautkan issue atau temuan audit (mis. M-1, L-4). -->

- 
- 

## Tipe

- [ ] `feat` — perilaku baru
- [ ] `fix` — perbaikan bug
- [ ] `refactor` — behaviour-preserving (tanpa perubahan perilaku)
- [ ] `docs` — dokumentasi saja
- [ ] `build` / `chore` — dependensi, CI, tooling
- [ ] `hotfix` — insiden produksi (tautan: )

## Catatan Risiko & Keamanan

<!-- Wajib untuk path sensitif keamanan (lihat CODE_REVIEW.md §2.2): trust boundary yang disentuh, ancaman yang dipertimbangkan, mengapa aman. -->

- Trust boundary / path sensitif yang disentuh:
- Level risiko: rendah / sedang / tinggi
- Rencana rollback (jika menyentuh data atau terlihat pengguna):

## Bukti Tes

<!-- Perintah yang dijalankan dan hasilnya. Tempel output kunci atau jelaskan tes baru. -->

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --locked --all-targets -- -D warnings`
- [ ] `cargo test --locked --all-targets` — hasil:
- [ ] `python3 website/backend/test_server.py` (jika Web API tersentuh)
- [ ] `node --check website/*.js` + `bash -n install.sh website/deploy-vps.sh` (jika JS/shell tersentuh)
- Verifikasi manual:

## Self-Review Penulis (wajib sebelum meminta review)

- [ ] Diff dibaca ujung-ke-ujung; tanpa kode debug, tanpa rahasia, tanpa file tak terkait
- [ ] Satu tujuan dan sesuai panduan ukuran (≤ 400 baris, atau berlabel `size:exception` dengan alasan)
- [ ] Tes ditambah/diperbarui untuk setiap perubahan perilaku; tes regresi untuk bug fix
- [ ] Docs diperbarui bila perilaku/flag/env/endpoint yang terlihat pengguna berubah
- [ ] Judul PR mengikuti conventional commits

## Checklist Review (diisi reviewer; tandai N/A dengan alasan)

### Correctness (Kebenaran)
- [ ] Mengimplementasikan intent yang dinyatakan, tidak lebih
- [ ] Edge case tertangani (kosong/None/nol/Unicode/panjang/duplikat/re-entrant)
- [ ] Error dilaporkan, tanpa kegagalan parsial senyap; state dibersihkan di semua jalur
- [ ] Paritas CLI ⇄ TUI untuk aturan bersama (approval, budget, plan mode, antrean tool)
- [ ] Tes menguji perilaku dan akan gagal tanpa perbaikan

### Readability & Maintainability (Keterbacaan & Pemeliharaan)
- [ ] Nama mendeskripsikan maksud; fungsi terfokus; komentar menjelaskan mengapa
- [ ] Tidak ada duplikasi logika di mana helper bersama sudah ada; kode di modul yang tepat
- [ ] Kompatibilitas ke belakang API/format persisten/migrasi
- [ ] Tanpa panic/unwrap pada data yang dikendalikan user atau model

### Security (Keamanan — wajib untuk path sensitif)
- [ ] Containment workspace, cek traversal/symlink/ADS, kebijakan file sensitif tetap utuh
- [ ] Rahasia tidak pernah di-log, tidak di error/argumen/URL; `Debug` meredaksi token
- [ ] Kontrol auth/OTP/sesi/CSRF/rate-limit/enumerasi utuh (`server.py`)
- [ ] URL OAuth/MCP, binding token, scrub env, batas ukuran/waktu tetap utuh
- [ ] Shell guard & alur approval utuh; output terminal disanitasi
- [ ] Input tidak tepercaya divalidasi/di-escape; DOM aman CSP; negative test ditambahkan
- [ ] Jika kontrol melemah: terdokumentasi di `SECURITY.md` dan diterima maintainer

### Performance (Performa)
- [ ] Tanpa I/O blocking atau CPU berat di async runtime / UI thread
- [ ] Buffer, cache, channel, riwayat dibatasi; timeout dan batas body ada
- [ ] Hot path menghindari alokasi/clone yang tidak perlu; query DB terbatas/berindeks

## Keputusan Reviewer

- [ ] Approved — semua kriteria `CODE_REVIEW.md` §7 terpenuhi
- [ ] Changes requested — lihat komentar bertag `[blocker]` / `[major]` / `[minor]` / `[nit]` / `[question]`

<!-- Tag severity: [blocker] wajib diperbaiki; [major] perbaiki atau tunda dengan issue tertaut + persetujuan maintainer; [minor] sebaiknya diperbaiki; [nit] opsional; [question] butuh jawaban; [teach] catatan pertumbuhan non-blocking (pola + referensi) — wajib minimal sekali di PR non-trivial; [praise] apresiasi kerja bagus. -->
