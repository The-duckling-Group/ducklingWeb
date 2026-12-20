#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

SDK_PATH="$(xcrun --sdk iphoneos --show-sdk-path)"
export IPHONEOS_DEPLOYMENT_TARGET="15.0"
export CC_aarch64_apple_ios="$(xcrun --sdk iphoneos --find clang)"
export AR_aarch64_apple_ios="$(xcrun --sdk iphoneos --find ar)"
export CFLAGS_aarch64_apple_ios="-isysroot ${SDK_PATH} -mios-version-min=15.0"

echo "==> Building Rust core staticlib (libducklingweb.a) for aarch64-apple-ios..."
cargo build --release --lib --target aarch64-apple-ios

BUILD_DIR="dist/ios-build"
PAYLOAD_DIR="${BUILD_DIR}/Payload"
APP_DIR="${PAYLOAD_DIR}/ducklingWeb.app"
rm -rf "$BUILD_DIR"
mkdir -p "$APP_DIR"

echo "==> Compiling Swift iOS app and linking libducklingweb.a..."
xcrun --sdk iphoneos swiftc \
  -O \
  -target arm64-apple-ios15.0 \
  -sdk "$SDK_PATH" \
  -import-objc-header ios/DucklingWeb/DucklingBridge.h \
  ios/DucklingWeb/AppDelegate.swift \
  ios/DucklingWeb/NativeBridge.swift \
  ios/DucklingWeb/BrowserViewController.swift \
  target/aarch64-apple-ios/release/libducklingweb.a \
  -framework UIKit \
  -framework WebKit \
  -framework Foundation \
  -framework CoreGraphics \
  -framework Security \
  -lsqlite3 \
  -lz \
  -o "${APP_DIR}/ducklingWeb"

chmod +x "${APP_DIR}/ducklingWeb"
cp ios/DucklingWeb/Info.plist "${APP_DIR}/Info.plist"

echo "==> Generating iOS App Icons from assets/Duck.png..."
sips -z 120 120 assets/Duck.png --out "${APP_DIR}/AppIcon60x60@2x.png" >/dev/null
sips -z 180 180 assets/Duck.png --out "${APP_DIR}/AppIcon60x60@3x.png" >/dev/null
sips -z 152 152 assets/Duck.png --out "${APP_DIR}/AppIcon76x76@2x.png" >/dev/null
sips -z 167 167 assets/Duck.png --out "${APP_DIR}/AppIcon83.5x83.5@2x.png" >/dev/null

echo "==> Ad-hoc signing iOS bundle (ready for AltStore / SideStore / Sideloadly / TrollStore)..."
codesign --force --deep --sign - "${APP_DIR}" || true

echo "==> Packaging dist/ducklingWeb-ios-universal.ipa..."
rm -f dist/ducklingWeb-ios-universal.ipa
(cd "$BUILD_DIR" && zip -r -y "../ducklingWeb-ios-universal.ipa" Payload >/dev/null)
rm -rf "$BUILD_DIR"

echo "==> iOS IPA build complete:"
ls -lh dist/ducklingWeb-ios-universal.ipa
