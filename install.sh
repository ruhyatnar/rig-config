#!/usr/bin/env bash
# Pasang rig beserta konfigurasi di repo ini ke RIG_HOME (default ~/.rig) di komputer ini.
# Aman dijalankan ulang untuk memperbarui konfigurasi setelah `git pull`.
# Otomatis masuk mode interaktif di terminal (kecuali -y/--yes). Secara default tidak menurunkan versi rig yang lebih baru; set RIG_VERSION=x.y.z untuk mem-pin versi.
set -euo pipefail

INTERACTIVE_MODE="auto"
INSTALL_OFFICE="${INSTALL_OFFICE:-0}"
OFFICE_FLAG_SET=0
if [ "${INSTALL_OFFICE:-0}" = "1" ]; then
  OFFICE_FLAG_SET=1
fi
SKIP_APT_FLAG_SET=0
RUN_BUILD=1
BUILD_FLAG_SET=0
OVERWRITE_CONFIG=1
OFFICE_ARGS=()

usage() {
  cat <<'EOF'
Cara pakai: install.sh [opsi]

  -i, --interactive  Paksa mode interaktif (tanya pilihan dan tampilkan ringkasan sebelum mengubah apa pun).
  -y, --yes          Paksa mode non-interaktif (pakai default/flag/env tanpa prompt).
  --with-office      Ikut jalankan setup-office.sh untuk dependensi runtime skill dokumen (pdf/xlsx/docx/pptx).
  --skip-apt         Lewati apt-get saat menjalankan setup-office.sh (hanya berlaku dengan --with-office).
  --no-build         Lewati langkah 'rig build'.
  -h, --help         Tampilkan bantuan ini.

Variabel lingkungan: RIG_HOME (default ~/.rig), RIG_VERSION, INSTALL_OFFICE=1.
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    -i|--interactive)
      [ "$INTERACTIVE_MODE" != "no" ] || { echo "Tidak bisa menggabungkan --interactive dengan --yes." >&2; exit 2; }
      INTERACTIVE_MODE="yes"
      ;;
    -y|--yes)
      [ "$INTERACTIVE_MODE" != "yes" ] || { echo "Tidak bisa menggabungkan --interactive dengan --yes." >&2; exit 2; }
      INTERACTIVE_MODE="no"
      ;;
    --with-office)
      INSTALL_OFFICE=1
      OFFICE_FLAG_SET=1
      ;;
    --skip-apt)
      OFFICE_ARGS+=(--skip-apt)
      SKIP_APT_FLAG_SET=1
      ;;
    --no-build)
      RUN_BUILD=0
      BUILD_FLAG_SET=1
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Argumen tidak dikenal: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

if [ "$INSTALL_OFFICE" != "1" ] && [ "$SKIP_APT_FLAG_SET" -eq 1 ]; then
  echo "--skip-apt hanya berlaku bersama --with-office atau INSTALL_OFFICE=1." >&2
  exit 2
fi

if [ "$INTERACTIVE_MODE" = "yes" ]; then
  INTERACTIVE=1
elif [ "$INTERACTIVE_MODE" = "no" ]; then
  INTERACTIVE=0
elif [ -t 0 ] && [ -t 1 ]; then
  INTERACTIVE=1
else
  INTERACTIVE=0
fi

DEFAULT_RIG_VERSION="0.48.0-rc.3"
PINNED_RIG_VERSION="${RIG_VERSION:-}"
TARGET_VERSION="${PINNED_RIG_VERSION:-$DEFAULT_RIG_VERSION}"
REPO="$(cd "$(dirname "$0")" && pwd)"
SRC="$REPO/rig-home"

normalize_dir() {
  local p="$1"
  case "$p" in
    "~") p="$HOME" ;;
    "~/"*) p="$HOME/${p#"~/"}" ;;
  esac
  if [ "$p" != "/" ]; then
    p="${p%/}"
  fi
  printf '%s' "$p"
}

export RIG_HOME="$(normalize_dir "${RIG_HOME:-$HOME/.rig}")"

valid_semver() {
  [[ "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+([+-][0-9A-Za-z.-]+)?$ ]]
}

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

prompt_line() {
  local prompt="$1" default="$2" ans
  printf '%s' "$prompt" >&2
  if ! IFS= read -r ans; then
    echo >&2
    echo "Input terputus. Dibatalkan; tidak ada berkas yang diubah." >&2
    exit 130
  fi
  if [ -z "$ans" ]; then
    printf '%s' "$default"
  else
    printf '%s' "$ans"
  fi
}

prompt_yes_no() {
  local prompt="$1" default="$2" hint ans
  if [ "$default" = "Y" ]; then
    hint="[Y/n]"
  else
    hint="[y/N]"
  fi
  while true; do
    ans="$(prompt_line "$prompt $hint " "$default")"
    case "$ans" in
      y|Y|ya|YA|Ya|yes|YES|Yes) return 0 ;;
      n|N|tidak|TIDAK|Tidak|no|NO|No) return 1 ;;
      *) echo "Jawab 'y' atau 'n'." >&2 ;;
    esac
  done
}

prompt_semver() {
  local prompt="$1" default="$2" ans
  while true; do
    ans="$(prompt_line "$prompt [$default]: " "$default")"
    if valid_semver "$ans"; then
      printf '%s' "$ans"
      return
    fi
    echo "Format versi tidak valid: '$ans' (contoh: $default)." >&2
  done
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
rig_action="keep"
if [ -n "$PINNED_RIG_VERSION" ]; then
  if [ "$current" != "$TARGET_VERSION" ]; then
    rig_action="pinned"
  fi
elif [ -z "$current" ]; then
  rig_action="install"
elif ! valid_semver "$current"; then
  rig_action="unknown"
elif version_is_older "$current" "$TARGET_VERSION"; then
  rig_action="upgrade"
fi

office_checked=0
office_ready=0

if [ "$INTERACTIVE" -eq 1 ]; then
  echo "==> Instalasi interaktif rig-config"
  echo "    Tekan Enter untuk menerima nilai default; Ctrl+C untuk batal."
  echo

  while true; do
    chosen_home="$(prompt_line "Lokasi RIG_HOME [$RIG_HOME]: " "$RIG_HOME")"
    chosen_home="$(normalize_dir "$chosen_home")"
    if [ -n "$chosen_home" ] && [[ "$chosen_home" == /* ]]; then
      export RIG_HOME="$chosen_home"
      break
    fi
    echo "RIG_HOME harus berupa path absolut (mis. ~/.rig atau /path/kustom)." >&2
  done

  if [ -z "$PINNED_RIG_VERSION" ]; then
    if [ "$rig_action" = "install" ]; then
      TARGET_VERSION="$(prompt_semver "Versi rig yang akan dipasang" "$DEFAULT_RIG_VERSION")"
    elif [ "$rig_action" = "upgrade" ]; then
      if ! prompt_yes_no "Perbarui rig $current -> $DEFAULT_RIG_VERSION?" "Y"; then
        rig_action="keep"
      fi
    elif [ "$rig_action" = "unknown" ]; then
      if ! prompt_yes_no "Versi rig tidak dikenali ('$current'). Biarkan tanpa mengubah?" "Y"; then
        TARGET_VERSION="$(prompt_semver "Versi rig yang akan dipasang" "$DEFAULT_RIG_VERSION")"
        rig_action="pinned"
      fi
    elif version_is_older "$DEFAULT_RIG_VERSION" "$current"; then
      if ! prompt_yes_no "Pertahankan rig $current (lebih baru dari default $DEFAULT_RIG_VERSION)?" "Y"; then
        TARGET_VERSION="$(prompt_semver "Versi rig yang akan dipasang" "$DEFAULT_RIG_VERSION")"
        if [ "$TARGET_VERSION" != "$current" ]; then
          rig_action="pinned"
        fi
      fi
    fi
  fi

  if [ -f "$RIG_HOME/settings.toml" ] || [ -f "$RIG_HOME/mcp.json" ]; then
    if ! prompt_yes_no "Timpa settings.toml dan mcp.json yang sudah ada (cadangan otomatis dibuat)?" "Y"; then
      OVERWRITE_CONFIG=0
    fi
  fi

  office_checked=1
  if office_check_out="$(RIG_HOME="$RIG_HOME" "$REPO/setup-office.sh" --check 2>&1)"; then
    office_ready=1
  else
    office_ready=0
    if [ "$OFFICE_FLAG_SET" -eq 0 ]; then
      echo "Catatan: dependensi runtime skill dokumen (pdf/xlsx/docx/pptx) belum lengkap."
      if prompt_yes_no "Pasang lewat setup-office.sh (membuat ~/.local/bin/python dan ~/.node_modules)?" "N"; then
        INSTALL_OFFICE=1
      fi
    fi
    if [ "$INSTALL_OFFICE" = "1" ] && [ "$SKIP_APT_FLAG_SET" -eq 0 ] && printf '%s\n' "$office_check_out" | grep -q 'paket apt belum terpasang:'; then
      if ! prompt_yes_no "Pasang paket sistem lewat apt-get (butuh sudo)?" "Y"; then
        OFFICE_ARGS+=(--skip-apt)
      fi
    fi
  fi

  if [ "$BUILD_FLAG_SET" -eq 0 ]; then
    if ! prompt_yes_no "Jalankan 'rig build' setelah menyalin konfigurasi?" "Y"; then
      RUN_BUILD=0
    fi
  fi

  case "$rig_action" in
    install) rig_summary="pasang $TARGET_VERSION (belum ada)" ;;
    upgrade) rig_summary="perbarui $current -> $TARGET_VERSION" ;;
    pinned) rig_summary="pasang $TARGET_VERSION (pin; sekarang: ${current:-belum ada})" ;;
    unknown) rig_summary="dibiarkan ('$current' tidak dikenali)" ;;
    keep) rig_summary="pertahankan $current" ;;
  esac

  if [ ! -f "$RIG_HOME/settings.toml" ] && [ ! -f "$RIG_HOME/mcp.json" ]; then
    cfg_summary="buat settings.toml dan mcp.json baru"
  elif [ "$OVERWRITE_CONFIG" -eq 1 ]; then
    cfg_summary="timpa settings.toml dan mcp.json (cadangan *.before-install-* dibuat)"
  else
    cfg_summary="pertahankan settings.toml dan mcp.json yang sudah ada (buat yang belum ada)"
  fi

  if [ "$office_ready" -eq 1 ]; then
    office_summary="sudah lengkap"
  elif [ "$INSTALL_OFFICE" = "1" ]; then
    if [ "${#OFFICE_ARGS[@]}" -gt 0 ]; then
      office_summary="jalankan setup-office.sh ${OFFICE_ARGS[*]}"
    else
      office_summary="jalankan setup-office.sh"
    fi
  else
    office_summary="dilewati (belum lengkap)"
  fi

  cat <<EOF

==> Ringkasan instalasi
  RIG_HOME          : $RIG_HOME
  Versi rig         : $rig_summary
  Konfigurasi       : $cfg_summary
  Skill/plugin/docs : salin ke $RIG_HOME & pasang ~/.local/bin/agy-bridge
  rig build         : $([ "$RUN_BUILD" -eq 1 ] && echo "ya" || echo "dilewati")
  Skill dokumen     : $office_summary
EOF
  echo
  if ! prompt_yes_no "Lanjutkan instalasi?" "Y"; then
    echo "Dibatalkan. Tidak ada berkas yang diubah."
    exit 0
  fi
fi

case "$rig_action" in
  pinned)
    echo "==> Memasang rig $TARGET_VERSION (pin; sekarang: ${current:-belum ada})"
    install_rig
    ;;
  install)
    echo "==> Memasang rig $TARGET_VERSION (sekarang: belum ada)"
    install_rig
    ;;
  upgrade)
    echo "==> Memperbarui rig $current -> $TARGET_VERSION"
    install_rig
    ;;
  unknown)
    echo "==> Versi rig tidak dikenali ('$current'); dibiarkan. Set RIG_VERSION=$TARGET_VERSION untuk memaksa."
    ;;
  keep)
    if [ -z "$PINNED_RIG_VERSION" ] && valid_semver "$current" && version_is_older "$TARGET_VERSION" "$current"; then
      echo "==> Mempertahankan rig $current (lebih baru dari default $TARGET_VERSION; set RIG_VERSION=$TARGET_VERSION untuk memaksa)"
    fi
    ;;
esac

mkdir -p "$RIG_HOME"
stamp="$(date +%Y%m%d%H%M%S)"
if [ "$OVERWRITE_CONFIG" -eq 1 ]; then
  for f in settings.toml mcp.json; do
    [ -f "$RIG_HOME/$f" ] && cp "$RIG_HOME/$f" "$RIG_HOME/$f.before-install-$stamp"
  done
fi

echo "==> Menyalin konfigurasi ke $RIG_HOME"
if [ "$OVERWRITE_CONFIG" -eq 1 ] || [ ! -f "$RIG_HOME/settings.toml" ]; then
  cp "$SRC/settings.toml" "$RIG_HOME/settings.toml"
  chmod 600 "$RIG_HOME/settings.toml"
else
  echo "==> Mempertahankan $RIG_HOME/settings.toml yang sudah ada"
fi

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
if [ "$OVERWRITE_CONFIG" -eq 1 ] || [ ! -f "$RIG_HOME/mcp.json" ]; then
  sed "s|__RIG_HOME__|$RIG_HOME|g" "$SRC/mcp.template.json" > "$RIG_HOME/mcp.json"
else
  echo "==> Mempertahankan $RIG_HOME/mcp.json yang sudah ada"
fi

# Plugin tambahan berbagi folder build agent agar dependensi tidak dikompilasi dua kali.
for p in "$RIG_HOME"/plugins/*/; do
  [ -f "$p/Cargo.toml" ] || continue
  mkdir -p "$p/.cargo"
  printf '[build]\ntarget-dir = "%s/target"\n' "$RIG_HOME" > "$p/.cargo/config.toml"
done

if [ "$RUN_BUILD" -eq 1 ]; then
  echo "==> rig build (pertama kali bisa beberapa menit)"
  rig build
else
  echo "==> Melewati 'rig build' (jalankan manual saat siap membangun ulang plugin)."
fi

office_status=0
if [ "$INSTALL_OFFICE" = "1" ] && [ "$office_ready" -eq 0 ]; then
  echo "==> Menyiapkan dependensi runtime skill dokumen"
  if [ "${#OFFICE_ARGS[@]}" -gt 0 ]; then
    "$REPO/setup-office.sh" "${OFFICE_ARGS[@]}" || office_status=$?
  else
    "$REPO/setup-office.sh" || office_status=$?
  fi
elif [ "$office_checked" -eq 0 ]; then
  if ! "$REPO/setup-office.sh" --check >/dev/null 2>&1; then
    echo "Catatan: dependensi runtime skill dokumen (pdf/xlsx/docx/pptx) belum lengkap. Jalankan: $REPO/setup-office.sh (atau cek: $REPO/setup-office.sh --check)" >&2
  fi
elif [ "$office_ready" -eq 0 ]; then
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
