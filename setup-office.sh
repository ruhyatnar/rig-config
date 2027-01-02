#!/usr/bin/env bash
# Pasang dependensi runtime untuk skill dokumen (pdf, xlsx, docx, pptx) ke RIG_HOME (default ~/.rig).
# Aman dijalankan ulang. Gunakan --check untuk memeriksa tanpa mengubah sistem, atau --skip-apt untuk melewati paket sistem (apt-get/pacman/dnf).
set -euo pipefail

RIG_HOME="${RIG_HOME:-$HOME/.rig}"
if [ "$RIG_HOME" != "/" ]; then
  RIG_HOME="${RIG_HOME%/}"
fi
VENV_DIR="$RIG_HOME/venv-office"
NODE_DIR="$RIG_HOME/node-office"
PY_WRAPPER="$HOME/.local/bin/python"
NODE_LINK="$HOME/.node_modules"

APT_PACKAGES=(
  poppler-utils
  libreoffice-core-nogui
  libreoffice-writer-nogui
  libreoffice-calc-nogui
  libreoffice-impress-nogui
  pandoc
  python3-venv
)
PY_PACKAGES=(
  pypdf
  pdfplumber
  pdf2image
  reportlab
  pillow
  openpyxl
  python-pptx
  python-docx
  defusedxml
  lxml
)
PY_IMPORTS=(
  pypdf
  pdfplumber
  pdf2image
  reportlab
  PIL
  openpyxl
  pptx
  docx
  defusedxml
  lxml
)
NODE_PACKAGES=(
  docx
  pptxgenjs
)

CHECK_ONLY=0
SKIP_APT=0
UPGRADE=0
ERRORS=0

usage() {
  cat <<'EOF'
Cara pakai: setup-office.sh [--check] [--skip-apt] [--upgrade] [-h|--help]

  --check     Periksa saja tanpa mengubah sistem atau mengakses jaringan.
  --skip-apt  Lewati pemasangan paket sistem lewat apt-get/pacman/dnf.
  --upgrade   Perbarui paket Python (pip --upgrade) dan paket Node (npm update) yang terkelola.
  -h, --help  Tampilkan bantuan ini.

Lokasi yang dipakai (hormati env RIG_HOME, default ~/.rig):
  - $RIG_HOME/venv-office
  - $RIG_HOME/node-office
  - ~/.local/bin/python   (wrapper POSIX sh ke venv-office)
  - ~/.node_modules       (symlink ke node-office/node_modules)
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --check) CHECK_ONLY=1 ;;
    --skip-apt) SKIP_APT=1 ;;
    --upgrade) UPGRADE=1 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Argumen tidak dikenal: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if [ "$CHECK_ONLY" -eq 1 ] && [ "$UPGRADE" -eq 1 ]; then
  echo "Tidak bisa menggabungkan --check dengan --upgrade." >&2
  exit 2
fi

note_err() {
  echo "KURANG: $1" >&2
  ERRORS=1
}

quote_sh() {
  printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

# Terima wrapper yang dikutip tunggal maupun tanpa kutip agar instalasi lama tetap dikenali.
is_our_py_wrapper() {
  local file="$1" target="$2" expected_quoted expected_plain
  [ -f "$file" ] && [ ! -L "$file" ] || return 1
  expected_quoted="$(printf '#!/bin/sh\nexec %s "$@"\n' "$(quote_sh "$target")")"
  expected_plain="$(printf '#!/bin/sh\nexec %s "$@"\n' "$target")"
  local content
  content="$(cat "$file" 2>/dev/null || true)"
  [ "$content" = "$expected_quoted" ] || [ "$content" = "$expected_plain" ]
}

missing_apt_packages() {
  local pkg status
  for pkg in "${APT_PACKAGES[@]}"; do
    status="$(dpkg-query -W -f='${Status}' "$pkg" 2>/dev/null || true)"
    if [ "$status" != "install ok installed" ]; then
      printf '%s\n' "$pkg"
    fi
  done
}

check_non_apt_system() {
  local missing=()
  command -v pdftoppm >/dev/null || missing+=("pdftoppm (poppler)")
  command -v soffice >/dev/null || missing+=("soffice (LibreOffice)")
  command -v pandoc >/dev/null || missing+=("pandoc")
  if ! command -v python3 >/dev/null || ! python3 -c 'import ensurepip' >/dev/null 2>&1; then
    missing+=("python3 dengan venv/ensurepip")
  fi
  if [ "${#missing[@]}" -gt 0 ]; then
    note_err "alat sistem belum ada: ${missing[*]} (macOS: brew install poppler pandoc libreoffice; distro Linux lain: pasang paket setara)"
  else
    echo "OK: alat sistem (pdftoppm, soffice, pandoc, python3 venv)"
  fi
}

setup_system_packages() {
  if command -v apt-get >/dev/null && command -v dpkg-query >/dev/null; then
    local missing=() line
    while IFS= read -r line; do
      [ -n "$line" ] && missing+=("$line")
    done < <(missing_apt_packages)
    if [ "${#missing[@]}" -eq 0 ]; then
      echo "OK: paket apt sistem"
      return
    fi
    if [ "$CHECK_ONLY" -eq 1 ]; then
      note_err "paket apt belum terpasang: ${missing[*]}"
      return
    fi
    if [ "$SKIP_APT" -eq 1 ]; then
      note_err "paket apt dilewati (--skip-apt): sudo apt-get update && sudo apt-get install -y --no-install-recommends ${missing[*]}"
      return
    fi
    local apt_cmd=(apt-get)
    if [ "$(id -u)" -ne 0 ]; then
      if command -v sudo >/dev/null && { [ -t 0 ] || sudo -n true >/dev/null 2>&1; }; then
        apt_cmd=(sudo apt-get)
      else
        note_err "tidak bisa menjalankan sudo apt-get otomatis; jalankan manual: sudo apt-get update && sudo apt-get install -y --no-install-recommends ${missing[*]}"
        return
      fi
    fi
    echo "==> Memasang paket apt: ${missing[*]}"
    if ! "${apt_cmd[@]}" update || ! "${apt_cmd[@]}" install -y --no-install-recommends "${missing[@]}"; then
      note_err "gagal memasang paket apt: ${missing[*]}"
    fi
  elif command -v pacman >/dev/null; then
    local missing=()
    command -v pdftoppm >/dev/null || missing+=("poppler")
    command -v soffice >/dev/null || missing+=("libreoffice-fresh")
    command -v pandoc >/dev/null || missing+=("pandoc-cli")
    if ! command -v python3 >/dev/null || ! python3 -c 'import ensurepip' >/dev/null 2>&1; then
      missing+=("python")
    fi
    if [ "${#missing[@]}" -eq 0 ]; then
      echo "OK: alat sistem (pdftoppm, soffice, pandoc, python3 venv)"
      return
    fi
    if [ "$CHECK_ONLY" -eq 1 ]; then
      note_err "paket pacman belum terpasang: ${missing[*]}"
      return
    fi
    if [ "$SKIP_APT" -eq 1 ]; then
      note_err "paket pacman dilewati (--skip-apt): sudo pacman -S --needed ${missing[*]}"
      return
    fi
    local pac_cmd=(pacman)
    if [ "$(id -u)" -ne 0 ]; then
      if command -v sudo >/dev/null && { [ -t 0 ] || sudo -n true >/dev/null 2>&1; }; then
        pac_cmd=(sudo pacman)
      else
        note_err "tidak bisa menjalankan sudo pacman otomatis; jalankan manual: sudo pacman -S --needed ${missing[*]}"
        return
      fi
    fi
    echo "==> Memasang paket pacman: ${missing[*]}"
    if ! "${pac_cmd[@]}" -S --needed --noconfirm "${missing[@]}"; then
      note_err "gagal memasang paket pacman: ${missing[*]}"
    fi
  elif command -v dnf >/dev/null; then
    local missing=()
    command -v pdftoppm >/dev/null || missing+=("poppler-utils")
    if ! command -v soffice >/dev/null; then
      missing+=("libreoffice-core" "libreoffice-writer" "libreoffice-calc" "libreoffice-impress")
    elif command -v rpm >/dev/null; then
      local lo_pkg
      for lo_pkg in libreoffice-writer libreoffice-calc libreoffice-impress; do
        rpm -q "$lo_pkg" >/dev/null 2>&1 || missing+=("$lo_pkg")
      done
    fi
    command -v pandoc >/dev/null || missing+=("pandoc-cli")
    if ! command -v python3 >/dev/null || ! python3 -c 'import ensurepip' >/dev/null 2>&1; then
      missing+=("python3")
    fi
    if [ "${#missing[@]}" -eq 0 ]; then
      echo "OK: alat sistem (pdftoppm, soffice, pandoc, python3 venv)"
      return
    fi
    if [ "$CHECK_ONLY" -eq 1 ]; then
      note_err "paket dnf belum terpasang: ${missing[*]}"
      return
    fi
    if [ "$SKIP_APT" -eq 1 ]; then
      note_err "paket dnf dilewati (--skip-apt): sudo dnf install -y ${missing[*]}"
      return
    fi
    local dnf_cmd=(dnf)
    if [ "$(id -u)" -ne 0 ]; then
      if command -v sudo >/dev/null && { [ -t 0 ] || sudo -n true >/dev/null 2>&1; }; then
        dnf_cmd=(sudo dnf)
      else
        note_err "tidak bisa menjalankan sudo dnf otomatis; jalankan manual: sudo dnf install -y ${missing[*]}"
        return
      fi
    fi
    echo "==> Memasang paket dnf: ${missing[*]}"
    if ! "${dnf_cmd[@]}" install -y "${missing[@]}"; then
      note_err "gagal memasang paket dnf: ${missing[*]}"
    fi
  else
    check_non_apt_system
  fi
}

missing_py_packages() {
  local py="$1" i
  for i in "${!PY_PACKAGES[@]}"; do
    if ! "$py" -c "import ${PY_IMPORTS[$i]}" >/dev/null 2>&1; then
      printf '%s\n' "${PY_PACKAGES[$i]}"
    fi
  done
}

setup_python() {
  local venv_py="$VENV_DIR/bin/python"
  if [ "$CHECK_ONLY" -eq 1 ]; then
    if [ ! -x "$venv_py" ]; then
      note_err "venv Python belum ada: $VENV_DIR"
    else
      local missing=() line
      while IFS= read -r line; do
        [ -n "$line" ] && missing+=("$line")
      done < <(missing_py_packages "$venv_py")
      if [ "${#missing[@]}" -gt 0 ]; then
        note_err "paket Python belum ada di $VENV_DIR: ${missing[*]}"
      else
        echo "OK: venv Python dan paket (${#PY_PACKAGES[@]} paket)"
      fi
    fi
    if is_our_py_wrapper "$PY_WRAPPER" "$venv_py" && [ -x "$PY_WRAPPER" ]; then
      echo "OK: wrapper $PY_WRAPPER"
    elif [ -e "$PY_WRAPPER" ] || [ -L "$PY_WRAPPER" ]; then
      note_err "$PY_WRAPPER ada tetapi bukan wrapper executable ke $venv_py (tidak ditimpa)"
    else
      note_err "wrapper $PY_WRAPPER belum ada"
    fi
    local resolved_py
    resolved_py="$(command -v python || true)"
    if [ "$resolved_py" != "$PY_WRAPPER" ]; then
      note_err "'python' di PATH mengarah ke '${resolved_py:-tidak ditemukan}', bukan $PY_WRAPPER (pastikan ~/.local/bin di awal PATH)"
    fi
    return
  fi

  if [ ! -x "$venv_py" ]; then
    if ! command -v python3 >/dev/null || ! python3 -c 'import ensurepip' >/dev/null 2>&1; then
      note_err "python3 atau modul venv/ensurepip tidak tersedia; venv Python dilewati"
      return
    fi
    echo "==> Membuat venv Python di $VENV_DIR"
    mkdir -p "$RIG_HOME"
    python3 -m venv "$VENV_DIR"
  fi

  if ! "$venv_py" -m pip --version >/dev/null 2>&1; then
    "$venv_py" -m ensurepip --upgrade
  fi

  local missing=() line
  while IFS= read -r line; do
    [ -n "$line" ] && missing+=("$line")
  done < <(missing_py_packages "$venv_py")
  if [ "$UPGRADE" -eq 1 ]; then
    echo "==> Memasang/memperbarui paket Python ke $VENV_DIR: ${PY_PACKAGES[*]}"
    "$venv_py" -m pip install --upgrade "${PY_PACKAGES[@]}"
  elif [ "${#missing[@]}" -gt 0 ]; then
    echo "==> Memasang paket Python ke $VENV_DIR: ${missing[*]}"
    "$venv_py" -m pip install "${missing[@]}"
  else
    echo "OK: venv Python dan paket (${#PY_PACKAGES[@]} paket)"
  fi

  # Pakai wrapper POSIX sh (bukan symlink) agar CPython tetap membaca pyvenv.cfg milik venv-office.
  if [ -e "$PY_WRAPPER" ] || [ -L "$PY_WRAPPER" ]; then
    if is_our_py_wrapper "$PY_WRAPPER" "$venv_py"; then
      chmod 755 "$PY_WRAPPER"
      echo "OK: wrapper $PY_WRAPPER"
    else
      note_err "$PY_WRAPPER sudah ada dan bukan wrapper ke $venv_py; dibiarkan agar tidak menimpa berkas Anda"
    fi
  else
    mkdir -p "$HOME/.local/bin"
    printf '#!/bin/sh\nexec %s "$@"\n' "$(quote_sh "$venv_py")" > "$PY_WRAPPER"
    chmod 755 "$PY_WRAPPER"
    echo "OK: membuat wrapper $PY_WRAPPER"
  fi

  local resolved_py
  resolved_py="$(command -v python || true)"
  if [ "$resolved_py" != "$PY_WRAPPER" ]; then
    echo "Peringatan: 'python' di PATH mengarah ke '${resolved_py:-tidak ditemukan}', bukan $PY_WRAPPER. Pastikan $HOME/.local/bin ada di awal PATH." >&2
  fi
}

missing_node_packages() {
  local node_modules="$1" pkg
  for pkg in "${NODE_PACKAGES[@]}"; do
    # Pastikan resolve benar-benar berasal dari $node_modules, bukan fallback $HOME/.node_modules.
    if ! (cd / && node -e '
      const fs = require("fs");
      const path = require("path");
      const [pkg, rawDir] = process.argv.slice(1);
      if (!fs.existsSync(rawDir)) process.exit(1);
      const dir = fs.realpathSync(rawDir);
      const resolved = fs.realpathSync(require.resolve(pkg, { paths: [dir] }));
      process.exit(resolved.startsWith(dir + path.sep) ? 0 : 1);
    ' "$pkg" "$node_modules" >/dev/null 2>&1); then
      printf '%s\n' "$pkg"
    fi
  done
}

node_link_matches() {
  local target expected
  [ -L "$NODE_LINK" ] || return 1
  target="$(readlink "$NODE_LINK")"
  expected="$NODE_DIR/node_modules"
  [ "${target%/}" = "${expected%/}" ]
}

setup_node() {
  local node_modules="$NODE_DIR/node_modules"
  if ! command -v node >/dev/null || ! command -v npm >/dev/null; then
    note_err "node/npm tidak ada di PATH; paket Node (${NODE_PACKAGES[*]}) dilewati"
    return
  fi

  if [ "$CHECK_ONLY" -eq 1 ]; then
    local missing=() line
    while IFS= read -r line; do
      [ -n "$line" ] && missing+=("$line")
    done < <(missing_node_packages "$node_modules")
    if [ "${#missing[@]}" -gt 0 ]; then
      note_err "paket Node belum ada di $NODE_DIR: ${missing[*]}"
    else
      echo "OK: paket Node di $NODE_DIR (${NODE_PACKAGES[*]})"
    fi
    if node_link_matches; then
      echo "OK: symlink $NODE_LINK -> $node_modules"
    elif [ -e "$NODE_LINK" ] || [ -L "$NODE_LINK" ]; then
      note_err "$NODE_LINK sudah ada tetapi bukan symlink ke $node_modules (tidak ditimpa)"
    else
      note_err "symlink $NODE_LINK belum ada"
    fi
    if ! (cd / && node -e 'for (const p of process.argv.slice(1)) require.resolve(p)' "${NODE_PACKAGES[@]}" >/dev/null 2>&1); then
      note_err "Node tidak bisa me-resolve ${NODE_PACKAGES[*]} secara global; periksa $NODE_LINK atau set NODE_PATH=$node_modules"
    else
      echo "OK: Node resolve global (${NODE_PACKAGES[*]})"
    fi
    return
  fi

  local missing=() line
  while IFS= read -r line; do
    [ -n "$line" ] && missing+=("$line")
  done < <(missing_node_packages "$node_modules")
  if [ "${#missing[@]}" -gt 0 ]; then
    mkdir -p "$NODE_DIR"
    if [ ! -f "$NODE_DIR/package.json" ]; then
      printf '{\n  "name": "rig-office",\n  "private": true\n}\n' > "$NODE_DIR/package.json"
    fi
    echo "==> Memasang paket Node ke $NODE_DIR: ${missing[*]}"
    (cd "$NODE_DIR" && npm install --no-audit --no-fund "${missing[@]}")
  fi
  if [ "$UPGRADE" -eq 1 ]; then
    if [ -f "$NODE_DIR/package.json" ]; then
      echo "==> Memperbarui paket Node di $NODE_DIR: ${NODE_PACKAGES[*]}"
      (cd "$NODE_DIR" && npm update --no-audit --no-fund "${NODE_PACKAGES[@]}")
    fi
  elif [ "${#missing[@]}" -eq 0 ]; then
    echo "OK: paket Node di $NODE_DIR (${NODE_PACKAGES[*]})"
  fi

  if node_link_matches; then
    echo "OK: symlink $NODE_LINK -> $node_modules"
  elif [ -e "$NODE_LINK" ] || [ -L "$NODE_LINK" ]; then
    note_err "$NODE_LINK sudah ada dan bukan symlink ke $node_modules; dibiarkan agar tidak menimpa berkas Anda"
  else
    ln -s "$node_modules" "$NODE_LINK"
    echo "OK: membuat symlink $NODE_LINK -> $node_modules"
  fi

  if ! (cd / && node -e 'for (const p of process.argv.slice(1)) require.resolve(p)' "${NODE_PACKAGES[@]}" >/dev/null 2>&1); then
    note_err "Node masih tidak bisa me-resolve ${NODE_PACKAGES[*]} secara global; set NODE_PATH=$node_modules"
  else
    echo "OK: Node resolve global (${NODE_PACKAGES[*]})"
  fi
}

setup_system_packages
setup_python
setup_node

if [ "$ERRORS" -ne 0 ]; then
  if [ "$CHECK_ONLY" -eq 1 ]; then
    echo "Pemeriksaan belum lengkap. Jalankan: $0" >&2
  else
    echo "Setup selesai dengan beberapa item yang perlu perhatian (lihat baris KURANG di atas)." >&2
  fi
  exit 1
fi

if [ "$CHECK_ONLY" -eq 1 ]; then
  echo "Semua dependensi runtime skill dokumen siap."
else
  echo "Selesai. Dependensi runtime skill dokumen siap."
fi
