# PRD: Dalang

## Ringkasan Produk

**“Satu Dalang, semua model.”** Dalang adalah aplikasi Rust berbasis CLI/TUI untuk memberi AI tugas di folder proyek yang sedang dibuka. Pengguna memilih file yang boleh dibaca, meninjau usulan perubahan, dan memutuskan apakah perubahan diterapkan. Pengguna dapat mengganti model lintas penyedia di tengah tugas tanpa memulai percakapan baru.

## Latar Belakang & Masalah

Developer yang memakai beberapa penyedia AI harus berpindah alat atau menyalin kode dan pesan error dari terminal ke aplikasi chat. Saat berganti model, mereka harus menyampaikan kembali tujuan tugas, memilih ulang konteks, dan menyesuaikan diri dengan cara kerja alat lain. Saat jawaban AI berupa potongan kode, pengguna juga harus mencocokkannya dengan versi file di disk sebelum menempelkan perubahan.

Dalang menyatukan alur tersebut di terminal. Unit kerjanya adalah **sesi milik proyek**, bukan percakapan milik penyedia. Berganti model mengubah tujuan permintaan berikutnya, bukan proyek, riwayat tugas, atau aturan persetujuan perubahan.

## Tujuan

- Memungkinkan pengguna menjalankan `dalang` di folder proyek dan langsung menulis tugas, tanpa mengimpor repositori.
- Menyediakan satu cara untuk memilih konteks, berdialog, dan meninjau perubahan, apa pun penyedianya.
- Mempertahankan kendali pengguna: izin membaca file bukan izin menulis file atau mengirim isinya ke penyedia lain.
- Memudahkan pekerjaan berulang melalui pemulihan sesi, preferensi per proyek, dan peringatan biaya.

## Target Pengguna

| Pengguna | Kebutuhan utama |
|---|---|
| Developer | Menyertakan kode yang relevan dengan sebuah error dan memeriksa perbaikannya sebagai diff. |
| Indie hacker | Memakai model berbeda untuk memahami masalah dan mengusulkan perubahan tanpa mengulang penjelasan. |
| Builder SaaS | Melanjutkan pekerjaan lintas sesi dengan konfigurasi proyek dan visibilitas biaya yang konsisten. |

## Ruang Lingkup (In/Out of Scope)

**Dalam cakupan MVP (Fase 1–2):** tugas dari direktori aktif, minimal dua penyedia AI berbeda, perpindahan model dalam sesi aktif, pemilihan file teks di dalam proyek, serta tinjauan dan persetujuan diff untuk file terpilih yang sudah ada.

**Dalam cakupan setelah MVP (Fase 3–4):** pemulihan sesi lokal, penyimpanan model dan izin per proyek, serta pelacakan pemakaian dan peringatan terhadap anggaran proyek.

**Di luar cakupan:** eksekusi perintah shell oleh model, pengiriman seluruh repositori secara otomatis, perubahan tanpa persetujuan, pembuatan atau penghapusan file pada MVP, sinkronisasi cloud, kolaborasi tim, dan pengelolaan tagihan penyedia.

## Fitur Utama

- **Sesi Multi-Provider** — Mulai tugas dari direktori aktif dan lanjutkan dialog dengan model penyedia lain. | sub: Prompt tugas, Pemilih model, Riwayat netral penyedia
- **Konteks File Terpilih** — Batasi konteks proyek pada file yang dipilih pengguna dan tampilkan tujuan pengirimannya. | sub: Pemilih file, Validasi lokasi file, Pratinjau konteks
- **Persetujuan Diff** — Tampilkan usulan terhadap isi file yang dibaca dan tulis hanya perubahan yang disetujui. | sub: Diff per file, Terima atau tolak, Deteksi konflik
- **Memori Proyek** — Lanjutkan sesi terakhir dengan preferensi yang terpisah untuk setiap proyek. | sub: Pemulihan sesi, Model terakhir, Izin tersimpan
- **Pemantauan Biaya** — Tampilkan pemakaian dan estimasi biaya terhadap anggaran yang ditentukan pengguna. | sub: Token per permintaan, Estimasi per proyek, Peringatan ambang

### Urutan Rilis Sesuai Fase

1. **Fase 1 — Tugas dengan konteks terbatas:** CLI/TUI, satu adaptor penyedia, pemilih file, dan jawaban untuk tugas di direktori aktif.
2. **Fase 2 — MVP lintas penyedia:** adaptor kedua, pergantian model dengan riwayat aktif, serta tinjauan dan penerapan diff.
3. **Fase 3 — Kembali ke proyek:** penyimpanan lokal, pemulihan sesi, serta preferensi model dan izin.
4. **Fase 4 — Kendali biaya:** pencatatan token, konfigurasi anggaran, estimasi, dan peringatan.

## User Flow

1. **Pengguna:** menjalankan `dalang` di folder proyek dan menulis tugas. Jika tersedia sesi sebelumnya, pengguna dapat memilih melanjutkannya atau memulai sesi baru.
2. **Dalang:** menampilkan root proyek, model tujuan, dan file yang akan disertakan. Jika kredensial belum tersedia, Dalang menunjukkan cara mengaturnya tanpa menghapus draf tugas.
3. **Pengguna:** memilih file dan mengonfirmasi pengiriman. **Dalang** memvalidasi lokasi file dan mengirim tugas beserta konteks yang diizinkan.
4. **Penyedia AI:** mengembalikan jawaban atau usulan perubahan. **Dalang** menyajikan usulan sebagai diff, tanpa langsung menulis ke disk.
5. **Pengguna:** menerima atau menolak diff per file. **Dalang** memeriksa ulang versi file sebelum menulis; jika berubah, usulan harus dibuat dan ditinjau ulang.
6. **Pengguna:** bila perlu, memilih model penyedia lain. **Dalang** menampilkan tujuan baru dan konteks riwayat yang akan dikirim. Membatalkan pengiriman tidak menghapus sesi.
7. **Dalang:** setelah fitur terkait dirilis, menyimpan sesi dan memperbarui indikator pemakaian agar pekerjaan dapat dilanjutkan pada kunjungan berikutnya.

### Diagram Alur Utama

```mermaid
sequenceDiagram
    actor U as "Pengguna"
    participant D as "Dalang CLI/TUI"
    participant F as "File proyek"
    participant A as "Penyedia A"
    participant B as "Penyedia B"
    U->>D: Tulis tugas dan pilih file
    D->>F: Validasi dan baca pilihan
    U->>D: Konfirmasi konteks dan tujuan
    D->>A: Kirim tugas dengan konteks
    A-->>D: Jawaban atau usulan perubahan
    D-->>U: Tampilkan jawaban dan diff jika ada
    opt Diff disetujui dan versi file cocok
        D->>F: Terapkan perubahan yang disetujui
    end
    opt Ganti penyedia
        U->>D: Pilih model dan konfirmasi konteks
        D->>B: Kirim riwayat sesi yang diizinkan
        B-->>D: Lanjutkan tugas
    end
```

## Kebutuhan Non-Fungsional

- **Privasi:** jangan memasukkan kunci API, isi file, atau prompt ke log diagnostik secara default. Sebelum berpindah penyedia, tampilkan bahwa riwayat dapat memuat kutipan file, bukan hanya pesan pengguna.
- **Batas akses:** validasi path kanonis terhadap root dan daftar izin saat membaca maupun menulis. Tolak symlink yang mengarah ke luar proyek dan target diff yang tidak dipilih.
- **Integritas:** kaitkan setiap diff dengan hash isi awal; gunakan penggantian atomik per file. Kegagalan pada satu file harus terlihat dan tidak boleh dilaporkan sebagai keberhasilan.
- **Ketahanan:** pembatalan, timeout, respons tidak valid, atau kegagalan autentikasi tidak boleh mengubah file. Jangan otomatis mengulang permintaan yang mungkin sudah dikenai biaya.
- **Transparansi konteks:** bila riwayat melebihi kapasitas model tujuan, hentikan pengiriman dan minta pengguna mempersempit konteks; jangan memangkas riwayat diam-diam.
- **Responsivitas:** input dan pembatalan di TUI tetap berfungsi saat menunggu jaringan. Kredensial dibaca dari environment, bukan disimpan dalam database proyek.

## Tech Stack

| Bagian | Rekomendasi | Alasan |
|---|---|---|
| Bahasa dan CLI | Rust, `clap` | Satu executable dengan argumen CLI bertipe. |
| TUI | `ratatui`, `crossterm` | Mendukung prompt, pemilih file, dan panel diff dalam terminal. |
| Jaringan | `tokio`, `reqwest` dengan Rustls, `serde` | Permintaan asinkron yang dapat dibatalkan dan pemetaan payload per penyedia. |
| Adaptor model | Trait Rust dengan pesan dan usulan perubahan bertipe netral | Menghindari ketergantungan sesi pada ID percakapan penyedia. |
| Akses file dan diff | `std::fs`, `similar`, `sha2`, `tempfile` | Membandingkan isi, memverifikasi versi awal, dan mengganti file melalui file sementara. |
| Penyimpanan | SQLite via `rusqlite`, migrasi SQL | Penyimpanan lokal transaksional tanpa layanan tambahan. |
| Pengujian | `cargo test`, `wiremock`, direktori sementara | Menguji kontrak penyedia dan efek pada file tanpa kredensial aktif. |

### Arsitektur Sistem

```mermaid
flowchart LR
    U["Pengguna"] --> UI["CLI dan TUI"]
    UI --> S["Pengelola sesi"]
    S --> G["Validasi izin dan perubahan"]
    G --> F["File proyek"]
    S --> A["Adaptor penyedia"]
    A --> P["API model pilihan"]
    S --> DB["SQLite lokal"]
    A --> M["Normalisasi pemakaian"]
    M --> DB
```

### Database Schema

```mermaid
erDiagram
    PROJECT ||--o{ SESSION : memiliki
    PROJECT ||--o{ FILE_GRANT : mengizinkan
    SESSION ||--o{ MESSAGE : menyimpan
    SESSION ||--o{ USAGE_EVENT : mencatat
```

**PROJECT**

| Kolom | Tipe | Kegunaan |
|---|---|---|
| id | INTEGER PK | Identitas proyek lokal. |
| root | TEXT UNIQUE | Path kanonis direktori proyek. |
| model_ref | TEXT | Referensi penyedia dan model terakhir. |
| budget_micro_usd | INTEGER NULL | Batas estimasi kumulatif proyek dalam mikro-USD; kosong bila tidak diatur. |
| warn_pct | INTEGER NULL | Persentase anggaran pemicu peringatan. |

**SESSION**

| Kolom | Tipe | Kegunaan |
|---|---|---|
| id | INTEGER PK | Identitas sesi. |
| project_id | INTEGER FK | Proyek pemilik. |
| updated_at | TEXT | Waktu UTC aktivitas terakhir untuk memilih sesi terbaru. |

**FILE_GRANT**

| Kolom | Tipe | Kegunaan |
|---|---|---|
| project_id | INTEGER FK | Bagian pertama kunci gabungan. |
| relative_path | TEXT | Bagian kedua kunci gabungan; izin baca untuk file relatif terhadap root, bukan izin tulis. |

**MESSAGE**

| Kolom | Tipe | Kegunaan |
|---|---|---|
| id | INTEGER PK | Urutan pesan. |
| session_id | INTEGER FK | Sesi pemilik. |
| role | TEXT | Peran pengirim dalam format netral. |
| content_json | TEXT | Konten, referensi konteks, dan hasil keputusan diff; usulan lama tidak otomatis diterapkan saat dipulihkan. |
| model_ref | TEXT NULL | Asal jawaban model, jika ada. |

**USAGE_EVENT**

| Kolom | Tipe | Kegunaan |
|---|---|---|
| id | INTEGER PK | Identitas peristiwa pemakaian. |
| session_id | INTEGER FK | Relasi ke sesi dan proyek. |
| request_ref | TEXT UNIQUE | Mencegah penghitungan ganda untuk permintaan yang sama. |
| model_ref | TEXT | Penyedia dan model yang digunakan. |
| input_tokens | INTEGER NULL | Token masukan jika dilaporkan. |
| output_tokens | INTEGER NULL | Token keluaran jika dilaporkan. |
| estimated_micro_usd | INTEGER NULL | Estimasi pada saat permintaan; kosong jika data tidak cukup. |

## Kriteria Selesai (Acceptance Criteria)

- [ ] **MVP:** dari direktori uji, `dalang` menampilkan root yang benar dan menerima tugas tanpa pengguna mengetik ulang path proyek.
- [ ] **MVP:** pada uji dua penyedia berbeda, payload penyedia kedua memuat tugas awal dan jawaban pertama dalam urutan yang benar setelah pengguna mengonfirmasi perpindahan. Jika dibatalkan, tidak ada permintaan ke penyedia kedua.
- [ ] **MVP:** pada proyek berisi dua file dengan penanda unik, hanya isi file terpilih yang muncul dalam payload konteks. Percobaan memilih symlink ke luar root ditolak.
- [ ] **MVP:** untuk usulan pada dua file, menerima satu dan menolak satu hanya mengubah file yang diterima. Target di luar pilihan tidak dapat diterapkan.
- [ ] **MVP:** bila file diedit setelah diff ditampilkan, konfirmasi tidak menimpa edit tersebut. Timeout dan pembatalan juga tidak mengubah file.
- [ ] **Fase 3:** setelah terminal ditutup dan dibuka kembali, proyek A dapat melanjutkan sesi, model, dan izin terakhirnya; membuka proyek B tidak memuat riwayat atau izin A.
- [ ] **Fase 4:** pada anggaran uji USD 1 dengan ambang 80%, kenaikan estimasi dari USD 0,79 ke USD 0,81 menampilkan peringatan sebelum permintaan berikutnya. Mencatat ulang ID permintaan yang sama tidak menambah total.
- [ ] **Fase 4:** jika tarif atau jumlah token tidak tersedia, UI menandai biaya permintaan sebagai tidak diketahui dan total sebagai tidak lengkap, bukan menganggap biayanya nol.

## Task Breakdown untuk AI Coding Agent

- [ ] T1 — Siapkan crate dan entry point CLI berbasis direktori aktif | fitur: Sesi Multi-Provider | prioritas: utama | file: src/main.rs | depends: none | kompleksitas: S
- [ ] T2 — Definisikan pesan, riwayat, dan kontrak adaptor netral | fitur: Sesi Multi-Provider | prioritas: utama | file: src/provider/mod.rs | depends: T1 | kompleksitas: M
- [ ] T3 — Implementasikan adaptor pertama beserta autentikasi environment | fitur: Sesi Multi-Provider | prioritas: utama | file: src/provider/primary.rs | depends: T2 | kompleksitas: M
- [ ] T4 — Buat validator root, symlink, dan izin baca per file | fitur: Konteks File Terpilih | prioritas: utama | file: src/context/policy.rs | depends: T1 | kompleksitas: M
- [ ] T5 — Implementasikan pemilih file dan pratinjau payload | fitur: Konteks File Terpilih | prioritas: utama | file: src/ui/context.rs | depends: T4 | kompleksitas: M
- [ ] T6 — Hubungkan prompt tugas ke sesi asinkron yang dapat dibatalkan | fitur: Sesi Multi-Provider | prioritas: utama | file: src/session/run.rs | depends: T3,T5 | kompleksitas: M
- [ ] T7 — Petakan payload penyedia kedua ke kontrak netral | fitur: Sesi Multi-Provider | prioritas: utama | file: src/provider/secondary.rs | depends: T2 | kompleksitas: M
- [ ] T8 — Implementasikan perpindahan model dan konfirmasi pengiriman riwayat | fitur: Sesi Multi-Provider | prioritas: utama | file: src/session/switch.rs | depends: T6,T7 | kompleksitas: M
- [ ] T9 — Validasi usulan file dan hasilkan diff terhadap snapshot | fitur: Persetujuan Diff | prioritas: utama | file: src/change/proposal.rs | depends: T2,T4 | kompleksitas: M
- [ ] T10 — Buat panel tinjauan dengan keputusan per file | fitur: Persetujuan Diff | prioritas: utama | file: src/ui/review.rs | depends: T6,T9 | kompleksitas: M
- [ ] T11 — Terapkan perubahan dengan pemeriksaan hash dan penggantian atomik | fitur: Persetujuan Diff | prioritas: utama | file: src/change/apply.rs | depends: T10 | kompleksitas: M
- [ ] T12 — Uji perpindahan penyedia, pembatalan, dan isolasi payload | fitur: Sesi Multi-Provider | prioritas: utama | file: tests/provider_flow.rs | depends: T8 | kompleksitas: M
- [ ] T13 — Uji penolakan target ilegal, konflik, dan persetujuan parsial | fitur: Persetujuan Diff | prioritas: utama | file: tests/change_review.rs | depends: T11 | kompleksitas: M
- [ ] T14 — Tambahkan migrasi untuk proyek, sesi, pesan, dan izin | fitur: Memori Proyek | prioritas: penting | file: migrations/001_sessions.sql | depends: T2,T4 | kompleksitas: S
- [ ] T15 — Simpan keputusan dan pulihkan sesi berdasarkan root proyek | fitur: Memori Proyek | prioritas: penting | file: src/session/restore.rs | depends: T8,T11,T14 | kompleksitas: M
- [ ] T16 — Uji pemulihan setelah restart dan isolasi dua proyek | fitur: Memori Proyek | prioritas: penting | file: tests/project_resume.rs | depends: T15 | kompleksitas: M
- [ ] T17 — Tambahkan migrasi anggaran dan peristiwa pemakaian unik | fitur: Pemantauan Biaya | prioritas: penting | file: migrations/002_usage.sql | depends: T14 | kompleksitas: S
- [ ] T18 — Normalisasi token dan hitung estimasi berdasarkan tarif model | fitur: Pemantauan Biaya | prioritas: penting | file: src/usage/meter.rs | depends: T7,T17 | kompleksitas: M
- [ ] T19 — Tampilkan anggaran, peringatan ambang, dan status data tidak lengkap | fitur: Pemantauan Biaya | prioritas: penting | file: src/ui/budget.rs | depends: T18 | kompleksitas: M
- [ ] T20 — Uji ambang biaya, tarif kosong, dan deduplikasi permintaan | fitur: Pemantauan Biaya | prioritas: penting | file: tests/usage_budget.rs | depends: T19 | kompleksitas: S

## Pertanyaan Terbuka

- Dua penyedia dan model mana yang harus didukung serta diuji untuk rilis MVP?
- Sistem operasi dan terminal mana yang wajib masuk matriks pengujian rilis pertama?
- Berapa batas ukuran file dan konteks per permintaan, terutama untuk model yang tidak menyediakan penghitung token lokal?
- Berapa lama riwayat lokal disimpan, dan apakah pengguna membutuhkan enkripsi database atau penghapusan otomatis?
- Dari mana tarif model diperoleh, seberapa sering diperbarui, dan apakah pengguna memerlukan periode anggaran selain kumulatif per proyek?