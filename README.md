# rig-config

Konfigurasi [rig](https://crates.io/crates/rig) pribadi: model, plugin yang aktif, plugin buatan sendiri, skill, dan server MCP.

## Komputer baru

Prasyarat: Rust ([rustup.rs](https://rustup.rs)), `git`, `rsync`, Node.js (untuk `npx`), `python3`.

```bash
git clone https://github.com/<user>/rig-config.git ~/rig-config
~/rig-config/install.sh
rig        # lalu /login ke provider model
```

`install.sh` memasang rig 0.47.2 bila belum ada, menyalin `rig-home/` ke `~/.rig` (atau `$RIG_HOME`), membuat `mcp.json` dari `mcp.template.json`, lalu menjalankan `rig build`. `settings.toml` dan `mcp.json` yang sudah ada dicadangkan sebagai `*.before-install-<waktu>`.

## Setelah mengubah konfigurasi

Di komputer tempat perubahan dibuat:

```bash
~/rig-config/export.sh
cd ~/rig-config && git add -A && git commit -m "perbarui konfigurasi rig" && git push
```

Di komputer lain:

```bash
cd ~/rig-config && git pull && ./install.sh
```

## Isi

| Path | Isi |
| --- | --- |
| `rig-home/settings.toml` | Model default, plugin yang aktif, plugin tambahan |
| `rig-home/mcp.template.json` | Server MCP; `__RIG_HOME__` diganti saat install |
| `rig-home/plugins/` | Plugin sendiri (`claude_compat`, `agent_orchestrator`), tanpa hasil build |
| `rig-home/skills/` | Skill, termasuk salinan skill dari plugin Claude Code |
| `rig-home/docs/` | Catatan rencana dan spesifikasi |

Tidak ikut: sesi, hasil build, dan kredensial login. Login ulang di tiap komputer.

`install.sh` tidak menghapus skill atau plugin yang hanya ada di komputer tujuan. Untuk membuangnya, hapus manual dari `~/.rig`.
