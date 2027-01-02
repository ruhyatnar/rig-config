#!/usr/bin/env bash
# Pasang rig beserta konfigurasi di repo ini ke RIG_HOME (default ~/.rig) di komputer ini.
# Aman dijalankan ulang untuk memperbarui konfigurasi setelah `git pull`.
# Otomatis masuk mode interaktif di terminal (kecuali -y/--yes). Secara default tidak menurunkan versi rig yang lebih baru; set RIG_VERSION=x.y.z untuk mem-pin versi.
set -euo pipefail

ORIG_ARGS=("$@")
INTERACTIVE_MODE="auto"
PROFILE_MODE="auto"
INSTALL_DEPS=0
UPDATE_MODE=0
INSTALL_OFFICE="${INSTALL_OFFICE:-0}"
OFFICE_FLAG_SET=0
if [ "${INSTALL_OFFICE:-0}" = "1" ]; then
  OFFICE_FLAG_SET=1
fi
SKIP_APT_FLAG_SET=0
UPGRADE_OFFICE=0
INSTALL_EXTRAS=0
INSTALL_ARCHIFY=1
ARCHIFY_FLAG_SET=0
UPDATE_ARCHIFY=0
ARCHIFY_REPO_URL="https://github.com/tt-a1i/archify.git"
RUN_BUILD=1
BUILD_FLAG_SET=0
OVERWRITE_CONFIG=1
OFFICE_ARGS=()

usage() {
  cat <<'EOF'
Cara pakai: install.sh [opsi]

  -i, --interactive  Paksa mode interaktif (tanya pilihan dan tampilkan ringkasan sebelum mengubah apa pun).
  -y, --yes          Paksa mode non-interaktif (pakai default/flag/env tanpa prompt).
  --profile <mode>   Profil sistem: auto (deteksi otomatis), headless, atau desktop.
  --install-deps     Pasang otomatis dependensi wajib/opsional yang belum terpasang (rustup + paket sistem).
  --update           Perbarui repo rig-config (git pull --ff-only), rig bila lebih lama, dan paket skill dokumen (--upgrade bila dijalankan).
  --with-office      Ikut jalankan setup-office.sh untuk dependensi runtime skill dokumen (pdf/xlsx/docx/pptx).
  --with-extras      Sama seperti --with-office --extras (Playwright Chromium, pandas, markitdown, numpy/scipy, anthropic/mcp, react-icons/sharp, @playwright/cli, qpdf/tesseract/ffmpeg).
  --skip-apt         Lewati paket sistem (apt-get/pacman/dnf) saat menjalankan setup-office.sh (hanya berlaku dengan --with-office/--with-extras).
  --skip-archify     Lewati pemasangan/pembaruan Archify (skill + MCP diagram interaktif di $RIG_HOME/archify).
  --no-build         Lewati langkah 'rig build'.
  -h, --help         Tampilkan bantuan ini.

Variabel lingkungan: RIG_HOME (default ~/.rig), RIG_VERSION, INSTALL_OFFICE=1.
EOF
}

validate_profile_mode() {
  case "$1" in
    auto|headless|desktop) ;;
    *)
      echo "Nilai --profile tidak valid: '$1' (gunakan: auto, headless, atau desktop)." >&2
      exit 2
      ;;
  esac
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
    --profile)
      [ "$#" -ge 2 ] || { echo "Opsi --profile membutuhkan nilai (auto, headless, atau desktop)." >&2; exit 2; }
      shift
      validate_profile_mode "$1"
      PROFILE_MODE="$1"
      ;;
    --profile=*)
      val="${1#--profile=}"
      validate_profile_mode "$val"
      PROFILE_MODE="$val"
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
    --with-extras)
      INSTALL_OFFICE=1
      OFFICE_FLAG_SET=1
      INSTALL_EXTRAS=1
      OFFICE_ARGS+=(--extras)
      ;;
    --skip-apt)
      OFFICE_ARGS+=(--skip-apt)
      SKIP_APT_FLAG_SET=1
      ;;
    --skip-archify)
      INSTALL_ARCHIFY=0
      ARCHIFY_FLAG_SET=1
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
  echo "--skip-apt hanya berlaku bersama --with-office, --with-extras, atau INSTALL_OFFICE=1." >&2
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

prompt_profile() {
  local default="$1" ans
  while true; do
    ans="$(prompt_line "Profil sistem [desktop/headless] [$default]: " "$default")"
    case "$ans" in
      desktop|DESKTOP|Desktop|d|D)
        printf 'desktop'
        return
        ;;
      headless|HEADLESS|Headless|h|H)
        printf 'headless'
        return
        ;;
      *)
        echo "Jawab 'desktop' atau 'headless'." >&2
        ;;
    esac
  done
}

install_rig() {
  if [ -n "$current" ]; then
    cargo install --force rig --version "$TARGET_VERSION"
  else
    cargo install rig --version "$TARGET_VERSION"
  fi
}

toml_plugin_in_list() {
  local file="$1" key="$2" target="$3"
  [ -f "$file" ] || return 1
  awk -v key="$key" -v target="\"$target\"" '
    /^\[plugins\][[:space:]]*($|#)/ { in_plugins = 1; next }
    /^\[/ { in_plugins = 0; in_arr = 0; next }
    !in_plugins { next }
    {
      line = $0
      sub(/#.*/, "", line)
      if (!in_arr && line ~ ("^[[:space:]]*" key "[[:space:]]*=")) in_arr = 1
      if (in_arr) {
        if (index(line, target) > 0) { found = 1; exit 0 }
        if (line ~ /\]/) in_arr = 0
      }
    }
    END { exit (found ? 0 : 1) }
  ' "$file"
}

plugin_branch_parts() {
  local p="$1" krate area rest
  krate="${p%%::*}"
  krate="${krate//_/-}"
  rest="${p#*::}"
  if [ "$rest" != "$p" ] && [[ "$rest" == *::* ]]; then
    area="${rest%%::*}"
    printf '%s\n%s/%s\n' "$krate" "$krate" "$area"
  else
    printf '%s\n' "$krate"
  fi
}

toml_plugin_in_off() {
  local file="$1" target="$2" branch
  while IFS= read -r branch; do
    [ -n "$branch" ] || continue
    if toml_plugin_in_list "$file" off "$branch"; then
      return 0
    fi
  done < <(plugin_branch_parts "$target")
  return 1
}

toml_extra_plugin_defined() {
  local file="$1" target="$2"
  [ -f "$file" ] || return 1
  awk -v target="\"$target\"" '
    /^\[\[plugins\.extra\]\][[:space:]]*($|#)/ { in_extra = 1; next }
    /^\[/ { in_extra = 0; next }
    in_extra {
      line = $0
      sub(/#.*/, "", line)
      if (line ~ /^[[:space:]]*plugin[[:space:]]*=/ && index(line, target) > 0) {
        found = 1; exit 0
      }
    }
    END { exit (found ? 0 : 1) }
  ' "$file"
}

plugin_disabled() {
  toml_plugin_in_list "$1" disable "$2" || toml_plugin_in_off "$1" "$2"
}

plugin_enabled() {
  if plugin_disabled "$1" "$2"; then
    return 1
  fi
  toml_plugin_in_list "$1" enable "$2" || toml_extra_plugin_defined "$1" "$2"
}

# Ubah array [plugins].enable (tambah/hapus) dan [plugins].disable (hapus yang diaktifkan, tambah yang dinonaktifkan eksplisit).
# Mendukung array satu baris maupun multi-baris sambil mempertahankan bagian/komentar lain.
update_plugins_toml() {
  local src_file="$1" dst_file="$2" add_csv="$3" rm_csv="$4" disable_csv="${5:-}"
  awk -v add_csv="$add_csv" -v rm_csv="$rm_csv" -v disable_csv="$disable_csv" '
    function format_arr(arr, n,    i, s) {
      s = "["
      for (i = 1; i <= n; i++) {
        if (i > 1) s = s ", "
        s = s "\"" arr[i] "\""
      }
      return s "]"
    }
    function extract_items(text, out,    n, pos, rest, item) {
      n = 0
      rest = text
      while (match(rest, /"[^"]*"/)) {
        item = substr(rest, RSTART + 1, RLENGTH - 2)
        out[++n] = item
        rest = substr(rest, RSTART + RLENGTH)
      }
      return n
    }
    function emit_enable(buf,    n_cur, cur, n_out, out, i, seen) {
      delete seen
      n_cur = extract_items(buf, cur)
      n_out = 0
      for (i = 1; i <= n_cur; i++) {
        if (!(cur[i] in rm_map) && !(cur[i] in dis_map) && !(cur[i] in seen)) {
          out[++n_out] = cur[i]
          seen[cur[i]] = 1
        }
      }
      for (i = 1; i <= n_add; i++) {
        if (!(add_list[i] in seen)) {
          out[++n_out] = add_list[i]
          seen[add_list[i]] = 1
        }
      }
      print "enable = " format_arr(out, n_out)
    }
    function emit_disable(buf,    n_cur, cur, n_out, out, i, seen) {
      delete seen
      n_cur = extract_items(buf, cur)
      n_out = 0
      for (i = 1; i <= n_cur; i++) {
        if (!(cur[i] in add_map) && !(cur[i] in seen)) {
          out[++n_out] = cur[i]
          seen[cur[i]] = 1
        }
      }
      for (i = 1; i <= n_dis; i++) {
        if (!(dis_list[i] in seen)) {
          out[++n_out] = dis_list[i]
          seen[dis_list[i]] = 1
        }
      }
      print "disable = " format_arr(out, n_out)
    }
    BEGIN {
      n_add = 0
      if (add_csv != "") {
        tmp_n = split(add_csv, tmp, ",")
        for (i = 1; i <= tmp_n; i++) {
          if (tmp[i] != "" && !(tmp[i] in add_map)) {
            add_list[++n_add] = tmp[i]
            add_map[tmp[i]] = 1
          }
        }
      }
      if (rm_csv != "") {
        tmp_n = split(rm_csv, tmp, ",")
        for (i = 1; i <= tmp_n; i++) {
          if (tmp[i] != "") rm_map[tmp[i]] = 1
        }
      }
      n_dis = 0
      if (disable_csv != "") {
        tmp_n = split(disable_csv, tmp, ",")
        for (i = 1; i <= tmp_n; i++) {
          if (tmp[i] != "" && !(tmp[i] in dis_map)) {
            dis_list[++n_dis] = tmp[i]
            dis_map[tmp[i]] = 1
          }
        }
      }
    }
    {
      if (in_arr != "") {
        clean = $0
        sub(/#.*/, "", clean)
        arr_buf = arr_buf " " clean
        if (clean ~ /\]/) {
          if (in_arr == "enable") {
            emit_enable(arr_buf)
            saw_enable = 1
          } else {
            emit_disable(arr_buf)
            saw_disable = 1
          }
          in_arr = ""
          arr_buf = ""
        }
        next
      }
      if ($0 ~ /^\[plugins\][[:space:]]*($|#)/) {
        in_plugins = 1
        saw_plugins = 1
        print
        next
      }
      if ($0 ~ /^\[/) {
        if (in_plugins && !saw_enable && n_add > 0) {
          emit_enable("")
          saw_enable = 1
        }
        if (in_plugins && !saw_disable && n_dis > 0) {
          emit_disable("")
          saw_disable = 1
        }
        in_plugins = 0
        print
        next
      }
      if (in_plugins) {
        clean = $0
        sub(/#.*/, "", clean)
        if (clean ~ /^[[:space:]]*enable[[:space:]]*=/) {
          sub(/^[[:space:]]*enable[[:space:]]*=/, "", clean)
          if (clean ~ /\]/) {
            emit_enable(clean)
            saw_enable = 1
          } else {
            in_arr = "enable"
            arr_buf = clean
          }
          next
        }
        if (clean ~ /^[[:space:]]*disable[[:space:]]*=/) {
          sub(/^[[:space:]]*disable[[:space:]]*=/, "", clean)
          if (clean ~ /\]/) {
            emit_disable(clean)
            saw_disable = 1
          } else {
            in_arr = "disable"
            arr_buf = clean
          }
          next
        }
      }
      print
    }
    END {
      if (in_plugins && !saw_enable && n_add > 0) {
        emit_enable("")
      }
      if (in_plugins && !saw_disable && n_dis > 0) {
        emit_disable("")
      } else if (!saw_plugins && (n_add > 0 || n_dis > 0)) {
        print ""
        print "[plugins]"
        if (n_add > 0) emit_enable("")
        if (n_dis > 0) emit_disable("")
      }
    }
  ' "$src_file" > "$dst_file"
}

in_list() {
  local needle="$1" item
  shift
  for item in "$@"; do
    [ "$item" = "$needle" ] && return 0
  done
  return 1
}

join_csv() {
  local out="" item
  for item in "$@"; do
    [ -n "$item" ] || continue
    if [ -n "$out" ]; then
      out="$out,$item"
    else
      out="$item"
    fi
  done
  printf '%s' "$out"
}

has_pkg_config_lib() {
  command -v pkg-config >/dev/null && pkg-config --exists "$1" 2>/dev/null
}

detect_system_profile() {
  local os_name uid sock details=()
  os_name="$(uname -s)"
  DETECTED_PROFILE="headless"
  DETECTED_DISPLAY_BACKEND="none"
  DETECTED_PROFILE_REASON=""

  if [ "$os_name" = "Darwin" ]; then
    DETECTED_PROFILE="desktop"
    DETECTED_DISPLAY_BACKEND="macos"
    DETECTED_PROFILE_REASON="macOS"
    return
  fi

  if [ "${XDG_SESSION_TYPE:-}" = "wayland" ] || [ -n "${WAYLAND_DISPLAY:-}" ]; then
    DETECTED_PROFILE="desktop"
    DETECTED_DISPLAY_BACKEND="wayland"
    details+=("wayland")
    [ -n "${XDG_CURRENT_DESKTOP:-}" ] && details+=("${XDG_CURRENT_DESKTOP}")
    [ -n "${WAYLAND_DISPLAY:-}" ] && details+=("WAYLAND_DISPLAY=${WAYLAND_DISPLAY}")
  elif [ "${XDG_SESSION_TYPE:-}" = "x11" ] || [ -n "${DISPLAY:-}" ]; then
    DETECTED_PROFILE="desktop"
    DETECTED_DISPLAY_BACKEND="x11"
    details+=("x11")
    [ -n "${XDG_CURRENT_DESKTOP:-}" ] && details+=("${XDG_CURRENT_DESKTOP}")
    [ -n "${DISPLAY:-}" ] && details+=("DISPLAY=${DISPLAY}")
  elif [ -n "${XDG_CURRENT_DESKTOP:-}" ] || [ -n "${DESKTOP_SESSION:-}" ]; then
    DETECTED_PROFILE="desktop"
    DETECTED_DISPLAY_BACKEND="unknown"
    [ -n "${XDG_CURRENT_DESKTOP:-}" ] && details+=("${XDG_CURRENT_DESKTOP}")
    [ -n "${DESKTOP_SESSION:-}" ] && details+=("${DESKTOP_SESSION}")
  fi

  if [ "$DETECTED_PROFILE" = "headless" ]; then
    uid="$(id -u)"
    for sock in "/run/user/$uid"/wayland-[0-9]*; do
      if [ -S "$sock" ]; then
        DETECTED_PROFILE="desktop"
        DETECTED_DISPLAY_BACKEND="wayland"
        details+=("socket Wayland aktif: $sock")
        break
      fi
    done
  fi

  if [ "$DETECTED_PROFILE" = "headless" ]; then
    for sock in /tmp/.X11-unix/X[0-9]*; do
      if [ -S "$sock" ]; then
        DETECTED_PROFILE="desktop"
        DETECTED_DISPLAY_BACKEND="x11"
        details+=("socket X11 aktif: $sock")
        break
      fi
    done
  fi

  if [ "$DETECTED_PROFILE" = "headless" ] && command -v systemctl >/dev/null 2>&1; then
    if systemctl is-active --quiet display-manager.service 2>/dev/null; then
      DETECTED_PROFILE="desktop"
      DETECTED_DISPLAY_BACKEND="unknown"
      details+=("display-manager.service aktif")
    fi
  fi

  if [ "$DETECTED_PROFILE" = "desktop" ]; then
    local joined="" part
    for part in "${details[@]}"; do
      if [ -n "$joined" ]; then
        joined="$joined; $part"
      else
        joined="$part"
      fi
    done
    DETECTED_PROFILE_REASON="$joined"
  else
    DETECTED_PROFILE_REASON="tidak ada sesi grafis (DISPLAY/WAYLAND_DISPLAY/XDG_SESSION_TYPE kosong)"
  fi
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
    apt:cc) printf 'build-essential' ;;
    pacman:cc) printf 'base-devel' ;;
    dnf:cc) printf 'gcc' ;;
    apt:npx|pacman:npx|dnf:npx) printf 'nodejs npm' ;;
    brew:npx) printf 'node' ;;
    apt:python3) printf 'python3 python3-venv' ;;
    pacman:python3) printf 'python' ;;
    dnf:python3|brew:python3) printf 'python3' ;;
    apt:sway|pacman:sway|dnf:sway) printf 'sway' ;;
    apt:dbus-run-session|pacman:dbus-run-session) printf 'dbus' ;;
    dnf:dbus-run-session) printf 'dbus-daemon' ;;
    apt:util-linux|pacman:util-linux|dnf:util-linux) printf 'util-linux' ;;
    apt:wayland) printf 'pkg-config libwayland-dev' ;;
    pacman:wayland) printf 'pkgconf wayland' ;;
    dnf:wayland) printf 'pkgconfig wayland-devel' ;;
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
detect_system_profile
if [ "$PROFILE_MODE" != "auto" ]; then
  SYSTEM_PROFILE="$PROFILE_MODE"
else
  SYSTEM_PROFILE="$DETECTED_PROFILE"
fi

DESKTOP_PLUGINS=(
  "rig_tui::WindowPlugin"
  "rig_computer_use::VirtualDesktopPlugin"
  "rig_computer_use::ComputerPlugin"
  "rig_computer_use::FoxPlugin"
)
if [ "$(uname -s)" = "Darwin" ]; then
  PLATFORM_DESKTOP_PLUGINS=(
    "rig_tui::WindowPlugin"
    "rig_computer_use::ComputerPlugin"
    "rig_computer_use::FoxPlugin"
  )
else
  PLATFORM_DESKTOP_PLUGINS=("${DESKTOP_PLUGINS[@]}")
fi
INSPECT_PLUGIN="rig_plugins::inspect::InspectPlugin"
VOICE_PLUGIN="rig_voice::VoicePlugin"
ADD_PLUGINS=()
REMOVE_PLUGINS=()
DISABLE_PLUGINS=()
WILL_WRITE_SETTINGS=1
DESKTOP_PLUGIN_ACTION="pertahankan"
BUILD_DEP_MISSING=0

MISSING_RUST=0
REQ_LABELS=()
REQ_PKGS=()
OPT_LABELS=()
OPT_PKGS=()
DO_INSTALL_REQ_DEPS=0
DO_INSTALL_OPT_DEPS=0

effective_plugin_enabled() {
  local p="$1"
  if in_list "$p" ${REMOVE_PLUGINS[@]+"${REMOVE_PLUGINS[@]}"} || in_list "$p" ${DISABLE_PLUGINS[@]+"${DISABLE_PLUGINS[@]}"}; then
    return 1
  fi
  if in_list "$p" ${ADD_PLUGINS[@]+"${ADD_PLUGINS[@]}"}; then
    return 0
  fi
  plugin_enabled "$EFFECTIVE_TOML_SOURCE" "$p"
}

check_all_deps() {
  MISSING_RUST=0
  REQ_LABELS=()
  REQ_PKGS=()
  OPT_LABELS=()
  OPT_PKGS=()
  BUILD_DEP_MISSING=0

  if ! command -v cargo >/dev/null; then
    MISSING_RUST=1
    REQ_LABELS+=("cargo/Rust (via rustup)")
    if ! command -v curl >/dev/null; then
      add_req_dep curl "curl (untuk memasang rustup)"
    fi
  fi
  if ! command -v cc >/dev/null && ! command -v gcc >/dev/null && ! command -v clang >/dev/null; then
    add_req_dep cc "compiler C (cc/gcc/clang untuk build aws-lc-sys & libsqlite3-sys)"
  fi
  command -v rsync >/dev/null || add_req_dep rsync "rsync (menyalin skills/plugins/docs)"
  command -v git >/dev/null || add_req_dep git "git (repo & dependensi plugin git)"

  command -v npx >/dev/null || add_opt_dep npx "npx/Node.js (MCP codegraph, archify & skill dokumen)"
  command -v python3 >/dev/null || add_opt_dep python3 "python3 (MCP antislop-contrast & skill dokumen)"
  if [ "$(uname -s)" = "Linux" ]; then
    local need_wayland=0 need_alsa=0
    local p
    for p in "${DESKTOP_PLUGINS[@]}"; do
      if effective_plugin_enabled "$p"; then
        need_wayland=1
        break
      fi
    done
    if effective_plugin_enabled "$INSPECT_PLUGIN"; then
      need_alsa=1
    fi
    if effective_plugin_enabled "$VOICE_PLUGIN"; then
      need_alsa=1
    fi
    if [ "$need_wayland" -eq 1 ] && ! has_pkg_config_lib wayland-client; then
      add_opt_dep wayland "pkg-config + header wayland-client (build WindowPlugin/rig-computer-use)"
      BUILD_DEP_MISSING=1
    fi
    if effective_plugin_enabled "rig_computer_use::VirtualDesktopPlugin"; then
      command -v sway >/dev/null || add_opt_dep sway "sway (runtime plugin rig_computer_use::VirtualDesktopPlugin)"
      command -v dbus-run-session >/dev/null || add_opt_dep dbus-run-session "dbus-run-session (runtime plugin rig_computer_use::VirtualDesktopPlugin)"
      if ! command -v unshare >/dev/null || ! command -v setpriv >/dev/null; then
        add_opt_dep util-linux "unshare & setpriv dari util-linux (runtime plugin rig_computer_use::VirtualDesktopPlugin)"
      fi
    fi
    if [ "$need_alsa" -eq 1 ] && ! has_pkg_config_lib alsa; then
      add_opt_dep alsa "pkg-config + header ALSA (build inspect/rig-voice)"
      BUILD_DEP_MISSING=1
    fi
  fi
}

plan_profile_plugins() {
  ADD_PLUGINS=()
  REMOVE_PLUGINS=()
  DISABLE_PLUGINS=()
  DESKTOP_PLUGIN_ACTION="pertahankan"

  if [ "$WILL_WRITE_SETTINGS" -eq 0 ]; then
    DESKTOP_PLUGIN_ACTION="tidak diubah (mempertahankan settings.toml lama)"
    return
  fi

  local os_name p has_any_desktop=0
  os_name="$(uname -s)"
  for p in "${PLATFORM_DESKTOP_PLUGINS[@]}"; do
    if plugin_enabled "$EFFECTIVE_TOML_SOURCE" "$p"; then
      has_any_desktop=1
      break
    fi
  done

  if [ "$os_name" = "Darwin" ] && plugin_enabled "$EFFECTIVE_TOML_SOURCE" "rig_computer_use::VirtualDesktopPlugin"; then
    REMOVE_PLUGINS+=("rig_computer_use::VirtualDesktopPlugin")
    echo "Catatan: menonaktifkan rig_computer_use::VirtualDesktopPlugin di macOS (hanya didukung di Linux)." >&2
  fi

  if [ "$SYSTEM_PROFILE" = "headless" ]; then
    has_any_desktop=0
    for p in "${DESKTOP_PLUGINS[@]}"; do
      if plugin_enabled "$EFFECTIVE_TOML_SOURCE" "$p"; then
        has_any_desktop=1
        break
      fi
    done
    if [ "$has_any_desktop" -eq 1 ]; then
      REMOVE_PLUGINS=("${DESKTOP_PLUGINS[@]}")
      DESKTOP_PLUGIN_ACTION="dinonaktifkan (profil headless)"
    else
      DESKTOP_PLUGIN_ACTION="nonaktif (profil headless)"
    fi
  elif [ "$SYSTEM_PROFILE" = "desktop" ]; then
    if [ "$INTERACTIVE" -eq 1 ]; then
      if [ "$os_name" = "Darwin" ]; then
        echo "Plugin desktop (WindowPlugin, ComputerPlugin, FoxPlugin)"
        echo "  tersedia di macOS (VirtualDesktopPlugin hanya tersedia di Linux)."
      else
        echo "Plugin desktop (WindowPlugin, VirtualDesktopPlugin, ComputerPlugin, FoxPlugin)"
        echo "  membutuhkan header wayland-client (+ sway/dbus-run-session/util-linux untuk VirtualDesktopPlugin) di Linux."
      fi
      if prompt_yes_no "Aktifkan plugin desktop di settings.toml?" "Y"; then
        ADD_PLUGINS=("${PLATFORM_DESKTOP_PLUGINS[@]}")
        DESKTOP_PLUGIN_ACTION="diaktifkan"
      elif [ "$has_any_desktop" -eq 1 ]; then
        REMOVE_PLUGINS=("${DESKTOP_PLUGINS[@]}")
        DESKTOP_PLUGIN_ACTION="dinonaktifkan"
      else
        DESKTOP_PLUGIN_ACTION="dilewati"
      fi
    elif [ "$PROFILE_MODE" = "desktop" ]; then
      ADD_PLUGINS=("${PLATFORM_DESKTOP_PLUGINS[@]}")
      DESKTOP_PLUGIN_ACTION="diaktifkan (--profile desktop)"
    elif [ "$has_any_desktop" -eq 1 ]; then
      DESKTOP_PLUGIN_ACTION="dipertahankan (sesuai repo)"
    else
      DESKTOP_PLUGIN_ACTION="tidak diubah (sesuai repo; gunakan --profile desktop untuk mengaktifkan)"
    fi
  fi

  if [ "$SYSTEM_PROFILE" = "headless" ] && [ "$os_name" = "Linux" ] && ! has_pkg_config_lib alsa; then
    if plugin_enabled "$EFFECTIVE_TOML_SOURCE" "$INSPECT_PLUGIN"; then
      if [ "$INTERACTIVE" -eq 1 ]; then
        echo "Catatan: $INSPECT_PLUGIN menarik dependensi build ALSA (via bevy_remote/bevy_dev_tools/bevy_audio/cpal)."
        if prompt_yes_no "Nonaktifkan $INSPECT_PLUGIN agar build headless tidak butuh header ALSA?" "Y"; then
          REMOVE_PLUGINS+=("$INSPECT_PLUGIN")
        fi
      else
        echo "Catatan: menonaktifkan $INSPECT_PLUGIN pada profil headless karena header ALSA tidak tersedia." >&2
        REMOVE_PLUGINS+=("$INSPECT_PLUGIN")
      fi
    fi
    if plugin_enabled "$EFFECTIVE_TOML_SOURCE" "$VOICE_PLUGIN"; then
      if [ "$INTERACTIVE" -eq 1 ]; then
        echo "Catatan: $VOICE_PLUGIN menarik dependensi build ALSA (cpal/alsa-sys)."
        if prompt_yes_no "Nonaktifkan $VOICE_PLUGIN agar build headless tidak butuh header ALSA?" "Y"; then
          DISABLE_PLUGINS+=("$VOICE_PLUGIN")
        fi
      else
        echo "Catatan: menonaktifkan $VOICE_PLUGIN pada profil headless karena header ALSA tidak tersedia." >&2
        DISABLE_PLUGINS+=("$VOICE_PLUGIN")
      fi
    fi
  fi
}

node_major_ok() {
  command -v node >/dev/null || return 1
  node -e 'process.exit(Number(process.versions.node.split(".")[0]) >= 18 ? 0 : 1)' >/dev/null 2>&1
}

archify_browser_ok() {
  if [ -n "${ARCHIFY_CHROME+x}" ]; then
    [ -n "$ARCHIFY_CHROME" ] && [ -x "$ARCHIFY_CHROME" ]
    return
  fi
  local cmd
  for cmd in google-chrome google-chrome-stable chromium chromium-browser microsoft-edge microsoft-edge-stable; do
    command -v "$cmd" >/dev/null 2>&1 && return 0
  done
  return 1
}

link_archify_skill() {
  local name="$1" target="$ARCHIFY_DIR/$1" link="$RIG_HOME/skills/$1"
  if [ -L "$link" ]; then
    if [ "$(readlink "$link")" = "$target" ]; then
      return 0
    fi
    echo "Peringatan: $link sudah berupa symlink ke tujuan lain ($(readlink "$link")); dilewati." >&2
    return 1
  fi
  if [ -e "$link" ]; then
    echo "Peringatan: $link sudah ada dan bukan symlink Archify; dilewati." >&2
    return 1
  fi
  ln -s "$target" "$link"
}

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
  echo "==> Deteksi lingkungan sistem"
  echo "  OS / arsitektur : $(uname -s) ($(uname -m))"
  echo "  Tipe terdeteksi : $DETECTED_PROFILE ($DETECTED_PROFILE_REASON)"
  echo "  Package manager : $PKG_MGR"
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

  if [ "$PROFILE_MODE" = "auto" ]; then
    SYSTEM_PROFILE="$(prompt_profile "$DETECTED_PROFILE")"
  fi

  if [ -f "$RIG_HOME/settings.toml" ] || [ -f "$RIG_HOME/mcp.json" ]; then
    if ! prompt_yes_no "Timpa settings.toml dan mcp.json yang sudah ada (cadangan otomatis dibuat)?" "Y"; then
      OVERWRITE_CONFIG=0
    fi
  fi

  if [ "$OVERWRITE_CONFIG" -eq 1 ] || [ ! -f "$RIG_HOME/settings.toml" ]; then
    WILL_WRITE_SETTINGS=1
    EFFECTIVE_TOML_SOURCE="$SRC/settings.toml"
  else
    WILL_WRITE_SETTINGS=0
    EFFECTIVE_TOML_SOURCE="$RIG_HOME/settings.toml"
  fi

  plan_profile_plugins
  check_all_deps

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
    echo "Dependensi opsional/build plugin yang belum terpasang:"
    for lbl in "${OPT_LABELS[@]}"; do
      echo "  - $lbl"
    done
    if [ "${#OPT_PKGS[@]}" -gt 0 ] && [ "$PKG_MGR" != "none" ]; then
      def_opt="N"
      if [ "$INSTALL_DEPS" -eq 1 ] || [ "$BUILD_DEP_MISSING" -eq 1 ]; then
        def_opt="Y"
      fi
      if prompt_yes_no "Pasang paket (${OPT_PKGS[*]}) via $PKG_MGR?" "$def_opt"; then
        DO_INSTALL_OPT_DEPS=1
      elif [ "$BUILD_DEP_MISSING" -eq 1 ]; then
        echo "Peringatan: tanpa header sistem tersebut, 'rig build' bisa gagal untuk plugin yang aktif." >&2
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

  office_checked=1
  office_check_args=(--check)
  [ "$INSTALL_EXTRAS" -eq 1 ] && office_check_args+=(--extras)
  if office_check_out="$(RIG_HOME="$RIG_HOME" "$REPO/setup-office.sh" "${office_check_args[@]}" 2>&1)"; then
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
    if [ "$INSTALL_OFFICE" = "1" ] && [ "$INSTALL_EXTRAS" -eq 0 ]; then
      if prompt_yes_no "Sertakan dependensi ekstra (--extras: Playwright Chromium, pandas, markitdown, numpy/scipy, anthropic/mcp, react-icons/sharp, @playwright/cli, qpdf/tesseract/ffmpeg)?" "N"; then
        INSTALL_EXTRAS=1
        in_list "--extras" ${OFFICE_ARGS[@]+"${OFFICE_ARGS[@]}"} || OFFICE_ARGS+=(--extras)
      fi
    fi
    if [ "$INSTALL_OFFICE" = "1" ] && [ "$UPDATE_MODE" -eq 1 ]; then
      UPGRADE_OFFICE=1
      in_list "--upgrade" ${OFFICE_ARGS[@]+"${OFFICE_ARGS[@]}"} || OFFICE_ARGS+=(--upgrade)
    fi
    if [ "$INSTALL_OFFICE" = "1" ] && [ "$SKIP_APT_FLAG_SET" -eq 0 ] && grep -Eq 'paket (apt|pacman|dnf) belum terpasang:' <<< "$office_check_out"; then
      if ! prompt_yes_no "Pasang paket sistem untuk skill dokumen (butuh sudo)?" "Y"; then
        OFFICE_ARGS+=(--skip-apt)
      fi
    fi
  fi

  ARCHIFY_DIR="$RIG_HOME/archify"
  archify_ready=0
  if [ -d "$ARCHIFY_DIR/.git" ]; then
    archify_ready=1
    if [ "$INSTALL_ARCHIFY" -eq 1 ]; then
      if [ "$UPDATE_MODE" -eq 1 ]; then
        UPDATE_ARCHIFY=1
      elif [ "$ARCHIFY_FLAG_SET" -eq 0 ]; then
        if prompt_yes_no "Archify sudah terpasang. Perbarui via git pull --ff-only?" "N"; then
          UPDATE_ARCHIFY=1
        fi
      fi
    fi
  elif [ "$ARCHIFY_FLAG_SET" -eq 0 ]; then
    if ! prompt_yes_no "Pasang Archify (skill + MCP diagram interaktif, ~36 MB dari GitHub)?" "Y"; then
      INSTALL_ARCHIFY=0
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

  if [ "$INSTALL_ARCHIFY" -eq 0 ]; then
    archify_summary="dilewati"
  elif [ "$archify_ready" -eq 1 ] && [ "$UPDATE_ARCHIFY" -eq 1 ]; then
    archify_summary="perbarui via git pull --ff-only di $ARCHIFY_DIR"
  elif [ "$archify_ready" -eq 1 ]; then
    archify_summary="sudah terpasang (pastikan symlink skill aktif)"
  elif [ -e "$ARCHIFY_DIR" ]; then
    archify_summary="peringatan: $ARCHIFY_DIR bukan checkout git (dilewati)"
  else
    archify_summary="clone sparse ke $ARCHIFY_DIR & tautkan skill archify/archify-pr"
  fi

  cat <<EOF

==> Ringkasan instalasi
  RIG_HOME          : $RIG_HOME
  Sistem terdeteksi : $DETECTED_PROFILE ($DETECTED_PROFILE_REASON)
  Profil aktif      : $SYSTEM_PROFILE
  Plugin desktop    : $DESKTOP_PLUGIN_ACTION
  Dependensi wajib  : $req_summary
  Dependensi ops.   : $opt_summary
  Versi rig         : $rig_summary
  Konfigurasi       : $cfg_summary
  Skill/plugin/docs : salin ke $RIG_HOME & pasang ~/.local/bin/agy-bridge
  Archify           : $archify_summary
  rig build         : $([ "$RUN_BUILD" -eq 1 ] && echo "ya" || echo "dilewati")
  Skill dokumen     : $office_summary
EOF
  echo
  if ! prompt_yes_no "Lanjutkan instalasi?" "Y"; then
    echo "Dibatalkan. Tidak ada berkas yang diubah."
    exit 0
  fi
else
  echo "==> Sistem terdeteksi: $DETECTED_PROFILE ($DETECTED_PROFILE_REASON); profil aktif: $SYSTEM_PROFILE"
  if [ "$OVERWRITE_CONFIG" -eq 1 ] || [ ! -f "$RIG_HOME/settings.toml" ]; then
    WILL_WRITE_SETTINGS=1
    EFFECTIVE_TOML_SOURCE="$SRC/settings.toml"
  else
    WILL_WRITE_SETTINGS=0
    EFFECTIVE_TOML_SOURCE="$RIG_HOME/settings.toml"
  fi
  plan_profile_plugins
  check_all_deps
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
  ARCHIFY_DIR="$RIG_HOME/archify"
  if [ "$INSTALL_ARCHIFY" -eq 1 ] && [ "$UPDATE_MODE" -eq 1 ] && [ -d "$ARCHIFY_DIR/.git" ]; then
    UPDATE_ARCHIFY=1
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
  add_csv="$(join_csv ${ADD_PLUGINS[@]+"${ADD_PLUGINS[@]}"})"
  rm_csv="$(join_csv ${REMOVE_PLUGINS[@]+"${REMOVE_PLUGINS[@]}"})"
  dis_csv="$(join_csv ${DISABLE_PLUGINS[@]+"${DISABLE_PLUGINS[@]}"})"
  if [ -n "$add_csv" ] || [ -n "$rm_csv" ] || [ -n "$dis_csv" ]; then
    update_plugins_toml "$SRC/settings.toml" "$RIG_HOME/settings.toml" "$add_csv" "$rm_csv" "$dis_csv"
  else
    cp "$SRC/settings.toml" "$RIG_HOME/settings.toml"
  fi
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

archify_status=0
if [ "$INSTALL_ARCHIFY" -eq 1 ]; then
  if [ -d "$ARCHIFY_DIR/.git" ]; then
    if [ "$UPDATE_ARCHIFY" -eq 1 ]; then
      if [ -n "$(git -C "$ARCHIFY_DIR" status --porcelain 2>/dev/null)" ]; then
        echo "Catatan: working tree $ARCHIFY_DIR memiliki perubahan lokal; pembaruan Archify dilewati." >&2
      else
        echo "==> Memperbarui Archify (git pull --ff-only)"
        if ! git -C "$ARCHIFY_DIR" pull --ff-only; then
          echo "Peringatan: gagal memperbarui Archify di $ARCHIFY_DIR." >&2
          archify_status=1
        fi
      fi
    fi
  elif [ -e "$ARCHIFY_DIR" ]; then
    echo "Peringatan: $ARCHIFY_DIR sudah ada tetapi bukan checkout git; pemasangan Archify dilewati." >&2
    archify_status=1
  else
    echo "==> Memasang Archify (sparse clone) ke $ARCHIFY_DIR"
    archify_tmp="$RIG_HOME/.archify-tmp.$$"
    rm -rf "$archify_tmp"
    if git clone --depth 1 --filter=blob:none --sparse "$ARCHIFY_REPO_URL" "$archify_tmp" \
      && git -C "$archify_tmp" sparse-checkout set --cone archify archify-pr \
      && mv "$archify_tmp" "$ARCHIFY_DIR"; then
      :
    else
      rm -rf "$archify_tmp"
      echo "Peringatan: gagal meng-clone Archify dari $ARCHIFY_REPO_URL." >&2
      archify_status=1
    fi
  fi

  if [ -d "$ARCHIFY_DIR/archify" ] && [ -d "$ARCHIFY_DIR/archify-pr" ]; then
    mkdir -p "$RIG_HOME/skills"
    link_archify_skill archify || archify_status=1
    link_archify_skill archify-pr || archify_status=1
  elif [ "$archify_status" -eq 0 ]; then
    echo "Peringatan: folder archify/archify-pr tidak lengkap di $ARCHIFY_DIR." >&2
    archify_status=1
  fi

  if ! node_major_ok; then
    echo "Peringatan: server MCP 'archify' membutuhkan Node.js >=18 di PATH." >&2
  fi
  if [ "$INSTALL_EXTRAS" -eq 0 ] && ! archify_browser_ok; then
    echo "Catatan: Chrome/Chromium/Edge tidak ditemukan; browser-check/export-svg/story video Archify akan dilewati sampai browser tersedia (atau jalankan setup-office.sh --extras)." >&2
  fi
fi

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
if [ "$archify_status" -ne 0 ]; then
  echo "Peringatan: instalasi rig selesai, tetapi pemasangan/pembaruan Archify belum lengkap (lihat peringatan di atas)." >&2
  exit "$archify_status"
fi
