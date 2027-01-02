# rig-config

Konfigurasi pribadi [rig](https://crates.io/crates/rig) (versi `0.48.0`) agar setup yang sama bisa dipasang di komputer lain: model default, plugin aktif, plugin buatan sendiri, skill, dan server MCP.

Repositori ini bersifat privat: `https://github.com/ruhyatnar/rig-config`.

## Prasyarat di komputer baru

| Alat | Kebutuhan | Keterangan |
| --- | --- | --- |
| Rust (`cargo`) | Wajib | Pasang lewat [rustup.rs](https://rustup.rs). Dicek (dan dapat dipasang via `rustup` oleh `install.sh` interaktif atau `--install-deps`). |
| `rsync` | Wajib | Mis. `sudo apt install rsync` (Debian/Ubuntu), `pacman -S rsync` (Arch), `sudo dnf install rsync` (Fedora), atau bawaan macOS. Dicek (dan dapat dipasang oleh `install.sh`). |
| `git` | Wajib | Dibutuhkan untuk mengambil/memperbarui repo ini serta mengambil dependensi plugin berbasis git bila diaktifkan (`rig-voice`). Dicek (dan dapat dipasang oleh `install.sh`). |
| Node.js (`node >=18`, `npx`) | Opsional (MCP `codegraph` & `archify`) | Jika tidak ada, `install.sh` menawarkan pemasangan (interaktif / `--install-deps`) atau memberi peringatan, dan server MCP `codegraph`/`archify` tidak akan jalan. |
| `python3` | Opsional (MCP `antislop-contrast`) | Jika tidak ada, `install.sh` menawarkan pemasangan (interaktif / `--install-deps`) atau memberi peringatan, dan server MCP `antislop-contrast` tidak akan jalan. |
| Compiler C (`cc`/`gcc`/`clang`) | Wajib | Dibutuhkan saat kompilasi `aws-lc-sys` dan `libsqlite3-sys` (`bundled`). Di Linux: `build-essential` (Debian/Ubuntu), `base-devel` (Arch), atau `gcc` (Fedora); di macOS: Xcode Command Line Tools. Dicek (dan dapat dipasang oleh `install.sh`). |
| `sway`, `dbus-run-session`, `util-linux` (Linux) | Opsional (bila `rig_computer_use::VirtualDesktopPlugin` diaktifkan) | Nonaktif secara default dan hanya tersedia di Linux (butuh juga `wayland-client`, stack GPU Bevy, dan unprivileged user namespaces; di Ubuntu: `sysctl kernel.apparmor_restrict_unprivileged_userns=0`). `install.sh` hanya memeriksa/menawarkan pemasangan di Linux bila `rig_computer_use::VirtualDesktopPlugin` aktif pada profil yang dipilih. |
| `pkg-config` + header `wayland-client` (Linux) | Opsional (bila plugin desktop diaktifkan) | Dibutuhkan saat `rig build` jika `rig_tui::WindowPlugin` atau `rig_computer_use::*` aktif (mis. `pkg-config` + `libwayland-dev` di Debian/Ubuntu, `pkgconf` + `wayland` di Arch, `pkgconfig` + `wayland-devel` di Fedora). `fontconfig` di-load lewat `dlopen` (`fontconfig-dlopen`) dan `x11-dl` tidak menggagalkan build bila `.pc` tidak ada. `InspectPlugin` tidak membutuhkan `wayland-client`. |
| `pkg-config` + header ALSA (Linux) | Opsional (bila `rig-voice` atau `inspect` diaktifkan) | `rig-voice` dan `inspect` nonaktif secara default di repo. Dibutuhkan saat `rig build` jika `rig_voice::VoicePlugin` atau `rig_plugins::inspect::InspectPlugin` aktif karena memakai `cpal`/`alsa-sys` (`inspect` menarik `bevy_remote` -> `bevy_dev_tools` -> `bevy_audio` -> `rodio` -> `cpal`). Paket: `pkg-config` + `libasound2-dev` (Debian/Ubuntu), `pkgconf` + `alsa-lib` (Arch), atau `pkgconfig` + `alsa-lib-devel` (Fedora). |
| PipeWire/PulseAudio (`pactl`) | Opsional (bila `rig-voice` diaktifkan) | Nonaktif secara default; hanya dipakai bila mengaktifkan `rig-voice` dan `echo_cancel`. |
| GitHub CLI (`gh`) | Opsional | Memudahkan login dan clone repo privat tanpa menyiapkan token manual. |
| Dependensi skill dokumen (`pdf`, `xlsx`, `docx`, `pptx`) | Opsional (diperlukan untuk skill dokumen) | Dipasang lewat `setup-office.sh`: paket Debian/Ubuntu (`poppler-utils`, `libreoffice-core-nogui`, `libreoffice-writer-nogui`, `libreoffice-calc-nogui`, `libreoffice-impress-nogui`, `pandoc`, `python3-venv`), Arch Linux (`poppler`, `libreoffice-fresh`, `pandoc-cli`, `python`), atau Fedora (`poppler-utils`, `libreoffice-core`, `libreoffice-writer`, `libreoffice-calc`, `libreoffice-impress`, `pandoc-cli`, `python3`), Node.js (`node`/`npm`) untuk `docx` dan `pptxgenjs`, serta paket Python (`pypdf`, `pdfplumber`, `pdf2image`, `reportlab`, `pillow`, `openpyxl`, `python-pptx`, `python-docx`, `defusedxml`, `lxml`). Di macOS atau distro Linux lain, pasang alat sistem manual lalu jalankan `setup-office.sh` (lihat Troubleshooting). |
| Chrome/Chromium/Edge | Opsional (`archify_finalize` browser check, `export-svg`, `story video`, `playwright-cli`, `antislop-pixel`) | Dipasang otomatis lewat `setup-office.sh --extras` (`install.sh --with-extras`) sebagai Playwright Chromium + symlink `~/.local/bin/chromium` (bila browser sistem belum ada) serta `~/.playwright/cli.config.json`. Tanpa browser, `archify_render` dan `.excalidraw` tetap jalan normal offline dan `browser-check` berstatus `skipped`. |

Build pertama (`cargo install rig --version 0.48.0` dan `rig build`) membutuhkan koneksi internet, waktu beberapa menit, serta ruang disk beberapa GB untuk cache kompilasi Rust di `target/`.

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

   Di terminal (TTY), `install.sh` otomatis berjalan dalam **mode interaktif**:
   - Menawarkan pembaruan repositori `rig-config` (`git pull --ff-only`, bila working tree bersih dan memiliki upstream); bila ada commit baru, `install.sh` otomatis dimuat ulang sebelum langkah berikutnya.
   - Mendeteksi tipe sistem terlebih dahulu (`desktop` vs `headless`, berdasarkan `WAYLAND_DISPLAY`, `DISPLAY`, `XDG_SESSION_TYPE`, `XDG_CURRENT_DESKTOP`, socket grafis, atau `display-manager.service`) dan menampilkan OS, arsitektur, serta package manager sebelum instalasi.
   - Menanyakan lokasi `RIG_HOME`, konfirmasi profil sistem (`desktop`/`headless`), apakah menimpa `settings.toml`/`mcp.json` lama (cadangan dibuat otomatis), serta apakah mengaktifkan plugin desktop (`WindowPlugin`, `VirtualDesktopPlugin` khusus Linux, `ComputerPlugin`, `FoxPlugin`) bila profil `desktop` dipilih (pada `headless`, plugin desktop otomatis dinonaktifkan; jika `rig_plugins::inspect::InspectPlugin` atau `rig_voice::VoicePlugin` aktif tanpa header ALSA di Linux headless, installer menawarkan untuk menonaktifkannya secara interaktif atau menonaktifkannya otomatis di mode non-interaktif termasuk saat `--install-deps`).
   - Menawarkan pemasangan dependensi wajib (`cargo`/Rust via `rustup`, compiler C `cc`/`gcc`/`clang`, `rsync`, `git`, plus `curl` bila diperlukan) dan dependensi opsional/build sesuai plugin efektif yang akan dibangun (`nodejs`/`npm`, `python3`, `pkg-config` + header `wayland-client`, `sway`/`dbus-run-session`/`util-linux`, serta `pkg-config` + header ALSA) melalui `apt-get`, `pacman`, `dnf`, atau `brew`.
   - Menanyakan pilihan versi `rig` (pasang baru, perbarui ke default, pertahankan versi lebih baru, atau pasang ulang/ganti versi meski sudah sesuai default).
   - Menanyakan pemasangan atau pembaruan (`--upgrade`) dependensi skill dokumen (`setup-office.sh` termasuk paket sistem `apt-get`/`pacman`/`dnf` bila kurang), serta apakah menjalankan `rig build`.
   - Menampilkan ringkasan dan konfirmasi akhir sebelum memasang dependensi atau mengubah berkas konfigurasi apa pun (kecuali `git pull`, yang langsung dijalankan bila disetujui agar memakai skrip terbaru). Tekan Enter di tiap prompt untuk memakai default; tekan `Ctrl+C`/`Ctrl+D` untuk membatalkan.

   Untuk pemakaian otomatis atau skrip/CI (atau non-TTY), `install.sh` berjalan non-interaktif dengan flag berikut:

   ```bash
   ~/rig-config/install.sh --yes                 # non-interaktif dengan nilai default (profil auto)
   ~/rig-config/install.sh --yes --profile headless  # paksa profil headless (nonaktifkan plugin desktop)
   ~/rig-config/install.sh --yes --profile desktop --install-deps  # paksa profil desktop + pasang deps
   ~/rig-config/install.sh --yes --install-deps  # sekaligus pasang dependensi yang kurang
   ~/rig-config/install.sh --yes --update        # sekaligus git pull --ff-only & perbarui (tambah --with-office untuk --upgrade paket dokumen)
   ~/rig-config/install.sh --with-office         # sekaligus jalankan setup-office.sh
   ~/rig-config/install.sh --with-extras         # sekaligus jalankan setup-office.sh --extras (browser Playwright + dependensi opsional lintas skill)
   ~/rig-config/install.sh --yes --with-office --skip-apt --no-build
   ~/rig-config/install.sh --yes --skip-archify  # lewati pemasangan/pembaruan Archify
   ~/rig-config/install.sh --interactive         # paksa mode interaktif
   ```

   (Atau jalankan `~/rig-config/setup-office.sh` secara terpisah kapan saja; tambahkan `--extras` untuk dependensi opsional lintas skill, `--upgrade` untuk memperbarui paket Python & Node, `--skip-apt` untuk melewati `apt-get`/`pacman`/`dnf`, atau `--check` untuk memeriksa tanpa mengubah sistem.)

   Skrip `install.sh` melakukan:
   - (Opsional, bila dipilih di mode interaktif atau `--update`) Menjalankan `git pull --ff-only` saat working tree bersih dan memuat ulang `install.sh` bila ada commit baru.
   - Mendeteksi tipe sistem (`desktop` atau `headless`) dan menyesuaikan daftar plugin aktif di `settings.toml` (bila menulis/menimpa konfigurasi) serta daftar dependensi build yang diperiksa (jika `settings.toml` lama dipertahankan, dependensi tetap dicek berdasarkan isi `settings.toml` lama tersebut). Pengecekan plugin memahami `[plugins] off` dan plugin `[[plugins.extra]]` yang aktif secara default bila tidak ada di `disable`. Pada Linux `headless` tanpa header ALSA, `rig_plugins::inspect::InspectPlugin` dan `rig_voice::VoicePlugin` ditawarkan untuk dinonaktifkan (default `Y`) di mode interaktif atau dinonaktifkan otomatis di mode non-interaktif termasuk saat `--install-deps`. Pada macOS, `rig_computer_use::VirtualDesktopPlugin` (khusus Linux) dilewati dan dicabut bila ada di sumber.
   - Memeriksa dan (bila disetujui di mode interaktif atau `--install-deps`) memasang dependensi wajib/opsional yang hilang via `apt-get` (`apt-get update && apt-get install`), `pacman -S --needed` (tanpa `-Sy` untuk menghindari partial upgrade di Arch), `dnf`, atau `brew`, serta Rust/`cargo` via `rustup`.
   - Memasang `rig` versi `0.48.0` bila belum ada atau lebih lama dari `0.48.0` (perbandingan versi mendukung tag prerelease SemVer seperti `-rc.3`). Jika `rig` yang terpasang sudah lebih baru, skrip tidak menurunkannya (di mode interaktif bisa memilih versi lain atau memasang ulang). Untuk memaksa versi tertentu lewat env (termasuk downgrade), jalankan `RIG_VERSION=0.48.0 ~/rig-config/install.sh`.
   - Mencadangkan `settings.toml` dan `mcp.json` lama (bila ada dan dipilih ditimpa) menjadi `*.before-install-<waktu>`.
   - Menyalin `rig-home/settings.toml` (izin `600`, bila ditimpa atau belum ada), `skills/`, `plugins/`, dan `docs/` ke `~/.rig` (atau `$RIG_HOME`), mengecualikan `target/`, `.cargo/`, `.git/`, `__pycache__/`, dan `*.pyc`.
   - Meng-clone `tt-a1i/archify` secara sparse (`--depth 1 --filter=blob:none --sparse`, hanya folder `archify/` dan `archify-pr/`, ~36 MB) ke `$RIG_HOME/archify`, lalu menautkan symlink `$RIG_HOME/skills/archify` dan `$RIG_HOME/skills/archify-pr` (lewati dengan `--skip-archify`; saat `--update` atau dipilih interaktif, diperbarui via `git pull --ff-only` bila working tree bersih).
   - Membuat `mcp.json` dari `rig-home/mcp.template.json` dengan mengganti `__RIG_HOME__` ke path sebenarnya (bila ditimpa atau belum ada).
   - Membuat `<RIG_HOME>/plugins/<nama>/.cargo/config.toml` agar plugin tambahan berbagi direktori build `$RIG_HOME/target`.
   - Memasang `bin/agy-bridge` ke `~/.local/bin/agy-bridge`. Pembungkus ini dipakai `[bridge] antigravity` agar daftar model Antigravity tidak kosong karena `agy models` melewati batas 5 detik saat rig start: hasil `agy models` disimpan di cache `${XDG_CACHE_HOME:-$HOME/.cache}/agy-bridge/models.txt` (disegarkan di latar belakang bila lebih dari 1 hari), sedangkan perintah `agy` lain diteruskan apa adanya. Pastikan `~/.local/bin` ada di `PATH`.
   - Menjalankan `rig build` (kecuali dilewati lewat prompt interaktif atau `--no-build`).
   - Memeriksa kesiapan runtime skill dokumen via `setup-office.sh --check` (hanya memberi catatan bila belum lengkap). Jika dipilih di mode interaktif, atau `--with-office` / `INSTALL_OFFICE=1` diberikan, `install.sh` langsung menjalankan `setup-office.sh` (dan meneruskan `--upgrade` bila dipilih atau `--update` aktif).

   Yang dilakukan `setup-office.sh` (idempoten, menghormati `RIG_HOME`):
   - Pada Debian/Ubuntu, memasang paket apt yang belum terpasang (`poppler-utils`, `libreoffice-core-nogui`, `libreoffice-writer-nogui`, `libreoffice-calc-nogui`, `libreoffice-impress-nogui`, `pandoc`, `python3-venv`) dengan `--no-install-recommends`; pada Arch Linux, memasang paket `pacman` yang kurang berdasarkan pemeriksaan biner (`poppler`, `libreoffice-fresh`, `pandoc-cli`, `python`) dengan `pacman -S --needed --noconfirm`; pada Fedora, memasang paket `dnf` yang kurang (`poppler-utils`, `libreoffice-core`, `libreoffice-writer`, `libreoffice-calc`, `libreoffice-impress`, `pandoc-cli`, `python3`) dengan `dnf install -y` (subpaket `libreoffice-writer`/`calc`/`impress` tetap dicek lewat `rpm -q` meski `soffice` sudah ada). Ketiganya memakai root/`sudo` interaktif atau `sudo -n`, dan mencetak perintah manual bila tidak tersedia.
   - Membuat `$RIG_HOME/venv-office` dan memasang 10 paket Python untuk skill dokumen (hanya paket yang belum bisa diimpor, atau semuanya diperbarui bila `--upgrade` diberikan).
   - Membuat `$RIG_HOME/node-office` dan memasang `docx` serta `pptxgenjs` (hanya yang belum terpasang, serta menjalankan `npm update` bila `--upgrade` diberikan).
   - Membuat wrapper POSIX `sh` `~/.local/bin/python` yang meneruskan ke `$RIG_HOME/venv-office/bin/python` (memakai wrapper, bukan symlink, agar CPython tetap membaca `pyvenv.cfg` milik venv).
   - Membuat symlink `~/.node_modules -> $RIG_HOME/node-office/node_modules` agar `require('docx')` dan `require('pptxgenjs')` bekerja dari direktori mana pun tanpa `NODE_PATH`.
   - Tidak menimpa `~/.local/bin/python` atau `~/.node_modules` bila sudah ada dan mengarah ke tempat lain.
   - Dengan `--extras` (atau `install.sh --with-extras`), skrip ikut memeriksa/memasang:
     - Paket sistem opsional: `qpdf`, `tesseract` (+ bahasa Inggris: `tesseract-ocr-eng` / `tesseract-data-eng` / `tesseract-langpack-eng`), dan `ffmpeg`/`ffprobe` (`ffmpeg-free` di Fedora bila `ffmpeg` belum ada).
     - Paket Python opsional di `$RIG_HOME/venv-office`: `pandas`, `pytesseract`, `numpy`, `scipy`, `playwright`, `anthropic`, `httpx2`, `mcp`.
     - Playwright Chromium (`python -m playwright install chromium`) + symlink `~/.local/bin/chromium` (hanya bila browser sistem belum ada) agar `archify` dan Playwright memakai satu binary Chromium yang sama.
     - Paket Node opsional di `$RIG_HOME/node-office`: `react`, `react-dom`, `react-icons`, `sharp`, serta `@playwright/cli` + symlink `~/.local/bin/playwright-cli` dan `~/.playwright/cli.config.json` (bila belum ada) agar `playwright-cli` memakai Chromium yang sama.
     - CLI `markitdown[xlsx]` via `uv tool install --python 3.13` (di Python 3.15, wheel `onnxruntime` untuk `magika` belum tersedia sehingga `markitdown >=0.1` harus berjalan di Python 3.13).

   Catatan efek global: `~/.local/bin/python` dan `~/.node_modules` (serta, jika `--extras` dipakai, `~/.local/bin/chromium`, `~/.local/bin/playwright-cli`, `~/.local/bin/markitdown`, dan `~/.playwright/cli.config.json`) berlaku untuk seluruh shell pengguna saat ini. Untuk membatalkannya: `rm -f ~/.local/bin/python ~/.node_modules ~/.local/bin/chromium ~/.local/bin/playwright-cli ~/.playwright/cli.config.json`, `uv tool uninstall markitdown`, dan hapus `~/.rig/venv-office` serta `~/.rig/node-office` bila tidak diperlukan lagi. `mcp.json` memakai `python3`, jadi tidak terpengaruh oleh wrapper `python`.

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
~/rig-config/setup-office.sh --check   # jika memakai skill dokumen (pdf/xlsx/docx/pptx)
```

Di dalam sesi `rig`:

- `/plugins` untuk melihat plugin aktif, termasuk plugin bawaan yang diaktifkan di `settings.toml` serta plugin tambahan (`claude_compat`, `agent_orchestrator`, `rig-workspaces`; sedangkan `rig-voice` nonaktif secara default).
- `/mcp` untuk memeriksa status server MCP (`context7`, `codegraph`, `antislop-contrast`, `archify`).
- `/model` untuk memastikan model default sesuai (`antigravity/gemini-4-hydrogen-low`).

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
| `rig plugin check [--build]` | Memeriksa `settings.toml` dan crate plugin lokal (dengan `--build`, ikut mengompilasi agent). |
| `rig update` | Memasang ulang `rig` dan membangun ulang agent. |
| `rig help` | Menampilkan bantuan lengkap. |

### Perintah slash di dalam `rig`

| Perintah | Fungsi |
| --- | --- |
| `/login`, `/logout` | Login atau logout provider model. |
| `/model`, `/effort` | Memilih model atau mengatur tingkat reasoning. |
| `/new`, `/resume`, `/name` | Membuat, melanjutkan, atau memberi nama sesi. |
| `/tree`, `/fork` | Menjelajahi cabang sesi atau membuat fork sesi baru (`ForksPlugin`). |
| `/agents`, `/compact`, `/budget`, `/usage` | Mengelola subagent, meringkas konteks, batas anggaran, dan pemakaian. |
| `/workspace`, `/virtual-desktop`, `/voice` | Mengelola workspace terminal, desktop Wayland terisolasi, dan kontrol suara (jika `rig-voice` diaktifkan). |
| `/mcp`, `/plugins`, `/reload`, `/update` | Memeriksa MCP/plugin, memuat ulang, atau memperbarui `rig`. |
| `/watch`, `/help`, `/quit` | Memantau berkas, melihat bantuan, atau keluar. |

### Plugin aktif, plugin tambahan, dan MCP yang disertakan

- **Plugin bawaan tambahan (`[plugins] enable`)**:
  - `rig_bridge::BridgePlugin`, `rig_mcp_client::acp::AcpPlugin`, `rig_mcp_client::mcp::McpPlugin`, `rig_mcp_client::approval::McpApprovalPlugin`
  - `rig_basics::redact::RedactPlugin`, `rig_basics::agent_picker::AgentPickerPlugin`, `rig_basics::approval::ApprovalPlugin`, `rig_basics::preview::PreviewPlugin`, `rig_basics::budget::BudgetPlugin`, `rig_basics::fast::FastPlugin`, `rig_basics::orchestrator::OrchestratorPlugin`, `rig_basics::coding_tools::remote::RemoteHostsPlugin`
  - `rig_basics::telemetry::effect_log::EffectLogPlugin`, `rig_basics::telemetry::diagnostics::DiagnosticsPlugin`
  - `rig_linear::linear::LinearPlugin`, `rig_linear::devlog::DevlogPlugin`
  - `rig_plugins::fold::FoldPlugin`, `rig_plugins::traffic::TrafficPlugin`
  - `rig_basics::sessions::forks::ForksPlugin`, `rig_db_sessions::DbSessionsPlugin`
  - (`rig_basics::subagents::SubagentsPlugin` dan `rig_plugins::watch::WatchPlugin` sudah aktif secara bawaan/`default on` di `rig 0.48.0`, jadi tidak perlu ditulis ulang di `[plugins] enable`.)
  - (Di `0.48.0`, `rig_hidden_desktop_wayland::HiddenDesktopWaylandPlugin` digantikan oleh `rig_computer_use::VirtualDesktopPlugin` yang nonaktif secara default karena menarik stack GPU/Wayland dev; `rig-remote-agents` tidak lagi tersedia di `0.48.0`. Pada profil `desktop`, `install.sh` dapat mengaktifkan `WindowPlugin`, `VirtualDesktopPlugin` khusus Linux, `ComputerPlugin`, dan `FoxPlugin` — di Linux, `ComputerPlugin` membutuhkan protokol wlr penuh seperti Hyprland/sway dan tidak berjalan di KDE Plasma, sedangkan `FoxPlugin` hanya membutuhkan `zwlr_layer_shell_v1` dan `VirtualDesktopPlugin` menjalankan `sway` headless sendiri.)
- **Plugin tambahan (`[[plugins.extra]]`)**:
  - **`claude_compat`** (`plugins/claude_compat`): memuat `GuardPlugin`, `SecurityGuidancePlugin`, dan `LspPlugin`.

    `SecurityGuidancePlugin` membutuhkan Claude Code plugin `security-guidance` terpasang (berkas `hooks/security_reminder_hook.py` di `~/.claude/plugins/cache/claude-plugins-official/security-guidance/`), karena skrip tersebut tidak ikut tersalin oleh `export.sh`. Tanpa itu, plugin diam-diam tidak aktif di komputer lain.
  - **`agent_orchestrator`** (`plugins/agent_orchestrator`): menyediakan tool `orchestrate` (Planner tanpa tool yang langsung menyusun rencana JSON dari brief tugas, worker paralel, Judge/Synthesizer). Batas giliran di `settings.toml` (`planner_turn_limit`, `worker_turn_limit`, `judge_turn_limit`) disetel ke `6`, `40`, dan `16`.
  - **`rig-workspaces`** (`version = "=0.48.0"`): `rig_workspaces::WorkspacesPlugin` untuk perintah `/workspace` dan pane terminal pseudo-terminal yang menampilkan sesi `rig` lain di dalam TUI.
  - **`rig-voice`** (`git = "https://github.com/0xPlaygrounds/rig"`, `rev = "v0.48.0"`, **nonaktif secara default**): `rig_voice::VoicePlugin` untuk kontrol suara lewat model live (OpenAI Realtime, Gemini Live, atau Grok Voice) melalui `/voice` dan `Ctrl+T`. Dinonaktifkan lewat `[plugins] disable = ["rig_voice::VoicePlugin"]` karena memakai `cpal`/`alsa-sys` (ALSA) sehingga `rig build` tidak memerlukan `pkg-config`/`libasound2-dev`. Untuk mengaktifkannya di Linux, pasang header ALSA (Debian/Ubuntu: `pkg-config libasound2-dev`, Arch: `pkgconf alsa-lib`, Fedora: `pkgconfig alsa-lib-devel`), lalu jalankan `rig plugin enable rig_voice::VoicePlugin` diikuti `rig build` (atau `/reload`).
- **Server MCP**:
  - `context7` (HTTP: `https://mcp.context7.com/mcp`)
  - `codegraph` (stdio via `npx -y @colbymchenry/codegraph serve --mcp --no-telemetry`)
  - `antislop-contrast` (stdio via `python3 <RIG_HOME>/skills/antislop/antislop-human/contrast-mcp.py`)
  - `archify` (stdio via `node <RIG_HOME>/archify/archify/bin/archify.mjs mcp`, dengan `ARCHIFY_UPDATE_CHECK_DISABLED=1` untuk menonaktifkan pengecekan update otomatis)
- **Skill**:
  - Umum/rekayasa: `antislop`, `explore`, `frontend-design`, `mcp-builder`, `playwright-cli`, `ponytail` (termasuk `ponytail-task-to-pr`), `security-review`, `superpowers` (7.1.0, 15 skill termasuk `dispatching-parallel-agents` dan `using-superpowers`), `test-runner`, `ui-ux-pro-max` (MIT, hanya folder skill utama; memakai Python stdlib tanpa paket tambahan), `writing-rig-plugins`.
  - Visualisasi & diagram (dipasang oleh `install.sh` sebagai symlink dari `$RIG_HOME/archify`, tidak di-vendor ke repo): `archify`, `archify-pr`.
  - Dokumen (membutuhkan `setup-office.sh`): `docx`, `pdf`, `pptx`, `xlsx`.
  - Dependensi opsional lintas skill (dipasang lewat `setup-office.sh --extras` atau `install.sh --with-extras`): `pandas`, `markitdown[xlsx]` (via `uv tool`, Python 3.13), `pytesseract`, `numpy`, `scipy`, `playwright` + Chromium (`~/.local/bin/chromium`), `@playwright/cli` (`~/.local/bin/playwright-cli` + `~/.playwright/cli.config.json`), `react`/`react-dom`/`react-icons`/`sharp` (ikon `pptx`), `anthropic`/`httpx2`/`mcp` (`mcp-builder/scripts/requirements.txt`), serta paket sistem `qpdf`, `tesseract` (+ bahasa Inggris), dan `ffmpeg`/`ffprobe` (`antislop-pixel` mode rekaman layar).
  - Setelah menambah atau memperbarui skill, jalankan `/reload` di dalam sesi `rig` yang sedang berjalan agar daftar skill termuat ulang.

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
- Menyalin `skills/`, `plugins/`, dan `docs/` dengan `rsync -aL --delete` sehingga symlink skill (mis. ke cache plugin Claude Code) diubah menjadi berkas biasa, sedangkan `target/`, `.cargo/`, `.git/`, `__pycache__/`, `*.pyc`, `archify`, dan `archify-pr` dikecualikan.
- Mengganti path `$RIG_HOME` menjadi `__RIG_HOME__` di `rig-home/mcp.template.json` dan memberi peringatan bila masih ada path `$HOME` yang tersisa.
- Tidak melakukan commit atau push otomatis; periksa `git status` / `git diff` sebelum commit.

### Mengambil pembaruan di komputer lain

```bash
cd ~/rig-config && ./install.sh --update
```

Atau secara terpisah:

```bash
cd ~/rig-config && git pull && ./install.sh
```

`install.sh` aman dijalankan ulang. Ia membuat cadangan `settings.toml.before-install-<waktu>` dan `mcp.json.before-install-<waktu>` sebelum menimpa berkas lama, dan tidak menghapus skill atau plugin yang hanya ada di komputer tujuan (hapus manual dari `~/.rig` bila tidak dipakai lagi).

### Verifikasi plugin `agent_orchestrator`

Stage 1 (`Planner`) di `agent_orchestrator` dijalankan tanpa tool (`Vec::new()` di `spawn_planner` dan larangan pemanggilan tool di `PLANNER_ROLE`) agar menyusun rencana JSON langsung dari brief tugas dan tidak terkena `Planner failed: went past the limit of 6 model calls`. Inspeksi file dan verifikasi tetap ditangani oleh Worker dan Judge; `planner_turn_limit = 6` tetap disimpan sebagai batas pengaman.

Hasil pada commit `691974f`: `rig plugin check --build` lulus (52 plugin aktif, semua valid), `cargo test` dan `cargo test --no-default-features` masing-masing 34 tes lulus, serta `cargo clippy --all-targets -- -D warnings` bersih. Build dev mengompilasi ulang dependensi besar (`rig-core` dengan `test-utils`, `bevy_ecs`) pada `opt-level = 0`, sehingga mesin dengan RAM kecil (mis. 2 vCPU dan 1.9 GiB) bisa kehabisan memori. Pada mesin seperti itu, tambahkan `CARGO_BUILD_JOBS=1` sebelum perintah `cargo`.

Setelah perapian temuan Code Analysis pada kedua plugin lokal (`agent_orchestrator/src/plan.rs` dan `claude_compat/src/{common.rs,lib.rs,lsp.rs,security_guidance.rs}`), kedua crate menghasilkan `0` temuan (`error`/`warning`/`info`) pada Archify Code Analysis (`rust-syn`), `cargo test` & `cargo test --no-default-features` (`agent_orchestrator`, masing-masing 34 tes lulus), `cargo test` (`claude_compat`, 9 tes lulus), `cargo clippy --all-targets -- -D warnings` bersih, serta `rig plugin check --build` lulus (58 plugin aktif pada mesin desktop ini, semua valid).

Untuk memverifikasi ulang setelah `git pull && ./install.sh` (atau jika tidak ingin menimpa `settings.toml` lokal, cukup `rsync -a --delete --exclude target --exclude .cargo rig-home/plugins/agent_orchestrator/ ~/.rig/plugins/agent_orchestrator/`):

```bash
cd ~/.rig/plugins/agent_orchestrator
cargo test
cargo test --no-default-features
cargo clippy --all-targets -- -D warnings
rig plugin check --build
```

Jika sesi `rig` sedang berjalan, jalankan `/reload` agar binary baru aktif.

## Isi repositori

| Path | Isi |
| --- | --- |
| `install.sh` | Installer interaktif (otomatis di TTY; `-y`/`--yes` untuk non-interaktif): deteksi sistem (`desktop`/`headless`, `--profile`), opsi update repo (`git pull --ff-only`, `--update`), penyesuaian plugin dan pemasangan dependensi wajib/opsional/build (`rustup`, `apt-get`/`pacman`/`dnf`/`brew`, `--install-deps`), pasang/perbarui/pasang ulang `rig`, menyalin konfigurasi ke `$RIG_HOME`, memasang/memperbarui Archify (`--skip-archify`), membuat `mcp.json` dan `.cargo/config.toml`, menjalankan `rig build` (`--no-build`), serta memeriksa/memasang/memperbarui dependensi skill dokumen & ekstra (`--with-office`, `--with-extras`, `--skip-apt`). |
| `setup-office.sh` | Memasang, memperbarui (`--upgrade`), atau memeriksa (`--check`) dependensi runtime skill dokumen (`pdf`, `xlsx`, `docx`, `pptx`) serta dependensi opsional lintas skill (`--extras`): paket sistem `apt-get`/`pacman`/`dnf` (bisa dilewati dengan `--skip-apt`), `$RIG_HOME/venv-office`, `$RIG_HOME/node-office`, `~/.local/bin/python`, `~/.node_modules`, serta (dengan `--extras`) Playwright Chromium, `~/.local/bin/chromium`, `playwright-cli`, `~/.playwright/cli.config.json`, dan `markitdown`. |
| `export.sh` | Menyalin konfigurasi portabel dari `$RIG_HOME` kembali ke `rig-home/`. |
| `bin/agy-bridge` | Pembungkus `agy` yang dipasang ke `~/.local/bin/agy-bridge` untuk `[bridge] antigravity`. |
| `rig-home/settings.toml` | Model default, daftar plugin aktif dan nonaktif default, plugin tambahan, konfigurasi bridge, dan orchestrator. |
| `rig-home/mcp.template.json` | Template konfigurasi server MCP dengan placeholder `__RIG_HOME__`. |
| `rig-home/plugins/` | Source code plugin lokal (`claude_compat`, `agent_orchestrator`) tanpa folder `target/`. Plugin `rig-workspaces` diambil Cargo dari crates.io saat `rig build`; `rig-voice` hanya diambil dan dikompilasi bila diaktifkan. |
| `rig-home/skills/` | Salinan skill lengkap tanpa symlink. |
| `rig-home/docs/` | Catatan rencana dan spesifikasi plugin. |

Tidak ikut di repositori: `__pycache__/`, `*.pyc`, `*.bak`, `.env`, `.archify/`, serta isi runtime di `$RIG_HOME` seperti `target/`, `plugins/*/target/`, `archify/`, `skills/archify`, `skills/archify-pr`, `venv-office/`, `node-office/`, `$RIG_HOME/bin/`, `project/`, `sessions/`, `bridge/`, `link/`, `run/`, `data/`, `projects/`, `.superpowers/`, `.settings.toml.lock`, `build.log`, cadangan `*.before-install-*`, `mcp.json` lokal, dan kredensial login.

## Troubleshooting

- **Gagal clone repo privat**: jalankan `gh auth login -h github.com` lalu ulangi `gh repo clone ruhyatnar/rig-config ~/rig-config`.
- **Server MCP `codegraph`, `archify`, atau `antislop-contrast` tidak aktif**: pastikan `node` (`>=18`) / `npx` (Node.js) dan `python3` ada di `PATH`, serta `$RIG_HOME/archify/archify/bin/archify.mjs` tersedia. Setelah memperbarui `mcp.json`, mulai ulang `rig` lalu periksa dengan `/mcp`.
- **`archify_finalize` menampilkan `browser-check` berstatus `skipped`**: jalankan `~/rig-config/setup-office.sh --extras` (memasang Playwright Chromium dan symlink `~/.local/bin/chromium`), atau pasang Chrome/Chromium/Edge / set `ARCHIFY_CHROME`. `archify_render` dan ekspor `.excalidraw` tetap berjalan normal tanpa browser.
- **Paket sistem ekstra (`qpdf`, `tesseract`, `ffmpeg`/`ffprobe`) belum terpasang di Fedora atau `cloudflare-warp-stable` gagal GPG**: jalankan `sudo dnf install -y --disablerepo=cloudflare-warp-stable qpdf tesseract tesseract-langpack-eng ffmpeg-free` (atau tanpa `--disablerepo` bila repo tersebut sehat).
- **Versi `node`/`npm` di shell non-interaktif berbeda dari `nvm`**: `nvm` biasanya hanya dimuat di `~/.bashrc` interaktif, sehingga sesi non-interaktif memakai Node sistem. `archify` dan `mcp.json` berjalan baik pada Node `>=18`; `playwright-cli` dipasang di `$RIG_HOME/node-office` dan ditautkan ke `~/.local/bin/playwright-cli` agar selalu tersedia di `PATH` tanpa bergantung pada `nvm`.
- **`rig` gagal start setelah perubahan plugin atau konfigurasi**: jalankan `rig --safe` untuk masuk tanpa plugin tambahan, periksa `settings.toml` atau pulihkan dari cadangan `*.before-install-<waktu>`, lalu jalankan `rig build`.
- **Mengubah `mcp.json` lokal memunculkan peringatan `$HOME` saat `export.sh`**: ganti path absolut milik komputer itu dengan perintah di `PATH` (mis. `npx`) atau path di bawah `$RIG_HOME`.
- **Daftar model Antigravity kosong atau usang**: pastikan `~/.local/bin` ada di `PATH` dan perintah `agy` terpasang (atau atur `AGY_REAL`). Untuk memaksa pembaruan daftar model, hapus `~/.cache/agy-bridge/models.txt` lalu jalankan ulang `rig`.
- **Skill `pdf`, `xlsx`, `docx`, atau `pptx` gagal impor / `require` / konversi**: jalankan `~/rig-config/setup-office.sh --check` untuk melihat item yang kurang, lalu jalankan `~/rig-config/setup-office.sh`. Pastikan `~/.local/bin` berada di awal `PATH` agar perintah `python` mengarah ke wrapper `~/.local/bin/python`.
- **`setup-office.sh` melaporkan konflik pada `~/.local/bin/python` atau `~/.node_modules`**: skrip sengaja tidak menimpa berkas atau symlink yang bukan buatannya. Pindahkan/hapus berkas lama bila aman, atau gunakan `NODE_PATH="$RIG_HOME/node-office/node_modules"` dan panggil `$RIG_HOME/venv-office/bin/python` langsung.
- **Sistem non-Debian/Ubuntu/Arch/Fedora (macOS atau distro Linux lain)**: pasang `poppler`, `pandoc`, dan `libreoffice` manual (mis. macOS: `brew install poppler pandoc libreoffice`), lalu jalankan `~/rig-config/setup-office.sh` untuk menyiapkan venv Python, paket Node, wrapper, dan symlink. (Di Debian/Ubuntu, Arch Linux, dan Fedora, `setup-office.sh` dapat memasang paket sistem otomatis via `apt-get`, `pacman`, atau `dnf`.)
- **Ingin menghapus efek global `setup-office.sh`**: jalankan `rm -f ~/.local/bin/python ~/.node_modules`, serta opsional `rm -rf ~/.rig/venv-office ~/.rig/node-office`.
- **Ingin memperbarui versi default `rig` yang dipasang `install.sh`**: ubah `DEFAULT_RIG_VERSION` di `install.sh`, perbarui versi dependensi `rig-*` di `rig-home/plugins/*/Cargo.toml` serta `version` (`rig-workspaces`) dan `rev` (`rig-voice`) di `rig-home/settings.toml`, uji dengan `rig build`, lalu commit dan push. Untuk memasang versi tertentu tanpa mengubah skrip, gunakan `RIG_VERSION=<versi> ~/rig-config/install.sh`.
