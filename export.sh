#!/usr/bin/env bash
# Salin konfigurasi rig yang portabel dari RIG_HOME (komputer ini) ke rig-home/ di repo ini.
# Setelah itu: git add -A && git commit && git push
set -euo pipefail

REPO="$(cd "$(dirname "$0")" && pwd)"
RIG_HOME="${RIG_HOME:-$HOME/.rig}"
DEST="$REPO/rig-home"

[ -f "$RIG_HOME/settings.toml" ] || { echo "Tidak ada $RIG_HOME/settings.toml" >&2; exit 1; }

# Repo ini akan di-push ke GitHub: tolak bila settings.toml tampak berisi rahasia.
if grep -nEi '^\s*[a-z_]*(api[_-]?key|token|secret|password)[a-z_]*\s*=' "$RIG_HOME/settings.toml" >/dev/null; then
  echo "settings.toml tampak berisi rahasia; pindahkan ke variabel lingkungan dulu." >&2
  exit 1
fi

mkdir -p "$DEST"
cp "$RIG_HOME/settings.toml" "$DEST/settings.toml"

# -L: sebagian skill adalah symlink ke cache plugin Claude Code, jadi isinya yang disalin.
# target/ adalah hasil build; .cargo/ berisi path target-dir lokal yang dibuat ulang oleh install.sh.
# Kecualikan juga metadata git, artefak cache Python, serta symlink skill Archify yang dipasang install.sh.
for d in skills plugins docs; do
  [ -d "$RIG_HOME/$d" ] || continue
  rsync -aL --delete --exclude target --exclude .cargo --exclude .git --exclude __pycache__ --exclude '*.pyc' --exclude archify --exclude archify-pr "$RIG_HOME/$d/" "$DEST/$d/"
done

if [ -f "$RIG_HOME/mcp.json" ]; then
  sed "s|$RIG_HOME|__RIG_HOME__|g" "$RIG_HOME/mcp.json" > "$DEST/mcp.template.json"
  if grep -n "$HOME" "$DEST/mcp.template.json"; then
    echo "Peringatan: baris di atas memakai path lokal yang tidak ada di komputer lain." >&2
  fi
fi

echo "Selesai. Periksa dengan: cd $REPO && git status"
