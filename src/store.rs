use crate::events::DownloadStatus;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomColors {
    pub enabled: bool,
    pub bg_tabstrip: String,
    pub bg_chrome: String,
    pub bg_surface: String,
    pub bg_page: String,
    pub text: String,
    pub accent: String,
}

impl Default for CustomColors {
    fn default() -> Self {
        Self {
            enabled: false,
            bg_tabstrip: "#0a0f18".into(),
            bg_chrome: "#111826".into(),
            bg_surface: "#161f30".into(),
            bg_page: "#0c121e".into(),
            text: "#e7eef8".into(),
            accent: "#00d2ff".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LandingPageSettings {
    pub show_clock: bool,
    pub show_search: bool,
    pub show_favorites: bool,
    pub show_browser_tiles: bool,
    pub water_ripple_enabled: bool,
    pub custom_bg_enabled: bool,
    pub custom_bg_mime: String,
    pub custom_bg_blur: u32,
    pub custom_bg_dim: u32,
    pub show_hero_logo: bool,
    pub hero_title: String,
}

impl Default for LandingPageSettings {
    fn default() -> Self {
        Self {
            show_clock: false,
            show_search: true,
            show_favorites: true,
            show_browser_tiles: false,
            water_ripple_enabled: true,
            custom_bg_enabled: false,
            custom_bg_mime: String::new(),
            custom_bg_blur: 0,
            custom_bg_dim: 32,
            show_hero_logo: true,
            hero_title: "ducklingWeb".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceSettings {
    pub tab_sleep_minutes: u32,
    pub hardware_acceleration: bool,
    pub reduce_animations: bool,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            tab_sleep_minutes: 15,
            hardware_acceleration: true,
            reduce_animations: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub provider: String,
    pub gemini_api_key: String,
    pub gemini_model: String,
    pub sidebar_width: u32,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: "gemini".into(),
            gemini_api_key: String::new(),
            gemini_model: "gemini-2.5-flash".into(),
            sidebar_width: 390,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    pub search_engine: String,
    pub homepage: String,
    pub tracker_blocker: bool,
    pub https_first: bool,
    pub clear_on_exit: bool,
    pub save_passwords: bool,
    pub show_bookmarks_bar: bool,
    pub show_browser_shortcut_buttons: bool,
    pub cyan_frame: bool,
    pub compact_tabs: bool,
    pub theme: String,
    pub custom_css: String,
    pub download_dir: String,
    pub total_blocked: u64,
    pub total_https_upgraded: u64,
    pub custom_colors: CustomColors,
    pub landing: LandingPageSettings,
    pub performance: PerformanceSettings,
    pub ai: AiSettings,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        let default_dl = dirs::download_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .to_string_lossy()
            .to_string();

        Self {
            search_engine: "duckduckgo".into(),
            homepage: "duckling://newtab".into(),
            tracker_blocker: true,
            https_first: true,
            clear_on_exit: false,
            save_passwords: true,
            show_bookmarks_bar: true,
            show_browser_shortcut_buttons: false,
            cyan_frame: true,
            compact_tabs: false,
            theme: "duckling-cyan".into(),
            custom_css: String::new(),
            download_dir: default_dl,
            total_blocked: 0,
            total_https_upgraded: 0,
            custom_colors: CustomColors::default(),
            landing: LandingPageSettings::default(),
            performance: PerformanceSettings::default(),
            ai: AiSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    pub favicon: String,
    #[serde(default)]
    pub folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTabRef {
    pub title: String,
    pub url: String,
    pub favicon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTabCollection {
    pub id: String,
    pub name: String,
    pub tabs: Vec<SavedTabRef>,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub favicon: String,
    pub timestamp: u64,
    #[serde(default = "default_visit_count")]
    pub visit_count: u32,
}

fn default_visit_count() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPassword {
    pub id: String,
    pub origin: String,
    pub username: String,
    pub password: String,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: String,
    pub filename: String,
    pub url: String,
    pub path: String,
    pub total_bytes: Option<u64>,
    pub received_bytes: u64,
    pub speed_bps: u64,
    pub status: DownloadStatus,
    pub started_at: u64,
    #[serde(default)]
    pub error: Option<String>,
}

/// Zentraler lokaler Datenspeicher von ducklingWeb.
/// Alle Browser-Daten (Einstellungen, Passwörter, Chronik, Lesezeichen, Downloads und Sessions)
/// werden ausschließlich lokal auf dem Dateisystem des Geräts gespeichert
/// (unter `%LOCALAPPDATA%\ducklingweb` auf Windows bzw. `~/.local/share/ducklingweb` auf Linux).
/// Es existieren keinerlei Telemetrie, Cloud-Sync oder externe Server-Abfragen.
pub struct BrowserStore {
    pub base_dir: PathBuf,
    pub settings: BrowserSettings,
    pub bookmarks: Vec<Bookmark>,
    pub collections: Vec<SavedTabCollection>,
    pub history: Vec<HistoryEntry>,
    pub passwords: Vec<SavedPassword>,
    pub downloads: Vec<DownloadRecord>,
}

impl BrowserStore {
    pub fn load() -> Self {
        let base_dir = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ducklingweb");
        Self::load_from_dir(base_dir, None)
    }

    pub fn load_from_dir(base_dir: PathBuf, default_download_dir: Option<PathBuf>) -> Self {
        let _ = fs::create_dir_all(&base_dir);

        let mut settings: BrowserSettings =
            Self::read_json(&base_dir.join("settings.json")).unwrap_or_default();
        if let Some(dl) = default_download_dir {
            if settings.download_dir.is_empty() || settings.download_dir == "." {
                settings.download_dir = dl.to_string_lossy().to_string();
            }
        }

        let bookmarks: Vec<Bookmark> = Self::read_json(&base_dir.join("bookmarks.json"))
            .unwrap_or_else(Self::default_bookmarks);

        let collections: Vec<SavedTabCollection> =
            Self::read_json(&base_dir.join("tab_collections.json")).unwrap_or_default();

        let history: Vec<HistoryEntry> =
            Self::read_json(&base_dir.join("history.json")).unwrap_or_default();

        let passwords: Vec<SavedPassword> =
            Self::read_json(&base_dir.join("passwords.json")).unwrap_or_default();

        let mut downloads: Vec<DownloadRecord> =
            Self::read_json(&base_dir.join("downloads.json")).unwrap_or_default();
        for d in &mut downloads {
            if d.status == DownloadStatus::Downloading {
                d.status = DownloadStatus::Paused;
                d.speed_bps = 0;
            }
        }

        let store = Self {
            base_dir,
            settings,
            bookmarks,
            collections,
            history,
            passwords,
            downloads,
        };
        store.save_settings();
        store.save_bookmarks();
        store
    }

    pub fn profile_dir(&self, name: &str) -> PathBuf {
        let dir = self.base_dir.join("profiles").join(name);
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn custom_bg_path(&self) -> PathBuf {
        self.base_dir.join("custom_bg.bin")
    }

    pub fn save_custom_bg(&mut self, bytes: &[u8], mime: &str) {
        if fs::write(self.custom_bg_path(), bytes).is_ok() {
            self.settings.landing.custom_bg_enabled = true;
            self.settings.landing.custom_bg_mime = mime.to_string();
            self.save_settings();
        }
    }

    pub fn clear_custom_bg(&mut self) {
        let _ = fs::remove_file(self.custom_bg_path());
        self.settings.landing.custom_bg_enabled = false;
        self.settings.landing.custom_bg_mime.clear();
        self.save_settings();
    }

    pub fn save_settings(&self) {
        Self::write_json(&self.base_dir.join("settings.json"), &self.settings);
    }

    pub fn save_bookmarks(&self) {
        Self::write_json(&self.base_dir.join("bookmarks.json"), &self.bookmarks);
    }

    pub fn save_collections(&self) {
        Self::write_json(&self.base_dir.join("tab_collections.json"), &self.collections);
    }

    pub fn save_history(&self) {
        Self::write_json(&self.base_dir.join("history.json"), &self.history);
    }

    pub fn save_passwords(&self) {
        Self::write_json(&self.base_dir.join("passwords.json"), &self.passwords);
    }

    pub fn save_downloads(&self) {
        Self::write_json(&self.base_dir.join("downloads.json"), &self.downloads);
    }

    pub fn save_collection(&mut self, name: String, tabs: Vec<SavedTabRef>) {
        if tabs.is_empty() {
            return;
        }
        let now = unix_now();
        let clean_name = if name.trim().is_empty() {
            format!("Fav-Session ({})", self.collections.len() + 1)
        } else {
            name.trim().to_string()
        };
        self.collections.insert(
            0,
            SavedTabCollection {
                id: format!("col-{now}-{}", self.collections.len()),
                name: clean_name,
                tabs,
                created_at: now,
            },
        );
        self.save_collections();
    }

    pub fn delete_collection(&mut self, id: &str) {
        self.collections.retain(|c| c.id != id);
        self.save_collections();
    }

    pub fn add_history(&mut self, url: &str, title: &str, favicon: Option<&str>) {
        if url.is_empty() || url.starts_with("duckling://") || url.starts_with("about:") {
            return;
        }
        let resolved_title = if title.trim().is_empty() {
            url.to_string()
        } else {
            title.trim().to_string()
        };
        let resolved_icon = favicon
            .filter(|f| !f.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| favicon_url_for(url));

        let now = unix_now();
        let existing_visits = if let Some(idx) = self.history.iter().position(|h| h.url == url) {
            let v = self.history[idx].visit_count.saturating_add(1);
            self.history.remove(idx);
            v
        } else {
            1
        };

        self.history.insert(
            0,
            HistoryEntry {
                id: format!("{now}-{}", self.history.len()),
                title: resolved_title,
                url: url.to_string(),
                favicon: resolved_icon,
                timestamp: now,
                visit_count: existing_visits,
            },
        );
        self.history.truncate(3000);
        self.save_history();
    }

    pub fn update_history_favicon(&mut self, url: &str, favicon: &str) {
        if favicon.is_empty() {
            return;
        }
        let mut changed = false;
        for entry in self.history.iter_mut().take(40) {
            if entry.url == url && entry.favicon != favicon {
                entry.favicon = favicon.to_string();
                changed = true;
            }
        }
        if changed {
            self.save_history();
        }
        let mut bm_changed = false;
        for bm in &mut self.bookmarks {
            if bm.url == url && bm.favicon != favicon {
                bm.favicon = favicon.to_string();
                bm_changed = true;
            }
        }
        if bm_changed {
            self.save_bookmarks();
        }
    }

    pub fn import_bookmarks_dedup(&mut self, items: Vec<(String, String, Option<String>)>) -> usize {
        let mut existing: HashSet<String> =
            self.bookmarks.iter().map(|b| b.url.clone()).collect();
        let mut added = 0usize;
        let now = unix_now();
        for (idx, (title, url, icon)) in items.into_iter().enumerate() {
            if url.is_empty()
                || (!url.starts_with("http://") && !url.starts_with("https://"))
                || !existing.insert(url.clone())
            {
                continue;
            }
            let favicon = icon
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| favicon_url_for(&url));
            self.bookmarks.push(Bookmark {
                id: format!("imp-{now}-{idx}"),
                title: if title.trim().is_empty() {
                    url.clone()
                } else {
                    title.trim().to_string()
                },
                url,
                favicon,
                folder: "Importiert".into(),
            });
            added += 1;
        }
        if added > 0 {
            self.save_bookmarks();
        }
        added
    }

    pub fn import_history_dedup(&mut self, items: Vec<(String, String, u64, u32)>) -> usize {
        let mut existing: HashSet<String> = self.history.iter().map(|h| h.url.clone()).collect();
        let mut added = 0usize;
        for (idx, (url, title, ts, visits)) in items.into_iter().enumerate() {
            if url.is_empty()
                || (!url.starts_with("http://") && !url.starts_with("https://"))
                || !existing.insert(url.clone())
            {
                continue;
            }
            let favicon = favicon_url_for(&url);
            self.history.push(HistoryEntry {
                id: format!("imph-{ts}-{idx}"),
                title: if title.trim().is_empty() {
                    url.clone()
                } else {
                    title.trim().to_string()
                },
                url,
                favicon,
                timestamp: if ts == 0 { unix_now() } else { ts },
                visit_count: visits.max(1),
            });
            added += 1;
        }
        if added > 0 {
            self.history.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
            self.history.truncate(3000);
            self.save_history();
        }
        added
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.save_history();
    }

    pub fn remove_history_entry(&mut self, id: &str) {
        self.history.retain(|h| h.id != id);
        self.save_history();
    }

    pub fn toggle_bookmark(&mut self, url: &str, title: &str, favicon: Option<&str>) -> bool {
        if let Some(pos) = self.bookmarks.iter().position(|b| b.url == url) {
            self.bookmarks.remove(pos);
            self.save_bookmarks();
            false
        } else {
            let icon = favicon
                .filter(|f| !f.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| favicon_url_for(url));
            self.bookmarks.push(Bookmark {
                id: format!("bm-{}", unix_now()),
                title: if title.trim().is_empty() {
                    url.to_string()
                } else {
                    title.trim().to_string()
                },
                url: url.to_string(),
                favicon: icon,
                folder: "Favoriten".into(),
            });
            self.save_bookmarks();
            true
        }
    }

    pub fn ensure_bookmark(&mut self, url: &str, title: &str, favicon: Option<&str>) {
        if !self.is_bookmarked(url) {
            self.toggle_bookmark(url, title, favicon);
        }
    }

    pub fn remove_bookmark(&mut self, id_or_url: &str) -> bool {
        let initial_len = self.bookmarks.len();
        self.bookmarks.retain(|b| b.id != id_or_url && b.url != id_or_url);
        if self.bookmarks.len() != initial_len {
            self.save_bookmarks();
            true
        } else {
            false
        }
    }

    pub fn update_bookmark(&mut self, id: &str, new_title: &str, new_url: &str) -> bool {
        let trimmed_url = new_url.trim().to_string();
        if trimmed_url.is_empty() {
            return false;
        }
        let trimmed_title = if new_title.trim().is_empty() {
            trimmed_url.clone()
        } else {
            new_title.trim().to_string()
        };

        if let Some(bm) = self.bookmarks.iter_mut().find(|b| b.id == id || b.url == id) {
            bm.title = trimmed_title;
            if bm.url != trimmed_url {
                bm.url = trimmed_url.clone();
                bm.favicon = favicon_url_for(&trimmed_url);
            }
            self.save_bookmarks();
            true
        } else {
            false
        }
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn upsert_password(&mut self, origin: String, username: String, password: String) {
        let now = unix_now();
        if let Some(existing) = self
            .passwords
            .iter_mut()
            .find(|p| p.origin == origin && p.username == username)
        {
            existing.password = password;
            existing.updated_at = now;
        } else {
            self.passwords.insert(
                0,
                SavedPassword {
                    id: format!("pw-{now}-{}", self.passwords.len()),
                    origin,
                    username,
                    password,
                    updated_at: now,
                },
            );
        }
        self.save_passwords();
    }

    pub fn delete_password(&mut self, id: &str) {
        self.passwords.retain(|p| p.id != id);
        self.save_passwords();
    }

    fn read_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Option<T> {
        let data = fs::read_to_string(path).ok()?;
        serde_json::from_str(&data).ok()
    }

    fn write_json<T: Serialize>(path: &PathBuf, data: &T) {
        if let Ok(json) = serde_json::to_string_pretty(data) {
            let _ = fs::write(path, json);
        }
    }

    fn default_bookmarks() -> Vec<Bookmark> {
        vec![
            Bookmark {
                id: "bm-ddg".into(),
                title: "DuckDuckGo".into(),
                url: "https://duckduckgo.com".into(),
                favicon: "https://duckduckgo.com/favicon.ico".into(),
                folder: "Favoriten".into(),
            },
            Bookmark {
                id: "bm-arch".into(),
                title: "Arch Wiki".into(),
                url: "https://wiki.archlinux.org".into(),
                favicon: "https://wiki.archlinux.org/favicon.ico".into(),
                folder: "Favoriten".into(),
            },
            Bookmark {
                id: "bm-gh".into(),
                title: "GitHub".into(),
                url: "https://github.com".into(),
                favicon: "https://github.githubassets.com/favicons/favicon.svg".into(),
                folder: "Favoriten".into(),
            },
            Bookmark {
                id: "bm-rust".into(),
                title: "Rust Lang".into(),
                url: "https://www.rust-lang.org".into(),
                favicon: "https://www.rust-lang.org/static/images/favicon-32x32.png".into(),
                folder: "Favoriten".into(),
            },
        ]
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn favicon_url_for(page_url: &str) -> String {
    if page_url.starts_with("duckling://") || page_url.starts_with("http://duckling.app") {
        return "/assets/Duck.png".to_string();
    }
    if let Ok(parsed) = Url::parse(page_url) {
        if let Some(host) = parsed.host_str() {
            return format!("https://www.google.com/s2/favicons?domain={host}&sz=64");
        }
    }
    String::new()
}
