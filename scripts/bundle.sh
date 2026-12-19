#!/usr/bin/env bash
# Build Imposter and package it as a macOS app bundle: dist/Imposter.app
set -euo pipefail

cd "$(dirname "$0")/.."
APP="dist/Imposter.app"
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)

cargo build --release --target aarch64-apple-darwin

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/aarch64-apple-darwin/release/imposter "$APP/Contents/MacOS/Imposter"

# App icon: render assets/icon.svg to an iconset, then compile it to .icns.
ICONSET="dist/Imposter.iconset"
rm -rf "$ICONSET"
"$APP/Contents/MacOS/Imposter" --export-iconset "$ICONSET"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Imposter.icns"
rm -rf "$ICONSET"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Imposter</string>
  <key>CFBundleDisplayName</key><string>Imposter</string>
  <key>CFBundleIdentifier</key><string>dev.imposter.app</string>
  <key>CFBundleExecutable</key><string>Imposter</string>
  <key>CFBundleIconFile</key><string>Imposter</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSDesktopFolderUsageDescription</key><string>Imposter measures how much space your files use.</string>
  <key>NSDocumentsFolderUsageDescription</key><string>Imposter measures how much space your files use.</string>
  <key>NSDownloadsFolderUsageDescription</key><string>Imposter measures how much space your files use.</string>
</dict>
</plist>
PLIST

# Ad-hoc signature so macOS can remember privacy permissions (Full Disk Access).
codesign --force --deep --sign - "$APP"

echo "Built $APP"
echo "Install:  cp -R $APP /Applications/"
