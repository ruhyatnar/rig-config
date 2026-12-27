# rig-config

Konfigurasi pribadi [rig](https://crates.io/crates/rig) (versi `0.47.2`) agar setup yang sama bisa dipasang di komputer lain: model default, plugin aktif, plugin buatan sendiri, skill, dan server MCP.

Repositori ini bersifat privat: `https://github.com/ruhyatnar/rig-config`.

## Prasyarat di komputer baru

| Alat | Kebutuhan | Keterangan |
| --- | --- | --- |
| Rust (`cargo`) | Wajib | Pasang lewat [rustup.rs](https://rustup.rs). Dicek oleh `install.sh`. |
| `rsync` | Wajib | Mis. `sudo apt install rsync` (Debian/Ubuntu) atau bawaan macOS. Dicek oleh `install.sh`. |
| `git` | Wajib untuk clone & sinkronisasi | Tidak dicek oleh `install.sh`, tetapi dibutuhkan untuk mengambil dan memperbarui repo ini. |
| Node.js (`npx`) | Opsional (MCP `codegraph`) | Jika tidak ada, `install.sh` memberi peringatan dan server MCP `codegraph` tidak akan jalan. |
| `python3` | Opsional (MCP `antislop-contrast`) | Jika tidak ada, `install.sh` memberi peringatan dan server MCP `antislop-contrast` tidak akan jalan. |
| GitHub CLI (`gh`) | Opsional | Memudahkan login dan clone repo privat tanpa menyiapkan token manual. |

Build pertama (`cargo install rig --version 0.47.2` dan `rig build`) membutuhkan koneksi internet, waktu beberapa menit, serta ruang disk beberapa GB untuk cache kompilasi Rust di `target/`.

## Instalasi di komputer baru

1. Pastikan akses ke repo privat GitHub (lewat `gh auth login`, SSH, atau credential helper Git). Contoh memakai `gh`:

   ```bash
   gh auth login -h github.com
   gh repo clone ruhyatnar/rig-config ~/rig-config
   ```

   Atau memakai Git biasa:

   ```bash
   git clone https://github.com/ruhyatnar/rig-config.git ~/rig-config
   ```

2. Jalankan skrip instalasi:

   ```bash
   ~/rig-config/install.sh
   ```

   Skrip ini melakukan:
   - Memasang `rig` versi `0.47.2` bila belum ada atau lebih lama dari `0.47.2`. Jika `rig` yang terpasang sudah lebih baru, skrip tidak menurunkannya. Untuk memaksa versi tertentu (termasuk downgrade), jalankan `RIG_VERSION=0.47.2 ~/rig-config/install.sh`.
   - Mencadangkan `settings.toml` dan `mcp.json` lama (bila sudah ada) menjadi `*.before-install-<waktu>`.
   - Menyalin `rig-home/settings.toml` (izin `600`), `skills/`, `plugins/`, dan `docs/` ke `~/.rig` (atau `$RIG_HOME`).
   - Membuat `mcp.json` dari `rig-home/mcp.template.json` dengan mengganti `__RIG_HOME__` ke path sebenarnya.
   - Membuat `<RIG_HOME>/plugins/<nama>/.cargo/config.toml` agar plugin tambahan berbagi direktori build `$RIG_HOME/target`.
   - Menjalankan `rig build`.

3. Jalankan `rig`, lalu login ke provider model dari dalam sesi:

   ```bash
   rig
   ```

   Di dalam `rig`, jalankan:

   ```text
   /login
   ```

   Kredensial login tidak disimpan di repo ini, jadi setiap komputer harus login sendiri.

### Menggunakan lokasi `RIG_HOME` kustom

Jika tidak ingin memakai `~/.rig`, tentukan `RIG_HOME` saat instalasi dan simpan di profil shell (`.bashrc` / `.zshrc`):

```bash
RIG_HOME=/path/kustom ~/rig-config/install.sh
export RIG_HOME=/path/kustom
```

## Verifikasi setelah instalasi

Di terminal:

```bash
rig --version
rig plugin list
```

Di dalam sesi `rig`:

- `/plugins` untuk melihat plugin aktif, termasuk `claude_compat` dan `agent_orchestrator`.
- `/mcp` untuk memeriksa status server MCP (`context7`, `codegraph`, `antislop-contrast`).
- `/model` untuk memastikan model default sesuai (`antigravity/claude-opus-5-5-medium`).

## Penggunaan sehari-hari

### Perintah CLI

| Perintah | Fungsi |
| --- | --- |
| `rig` | Membuka sesi baru di direktori saat ini. |
| `rig -r <id\|name>` | Melanjutkan sesi sebelumnya. |
| `rig -p "tugas"` | Menjalankan satu tugas headless lalu keluar. |
| `rig -p --json "tugas"` | Sama seperti di atas dengan output JSON per baris. |
| `rig build` | Membangun ulang binary agent dan plugin. |
| `rig --safe` | Menjalankan `rig` hanya dengan plugin bawaan (mengabaikan `[plugins]` di `settings.toml`). |
| `rig plugin list` | Menampilkan daftar plugin (`on`/`off`). |
| `rig plugin enable <nama>` | Mengaktifkan plugin di `settings.toml`. |
| `rig plugin disable <nama>` | Menonaktifkan plugin di `settings.toml`. |
| `rig update` | Memasang ulang `rig` dan membangun ulang agent. |
| `rig help` | Menampilkan bantuan lengkap. |

### Perintah slash di dalam `rig`

| Perintah | Fungsi |
| --- | --- |
| `/login`, `/logout` | Login atau logout provider model. |
| `/model`, `/effort` | Memilih model atau mengatur tingkat reasoning. |
| `/new`, `/resume`, `/name` | Membuat, melanjutkan, atau memberi nama sesi. |
| `/agents`, `/compact`, `/budget`, `/usage` | Mengelola subagent, meringkas konteks, batas anggaran, dan pemakaian. |
| `/mcp`, `/plugins`, `/reload`, `/update` | Memeriksa MCP/plugin, memuat ulang, atau memperbarui `rig`. |
| `/watch`, `/help`, `/quit` | Memantau berkas, melihat bantuan, atau keluar. |

### Plugin tambahan dan MCP yang disertakan

- **Plugin `claude_compat`**: memuat `GuardPlugin`, `SecurityGuidancePlugin`, dan `LspPlugin`.
- **Plugin `agent_orchestrator`**: menyediakan tool `orchestrate` (Planner, worker paralel, Judge/Synthesizer) dengan konfigurasi di `settings.toml` (`planner_turn_limit = 40`, `worker_turn_limit = 100`, `judge_turn_limit = 30`).
- **Server MCP**:
  - `context7` (HTTP: `https://mcp.context7.com/mcp`)
  - `codegraph` (stdio via `npx -y @colbymchenry/codegraph serve --mcp --no-telemetry`)
  - `antislop-contrast` (stdio via `python3 <RIG_HOME>/skills/antislop/antislop-human/contrast-mcp.py`)
- **Skill**: `antislop`, `explore`, `playwright-cli`, `ponytail`, `risk-judge`, `security-review`, `superpowers`, `test-runner`, `writing-rig-plugins`.

## Sinkronisasi antar komputer

### Setelah mengubah konfigurasi di salah satu komputer

```bash
~/rig-config/export.sh
cd ~/rig-config
git status
git add -A && git commit -m "perbarui konfigurasi rig" && git push
```

Catatan `export.sh`:
- Menolak berjalan bila `settings.toml` memiliki baris yang tampak berisi rahasia (`api_key`, `token`, `secret`, `password`).
- Menyalin `skills/`, `plugins/`, dan `docs/` dengan `rsync -aL --delete` sehingga symlink skill (mis. ke cache plugin Claude Code) diubah menjadi berkas biasa, sedangkan `target/` dan `.cargo/` dikecualikan.
- Mengganti path `$RIG_HOME` menjadi `__RIG_HOME__` di `rig-home/mcp.template.json` dan memberi peringatan bila masih ada path `$HOME` yang tersisa.
- Tidak melakukan commit atau push otomatis; periksa `git status` / `git diff` sebelum commit.

### Mengambil pembaruan di komputer lain

```bash
cd ~/rig-config && git pull && ./install.sh
```

`install.sh` aman dijalankan ulang. Ia membuat cadangan `settings.toml.before-install-<waktu>` dan `mcp.json.before-install-<waktu>` sebelum menimpa berkas lama, dan tidak menghapus skill atau plugin yang hanya ada di komputer tujuan (hapus manual dari `~/.rig` bila tidak dipakai lagi).

## Isi repositori

| Path | Isi |
| --- | --- |
| `install.sh` | Memasang `rig` (bila perlu), menyalin konfigurasi ke `$RIG_HOME`, membuat `mcp.json` dan `.cargo/config.toml`, lalu menjalankan `rig build`. |
| `export.sh` | Menyalin konfigurasi portabel dari `$RIG_HOME` kembali ke `rig-home/`. |
| `rig-home/settings.toml` | Model default, daftar plugin aktif, plugin tambahan, dan konfigurasi orchestrator. |
| `rig-home/mcp.template.json` | Template konfigurasi server MCP dengan placeholder `__RIG_HOME__`. |
| `rig-home/plugins/` | Source code plugin tambahan (`claude_compat`, `agent_orchestrator`) tanpa folder `target/`. |
| `rig-home/skills/` | Salinan skill lengkap tanpa symlink. |
| `rig-home/docs/` | Catatan rencana dan spesifikasi plugin. |

Tidak ikut di repositori: `target/`, `plugins/*/target/`, `bin/`, `project/`, `sessions/`, `bridge/`, `run/`, `data/`, `projects/`, cadangan `*.before-install-*`, `mcp.json` lokal, dan kredensial login.

## Troubleshooting

- **Gagal clone repo privat**: jalankan `gh auth login -h github.com` lalu ulangi `gh repo clone ruhyatnar/rig-config ~/rig-config`.
- **Server MCP `codegraph` atau `antislop-contrast` tidak aktif**: pastikan `npx` (Node.js) dan `python3` ada di `PATH`. Setelah memperbarui `mcp.json`, mulai ulang `rig` lalu periksa dengan `/mcp`.
- **`rig` gagal start setelah perubahan plugin atau konfigurasi**: jalankan `rig --safe` untuk masuk tanpa plugin tambahan, periksa `settings.toml` atau pulihkan dari cadangan `*.before-install-<waktu>`, lalu jalankan `rig build`.
- **Mengubah `mcp.json` lokal memunculkan peringatan `$HOME` saat `export.sh`**: ganti path absolut milik komputer itu dengan perintah di `PATH` (mis. `npx`) atau path di bawah `$RIG_HOME`.
- **Ingin memperbarui versi default `rig` yang dipasang `install.sh`**: ubah `DEFAULT_RIG_VERSION` di `install.sh` (dan versi dependensi `rig-*` di `plugins/*/Cargo.toml` bila diperlukan, terutama saat update minor/major), uji dengan `rig build`, lalu commit dan push. Untuk memasang versi tertentu tanpa mengubah skrip, gunakan `RIG_VERSION=<versi> ~/rig-config/install.sh`.
