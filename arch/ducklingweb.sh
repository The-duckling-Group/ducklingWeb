#!/usr/bin/env bash
# Duckling Web — Arch Linux / DucklingOS (KDE Plasma Wayland & X11) Launcher

# Use native KDE Plasma xdg-desktop-portal (Dolphin file dialogs, KDE theme integration)
export GTK_USE_PORTAL=1

# Enable smooth hardware-accelerated rendering on KDE KWin Wayland & X11
if [[ "${XDG_SESSION_TYPE}" == "wayland" ]]; then
  export GDK_BACKEND="wayland,x11"
  export WEBKIT_DISABLE_DMABUF_RENDERER="${WEBKIT_DISABLE_DMABUF_RENDERER:-0}"
else
  export GDK_BACKEND="x11"
fi

if [[ -x "/usr/bin/ducklingweb-bin" ]]; then
  exec /usr/bin/ducklingweb-bin "$@"
else
  SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  exec "${SCRIPT_DIR}/../target/release/ducklingweb" "$@"
fi
