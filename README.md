# ducklingWeb (Native Rust Browser)

> **Schneller, privater und vollständig anpassbarer Full-Stack Webbrowser in 100% Rust** für **DucklingOS / Arch Linux (KDE Plasma Wayland & X11)** und **Windows 10/11**.  
> Entwickelt von **The duckling Group** — [github.com/The-duckling-Group/ducklingWeb](https://github.com/The-duckling-Group/ducklingWeb)

---

## Kernfunktionen (1:1 auf Windows & Arch Linux / KDE Plasma)

### 1. Native Multi-WebView Engine (Ohne Electron-Overhead)
- **Windows:** Native Microsoft WebView2 (Chromium/Edge-Rendering inkl. DRM/PlayReady/Widevine & Autoplay für Netflix, Disney+, YouTube, Twitch).
- **Arch Linux & DucklingOS (KDE Plasma):** Native WebKitGTK 4.1 Engine mit GTK3-Fixed Multi-View-Koordinator, DMA-BUF Hardwarebeschleunigung auf KWin Wayland/X11, `GTK_USE_PORTAL=1` für native KDE Dolphin Dateidialoge sowie aktivierten Encrypted Media (EME) & MediaSource (MSE) Erweiterungen.

### 2. Erweiterungen: Echte Firefox `.xpi` & Eigene Erweiterungen (Extension Studio)
- **Firefox Add-ons (`.xpi`) & Chrome (`.crx`):** Direkt per URL von `addons.mozilla.org`, per 1-Klick-Installer (Dark Reader, uBlock Origin, Return YouTube Dislike, SponsorBlock) oder als lokale Datei installierbar.
- **Vollständige WebExtension-Runtime:** Globale `window.browser` / `self.browser` & `chrome.*` API (`runtime.sendMessage`, `runtime.onMessage`, `storage.local`, `i18n.getMessage` inkl. `_locales`-Auflösung, `tabs`, `GM_*` Userscript-Funktionen).
- **Integriertes Extension Studio (`duckling://extensions`):** Eigene Browser-Erweiterungen mit JavaScript, CSS und URL-Match-Mustern direkt im Browser erstellen, live testen und jederzeit bearbeiten.

### 3. Modernes Control Center (`duckling://settings`)
- **Live-Einstellungssuche:** Durchsucht alle Kategorien in Echtzeit.
- **Fav-Tabs & Favoriten-Manager:** Eigener Bereich zum Umbenennen, URL-Anpassen, Filtern, Öffnen und Löschen von Fav-Tabs.
- **Startseiten-Konfigurator:** Eigenes Hintergrundbild mit Blur- & Dimming-Regler, an-/abschaltbarer Wasser-Ripple-Effekt, Uhrzeit sowie ein-/ausblendbares `ducklingWeb`-Branding.
- **13 Themes + Eigene Benutzerfarben + Live `userChrome.css`:** Volle optische Anpassbarkeit wie in Firefox.
- **100% Lokale Datenhaltung:** Passwörter, Einstellungen, Fav-Tabs und Chronik liegen ausschließlich lokal auf dem Gerät.

---

## Installation & Build

### 1. Arch Linux / DucklingOS (mit KDE Plasma)

#### Option A: 1-Klick Build & Installation
```bash
git clone https://github.com/The-duckling-Group/ducklingWeb.git
cd ducklingWeb
chmod +x arch/install-arch.sh
./arch/install-arch.sh
```

#### Option B: Über Arch `PKGBUILD` (`makepkg`)
```bash
cd arch
makepkg -si
```

#### Option C: Direkt mit Cargo kompilieren & starten
```bash
sudo pacman -S --needed base-devel rust cargo pkgconf clang webkit2gtk-4.1 gtk3 glib2 openssl sqlite gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav
cargo build --release
./target/release/ducklingweb
```

---

### 2. Windows 10 / 11

Die vorkompilierte Release-Version (`ducklingweb.exe` + `WebView2Loader.dll`) liegt direkt im Hauptverzeichnis bereit:
```powershell
.\ducklingweb.exe
```

Oder jederzeit selbst kompilieren:
```powershell
cargo build --release
```
*(Das `build.rs`-Skript kopiert die benötigte `WebView2Loader.dll` automatisch neben die ausführbare Datei.)*

---

## Projektstruktur

```text
ducklingWeb/
├── arch/
│   ├── PKGBUILD              # Arch Linux / DucklingOS Paket-Build (inkl. KDE & GStreamer-Abhängigkeiten)
│   ├── install-arch.sh       # 1-Befehl Build- & Installationsskript für Arch Linux / KDE Plasma
│   ├── ducklingweb.sh        # KDE Plasma Wayland/X11 Launcher (GTK_USE_PORTAL=1 & DMA-BUF)
│   └── ducklingweb.desktop   # Desktop-Eintrag für KDE Application Launcher
├── assets/                   # Originale Duckling Logos & Grafiken
├── src/
│   ├── main.rs               # Event-Loop, Multi-WebView-Layout & IPC-Koordinator
│   ├── engine.rs             # 1:1 Plattform-Abstraktion (Windows WebView2 & Linux WebKitGTK/GTK Fixed)
│   ├── extensions.rs         # Firefox .xpi, Chrome .crx, Userscript & Custom Extension Studio Engine
│   ├── privacy.rs            # Duckling Shield Tracker-Blocker, Smart-Redirect-Unwrapper & HTTPS-First
│   ├── tabs.rs               # Tab-Management (Pinning, Gruppen, Stummschalten, RAM-Tab-Sleep)
│   ├── omnibox.rs            # Globaler Suchverlauf, URL-Auflösung & Suchmaschinen-Shortcuts
│   ├── downloads.rs          # Multithreaded Download-Manager mit Pause/Fortsetzen
│   ├── importer.rs           # Profil-Importer für Firefox, LibreWolf, Chrome, Edge, Brave, Vivaldi
│   ├── store.rs              # 100% lokale JSON-Persistenz (Settings, Passwords, Bookmarks, History)
│   ├── account.rs            # Vorbereiteter Hintergrund-Connector für das zukünftige Duckling Account System
│   └── ui/                   # Interne Browser-Oberflächen (chrome, newtab, settings, extensions, ai, ...)
├── build.rs                  # Automatische Bereitstellung der WebView2Loader.dll unter Windows
├── Cargo.toml                # Rust-Crate-Konfiguration
└── README.md
```

---
*by The duckling Group*
