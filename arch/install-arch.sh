#!/usr/bin/env bash
set -euo pipefail

# Duckling Web — 1-Click Native Build & Installer for Arch Linux / DucklingOS (KDE Plasma)
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

echo "==> [Duckling Web] Prüfe und installiere Arch Linux / KDE Plasma Abhängigkeiten..."
sudo pacman -S --needed --noconfirm \
  base-devel rust cargo pkgconf clang \
  webkit2gtk-4.1 gtk3 glib2 openssl sqlite \
  gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav \
  xdg-desktop-portal-kde xdg-utils

echo "==> [Duckling Web] Kompiliere nativen Release-Build (1:1 zum Windows-Build)..."
cd "${ROOT_DIR}"
cargo build --release

echo "==> [Duckling Web] Installiere Systemdateien für DucklingOS / KDE Plasma..."
sudo install -dm755 /usr/bin
sudo install -dm755 /usr/share/applications
sudo install -dm755 /usr/share/pixmaps
sudo install -dm755 /usr/share/icons/hicolor/256x256/apps

sudo install -m755 "${ROOT_DIR}/target/release/ducklingweb" /usr/bin/ducklingweb-bin
sudo install -m755 "${SCRIPT_DIR}/ducklingweb.sh" /usr/bin/ducklingweb
sudo install -m644 "${SCRIPT_DIR}/ducklingweb.desktop" /usr/share/applications/ducklingweb.desktop
sudo install -m644 "${ROOT_DIR}/assets/Duck.png" /usr/share/pixmaps/ducklingweb.png
sudo install -m644 "${ROOT_DIR}/assets/Duck.png" /usr/share/icons/hicolor/256x256/apps/ducklingweb.png

echo "==> [Duckling Web] Fertig! Starte mit 'ducklingweb' oder über das KDE Plasma Anwendungsmenü."
