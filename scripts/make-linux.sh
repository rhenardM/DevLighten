#!/bin/bash
# Builds dist/devlighten_<version>_<arch>.deb and dist/devlighten-<version>-linux-<arch>.tar.gz
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(dpkg --print-architecture)
cargo build --release --locked --workspace
bin=${CARGO_TARGET_DIR:-target}/release

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root="$work/devlighten_${version}_$arch"
install -Dm755 -s "$bin/devlighten" "$root/usr/bin/devlighten"
install -Dm755 -s "$bin/devlighten-gui" "$root/usr/bin/devlighten-gui"
install -Dm644 packaging/devlighten.desktop "$root/usr/share/applications/devlighten.desktop"
install -Dm644 gui/assets/icon.png "$root/usr/share/icons/hicolor/256x256/apps/devlighten.png"
install -Dm644 LICENSE "$root/usr/share/doc/devlighten/copyright"

# Oldest C library that has everything the programs use.
glibc=$(objdump -T "$bin/devlighten" "$bin/devlighten-gui" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: devlighten
Version: $version
Architecture: $arch
Maintainer: The DevLighten contributors <noreply@example.com>
Section: utils
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= ${glibc#GLIBC_}), libgcc-s1, libgl1, libegl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1
Recommends: git, xdg-desktop-portal
Description: Find and safely remove rebuildable developer files
 Build output, dependencies and caches of Rust, Node, Flutter, Gradle, PHP,
 Python and other projects. Simulates by default.
CONTROL

mkdir -p dist
dpkg-deb --root-owner-group --build "$root" "dist/devlighten_${version}_$arch.deb" >/dev/null
plain="$work/devlighten-$version"
mkdir "$plain"
cp "$root/usr/bin/"* LICENSE README.md README.fr.md "$plain/"
tar -C "$work" -czf "dist/devlighten-$version-linux-$arch.tar.gz" "devlighten-$version"
ls dist/*.deb dist/*.tar.gz
