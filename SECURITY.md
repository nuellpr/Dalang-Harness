# Kebijakan Keamanan — Dalang Harness

## Melaporkan Kerentanan

Jangan membuka issue publik untuk masalah keamanan. Gunakan **GitHub Private Vulnerability Reporting**
(tab *Security* → *Report a vulnerability*) di repositori `nuellpr/Dalang-Harness`, atau hubungi
pemelihara secara langsung. Sertakan langkah reproduksi, dampak, dan versi yang terdampak.

Kami berupaya mengonfirmasi laporan dalam 72 jam dan memberikan perbaikan atau mitigasi secepatnya.
Mohon beri waktu wajar sebelum melakukan pengungkapan publik.

## Versi yang Didukung

| Versi | Didukung |
| :--- | :--- |
| `0.1.x` (rilis terbaru) | Ya |
| lebih lama | Tidak |

## Model Keamanan (Ringkas)

- **Batas workspace**: semua akses file dibatasi ke root proyek hasil kanonisasi; symlink keluar root,
  `.git/`, `.dalang/`, dan `.env*` ditolak. Bukan sandbox OS — jalankan di direktori yang Anda percaya.
- **Persetujuan manusia**: `edit_file`/`write_file` diverifikasi SHA-256 dan ditampilkan sebagai diff;
  `run_command` memakai guard dua tahap. Mode `--yolo`/`/yolo` mengotomatiskan persetujuan; perintah
  berisiko tinggi tetap meminta konfirmasi. Guard shell berbasis denylist adalah pertahanan berlapis,
  bukan jaminan.
- **Rahasia**: API key provider disimpan di `~/.dalang/.env` (Unix `0600`); token OAuth dan sesi web
  memakai Windows DPAPI di Windows dan file `0600` di Unix. Rahasia di-scrub dari proses anak.
  `.dalang/state.db` bersifat lokal, plaintext, dan dapat memuat kutipan file dari sesi.
- **Gerbang login web**: login Google ke `dalangharness.web.id` adalah mekanisme onboarding/revokasi
  sesi, bukan batas keamanan kriptografis (file sesi lokal dapat dimodifikasi oleh pemilik akun OS).
- **Tautan akun Google (W-9)**: login Google dengan email yang sudah terdaftar otomatis menautkan
  `google_sub` ke akun tersebut (karena Google sudah memverifikasi kepemilikan email). Ini disengaja;
  belum ada tombol putus tautan mandiri — hubungi pemelihara bila perlu memutusnya.
- **Web API**: cookie sesi `HttpOnly` + `SameSite=Lax` (+ `Secure` di HTTPS), cek Origin untuk request
  ber-cookie, OTP 6 digit dengan lockout 5x/24 jam, scrypt berbatas konkurensi, rate limit per IP.
  Produksi: set `DALANG_OTP_PEPPER` di `/etc/dalang-web/api.env` dan sajikan hanya melalui HTTPS.
- **Konten tidak tepercaya**: instruksi repo (`AGENTS.md`, `CLAUDE.md`, `DALANG.md`) dan output model
  diperlakukan sebagai data tidak tepercaya; escape terminal disaring sebelum dicetak.

## Praktik Aman untuk Pengguna

- Jangan jalankan `--yolo` pada repositori yang tidak Anda percaya.
- Rotasi kredensial di `.env` proyek/global bila pernah dibagikan.
- Jalankan `cargo audit` dan `python3 website/backend/test_server.py` sebelum rilis.
