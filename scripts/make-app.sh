#!/bin/bash
# Builds dist/balai.app and dist/balai-<version>-<arch>.dmg
#   DEBUG=1         test build in dist/debug, without installer
#   UNIVERSAL=1     Apple silicon + Intel (needs: rustup target add x86_64-apple-darwin)
#   SIGN_IDENTITY   "Developer ID Application: …"; ad-hoc signature otherwise
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
minimum=14.0
native=$(uname -m)
archs=("$native")
[[ -n "${UNIVERSAL:-}" ]] && archs=(arm64 x86_64)
out=dist
flags=(-O)
if [[ -n "${DEBUG:-}" ]]; then out=dist/debug; flags=(-D DEBUG); fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$out/balai.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

tools=() guis=()
export MACOSX_DEPLOYMENT_TARGET=$minimum
for arch in "${archs[@]}"; do
  target="${arch/arm64/aarch64}-apple-darwin"
  cargo build --release --locked --target "$target"
  tools+=("target/$target/release/balai")
  xcrun swiftc "${flags[@]}" -parse-as-library -target "$arch-apple-macos$minimum" \
    app/App.swift app/Model.swift -o "$work/gui-$arch"
  guis+=("$work/gui-$arch")
done
lipo -create "${tools[@]}" -output "$app/Contents/Resources/balai"
lipo -create "${guis[@]}" -output "$app/Contents/MacOS/balai-app"

xcrun swiftc app/Icon.swift -o "$work/icon"
mkdir "$work/balai.iconset"
"$work/icon" "$work/balai.iconset"
iconutil -c icns "$work/balai.iconset" -o "$app/Contents/Resources/balai.icns"
cp LICENSE "$app/Contents/Resources/"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>io.github.balai</string>
  <key>CFBundleName</key><string>balai</string>
  <key>CFBundleExecutable</key><string>balai-app</string>
  <key>CFBundleIconFile</key><string>balai</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>$minimum</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSDesktopFolderUsageDescription</key><string>Find rebuildable files in projects stored on the Desktop.</string>
  <key>NSDocumentsFolderUsageDescription</key><string>Find rebuildable files in projects stored in Documents.</string>
  <key>NSDownloadsFolderUsageDescription</key><string>Find rebuildable files in projects stored in Downloads.</string>
</dict></plist>
PLIST
plutil -lint -s "$app/Contents/Info.plist"

identity="${SIGN_IDENTITY:--}"
sign=(codesign --force --sign "$identity")
[[ "$identity" != "-" ]] && sign+=(--options runtime --timestamp)
"${sign[@]}" "$app/Contents/Resources/balai"
"${sign[@]}" "$app"
codesign --verify --strict --deep "$app"
echo "$app"
[[ -n "${DEBUG:-}" ]] && exit 0

name=$native
[[ -n "${UNIVERSAL:-}" ]] && name=universal
dmg="$out/balai-$version-$name.dmg"
mkdir "$work/dmg"
cp -R "$app" "$work/dmg/"
ln -s /Applications "$work/dmg/Applications"
rm -f "$dmg"
hdiutil create -quiet -volname "balai $version" -srcfolder "$work/dmg" -format UDZO "$dmg"
hdiutil verify -quiet "$dmg"
echo "$dmg"
