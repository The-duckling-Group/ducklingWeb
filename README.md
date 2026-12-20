# ducklingWeb (Native Rust Browser)

> **Schneller, privater und vollständig anpassbarer Full-Stack Webbrowser in Rust** für **Apple macOS (Universal)**, **iOS / iPadOS (.ipa Sideload)**, **Web App (PWA)**, **DucklingOS / Arch Linux (KDE Plasma Wayland & X11)**, **Windows 10/11** und **Android (Universal APK)**.  
> Entwickelt von **The duckling Group** — [github.com/The-duckling-Group/ducklingWeb](https://github.com/The-duckling-Group/ducklingWeb)

---

## Kernfunktionen (1:1 auf macOS, iOS, Web PWA, Windows, Arch Linux / KDE Plasma & Android)

### 1. Native Multi-WebView Engine (Ohne Electron-Overhead)
- **Apple macOS (Apple Silicon M1–M4 & Intel):** Native Universal Binary (`ducklingWeb.app` / `.dmg`) auf Basis von Apple `WKWebView` inkl. Finder-Integration, macOS Browser-Importer und `Cmd`-Tastenkürzeln — komplett **ohne Mac App Store** nutzbar.
- **Apple iOS & iPadOS (iPhone & iPad):** Native Swift + `WKWebView` App gekoppelt mit dem geteilten Rust-Kern (`libducklingweb.a` via C-ABI FFI) als `ducklingWeb-ios-universal.ipa` — kostenlos ohne App Store über **AltStore**, **SideStore**, **Sideloadly** oder **TrollStore** installierbar.
- **Apple & Universal Web App (PWA):** Vollständige, offline-fähige Web-Edition (`ducklingWeb-web-pwa.zip`) für Safari („Zum Home-Bildschirm“) und jeden Browser mit Multi-Tabs, Gruppen, allen 13 Themes, `userChrome.css`, Duckling Shield, Side-KI (Gemini Direct API), Extension Studio, lokalem Tresor und JSON-Profil-Sync.
- **Windows:** Native Microsoft WebView2 (Chromium/Edge-Rendering inkl. DRM/PlayReady/Widevine & Autoplay für Netflix, Disney+, YouTube, Twitch).
- **Arch Linux & DucklingOS (KDE Plasma):** Native WebKitGTK 4.1 Engine mit GTK3-Fixed Multi-View-Koordinator, DMA-BUF Hardwarebeschleunigung auf KWin Wayland/X11, `GTK_USE_PORTAL=1` für native KDE Dolphin Dateidialoge sowie aktivierten Encrypted Media (EME) & MediaSource (MSE) Erweiterungen.
- **Android (8.0+ / API 26–35):** Nativer Rust-Browser-Kern (`libducklingweb.so` via JNI für `arm64-v8a`, `armeabi-v7a` & `x86_64`) gekoppelt mit Android Chromium System-WebView inkl. EME/Widevine DRM, Vollbild-Video, Desktop-/Mobil-Umschalter pro Tab, System-Browser-Intent-Registrierung und Touch-optimierter Chrome-Leiste.

### 2. Erweiterungen: Echte Firefox `.xpi` & Eigene Erweiterungen (Extension Studio)
- **Firefox Add-ons (`.xpi`) & Chrome (`.crx`):** Direkt per URL von `addons.mozilla.org`, per 1-Klick-Installer (Dark Reader, uBlock Origin, Return YouTube Dislike, SponsorBlock) oder als lokale Datei installierbar – auch mobil auf Android & iOS!
- **Vollständige WebExtension-Runtime:** Globale `window.browser` / `self.browser` & `chrome.*` API (`runtime.sendMessage`, `runtime.onMessage`, `storage.local`, `i18n.getMessage` inkl. `_locales`-Auflösung, `tabs`, `GM_*` Userscript-Funktionen).
- **Integriertes Extension Studio (`duckling://extensions`):** Eigene Browser-Erweiterungen mit JavaScript, CSS und URL-Match-Mustern direkt im Browser erstellen, live testen und jederzeit bearbeiten.

### 3. Modernes Control Center (`duckling://settings`) & Side-KI
- **Side-KI Panel (`Gemini Direct API`, `Gemini Web`, `Duck.ai`, `ChatGPT`, `Claude`, `Perplexity`):** Inkl. 1-Klick Seitenkontext-Analyse.
- **Tab-Management:** Tab-Gruppen mit Farben, Anpinnen, Audio-Mute pro Tab, Privater Modus, Fav-Sessions und automatischer RAM-Tab-Sleep.
- **Duckling Shield & HTTPS-First:** Integrierter Tracker-/Ad-Blocker (Navigation, Subresources, `fetch` & `sendBeacon`), Smart-Redirect-Unwrapper und HTTPS-First-Upgrade.
- **13 Themes + Eigene Benutzerfarben + Live `userChrome.css`:** Volle optische Anpassbarkeit wie in Firefox inkl. Wasser-Ripple-Startseite & eigenem Hintergrundbild.
- **Optionales Duckling Account System & Cloud-Sync (Clerk OAuth — `accounts.ducklingos.me`):** Melde dich nach Wahl an, um Browser-Einstellungen, Themes, `userChrome.css`, Fav-Tabs, gespeicherte Sessions und eigene Erweiterungen nahtlos zwischen macOS, iOS, Windows, Arch Linux / DucklingOS und Android zu synchronisieren. Ohne Anmeldung bleibt der Browser zu 100 % offline & lokal; lokale Passwörter, Download-Pfade und API-Keys verlassen niemals dein Gerät.
- **100% Lokale Datenhaltung:** Passwörter, Einstellungen, Fav-Tabs, Downloads (mit Pause/Fortsetzen via HTTP-Range) und Chronik liegen lokal auf dem Gerät.

---

## Installation & Build

### 0. Apple (macOS, iOS / iPadOS & Web App — Ohne App Store!)

- **macOS (Apple Silicon & Intel):** Lade `ducklingWeb-macos-universal.dmg` (oder `.zip`) aus den [GitHub Releases](https://github.com/The-duckling-Group/ducklingWeb/releases) herunter, ziehe `ducklingWeb.app` in `Programme` und starte beim ersten Mal per Rechtsklick → **Öffnen**.
- **iOS / iPadOS (Native App `.ipa`):** Lade `ducklingWeb-ios-universal.ipa` aus den [GitHub Releases](https://github.com/The-duckling-Group/ducklingWeb/releases) herunter und installiere sie kostenlos über **AltStore**, **SideStore**, **Sideloadly** oder **TrollStore**.
- **Web App / PWA (iPhone, iPad, Mac & alle Browser):** Öffne direkt **[https://the-duckling-group.github.io/ducklingWeb/](https://the-duckling-group.github.io/ducklingWeb/)** in Safari → **Teilen (□↑) → Zum Home-Bildschirm** (kein Download, kein Entpacken, kein PC nötig!). Alternativ für Offline-Hosting: `ducklingWeb-web-pwa.zip` aus den [GitHub Releases](https://github.com/The-duckling-Group/ducklingWeb/releases) (inkl. 1-Klick-Starter `Start-ducklingWeb-macOS.command` für macOS).

Selbst bauen auf macOS:
```bash
./macos/build-macos.sh   # -> dist/ducklingWeb-macos-universal.dmg & .zip
./ios/build-ipa.sh       # -> dist/ducklingWeb-ios-universal.ipa
./web/build-web.sh       # -> dist/ducklingWeb-web-pwa.zip
```

---

### 1. Android (Smartphone & Tablet — Universal APK)

Lade die signierte Universal-APK (`arm64-v8a`, `armeabi-v7a`, `x86_64`) direkt aus den [GitHub Releases](https://github.com/The-duckling-Group/ducklingWeb/releases) herunter und installiere sie auf deinem Android-Gerät.

Oder selbst aus dem Quellcode kompilieren:
```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
chmod +x android/build-apk.sh
./android/build-apk.sh
# Signierte APK liegt unter: dist/ducklingWeb-android-universal.apk
```

---

### 2. Windows 10 / 11

Lade das aktuelle Windows-Release (`ducklingweb.exe` + `WebView2Loader.dll` bzw. das Release-ZIP) direkt aus den [GitHub Releases](https://github.com/The-duckling-Group/ducklingWeb/releases) oder starte die im Hauptverzeichnis enthaltene Version:
```powershell
.\ducklingweb.exe
```

Oder jederzeit selbst kompilieren:
```powershell
cargo build --release --bin ducklingweb
```
*(Das `build.rs`-Skript kopiert die benötigte `WebView2Loader.dll` automatisch neben die ausführbare Datei.)*

---

### 3. Arch Linux / DucklingOS (mit KDE Plasma)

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
cargo build --release --bin ducklingweb
./target/release/ducklingweb
```

---

## Projektstruktur

```text
ducklingWeb/
├── android/
│   ├── build-apk.sh          # Reproduzierbarer Universal-APK-Builder (cargo-ndk + aapt2 + d8 + apksigner)
│   └── app/src/main/         # Android Manifest, NativeBridge (JNI) & Multi-WebView MainActivity
├── arch/
│   ├── PKGBUILD              # Arch Linux / DucklingOS Paket-Build (inkl. KDE & GStreamer-Abhängigkeiten)
│   ├── install-arch.sh       # 1-Befehl Build- & Installationsskript für Arch Linux / KDE Plasma
│   ├── ducklingweb.sh        # KDE Plasma Wayland/X11 Launcher (GTK_USE_PORTAL=1 & DMA-BUF)
│   └── ducklingweb.desktop   # Desktop-Eintrag für KDE Application Launcher
├── assets/                   # Originale Duckling Logos & Grafiken
├── src/
│   ├── main.rs               # Desktop Event-Loop, Multi-WebView-Layout & IPC-Koordinator
│   ├── lib.rs                # Geteilter Rust-Kern & Android cdylib Entry-Point
│   ├── android_bridge.rs     # Vollständiger Rust-Android-Browserkern & JNI-Exports
│   ├── engine.rs             # Desktop Plattform-Abstraktion (Windows WebView2 & Linux WebKitGTK)
│   ├── extensions.rs         # Firefox .xpi, Chrome .crx, Userscript & Custom Extension Studio Engine
│   ├── privacy.rs            # Duckling Shield Tracker-Blocker, Smart-Redirect-Unwrapper & HTTPS-First
│   ├── tabs.rs               # Tab-Management (Pinning, Gruppen, Stummschalten, RAM-Tab-Sleep)
│   ├── omnibox.rs            # Globaler Suchverlauf, URL-Auflösung & Suchmaschinen-Shortcuts
│   ├── downloads.rs          # Multithreaded Download-Manager mit Pause/Fortsetzen
│   ├── importer.rs           # Profil-Importer für Firefox, LibreWolf, Chrome, Edge, Brave, Vivaldi
│   ├── store.rs              # 100% lokale JSON-Persistenz (Settings, Passwords, Bookmarks, History)
│   ├── account.rs            # Optionales Duckling Account System & Clerk OAuth Cloud-Sync (accounts.ducklingos.me)
│   └── ui/                   # Interne Browser-Oberflächen (Desktop & Mobile Chrome, Newtab, Settings, KI...)
├── build.rs                  # Automatische Bereitstellung der WebView2Loader.dll unter Windows
├── Cargo.toml                # Rust-Crate-Konfiguration (Desktop Binary + Android Native Library)
└── README.md
```

---
*by The duckling Group*
