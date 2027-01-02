#!/usr/bin/env bash
# Pasang rig beserta konfigurasi di repo ini ke RIG_HOME (default ~/.rig) di komputer ini.
# Aman dijalankan ulang untuk memperbarui konfigurasi setelah `git pull`.
# Otomatis masuk mode interaktif di terminal (kecuali -y/--yes). Secara default tidak menurunkan versi rig yang lebih baru; set RIG_VERSION=x.y.z untuk mem-pin versi.
set -euo pipefail

ORIG_ARGS=("$@")
INTERACTIVE_MODE="auto"
INSTALL_DEPS=0
UPDATE_MODE=0
INSTALL_OFFICE="${INSTALL_OFFICE:-0}"
OFFICE_FLAG_SET=0
if [ "${INSTALL_OFFICE:-0}" = "1" ]; then
  OFFICE_FLAG_SET=1
fi
SKIP_APT_FLAG_SET=0
UPGRADE_OFFICE=0
RUN_BUILD=1
BUILD_FLAG_SET=0
OVERWRITE_CONFIG=1
OFFICE_ARGS=()

usage() {
  cat <<'EOF'
Cara pakai: install.sh [opsi]

  -i, --interactive  Paksa mode interaktif (tanya pilihan dan tampilkan ringkasan sebelum mengubah apa pun).
  -y, --yes          Paksa mode non-interaktif (pakai default/flag/env tanpa prompt).
  --install-deps     Pasang otomatis dependensi wajib/opsional yang belum terpasang (rustup + paket sistem).
  --update           Perbarui repo rig-config (git pull --ff-only), rig bila lebih lama, dan paket skill dokumen (--upgrade bila dijalankan).
  --with-office      Ikut jalankan setup-office.sh untuk dependensi runtime skill dokumen (pdf/xlsx/docx/pptx).
  --skip-apt         Lewati paket sistem (apt-get/pacman) saat menjalankan setup-office.sh (hanya berlaku dengan --with-office).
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
    --install-deps)
      INSTALL_DEPS=1
      ;;
    --update)
      UPDATE_MODE=1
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

DEFAULT_RIG_VERSION="0.48.0"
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

in_list() {
  local needle="$1" item
  shift
  for item in "$@"; do
    [ "$item" = "$needle" ] && return 0
  done
  return 1
}

detect_pkg_mgr() {
  if command -v apt-get >/dev/null && command -v dpkg-query >/dev/null; then
    printf 'apt'
  elif command -v pacman >/dev/null; then
    printf 'pacman'
  elif command -v dnf >/dev/null; then
    printf 'dnf'
  elif command -v brew >/dev/null; then
    printf 'brew'
  else
    printf 'none'
  fi
}

# Pemetaan tool ke nama paket per package manager (bisa lebih dari satu kata, dipisah spasi).
pkg_for() {
  local tool="$1"
  case "$PKG_MGR:$tool" in
    apt:rsync|pacman:rsync|dnf:rsync|brew:rsync) printf 'rsync' ;;
    apt:git|pacman:git|dnf:git|brew:git) printf 'git' ;;
    apt:curl|pacman:curl|dnf:curl|brew:curl) printf 'curl' ;;
    apt:npx|pacman:npx|dnf:npx) printf 'nodejs npm' ;;
    brew:npx) printf 'node' ;;
    apt:python3) printf 'python3 python3-venv' ;;
    pacman:python3) printf 'python' ;;
    dnf:python3|brew:python3) printf 'python3' ;;
    apt:sway|pacman:sway|dnf:sway) printf 'sway' ;;
    apt:alsa) printf 'pkg-config libasound2-dev' ;;
    pacman:alsa) printf 'pkgconf alsa-lib' ;;
    dnf:alsa) printf 'pkgconfig alsa-lib-devel' ;;
    *) printf '' ;;
  esac
}

add_req_dep() {
  local tool="$1" label="$2" pkgs p
  REQ_LABELS+=("$label")
  pkgs="$(pkg_for "$tool")"
  for p in $pkgs; do
    in_list "$p" ${REQ_PKGS[@]+"${REQ_PKGS[@]}"} || REQ_PKGS+=("$p")
  done
}

add_opt_dep() {
  local tool="$1" label="$2" pkgs p
  OPT_LABELS+=("$label")
  pkgs="$(pkg_for "$tool")"
  for p in $pkgs; do
    in_list "$p" ${OPT_PKGS[@]+"${OPT_PKGS[@]}"} || OPT_PKGS+=("$p")
  done
}

# Kembalikan perintah manual atau jalankan instalasi paket sistem dengan sudo bila perlu.
install_sys_pkgs() {
  local fatal="$1"
  shift
  [ "$#" -gt 0 ] || return 0

  local manual_cmd="" use_sudo=0
  case "$PKG_MGR" in
    apt) manual_cmd="sudo apt-get update && sudo apt-get install -y --no-install-recommends $*" ; use_sudo=1 ;;
    pacman) manual_cmd="sudo pacman -S --needed $*" ; use_sudo=1 ;;
    dnf) manual_cmd="sudo dnf install -y $*" ; use_sudo=1 ;;
    brew) manual_cmd="brew install $*" ; use_sudo=0 ;;
    *)
      echo "Peringatan: package manager tidak dikenali; pasang manual: $*" >&2
      return 1
      ;;
  esac

  local prefix=()
  if [ "$use_sudo" -eq 1 ] && [ "$(id -u)" -ne 0 ]; then
    if command -v sudo >/dev/null && { [ -t 0 ] || sudo -n true >/dev/null 2>&1; }; then
      prefix=(sudo)
    else
      echo "Peringatan: tidak bisa menjalankan sudo otomatis; jalankan manual: $manual_cmd" >&2
      return 1
    fi
  fi

  echo "==> Memasang paket sistem ($PKG_MGR): $*"
  local rc=0
  case "$PKG_MGR" in
    apt)
      ${prefix[@]+"${prefix[@]}"} apt-get update && ${prefix[@]+"${prefix[@]}"} apt-get install -y --no-install-recommends "$@" || rc=$?
      ;;
    pacman)
      # Tanpa -Sy untuk menghindari partial upgrade di Arch Linux.
      ${prefix[@]+"${prefix[@]}"} pacman -S --needed --noconfirm "$@" || rc=$?
      ;;
    dnf)
      ${prefix[@]+"${prefix[@]}"} dnf install -y "$@" || rc=$?
      ;;
    brew)
      brew install "$@" || rc=$?
      ;;
  esac

  if [ "$rc" -ne 0 ]; then
    if [ "$fatal" -eq 1 ]; then
      echo "Gagal memasang paket wajib ($*). Coba manual: $manual_cmd" >&2
    else
      echo "Peringatan: gagal memasang paket opsional ($*). Coba manual: $manual_cmd" >&2
    fi
    return "$rc"
  fi
  return 0
}

maybe_update_repo() {
  [ "${RIG_INSTALL_AFTER_PULL:-0}" != "1" ] || return 0
  command -v git >/dev/null || return 0
  git -C "$REPO" rev-parse --is-inside-work-tree >/dev/null 2>&1 || return 0
  git -C "$REPO" rev-parse --abbrev-ref --symbolic-full-name '@{u}' >/dev/null 2>&1 || return 0

  if [ -n "$(git -C "$REPO" status --porcelain 2>/dev/null)" ]; then
    if [ "$INTERACTIVE" -eq 1 ] || [ "$UPDATE_MODE" -eq 1 ]; then
      echo "Catatan: working tree $REPO memiliki perubahan lokal; pembaruan repo (git pull) dilewati." >&2
    fi
    return 0
  fi

  local do_pull=0
  if [ "$INTERACTIVE" -eq 1 ]; then
    local def="N"
    [ "$UPDATE_MODE" -eq 1 ] && def="Y"
    if prompt_yes_no "Perbarui repositori rig-config sekarang (git pull --ff-only, sebelum ringkasan)?" "$def"; then
      do_pull=1
    fi
  elif [ "$UPDATE_MODE" -eq 1 ]; then
    do_pull=1
  fi

  [ "$do_pull" -eq 1 ] || return 0

  local head_before head_after
  head_before="$(git -C "$REPO" rev-parse HEAD)"
  echo "==> Memperbarui repositori rig-config (git pull --ff-only)"
  git -C "$REPO" pull --ff-only
  head_after="$(git -C "$REPO" rev-parse HEAD)"
  if [ "$head_before" != "$head_after" ]; then
    echo "==> Repositori diperbarui; memuat ulang install.sh..."
    exec env RIG_INSTALL_AFTER_PULL=1 "$REPO/install.sh" ${ORIG_ARGS[@]+"${ORIG_ARGS[@]}"}
  fi
  echo "OK: repositori rig-config sudah terbaru."
}

maybe_update_repo

CARGO_PATH_NOTE=0
if [ -x "$HOME/.cargo/bin/cargo" ] && ! command -v cargo >/dev/null; then
  export PATH="$HOME/.cargo/bin:$PATH"
  CARGO_PATH_NOTE=1
fi

PKG_MGR="$(detect_pkg_mgr)"
MISSING_RUST=0
REQ_LABELS=()
REQ_PKGS=()
OPT_LABELS=()
OPT_PKGS=()
DO_INSTALL_REQ_DEPS=0
DO_INSTALL_OPT_DEPS=0

if ! command -v cargo >/dev/null; then
  MISSING_RUST=1
  REQ_LABELS+=("cargo/Rust (via rustup)")
  if ! command -v curl >/dev/null; then
    add_req_dep curl "curl (untuk memasang rustup)"
  fi
fi
command -v rsync >/dev/null || add_req_dep rsync "rsync (menyalin skills/plugins/docs)"
command -v git >/dev/null || add_req_dep git "git (repo & dependensi plugin git)"

command -v npx >/dev/null || add_opt_dep npx "npx/Node.js (MCP codegraph & skill dokumen)"
command -v python3 >/dev/null || add_opt_dep python3 "python3 (MCP antislop-contrast & skill dokumen)"
if [ "$(uname -s)" = "Linux" ]; then
  if grep -q '"rig_computer_use::VirtualDesktopPlugin"' "$SRC/settings.toml" && ! plugin_disabled "rig_computer_use::VirtualDesktopPlugin"; then
    command -v sway >/dev/null || add_opt_dep sway "sway (plugin rig_computer_use::VirtualDesktopPlugin)"
  fi
  if grep -q '"rig_voice::VoicePlugin"' "$SRC/settings.toml" && ! plugin_disabled "rig_voice::VoicePlugin"; then
    if ! command -v pkg-config >/dev/null || ! pkg-config --exists alsa 2>/dev/null; then
      add_opt_dep alsa "pkg-config + header ALSA (build rig-voice)"
    fi
  fi
fi

if grep -q 'antigravity[[:space:]]*=[[:space:]]*"agy-bridge"' "$SRC/settings.toml" && ! command -v agy >/dev/null; then
  echo "Catatan: CLI 'agy' tidak ditemukan di PATH; [bridge] antigravity (agy-bridge) membutuhkan 'agy' yang dipasang terpisah." >&2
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

  if [ "${#REQ_LABELS[@]}" -gt 0 ]; then
    echo "Dependensi wajib yang belum terpasang:"
    for lbl in "${REQ_LABELS[@]}"; do
      echo "  - $lbl"
    done
    can_auto_req=1
    if [ "${#REQ_PKGS[@]}" -gt 0 ] && [ "$PKG_MGR" = "none" ]; then
      can_auto_req=0
    fi
    if [ "$can_auto_req" -eq 1 ]; then
      if prompt_yes_no "Pasang dependensi wajib yang hilang sekarang?" "Y"; then
        DO_INSTALL_REQ_DEPS=1
      else
        echo "Dibatalkan: dependensi wajib belum terpenuhi. Tidak ada berkas yang diubah." >&2
        exit 1
      fi
    else
      echo "Package manager otomatis tidak terdeteksi. Pasang dependensi wajib di atas secara manual lalu jalankan ulang." >&2
      exit 1
    fi
  fi

  if [ "${#OPT_LABELS[@]}" -gt 0 ]; then
    echo "Dependensi opsional yang belum terpasang:"
    for lbl in "${OPT_LABELS[@]}"; do
      echo "  - $lbl"
    done
    if [ "${#OPT_PKGS[@]}" -gt 0 ] && [ "$PKG_MGR" != "none" ]; then
      def_opt="N"
      [ "$INSTALL_DEPS" -eq 1 ] && def_opt="Y"
      if prompt_yes_no "Pasang paket opsional (${OPT_PKGS[*]}) via $PKG_MGR?" "$def_opt"; then
        DO_INSTALL_OPT_DEPS=1
      fi
    else
      echo "Peringatan: package manager tidak dikenali atau paket tidak tersedia otomatis; lewati." >&2
    fi
  fi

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
    elif [ "$current" = "$DEFAULT_RIG_VERSION" ]; then
      if prompt_yes_no "rig $current sudah versi default. Pasang ulang atau ganti versi?" "N"; then
        TARGET_VERSION="$(prompt_semver "Versi rig yang akan dipasang" "$DEFAULT_RIG_VERSION")"
        if [ "$TARGET_VERSION" = "$current" ]; then
          rig_action="reinstall"
        else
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
    if [ "$UPDATE_MODE" -eq 1 ]; then
      INSTALL_OFFICE=1
      UPGRADE_OFFICE=1
      in_list "--upgrade" ${OFFICE_ARGS[@]+"${OFFICE_ARGS[@]}"} || OFFICE_ARGS+=(--upgrade)
    elif [ "$OFFICE_FLAG_SET" -eq 0 ]; then
      if prompt_yes_no "Dependensi skill dokumen sudah lengkap. Perbarui paket Python & Node (--upgrade)?" "N"; then
        INSTALL_OFFICE=1
        UPGRADE_OFFICE=1
        OFFICE_ARGS+=(--upgrade)
      fi
    fi
  else
    office_ready=0
    if [ "$OFFICE_FLAG_SET" -eq 0 ]; then
      echo "Catatan: dependensi runtime skill dokumen (pdf/xlsx/docx/pptx) belum lengkap."
      if prompt_yes_no "Pasang lewat setup-office.sh (membuat ~/.local/bin/python dan ~/.node_modules)?" "N"; then
        INSTALL_OFFICE=1
      fi
    fi
    if [ "$INSTALL_OFFICE" = "1" ] && [ "$UPDATE_MODE" -eq 1 ]; then
      UPGRADE_OFFICE=1
      in_list "--upgrade" ${OFFICE_ARGS[@]+"${OFFICE_ARGS[@]}"} || OFFICE_ARGS+=(--upgrade)
    fi
    if [ "$INSTALL_OFFICE" = "1" ] && [ "$SKIP_APT_FLAG_SET" -eq 0 ] && grep -Eq 'paket (apt|pacman) belum terpasang:' <<< "$office_check_out"; then
      if ! prompt_yes_no "Pasang paket sistem untuk skill dokumen (butuh sudo)?" "Y"; then
        OFFICE_ARGS+=(--skip-apt)
      fi
    fi
  fi

  if [ "$BUILD_FLAG_SET" -eq 0 ]; then
    if ! prompt_yes_no "Jalankan 'rig build' setelah menyalin konfigurasi?" "Y"; then
      RUN_BUILD=0
    fi
  fi

  req_parts=()
  [ "$MISSING_RUST" -eq 1 ] && req_parts+=("rustup/cargo")
  [ "${#REQ_PKGS[@]}" -gt 0 ] && req_parts+=("${REQ_PKGS[*]} via $PKG_MGR")
  if [ "${#req_parts[@]}" -eq 0 ]; then
    req_summary="lengkap"
  else
    req_summary="pasang ${req_parts[*]}"
  fi

  if [ "${#OPT_PKGS[@]}" -eq 0 ] && [ "${#OPT_LABELS[@]}" -eq 0 ]; then
    opt_summary="lengkap"
  elif [ "$DO_INSTALL_OPT_DEPS" -eq 1 ]; then
    opt_summary="pasang ${OPT_PKGS[*]} via $PKG_MGR"
  else
    opt_summary="dilewati (${OPT_LABELS[*]})"
  fi

  case "$rig_action" in
    install) rig_summary="pasang $TARGET_VERSION (belum ada)" ;;
    upgrade) rig_summary="perbarui $current -> $TARGET_VERSION" ;;
    reinstall) rig_summary="pasang ulang $TARGET_VERSION" ;;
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

  if [ "$office_ready" -eq 1 ] && [ "$UPGRADE_OFFICE" -eq 1 ]; then
    office_summary="perbarui paket Python & Node (setup-office.sh ${OFFICE_ARGS[*]})"
  elif [ "$office_ready" -eq 1 ]; then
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
  Dependensi wajib  : $req_summary
  Dependensi ops.   : $opt_summary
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
else
  if [ "$INSTALL_DEPS" -eq 1 ]; then
    DO_INSTALL_REQ_DEPS=1
    [ "$PKG_MGR" != "none" ] && DO_INSTALL_OPT_DEPS=1
  else
    if [ "${#REQ_LABELS[@]}" -gt 0 ]; then
      echo "Dependensi wajib belum terpasang:" >&2
      for lbl in "${REQ_LABELS[@]}"; do
        echo "  - $lbl" >&2
      done
      echo "Pasang manual atau jalankan ulang dengan --install-deps (atau mode interaktif)." >&2
      exit 1
    fi
    for lbl in ${OPT_LABELS[@]+"${OPT_LABELS[@]}"}; do
      echo "Peringatan: $lbl belum ada." >&2
    done
  fi
  if [ "$UPDATE_MODE" -eq 1 ] && [ "$INSTALL_OFFICE" = "1" ]; then
    UPGRADE_OFFICE=1
    in_list "--upgrade" ${OFFICE_ARGS[@]+"${OFFICE_ARGS[@]}"} || OFFICE_ARGS+=(--upgrade)
  fi
fi

if [ "$DO_INSTALL_REQ_DEPS" -eq 1 ] && [ "${#REQ_PKGS[@]}" -gt 0 ]; then
  install_sys_pkgs 1 "${REQ_PKGS[@]}"
fi
if [ "$DO_INSTALL_OPT_DEPS" -eq 1 ] && [ "${#OPT_PKGS[@]}" -gt 0 ]; then
  install_sys_pkgs 0 "${OPT_PKGS[@]}" || true
fi
if [ "$DO_INSTALL_REQ_DEPS" -eq 1 ] && [ "$MISSING_RUST" -eq 1 ]; then
  if ! command -v curl >/dev/null; then
    echo "Butuh 'curl' untuk memasang Rust lewat rustup." >&2
    exit 1
  fi
  echo "==> Memasang Rust (cargo) lewat rustup"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  export PATH="$HOME/.cargo/bin:$PATH"
  CARGO_PATH_NOTE=1
fi

need() { command -v "$1" >/dev/null || { echo "Butuh '$1': $2" >&2; exit 1; }; }
need cargo "pasang Rust lewat https://rustup.rs"
need rsync "pasang paket rsync (mis. sudo apt install rsync)"
need git "pasang git (diperlukan untuk repo ini dan dependensi plugin git bila diaktifkan seperti rig-voice)"

case "$rig_action" in
  pinned)
    echo "==> Memasang rig $TARGET_VERSION (pin; sekarang: ${current:-belum ada})"
    install_rig
    ;;
  reinstall)
    echo "==> Memasang ulang rig $TARGET_VERSION"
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
if [ "$INSTALL_OFFICE" = "1" ] && { [ "$office_ready" -eq 0 ] || [ "$UPGRADE_OFFICE" -eq 1 ]; }; then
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

if [ "$CARGO_PATH_NOTE" -eq 1 ]; then
  echo "Catatan: pastikan $HOME/.cargo/bin ada di PATH profil shell Anda agar 'cargo' dan 'rig' dapat dipanggil langsung." >&2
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
