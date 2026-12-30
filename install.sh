#!/usr/bin/env bash
# Pasang rig beserta konfigurasi di repo ini ke RIG_HOME (default ~/.rig) di komputer ini.
# Aman dijalankan ulang untuk memperbarui konfigurasi setelah `git pull`.
# Secara default tidak menurunkan versi rig yang lebih baru; set RIG_VERSION=x.y.z untuk mem-pin versi.
set -euo pipefail

INSTALL_OFFICE="${INSTALL_OFFICE:-0}"
OFFICE_ARGS=()

usage() {
  cat <<'EOF'
Cara pakai: install.sh [--with-office] [--skip-apt] [-h|--help]

  --with-office  Ikut jalankan setup-office.sh untuk dependensi runtime skill dokumen (pdf/xlsx/docx/pptx).
  --skip-apt     Lewati apt-get saat menjalankan setup-office.sh (hanya berlaku dengan --with-office).
  -h, --help     Tampilkan bantuan ini.

Variabel lingkungan: RIG_HOME (default ~/.rig), RIG_VERSION, INSTALL_OFFICE=1.
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --with-office) INSTALL_OFFICE=1 ;;
    --skip-apt) OFFICE_ARGS+=(--skip-apt) ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Argumen tidak dikenal: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if [ "$INSTALL_OFFICE" != "1" ] && [ "${#OFFICE_ARGS[@]}" -gt 0 ]; then
  echo "--skip-apt hanya berlaku bersama --with-office atau INSTALL_OFFICE=1." >&2
  exit 2
fi

DEFAULT_RIG_VERSION="0.48.0-rc.3"
PINNED_RIG_VERSION="${RIG_VERSION:-}"
TARGET_VERSION="${PINNED_RIG_VERSION:-$DEFAULT_RIG_VERSION}"
REPO="$(cd "$(dirname "$0")" && pwd)"
SRC="$REPO/rig-home"
export RIG_HOME="${RIG_HOME:-$HOME/.rig}"

# Kembalikan 0 jika versi $1 lebih lama dari $2 (MAJOR.MINOR.PATCH[-pre][+build]).
version_is_older() {
  awk -v a="$1" -v b="$2" '
    function parse(v, out,    n, base_pre, nums) {
      sub(/\+.*/, "", v)
      n = split(v, base_pre, "-")
      out["pre"] = (n > 1) ? substr(v, length(base_pre[1]) + 2) : ""
      split(base_pre[1], nums, ".")
      out["maj"] = nums[1] + 0
      out["min"] = nums[2] + 0
      out["pat"] = nums[3] + 0
    }
    BEGIN {
      parse(a, va)
      parse(b, vb)
      if (va["maj"] != vb["maj"]) exit (va["maj"] < vb["maj"] ? 0 : 1)
      if (va["min"] != vb["min"]) exit (va["min"] < vb["min"] ? 0 : 1)
      if (va["pat"] != vb["pat"]) exit (va["pat"] < vb["pat"] ? 0 : 1)
      if (va["pre"] == vb["pre"]) exit 1
      if (va["pre"] == "") exit 1
      if (vb["pre"] == "") exit 0
      # Bandingkan pengenal prerelease sesuai SemVer (dipisah titik; angka < teks).
      na = split(va["pre"], pa, ".")
      nb = split(vb["pre"], pb, ".")
      limit = (na < nb) ? na : nb
      for (i = 1; i <= limit; i++) {
        if (pa[i] == pb[i]) continue
        da = (pa[i] ~ /^[0-9]+$/)
        db = (pb[i] ~ /^[0-9]+$/)
        if (da && db) exit (pa[i] + 0 < pb[i] + 0 ? 0 : 1)
        if (da != db) exit (da ? 0 : 1)
        exit (pa[i] < pb[i] ? 0 : 1)
      }
      exit (na < nb ? 0 : 1)
    }
  '
}

install_rig() {
  if [ -n "$current" ]; then
    cargo install --force rig --version "$TARGET_VERSION"
  else
    cargo install rig --version "$TARGET_VERSION"
  fi
}

plugin_disabled() {
  awk -v target="\"$1\"" '
    /^\[plugins\][[:space:]]*($|#)/ { in_plugins = 1; next }
    /^\[/ { in_plugins = 0; in_disable = 0; next }
    !in_plugins { next }
    {
      line = $0
      sub(/#.*/, "", line)
      if (!in_disable && line ~ /^[[:space:]]*disable[[:space:]]*=/) in_disable = 1
      if (in_disable) {
        if (index(line, target) > 0) { found = 1; exit 0 }
        if (line ~ /\]/) in_disable = 0
      }
    }
    END { exit (found ? 0 : 1) }
  ' "$SRC/settings.toml"
}

need() { command -v "$1" >/dev/null || { echo "Butuh '$1': $2" >&2; exit 1; }; }
need cargo "pasang Rust lewat https://rustup.rs"
need rsync "pasang paket rsync (mis. sudo apt install rsync)"
need git "pasang git (diperlukan untuk repo ini dan dependensi plugin git bila diaktifkan seperti rig-voice)"
command -v npx >/dev/null || echo "Peringatan: npx (Node.js) tidak ada; MCP codegraph tidak akan jalan." >&2
command -v python3 >/dev/null || echo "Peringatan: python3 tidak ada; MCP antislop-contrast tidak akan jalan." >&2
if [ "$(uname -s)" = "Linux" ]; then
  command -v sway >/dev/null || echo "Peringatan: sway tidak ada; plugin rig_hidden_desktop_wayland tidak akan jalan." >&2
  if grep -q '"rig_voice::VoicePlugin"' "$SRC/settings.toml" && ! plugin_disabled "rig_voice::VoicePlugin"; then
    if ! command -v pkg-config >/dev/null || ! pkg-config --exists alsa 2>/dev/null; then
      echo "Peringatan: pkg-config atau header ALSA (mis. libasound2-dev) tidak ada; build rig-voice (cpal) bisa gagal." >&2
    fi
  fi
fi

current="$(rig --version 2>/dev/null | awk '{print $2}' || true)"
if [ -n "$PINNED_RIG_VERSION" ]; then
  if [ "$current" != "$TARGET_VERSION" ]; then
    echo "==> Memasang rig $TARGET_VERSION (pin RIG_VERSION; sekarang: ${current:-belum ada})"
    install_rig
  fi
elif [ -z "$current" ]; then
  echo "==> Memasang rig $TARGET_VERSION (sekarang: belum ada)"
  install_rig
elif ! [[ "$current" =~ ^[0-9]+\.[0-9]+\.[0-9]+([+-].*)?$ ]]; then
  echo "==> Versi rig tidak dikenali ('$current'); dibiarkan. Set RIG_VERSION=$TARGET_VERSION untuk memaksa."
elif version_is_older "$current" "$TARGET_VERSION"; then
  echo "==> Memperbarui rig $current -> $TARGET_VERSION"
  install_rig
elif version_is_older "$TARGET_VERSION" "$current"; then
  echo "==> Mempertahankan rig $current (lebih baru dari default $TARGET_VERSION; set RIG_VERSION=$TARGET_VERSION untuk memaksa)"
fi

mkdir -p "$RIG_HOME"
stamp="$(date +%Y%m%d%H%M%S)"
for f in settings.toml mcp.json; do
  [ -f "$RIG_HOME/$f" ] && cp "$RIG_HOME/$f" "$RIG_HOME/$f.before-install-$stamp"
done

echo "==> Menyalin konfigurasi ke $RIG_HOME"
cp "$SRC/settings.toml" "$RIG_HOME/settings.toml"
chmod 600 "$RIG_HOME/settings.toml"

# Pembungkus agy untuk [bridge] antigravity (lihat bin/agy-bridge).
mkdir -p "$HOME/.local/bin"
install -m 755 "$REPO/bin/agy-bridge" "$HOME/.local/bin/agy-bridge"
case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) echo "Peringatan: $HOME/.local/bin tidak ada di PATH; [bridge] antigravity (agy-bridge) tidak akan ditemukan." >&2 ;;
esac
for d in skills plugins docs; do
  [ -d "$SRC/$d" ] || continue
  rsync -a --exclude target --exclude .cargo --exclude .git --exclude __pycache__ --exclude '*.pyc' "$SRC/$d/" "$RIG_HOME/$d/"
done
sed "s|__RIG_HOME__|$RIG_HOME|g" "$SRC/mcp.template.json" > "$RIG_HOME/mcp.json"

# Plugin tambahan berbagi folder build agent agar dependensi tidak dikompilasi dua kali.
for p in "$RIG_HOME"/plugins/*/; do
  [ -f "$p/Cargo.toml" ] || continue
  mkdir -p "$p/.cargo"
  printf '[build]\ntarget-dir = "%s/target"\n' "$RIG_HOME" > "$p/.cargo/config.toml"
done

echo "==> rig build (pertama kali bisa beberapa menit)"
rig build

office_status=0
if [ "$INSTALL_OFFICE" = "1" ]; then
  echo "==> Menyiapkan dependensi runtime skill dokumen"
  if [ "${#OFFICE_ARGS[@]}" -gt 0 ]; then
    "$REPO/setup-office.sh" "${OFFICE_ARGS[@]}" || office_status=$?
  else
    "$REPO/setup-office.sh" || office_status=$?
  fi
elif ! "$REPO/setup-office.sh" --check >/dev/null 2>&1; then
  echo "Catatan: dependensi runtime skill dokumen (pdf/xlsx/docx/pptx) belum lengkap. Jalankan: $REPO/setup-office.sh (atau cek: $REPO/setup-office.sh --check)" >&2
fi

cat <<EOF

Selesai. Langkah berikutnya:
  1. Jalankan: rig
  2. Login ke provider model dengan /login (kredensial tidak ikut di repo).
EOF

if [ "$office_status" -ne 0 ]; then
  echo "Peringatan: instalasi rig selesai, tetapi setup-office.sh belum lengkap (lihat baris KURANG di atas)." >&2
  exit "$office_status"
fi
