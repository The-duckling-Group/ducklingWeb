#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> Packaging ducklingWeb Web App (PWA)..."
STAGE_DIR="dist/ducklingWeb-web-pwa"
rm -rf "$STAGE_DIR" dist/ducklingWeb-web-pwa.zip
mkdir -p "${STAGE_DIR}/assets"

cp web/index.html web/styles.css web/app.js web/manifest.webmanifest web/sw.js web/Start-ducklingWeb-macOS.command "${STAGE_DIR}/"
chmod +x "${STAGE_DIR}/Start-ducklingWeb-macOS.command"
cp assets/Duck.png "${STAGE_DIR}/assets/Duck.png"
cp assets/Duck_20260627114158.png "${STAGE_DIR}/assets/Duck_pond.png"
cp ios/README-iOS.txt "${STAGE_DIR}/README-Apple-Web.txt"

(cd dist && zip -r "ducklingWeb-web-pwa.zip" "ducklingWeb-web-pwa" >/dev/null)

echo "==> Web App (PWA) bundle complete:"
ls -lh dist/ducklingWeb-web-pwa.zip
