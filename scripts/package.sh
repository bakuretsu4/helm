#!/bin/bash
# Builds the release binary and packs it:
#   dist/helm-<version>-x86_64.tar.gz      binary, launcher entry, icon and an installer that works from the unpacked folder
#   dist/helm-<version>-1-x86_64.pkg.tar.zst   an Arch/CachyOS package (only with --arch; needs makepkg)
#
# Nothing is installed. The tarball's install.sh puts Helm under ~/.local; the .pkg.tar.zst is for `sudo pacman -U`.
set -eu
cd "$(dirname "$0")/.."
ver=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
name="helm-$ver-x86_64"
cargo build --release --locked
rm -rf "dist/$name" && mkdir -p "dist/$name"
install -Dm755 target/release/omp-ui "dist/$name/helm"
install -Dm644 packaging/helm.svg "dist/$name/helm.svg"
install -Dm644 packaging/helm.desktop "dist/$name/helm.desktop"
install -Dm644 README.md "dist/$name/README.md"
cat > "dist/$name/install.sh" <<'INSTALL'
#!/bin/bash
# Installs Helm for this user from the unpacked folder (or removes it with --uninstall).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin/helm"
desktop="$HOME/.local/share/applications/helm.desktop"
icon="$HOME/.local/share/icons/hicolor/scalable/apps/helm.svg"
if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin" "$desktop" "$icon"
  echo "removed Helm (your settings in ~/.config/omp-ui are untouched)"
  exit 0
fi
install -Dm755 "$here/helm" "$bin"
install -Dm644 "$here/helm.svg" "$icon"
mkdir -p "$(dirname "$desktop")"
sed "s|@EXEC@|$bin|" "$here/helm.desktop" > "$desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$(dirname "$desktop")" 2>/dev/null || true
echo "installed $bin. Helm needs omp on your PATH: https://omp.sh"
INSTALL
chmod +x "dist/$name/install.sh"
tar -C dist -czf "dist/$name.tar.gz" "$name"
echo "built dist/$name.tar.gz ($(du -h "dist/$name.tar.gz" | cut -f1))"
if [ "${1:-}" = "--arch" ]; then
  (cd packaging/arch && makepkg -f --nodeps --noconfirm >/dev/null)
  mv packaging/arch/helm-*.pkg.tar.zst dist/
  echo "built $(ls dist/helm-*.pkg.tar.zst | tail -1)"
fi
