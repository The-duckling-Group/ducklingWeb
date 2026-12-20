#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

APP_NAME="ducklingWeb"
BUNDLE_DIR="dist/${APP_NAME}.app"
CONTENTS_DIR="${BUNDLE_DIR}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"

echo "==> Building ducklingWeb for Apple Silicon (aarch64-apple-darwin)..."
cargo build --release --bin ducklingweb --target aarch64-apple-darwin

echo "==> Building ducklingWeb for Intel Mac (x86_64-apple-darwin)..."
cargo build --release --bin ducklingweb --target x86_64-apple-darwin

echo "==> Creating Universal macOS binary via lipo..."
rm -rf "$BUNDLE_DIR" dist/macos-dmg-stage
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

lipo -create \
  target/aarch64-apple-darwin/release/ducklingweb \
  target/x86_64-apple-darwin/release/ducklingweb \
  -output "${MACOS_DIR}/ducklingweb"
chmod +x "${MACOS_DIR}/ducklingweb"

cp macos/Info.plist "${CONTENTS_DIR}/Info.plist"

echo "==> Generating AppIcon.icns from assets/Duck.png..."
ICONSET_DIR="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET_DIR"
for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" assets/Duck.png --out "${ICONSET_DIR}/icon_${sz}x${sz}.png" >/dev/null
  sz2=$((sz * 2))
  sips -z "$sz2" "$sz2" assets/Duck.png --out "${ICONSET_DIR}/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET_DIR" -o "${RESOURCES_DIR}/AppIcon.icns"

echo "==> Ad-hoc code signing ${BUNDLE_DIR} (usable without App Store)..."
codesign --force --deep --sign - "$BUNDLE_DIR"

echo "==> Creating macOS Universal ZIP..."
rm -f dist/ducklingWeb-macos-universal.zip
mkdir -p dist/macos-zip-stage
cp -R "$BUNDLE_DIR" dist/macos-zip-stage/
cp macos/README-macOS.txt dist/macos-zip-stage/
(cd dist/macos-zip-stage && zip -r -y "../ducklingWeb-macos-universal.zip" "${APP_NAME}.app" "README-macOS.txt" >/dev/null)
rm -rf dist/macos-zip-stage

echo "==> Creating macOS Universal DMG..."
rm -f dist/ducklingWeb-macos-universal.dmg
mkdir -p dist/macos-dmg-stage
cp -R "$BUNDLE_DIR" dist/macos-dmg-stage/
cp macos/README-macOS.txt dist/macos-dmg-stage/
ln -s /Applications dist/macos-dmg-stage/Applications
hdiutil create \
  -volname "ducklingWeb" \
  -srcfolder dist/macos-dmg-stage \
  -ov \
  -format UDZO \
  dist/ducklingWeb-macos-universal.dmg
rm -rf dist/macos-dmg-stage

echo "==> macOS Universal build complete:"
ls -lh dist/ducklingWeb-macos-universal.dmg dist/ducklingWeb-macos-universal.zip
