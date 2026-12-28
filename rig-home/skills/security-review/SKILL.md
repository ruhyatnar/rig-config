---
name: security-review
description: Tinjau perubahan git untuk kerentanan keamanan dan kebocoran kunci sebelum commit atau merge. Pakai saat diminta /security-review atau sebelum merge perubahan di area berisiko.
---

# Security Review

Lakukan tinjauan keamanan pada diff saat ini tanpa mengubah file, kecuali pengguna meminta perbaikan.

1. Jalankan pemindaian kunci/rahasia (live key scan) dan lihat diff:
   - `git diff HEAD` (serta `git diff --cached` bila ada staged changes)
   - Periksa pola kebocoran rahasia (`.env`, API key, token, private key, kredensial di log/respons/repo).
2. Periksa kelas kerentanan utama pada kode yang berubah dan pemanggilnya:
   - Bypass autentikasi atau otorisasi (termasuk fail-open saat kosong/error).
   - Injeksi (SQL, shell, path traversal, XSS/HTML, unsafe deserialization).
   - SSRF, validasi input di trust boundary, kriptografi lemah.
   - Race condition, operasi ganda (non-idempoten pada pembayaran/order), transaksi setengah jadi.
   - Risiko data/migrasi (tanpa rollback, hapus tanpa filter) atau perubahan kontrak API yang memutus pemakai.
   - Perilaku baru atau berisiko tanpa tes yang akan gagal bila perilakunya rusak: laporkan sebagai temuan (`MEDIUM`, kecuali menyangkut autentikasi/auth, pembayaran, atau data, maka `HIGH`).
3. Laporkan hanya temuan nyata dengan skenario gagal yang konkret:
   - Baris pertama: `AMAN` atau `TEMUAN KEAMANAN`.
   - Per temuan: tingkat keparahan (`HIGH`/`MEDIUM`/`LOW`), `file:baris`, skenario eksploitasi/gagal, dan saran perbaikan singkat.
