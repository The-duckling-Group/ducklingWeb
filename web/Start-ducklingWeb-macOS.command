#!/usr/bin/env bash
set -euo pipefail
DIR="$(cd "$(dirname "$0")" && pwd)"
PORT=8765
echo "Starte ducklingWeb Web Edition auf http://localhost:${PORT} ..."
(sleep 1 && open "http://localhost:${PORT}") &
if command -v python3 >/dev/null 2>&1; then
  exec python3 -m http.server "$PORT" --directory "$DIR"
elif command -v npx >/dev/null 2>&1; then
  exec npx --yes serve -l "$PORT" "$DIR"
else
  open "${DIR}/index.html"
fi
