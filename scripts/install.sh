#!/bin/bash
# Installs Helm for the current user: the binary as ~/.local/bin/helm, a launcher entry and the icon.
#
#   scripts/install.sh             # build (release) and install
#   scripts/install.sh --uninstall
set -eu
cd "$(dirname "$0")/.."
bin="$HOME/.local/bin/helm"
desktop="$HOME/.local/share/applications/helm.desktop"
icon="$HOME/.local/share/icons/hicolor/scalable/apps/helm.svg"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin" "$desktop" "$icon"
  echo "removed $bin, $desktop and $icon (your config in ~/.config/omp-ui is untouched)"
  exit 0
fi

cargo build --release
install -Dm755 target/release/omp-ui "$bin"
install -Dm644 packaging/helm.svg "$icon"
mkdir -p "$(dirname "$desktop")"
sed "s|@EXEC@|$bin|" packaging/helm.desktop > "$desktop"
chmod 644 "$desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$(dirname "$desktop")" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
echo "installed: $bin (launcher: Helm)"
