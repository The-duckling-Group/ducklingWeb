#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod account;
mod downloads;
mod engine;
mod events;
mod extensions;
mod importer;
mod omnibox;
mod privacy;
mod store;
mod tabs;
mod ui;

use crate::account::DucklingAccountConnector;
use crate::downloads::DownloadManager;
use crate::engine::WebEngine;
use crate::events::{BrowserEvent, DownloadStatus, IpcSource};
use crate::extensions::ExtensionManager;
use crate::omnibox::SEARCH_ENGINES;
use crate::privacy::{HttpsDecision, PrivacyManager};
use crate::store::{
    favicon_url_for, unix_now, Bookmark, BrowserSettings, BrowserStore, DownloadRecord, SavedTabRef,
};
use crate::tabs::{default_title_for, TabGroup, TabManager, TabSnapshot};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};
use wry::{Rect, WebView};

const MENU_PANEL_WIDTH: f64 = 272.0;
const AI_HEADER_HEIGHT: f64 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightPanelMode {
    None,
    VerticalMenu,
    AiSidebar,
}

#[derive(Debug, Clone, Serialize)]
struct PendingPasswordPrompt {
    origin: String,
    username: String,
    #[serde(skip_serializing)]
    password: String,
}

#[derive(Serialize)]
struct ChromeStatePayload<'a> {
    tabs: Vec<TabSnapshot>,
    groups: Vec<TabGroup>,
    active_tab_id: u64,
    can_reopen_closed: bool,
    bookmarks: &'a [Bookmark],
    settings: &'a BrowserSettings,
    engines: &'static [omnibox::SearchEngineInfo],
    active_downloads: usize,
    pending_password: Option<&'a PendingPasswordPrompt>,
    account: Value,
}

struct BrowserApp {
    store: BrowserStore,
    account: DucklingAccountConnector,
    extensions: ExtensionManager,
    privacy: Arc<RwLock<PrivacyManager>>,
    download_dir: Arc<RwLock<String>>,
    custom_bg_meta: Arc<RwLock<(PathBuf, String)>>,
    proxy: EventLoopProxy<BrowserEvent>,
    downloads: DownloadManager,
    tabs: TabManager,
    engine: WebEngine,
    chrome_webview: WebView,
    drawer_height: f64,
    right_panel: RightPanelMode,
    menu_webview: Option<WebView>,
    ai_header_webview: Option<WebView>,
    ai_webview: Option<WebView>,
    ai_webview_provider: String,
    pending_ai_auto_prompt: Option<String>,
    pending_password: Option<PendingPasswordPrompt>,
    native_download_ids: HashMap<String, String>,
    last_import_msg: String,
    last_ext_status: Option<(String, bool)>,
}

impl BrowserApp {
    fn new(
        event_loop: &EventLoop<BrowserEvent>,
        proxy: EventLoopProxy<BrowserEvent>,
        store: BrowserStore,
    ) -> wry::Result<Self> {
        let privacy = Arc::new(RwLock::new(PrivacyManager::new(
            store.settings.tracker_blocker,
            store.settings.https_first,
        )));
        let download_dir = Arc::new(RwLock::new(store.settings.download_dir.clone()));
        let custom_bg_meta = Arc::new(RwLock::new((
            store.custom_bg_path(),
            store.settings.landing.custom_bg_mime.clone(),
        )));

        let chrome_dir = store.profile_dir("chrome");
        let normal_dir = store.profile_dir("default");
        let incognito_dir = store.profile_dir("incognito");
        let account = DucklingAccountConnector::load(&store.base_dir);
        let extensions = ExtensionManager::load(&store.base_dir);

        let bg_for_proto = Arc::clone(&custom_bg_meta);
        let protocol_handler = Arc::new(move |uri: &str| {
            let guard = bg_for_proto.read().ok();
            ui::resolve_duckling_protocol_with_bg(uri, guard.as_deref())
        });

        let mut engine = WebEngine::new(
            event_loop,
            chrome_dir,
            normal_dir,
            incognito_dir,
            Arc::clone(&privacy),
            Arc::clone(&download_dir),
            protocol_handler,
        )?;

        let initial_chrome_h = calc_base_chrome_height(&store.settings);
        let chrome_webview = engine.build_chrome_webview(initial_chrome_h)?;

        // Background ticker to sleep inactive tabs when performance mode enables tab sleep
        let sleep_proxy = proxy.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(30));
            if sleep_proxy.send_event(BrowserEvent::SleepCheckTick).is_err() {
                break;
            }
        });

        let mut app = Self {
            store,
            account,
            extensions,
            privacy,
            download_dir,
            custom_bg_meta,
            downloads: DownloadManager::new(proxy.clone()),
            proxy,
            tabs: TabManager::new(),
            engine,
            chrome_webview,
            drawer_height: 0.0,
            right_panel: RightPanelMode::None,
            menu_webview: None,
            ai_header_webview: None,
            ai_webview: None,
            ai_webview_provider: String::new(),
            pending_ai_auto_prompt: None,
            pending_password: None,
            native_download_ids: HashMap::new(),
            last_import_msg: String::new(),
            last_ext_status: None,
        };

        let start_url = app.store.settings.homepage.clone();
        let bounds = app.content_bounds();
        let engine_start = ui::initial_engine_url(&start_url);
        let tab_id = app.tabs.open_tab(
            &mut app.engine,
            &engine_start,
            Some(&default_title_for(&start_url, false)),
            Some(&favicon_url_for(&start_url)),
            false,
            false,
            None,
            bounds,
            true,
        )?;
        if let Some(tab) = app.tabs.tab_mut(tab_id) {
            tab.url = start_url;
        }
        app.sync_layout();
        if app.account.state.connected && app.account.state.sync_prefs.auto_sync {
            app.trigger_account_pull(false, None);
        }
        Ok(app)
    }

    fn base_chrome_height(&self) -> f64 {
        calc_base_chrome_height(&self.store.settings)
    }

    fn right_panel_width(&self, win_w: f64) -> f64 {
        match self.right_panel {
            RightPanelMode::None => 0.0,
            RightPanelMode::VerticalMenu => MENU_PANEL_WIDTH.min((win_w * 0.45).max(200.0)),
            RightPanelMode::AiSidebar => {
                (self.store.settings.ai.sidebar_width as f64).clamp(280.0, (win_w * 0.55).max(300.0))
            }
        }
    }

    fn content_bounds(&self) -> Rect {
        let (win_w, win_h) = self.engine.logical_window_size();
        let chrome_total = self.base_chrome_height() + self.drawer_height;
        let rw = self.right_panel_width(win_w);
        let content_w = (win_w - rw).max(220.0);
        WebEngine::make_rect(0.0, chrome_total, content_w, (win_h - chrome_total).max(80.0))
    }

    fn sync_layout(&self) {
        let (win_w, win_h) = self.engine.logical_window_size();
        let chrome_total = self.base_chrome_height() + self.drawer_height;
        self.engine.set_webview_bounds(
            &self.chrome_webview,
            WebEngine::make_rect(0.0, 0.0, win_w, chrome_total),
        );

        let rw = self.right_panel_width(win_w);
        let content_w = (win_w - rw).max(220.0);
        let panel_h = (win_h - chrome_total).max(80.0);

        if let Some(menu) = &self.menu_webview {
            let show = self.right_panel == RightPanelMode::VerticalMenu;
            if show {
                self.engine.set_webview_bounds(
                    menu,
                    WebEngine::make_rect(content_w, chrome_total, rw, panel_h),
                );
            }
            self.engine.set_webview_visible(menu, show);
        }

        let show_ai = self.right_panel == RightPanelMode::AiSidebar;
        if let Some(ah) = &self.ai_header_webview {
            if show_ai {
                self.engine.set_webview_bounds(
                    ah,
                    WebEngine::make_rect(content_w, chrome_total, rw, AI_HEADER_HEIGHT),
                );
            }
            self.engine.set_webview_visible(ah, show_ai);
        }
        if let Some(av) = &self.ai_webview {
            if show_ai {
                self.engine.set_webview_bounds(
                    av,
                    WebEngine::make_rect(
                        content_w,
                        chrome_total + AI_HEADER_HEIGHT,
                        rw,
                        (panel_h - AI_HEADER_HEIGHT).max(80.0),
                    ),
                );
            }
            self.engine.set_webview_visible(av, show_ai);
        }

        self.tabs.resize_visible(&self.engine, self.content_bounds());
    }

    fn sync_chrome(&self) {
        let snap = self.tabs.snapshot();
        let active_downloads = self
            .store
            .downloads
            .iter()
            .filter(|d| d.status == DownloadStatus::Downloading)
            .count();

        let payload = ChromeStatePayload {
            tabs: snap.tabs,
            groups: snap.groups,
            active_tab_id: snap.active_tab_id,
            can_reopen_closed: snap.can_reopen_closed,
            bookmarks: &self.store.bookmarks,
            settings: &self.store.settings,
            engines: SEARCH_ENGINES,
            active_downloads,
            pending_password: self.pending_password.as_ref(),
            account: self.account.status_snapshot(),
        };
        if let Ok(json) = serde_json::to_string(&payload) {
            let js = format!("window.__duckling && window.__duckling.syncState({json});");
            let _ = self.chrome_webview.evaluate_script(&js);
        }

        self.sync_side_panels_state();
    }

    fn sync_side_panels_state(&self) {
        let active_tab = self.tabs.active_tab();
        let is_incog = active_tab.map(|t| t.is_incognito).unwrap_or(false);
        let zoom = active_tab.map(|t| t.zoom).unwrap_or(1.0);

        let payload = serde_json::json!({
            "settings": self.store.settings,
            "is_incognito": is_incog,
            "zoom": zoom,
            "account": self.account.status_snapshot(),
        });
        let Ok(json) = serde_json::to_string(&payload) else {
            return;
        };

        if let Some(menu) = &self.menu_webview {
            let js = format!("window.__ducklingMenu && window.__ducklingMenu.syncState({json});");
            let _ = menu.evaluate_script(&js);
        }
        if let Some(ah) = &self.ai_header_webview {
            let js = format!("window.__ducklingAiHeader && window.__ducklingAiHeader.syncState({json});");
            let _ = ah.evaluate_script(&js);
        }
        if self.ai_webview_provider == "gemini_api" {
            if let Some(av) = &self.ai_webview {
                let js = format!("window.__ducklingAi && window.__ducklingAi.syncState({json});");
                let _ = av.evaluate_script(&js);
            }
        }
    }

    fn toggle_right_panel(&mut self, target: RightPanelMode) {
        if self.right_panel == target {
            self.right_panel = RightPanelMode::None;
        } else {
            self.right_panel = target;
            match target {
                RightPanelMode::VerticalMenu => {
                    if self.menu_webview.is_none() {
                        let (win_w, win_h) = self.engine.logical_window_size();
                        let chrome_total = self.base_chrome_height() + self.drawer_height;
                        let bounds = WebEngine::make_rect(
                            (win_w - MENU_PANEL_WIDTH).max(200.0),
                            chrome_total,
                            MENU_PANEL_WIDTH,
                            (win_h - chrome_total).max(160.0),
                        );
                        if let Ok(wv) = self.engine.build_chrome_panel_webview(
                            "duckling://app/sidemenu",
                            bounds,
                            true,
                        ) {
                            self.menu_webview = Some(wv);
                        }
                    }
                }
                RightPanelMode::AiSidebar => {
                    let (win_w, win_h) = self.engine.logical_window_size();
                    let chrome_total = self.base_chrome_height() + self.drawer_height;
                    let rw = self.right_panel_width(win_w);
                    let x = (win_w - rw).max(220.0);
                    let panel_h = (win_h - chrome_total).max(80.0);

                    if self.ai_header_webview.is_none() {
                        let h_bounds = WebEngine::make_rect(x, chrome_total, rw, AI_HEADER_HEIGHT);
                        if let Ok(wv) = self.engine.build_chrome_panel_webview(
                            "duckling://app/aiheader",
                            h_bounds,
                            true,
                        ) {
                            self.ai_header_webview = Some(wv);
                        }
                    }

                    let desired = self.store.settings.ai.provider.clone();
                    if self.ai_webview.is_none() {
                        let initial = ai_provider_initial_url(&desired);
                        let v_bounds = WebEngine::make_rect(
                            x,
                            chrome_total + AI_HEADER_HEIGHT,
                            rw,
                            (panel_h - AI_HEADER_HEIGHT).max(80.0),
                        );
                        if let Ok(wv) = self.engine.build_ai_webview(&initial, v_bounds, true) {
                            self.ai_webview = Some(wv);
                            self.ai_webview_provider = desired;
                        }
                    } else if self.ai_webview_provider != desired {
                        self.switch_ai_provider(&desired);
                    }
                }
                RightPanelMode::None => {}
            }
        }
        self.sync_layout();
        self.sync_side_panels_state();
        self.sync_chrome();
    }

    fn switch_ai_provider(&mut self, provider: &str) {
        self.store.settings.ai.provider = provider.to_string();
        self.store.save_settings();

        if let Some(av) = &self.ai_webview {
            if self.ai_webview_provider != provider {
                let target = ai_provider_loadable_url(provider);
                let _ = av.load_url(&target);
                self.ai_webview_provider = provider.to_string();
            }
        }
        self.sync_side_panels_state();
    }

    fn push_page_data(&self, tab_id: u64) {
        let Some(tab) = self.tabs.tab(tab_id) else {
            return;
        };
        let Some(wv) = &tab.webview else {
            return;
        };
        if !tab.url.starts_with("duckling://") {
            return;
        }
        let base = tab.url.split(['?', '#']).next().unwrap_or(tab.url.as_str());

        let data = match base {
            "duckling://newtab" => serde_json::json!({
                "settings": self.store.settings,
                "bookmarks": self.store.bookmarks,
                "collections": self.store.collections,
                "engines": SEARCH_ENGINES,
                "account": self.account.status_snapshot(),
                "is_incognito": tab.is_incognito,
            }),
            "duckling://settings" => {
                let awake = self.tabs.tabs.iter().filter(|t| t.webview.is_some()).count();
                let sleeping = self.tabs.tabs.iter().filter(|t| t.is_sleeping).count();
                serde_json::json!({
                    "settings": self.store.settings,
                    "bookmarks": self.store.bookmarks,
                    "engines": SEARCH_ENGINES,
                    "passwords": self.store.passwords,
                    "detected_browsers": importer::detect_browsers(),
                    "tab_stats": { "awake": awake, "sleeping": sleeping },
                    "import_message": self.last_import_msg,
                    "account": self.account.status_snapshot(),
                    "is_incognito": tab.is_incognito,
                })
            }
            "duckling://downloads" => serde_json::json!({
                "settings": self.store.settings,
                "downloads": self.store.downloads,
                "is_incognito": tab.is_incognito,
            }),
            "duckling://history" | "duckling://bookmarks" => serde_json::json!({
                "settings": self.store.settings,
                "history": self.store.history,
                "bookmarks": self.store.bookmarks,
                "collections": self.store.collections,
                "is_incognito": tab.is_incognito,
            }),
            "duckling://extensions" => serde_json::json!({
                "settings": self.store.settings,
                "extensions": self.extensions.extensions,
                "status_message": self.last_ext_status.as_ref().map(|x| x.0.as_str()).unwrap_or(""),
                "status_error": self.last_ext_status.as_ref().map(|x| x.1).unwrap_or(false),
                "is_incognito": tab.is_incognito,
            }),
            _ => return,
        };

        if let Ok(json) = serde_json::to_string(&data) {
            let js = format!("window.__ducklingPage && window.__ducklingPage.init({json});");
            let _ = wv.evaluate_script(&js);
        }
    }

    fn refresh_open_internal_pages(&self, route: Option<&str>) {
        let ids: Vec<u64> = self
            .tabs
            .tabs
            .iter()
            .filter(|t| {
                let base = t.url.split(['?', '#']).next().unwrap_or(t.url.as_str());
                t.url.starts_with("duckling://") && route.map(|r| base == r).unwrap_or(true)
            })
            .map(|t| t.id)
            .collect();
        for id in ids {
            self.push_page_data(id);
        }
    }

    fn push_downloads_live(&self) {
        let Ok(json) = serde_json::to_string(&self.store.downloads) else {
            return;
        };
        let js = format!("window.__ducklingPage && window.__ducklingPage.updateDownloads({json});");
        for tab in &self.tabs.tabs {
            if tab.url == "duckling://downloads" {
                if let Some(wv) = &tab.webview {
                    let _ = wv.evaluate_script(&js);
                }
            }
        }
    }

    fn navigate_tab(&mut self, tab_id: u64, raw_input: &str) {
        let bounds = self.content_bounds();
        self.tabs.activate_tab(tab_id, &mut self.engine, bounds);

        let mut target = omnibox::resolve_input(raw_input, &self.store.settings.search_engine);
        let mut was_upgraded = false;

        if !target.starts_with("duckling://") {
            let guard = self.privacy.read().unwrap_or_else(|e| e.into_inner());
            if let HttpsDecision::Upgraded { to, .. } = guard.apply_https_first(&target) {
                target = to;
                was_upgraded = true;
            }
        }

        if was_upgraded {
            self.store.settings.total_https_upgraded += 1;
            self.store.save_settings();
        }

        let load_url = ui::loadable_engine_url(&target);
        if let Some(tab) = self.tabs.tab_mut(tab_id) {
            tab.url = target.clone();
            tab.title = default_title_for(&target, tab.is_incognito);
            tab.favicon = favicon_url_for(&target);
            tab.is_loading = !target.starts_with("duckling://");
            tab.https_upgraded = was_upgraded;
            tab.blocked_count = 0;
            tab.blocked_hosts.clear();
            if let Some(wv) = &tab.webview {
                let _ = wv.load_url(&load_url);
                let _ = wv.focus();
            }
        }
        self.drawer_height = 0.0;
        self.sync_layout();
        self.sync_chrome();
    }

    fn open_new_tab(&mut self, url: &str, incognito: bool, activate: bool) {
        let canonical = ui::canonical_url(url);
        let load_url = ui::initial_engine_url(&canonical);
        let bounds = self.content_bounds();
        if let Ok(id) = self.tabs.open_tab(
            &mut self.engine,
            &load_url,
            Some(&default_title_for(&canonical, incognito)),
            Some(&favicon_url_for(&canonical)),
            false,
            incognito,
            None,
            bounds,
            activate,
        ) {
            if let Some(t) = self.tabs.tab_mut(id) {
                t.url = canonical;
            }
        }
        self.drawer_height = 0.0;
        self.sync_layout();
        self.sync_chrome();
    }

    fn reload_active_tab(&mut self) {
        let bounds = self.content_bounds();
        let active_id = self.tabs.active_tab_id;
        self.tabs.activate_tab(active_id, &mut self.engine, bounds);

        if let Some(tab) = self.tabs.tab_mut(active_id) {
            let is_http = !tab.url.starts_with("duckling://");
            if let Some(wv) = &tab.webview {
                if is_http && tab.url.contains('#') {
                    let _ = wv.evaluate_script("location.reload()");
                } else {
                    let load_url = ui::loadable_engine_url(&tab.url);
                    let _ = wv.load_url(&load_url);
                }
                tab.is_loading = is_http;
            }
        }
        self.sync_chrome();
    }

    fn handle_event(&mut self, event: BrowserEvent) {
        match event {
            BrowserEvent::IpcMessage { source, payload } => {
                self.handle_ipc(source, &payload);
            }
            BrowserEvent::PageLoad {
                tab_id,
                started,
                url,
            } => {
                let canon = ui::canonical_url(&url);
                let mut record_history_args = None;
                let is_muted = self.tabs.tab(tab_id).map(|t| t.is_muted).unwrap_or(false);

                if let Some(tab) = self.tabs.tab_mut(tab_id) {
                    tab.url = canon.clone();
                    tab.is_loading = started && !canon.starts_with("duckling://");
                    if tab.favicon.is_empty() || started {
                        tab.favicon = favicon_url_for(&canon);
                    }
                    if started {
                        if let Some(wv) = &tab.webview {
                            let start_script = self.extensions.build_script_for_url_stage(&canon, "document_start");
                            if !start_script.is_empty() {
                                let _ = wv.evaluate_script(&start_script);
                            }
                        }
                    } else {
                        let is_incog = tab.is_incognito;
                        if let Some(wv) = &tab.webview {
                            if is_muted {
                                let _ = wv.evaluate_script(
                                    "window.__ducklingSetMuted && window.__ducklingSetMuted(true);",
                                );
                            }
                            let ext_script = self.extensions.build_script_for_url(&canon);
                            if !ext_script.is_empty() {
                                let _ = wv.evaluate_script(&ext_script);
                            }
                            if !is_incog && account::is_duckling_auth_host(&canon) {
                                let bundle = account::build_local_sync_bundle(
                                    &self.store,
                                    &self.extensions,
                                    &self.account.state.sync_prefs,
                                );
                                let bridge_js = account::build_portal_bridge_script(
                                    self.account.pending_portal_auth,
                                    self.account.state.connected,
                                    Some(&bundle),
                                );
                                let _ = wv.evaluate_script(&bridge_js);
                            }
                        }
                        if !is_incog {
                            record_history_args =
                                Some((canon.clone(), tab.title.clone(), tab.favicon.clone()));
                        }
                    }
                }

                if let Some((h_url, h_title, h_icon)) = record_history_args {
                    self.store.add_history(&h_url, &h_title, Some(&h_icon));
                }
                if !started {
                    if canon.starts_with("duckling://account/callback")
                        || canon.starts_with("duckling://auth/clerk/callback")
                    {
                        self.handle_account_callback_url(tab_id, &url);
                    } else if account::is_duckling_auth_host(&canon)
                        && self.account.pending_portal_auth
                    {
                        self.trigger_account_pull(true, Some(tab_id));
                    } else if canon.starts_with("duckling://") {
                        self.push_page_data(tab_id);
                    }
                }
                self.sync_chrome();
            }
            BrowserEvent::TitleChanged { tab_id, title } => {
                let clean = title.trim();
                let mut hist_update = None;
                if let Some(tab) = self.tabs.tab_mut(tab_id) {
                    if !clean.is_empty() {
                        tab.title = clean.to_string();
                        if !tab.is_incognito {
                            hist_update =
                                Some((tab.url.clone(), tab.title.clone(), tab.favicon.clone()));
                        }
                    }
                }
                if let Some((u, t, f)) = hist_update {
                    self.store.add_history(&u, &t, Some(&f));
                }
                self.sync_chrome();
            }
            BrowserEvent::OpenInNewTab { url, incognito } => {
                let mut target = url;
                {
                    let guard = self.privacy.read().unwrap_or_else(|e| e.into_inner());
                    if guard.match_tracker(&target).is_some() {
                        return;
                    }
                    if let HttpsDecision::Upgraded { to, .. } = guard.apply_https_first(&target) {
                        target = to;
                    }
                }
                self.open_new_tab(&target, incognito, true);
            }
            BrowserEvent::TrackerBlocked { tab_id, host } => {
                if let Some(tab) = self.tabs.tab_mut(tab_id) {
                    tab.blocked_count += 1;
                    if !tab.blocked_hosts.contains(&host) {
                        tab.blocked_hosts.push(host);
                    }
                }
                self.store.settings.total_blocked += 1;
                self.store.save_settings();
                self.sync_chrome();
            }
            BrowserEvent::HttpsUpgraded { tab_id, to_url } => {
                self.store.settings.total_https_upgraded += 1;
                self.store.save_settings();
                if let Some(tab) = self.tabs.tab_mut(tab_id) {
                    tab.https_upgraded = true;
                    tab.url = to_url.clone();
                    if let Some(wv) = &tab.webview {
                        let _ = wv.load_url(&to_url);
                    }
                }
                self.sync_chrome();
            }
            BrowserEvent::NativeDownloadStarted { url, file_path } => {
                let id = format!("ndl-{}-{}", unix_now(), self.store.downloads.len());
                let filename = file_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("download.bin")
                    .to_string();
                let record = DownloadRecord {
                    id: id.clone(),
                    filename,
                    url: url.clone(),
                    path: file_path.to_string_lossy().to_string(),
                    total_bytes: None,
                    received_bytes: 0,
                    speed_bps: 0,
                    status: DownloadStatus::Downloading,
                    started_at: unix_now(),
                    error: None,
                };
                self.native_download_ids.insert(url, id);
                self.store.downloads.insert(0, record);
                self.store.save_downloads();
                self.push_downloads_live();
                self.sync_chrome();
            }
            BrowserEvent::NativeDownloadFinished {
                url,
                file_path,
                success,
            } => {
                if let Some(id) = self.native_download_ids.remove(&url) {
                    if let Some(rec) = self.store.downloads.iter_mut().find(|d| d.id == id) {
                        if let Some(p) = file_path {
                            rec.path = p.to_string_lossy().to_string();
                            if let Ok(meta) = std::fs::metadata(&p) {
                                rec.received_bytes = meta.len();
                                rec.total_bytes = Some(meta.len());
                            }
                        }
                        rec.status = if success {
                            DownloadStatus::Completed
                        } else {
                            DownloadStatus::Failed
                        };
                        rec.speed_bps = 0;

                        if success {
                            let lower = rec.filename.to_ascii_lowercase();
                            if lower.ends_with(".xpi") || lower.ends_with(".crx") || lower.ends_with(".user.js") {
                                if let Ok(bytes) = std::fs::read(&rec.path) {
                                    if let Ok(ext) = self.extensions.install_from_bytes(&rec.filename, &bytes) {
                                        self.last_ext_status = Some((
                                            format!("Heruntergeladene Erweiterung '{}' (v{}) automatisch installiert.", ext.name, ext.version),
                                            false,
                                        ));
                                        self.refresh_open_internal_pages(Some("duckling://extensions"));
                                    }
                                }
                            }
                        }
                    }
                    self.store.save_downloads();
                    self.push_downloads_live();
                    self.sync_chrome();
                }
            }
            BrowserEvent::DownloadProgress {
                id,
                received_bytes,
                total_bytes,
                speed_bps,
                status,
                error,
            } => {
                let mut terminal_transition = false;
                if let Some(rec) = self.store.downloads.iter_mut().find(|d| d.id == id) {
                    terminal_transition = rec.status != status;
                    rec.received_bytes = received_bytes;
                    if total_bytes.is_some() {
                        rec.total_bytes = total_bytes;
                    }
                    rec.speed_bps = speed_bps;
                    rec.status = status;
                    rec.error = error;
                }
                if terminal_transition {
                    self.store.save_downloads();
                    self.sync_chrome();
                }
                self.push_downloads_live();
            }
            BrowserEvent::FaviconUpdated { tab_id, favicon } => {
                let mut page_url = None;
                if let Some(tab) = self.tabs.tab_mut(tab_id) {
                    if !tab.url.starts_with("duckling://") && !favicon.is_empty() {
                        tab.favicon = favicon.clone();
                        if !tab.is_incognito {
                            page_url = Some(tab.url.clone());
                        }
                    }
                }
                if let Some(u) = page_url {
                    self.store.update_history_favicon(&u, &favicon);
                }
                self.sync_chrome();
            }
            BrowserEvent::PageContextForAi {
                title,
                url,
                excerpt,
            } => {
                let auto_prompt = self.pending_ai_auto_prompt.take();
                if self.right_panel != RightPanelMode::AiSidebar {
                    self.toggle_right_panel(RightPanelMode::AiSidebar);
                }
                if self.store.settings.ai.provider == "gemini_api" {
                    if let Some(av) = &self.ai_webview {
                        let ctx = serde_json::json!({
                            "title": title,
                            "url": url,
                            "excerpt": excerpt,
                            "auto_prompt": auto_prompt,
                        });
                        if let Ok(json) = serde_json::to_string(&ctx) {
                            let js = format!(
                                "window.__ducklingAi && window.__ducklingAi.attachPageContext({json});"
                            );
                            let _ = av.evaluate_script(&js);
                        }
                    }
                } else if let Some(av) = &self.ai_webview {
                    let formatted = format!(
                        "Bitte analysiere folgende Webseite ({} - {}):\n\n{}",
                        title, url, excerpt
                    );
                    if let Ok(text_json) = serde_json::to_string(&formatted) {
                        let js = format!(
                            r#"(function(){{
                              const t = {text_json};
                              if (navigator.clipboard && navigator.clipboard.writeText) {{
                                navigator.clipboard.writeText(t).catch(function(){{}});
                              }}
                              const box = document.querySelector('rich-textarea .ql-editor, textarea, [contenteditable="true"]');
                              if (box) {{
                                if (box.tagName === 'TEXTAREA') {{
                                  box.value = t;
                                  box.dispatchEvent(new Event('input', {{ bubbles: true }}));
                                }} else {{
                                  box.textContent = t;
                                  box.dispatchEvent(new Event('input', {{ bubbles: true }}));
                                }}
                                box.focus();
                              }}
                            }})();"#,
                        );
                        let _ = av.evaluate_script(&js);
                    }
                }
            }
            BrowserEvent::AiReply {
                request_id,
                ok,
                text,
            } => {
                if self.ai_webview_provider == "gemini_api" {
                    if let Some(av) = &self.ai_webview {
                        let payload = serde_json::json!({
                            "request_id": request_id,
                            "ok": ok,
                            "text": text,
                        });
                        if let Ok(json) = serde_json::to_string(&payload) {
                            let js = format!(
                                "window.__ducklingAi && window.__ducklingAi.receiveReply({json});"
                            );
                            let _ = av.evaluate_script(&js);
                        }
                    }
                }
            }
            BrowserEvent::AccountSessionFetched {
                ok,
                is_initial_link,
                source_tab_id,
                client_cookie,
                session,
                error,
            } => {
                if ok {
                    if let Some(fetched) = session {
                        let was_connected = self.account.state.connected;
                        self.account
                            .apply_fetched_session(&fetched, Some(&client_cookie));

                        if let Some(bundle) = &fetched.cloud_bundle {
                            if is_initial_link
                                || bundle.updated_at > self.account.state.last_synced_bundle_at
                            {
                                let summary = account::apply_cloud_sync_bundle(
                                    bundle,
                                    &mut self.store,
                                    &mut self.extensions,
                                    &self.account.state.sync_prefs,
                                    is_initial_link,
                                );
                                self.account.state.last_synced_bundle_at = bundle.updated_at;
                                self.account.state.last_sync_at = Some(unix_now());
                                self.account.state.last_sync_status = summary;
                                self.account.save();
                                self.apply_settings_side_effects_no_push();
                                if is_initial_link {
                                    self.trigger_account_push();
                                }
                            } else {
                                self.account.state.last_sync_at = Some(unix_now());
                                self.account.state.last_sync_status =
                                    "Cloud-Stand ist aktuell".into();
                                self.account.save();
                            }
                        } else {
                            self.account.state.last_sync_status =
                                "Verbunden – erstelle initiales Cloud-Backup…".into();
                            self.account.save();
                            self.trigger_account_push();
                        }

                        if is_initial_link || !was_connected {
                            if let Some(tid) = source_tab_id {
                                let should_redirect = self
                                    .tabs
                                    .tab(tid)
                                    .map(|t| {
                                        account::is_duckling_auth_host(&t.url)
                                            || t.url.starts_with("duckling://account/callback")
                                            || t.url.starts_with("duckling://auth/clerk/callback")
                                    })
                                    .unwrap_or(false);
                                if should_redirect {
                                    self.navigate_tab(tid, "duckling://settings#account");
                                }
                            }
                        }
                    }
                } else if is_initial_link
                    && self.account.pending_portal_auth
                    && !self.account.state.connected
                {
                    self.account.state.last_sync_status =
                        "Warte auf Anmeldung im Duckling Account Portal…".into();
                    self.account.state.last_sync_error = None;
                    self.account.save();
                } else {
                    self.account.state.last_sync_error = error.clone();
                    if let Some(e) = error {
                        self.account.state.last_sync_status = format!("Sync-Hinweis: {e}");
                    }
                    self.account.save();
                }
                self.sync_chrome();
                self.refresh_open_internal_pages(None);
            }
            BrowserEvent::AccountPushFinished {
                ok,
                updated_at,
                rotated_cookie,
                error,
            } => {
                if ok {
                    if let Some(rot) = rotated_cookie.filter(|s| !s.is_empty()) {
                        self.account.state.clerk_client_cookie = Some(rot);
                    }
                    self.account.state.last_synced_bundle_at = updated_at;
                    self.account.state.last_sync_at = Some(unix_now());
                    self.account.state.last_sync_status =
                        "Mit Duckling Cloud synchronisiert".into();
                    self.account.state.last_sync_error = None;
                    self.account.save();
                } else {
                    self.account.state.last_sync_error = error.clone();
                    if let Some(e) = error {
                        self.account.state.last_sync_status = format!("Sync-Fehler: {e}");
                    }
                    self.account.save();
                }
                self.sync_chrome();
                self.refresh_open_internal_pages(Some("duckling://settings"));
                self.refresh_open_internal_pages(Some("duckling://newtab"));
            }
            BrowserEvent::AccountOAuthCodeReceived { code, state } => {
                let state_ok = self
                    .account
                    .pending_pkce_state
                    .as_deref()
                    .map(|expected| expected == state)
                    .unwrap_or(true);
                if !state_ok {
                    self.account.state.last_sync_error =
                        Some("Ungültiger OAuth-State beim Callback.".into());
                    self.account.save();
                    self.sync_chrome();
                    self.refresh_open_internal_pages(Some("duckling://settings"));
                    return;
                }
                let Some(verifier) = self.account.pending_pkce_verifier.take() else {
                    return;
                };
                self.account.pending_pkce_state = None;
                let clerk_api = self.account.clerk_api_base();
                let client_id = self.account.state.client_id.clone();
                let redirect_uri = self.account.state.redirect_uri.clone();
                let harvested_cookie = self.extract_clerk_cookie_from_any_tab().unwrap_or_default();
                let proxy = self.proxy.clone();

                std::thread::spawn(move || {
                    match account::exchange_oauth_pkce_code(
                        &clerk_api,
                        &client_id,
                        &redirect_uri,
                        &code,
                        &verifier,
                    ) {
                        Ok((mut sess, _access, _refresh)) => {
                            if !harvested_cookie.is_empty() {
                                if let Ok(full_sess) =
                                    account::fetch_clerk_client_session(&clerk_api, &harvested_cookie)
                                {
                                    sess = full_sess;
                                }
                            }
                            let _ = proxy.send_event(BrowserEvent::AccountSessionFetched {
                                ok: true,
                                is_initial_link: true,
                                source_tab_id: None,
                                client_cookie: harvested_cookie,
                                session: Some(sess),
                                error: None,
                            });
                        }
                        Err(err) => {
                            let _ = proxy.send_event(BrowserEvent::AccountSessionFetched {
                                ok: false,
                                is_initial_link: false,
                                source_tab_id: None,
                                client_cookie: String::new(),
                                session: None,
                                error: Some(err),
                            });
                        }
                    }
                });
            }
            BrowserEvent::SleepCheckTick => {
                let mins = self.store.settings.performance.tab_sleep_minutes as u64;
                if mins > 0 {
                    let slept = self.tabs.sleep_inactive_tabs(mins * 60);
                    if slept > 0 {
                        self.sync_chrome();
                        self.refresh_open_internal_pages(Some("duckling://settings"));
                    }
                }
            }
        }
    }

    fn handle_ipc(&mut self, source: IpcSource, payload: &str) {
        let Ok(val) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        let Some(cmd) = val.get("cmd").and_then(|v| v.as_str()) else {
            return;
        };

        let is_privileged = match source {
            IpcSource::Chrome | IpcSource::Sidebar => true,
            IpcSource::AiView => self.ai_webview_provider == "gemini_api",
            IpcSource::Tab(tid) => self
                .tabs
                .tab(tid)
                .map(|t| t.url.starts_with("duckling://"))
                .unwrap_or(false),
        };

        // Non-privileged telemetry / webpage messages
        match cmd {
            "favicon_detected" => {
                if let IpcSource::Tab(tid) = source {
                    if let Some(fav) = val.get("favicon").and_then(|v| v.as_str()) {
                        self.handle_event(BrowserEvent::FaviconUpdated {
                            tab_id: tid,
                            favicon: fav.to_string(),
                        });
                    }
                }
                return;
            }
            "tracker_blocked" => {
                if let IpcSource::Tab(tid) = source {
                    if let Some(host) = val.get("host").and_then(|v| v.as_str()) {
                        self.handle_event(BrowserEvent::TrackerBlocked {
                            tab_id: tid,
                            host: host.to_string(),
                        });
                    }
                }
                return;
            }
            "password_submitted" => {
                if let IpcSource::Tab(tid) = source {
                    let is_incog = self.tabs.tab(tid).map(|t| t.is_incognito).unwrap_or(true);
                    if !is_incog && self.store.settings.save_passwords {
                        let origin = val.get("origin").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let username = val.get("username").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let password = val.get("password").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        if !origin.is_empty() && !username.is_empty() && !password.is_empty() {
                            self.pending_password = Some(PendingPasswordPrompt {
                                origin,
                                username,
                                password,
                            });
                            self.sync_chrome();
                        }
                    }
                }
                return;
            }
            "shortcut" => {
                if let Some(action) = val.get("action").and_then(|v| v.as_str()) {
                    self.execute_shortcut(action);
                }
                return;
            }
            "ext_storage_set" => {
                if let (Some(ext_id), Some(key)) = (
                    val.get("ext_id").and_then(|v| v.as_str()),
                    val.get("key").and_then(|v| v.as_str()),
                ) {
                    if payload.len() <= 65_536 && !key.is_empty() {
                        let store_val = val.get("value").cloned().unwrap_or(Value::Null);
                        self.extensions
                            .set_storage_item(ext_id, key.to_string(), store_val);
                    }
                }
                return;
            }
            "__ai_page_context" => {
                if matches!(source, IpcSource::Tab(_)) {
                    let title = val.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let url = val.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let excerpt = val
                        .get("excerpt")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .chars()
                        .take(6000)
                        .collect();
                    self.handle_event(BrowserEvent::PageContextForAi {
                        title,
                        url,
                        excerpt,
                    });
                }
                return;
            }
            "duckling_account_portal_linked" => {
                if let IpcSource::Tab(tid) = source {
                    let allowed = self
                        .tabs
                        .tab(tid)
                        .map(|t| !t.is_incognito && account::is_duckling_auth_host(&t.url))
                        .unwrap_or(false);
                    if allowed {
                        if let Some(ck) = self
                            .extract_clerk_cookie_from_tab(tid)
                            .or_else(|| self.extract_clerk_cookie_from_any_tab())
                        {
                            self.account.state.clerk_client_cookie = Some(ck);
                        }
                        if let Some(bundle) = self.account.apply_portal_js_payload(&val) {
                            let summary = account::apply_cloud_sync_bundle(
                                &bundle,
                                &mut self.store,
                                &mut self.extensions,
                                &self.account.state.sync_prefs,
                                true,
                            );
                            self.account.state.last_synced_bundle_at = bundle.updated_at;
                            self.account.state.last_sync_at = Some(unix_now());
                            self.account.state.last_sync_status = summary;
                            self.account.save();
                            self.apply_settings_side_effects_no_push();
                        }
                        self.trigger_account_push();
                        if val
                            .get("redirect_to_settings")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            self.navigate_tab(tid, "duckling://settings#account");
                        } else {
                            self.sync_chrome();
                            self.refresh_open_internal_pages(None);
                        }
                    }
                }
                return;
            }
            _ => {}
        }

        if !is_privileged {
            return;
        }

        match cmd {
            "chrome_ready" => {
                self.sync_layout();
                self.sync_chrome();
            }
            "sidemenu_ready" | "ai_header_ready" => {
                self.sync_side_panels_state();
            }
            "set_drawer_height" => {
                let h = val.get("height").and_then(|v| v.as_f64()).unwrap_or(0.0);
                self.drawer_height = h.clamp(0.0, 440.0);
                self.sync_layout();
            }
            "toggle_right_panel" => {
                let mode = val.get("mode").and_then(|v| v.as_str()).unwrap_or("");
                let target = match mode {
                    "ai" => RightPanelMode::AiSidebar,
                    "menu" => RightPanelMode::VerticalMenu,
                    _ => RightPanelMode::None,
                };
                self.toggle_right_panel(target);
            }
            "close_right_panel" => {
                if self.right_panel != RightPanelMode::None {
                    self.right_panel = RightPanelMode::None;
                    self.sync_layout();
                    self.sync_chrome();
                }
            }
            "open_tab_switcher" => {
                let _ = self.chrome_webview.focus();
                let _ = self
                    .chrome_webview
                    .evaluate_script("window.__duckling && window.__duckling.openTabSwitcher();");
            }
            "get_page_data" => {
                match source {
                    IpcSource::Tab(tid) => self.push_page_data(tid),
                    IpcSource::AiView => self.sync_side_panels_state(),
                    _ => {}
                }
            }
            "omnibox_query" => {
                let q = val.get("query").and_then(|v| v.as_str()).unwrap_or("");
                let batch = omnibox::suggest(
                    q,
                    &self.store.bookmarks,
                    &self.store.history,
                    &self.store.settings.search_engine,
                );
                if let Ok(json) = serde_json::to_string(&batch) {
                    let js =
                        format!("window.__duckling && window.__duckling.showSuggestions({json});");
                    let _ = self.chrome_webview.evaluate_script(&js);
                }
            }
            "navigate" => {
                let input = val.get("input").and_then(|v| v.as_str()).unwrap_or("");
                let target_tab = match source {
                    IpcSource::Tab(tid) => tid,
                    _ => self.tabs.active_tab_id,
                };
                if target_tab != 0 {
                    self.navigate_tab(target_tab, input);
                }
            }
            "open_internal" => {
                let url = val
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("duckling://newtab");
                let tid = self.tabs.active_tab_id;
                if tid != 0 {
                    self.navigate_tab(tid, url);
                }
            }
            "open_in_new_tab" => {
                let url = val
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("duckling://newtab");
                let incog = val.get("incognito").and_then(|v| v.as_bool()).unwrap_or(false);
                self.open_new_tab(url, incog, true);
            }
            "new_tab" => {
                let incog = val.get("incognito").and_then(|v| v.as_bool()).unwrap_or(false);
                self.open_new_tab("duckling://newtab", incog, true);
            }
            "switch_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    let bounds = self.content_bounds();
                    self.tabs.activate_tab(id, &mut self.engine, bounds);
                    self.sync_chrome();
                }
            }
            "close_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    let bounds = self.content_bounds();
                    self.tabs.close_tab(id, &mut self.engine, bounds);
                    self.sync_chrome();
                }
            }
            "reopen_closed_tab" => {
                let bounds = self.content_bounds();
                if self.tabs.reopen_closed_tab(&mut self.engine, bounds) {
                    self.sync_layout();
                    self.sync_chrome();
                }
            }
            "pin_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    self.tabs.toggle_pin(id);
                    self.sync_chrome();
                }
            }
            "mute_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    self.tabs.toggle_mute(id);
                    self.sync_chrome();
                }
            }
            "duplicate_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    if let Some(src) = self.tabs.tab(id) {
                        let url = src.url.clone();
                        let incog = src.is_incognito;
                        self.open_new_tab(&url, incog, true);
                    }
                }
            }
            "create_group" => {
                let name = val
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Gruppe")
                    .to_string();
                let color = val
                    .get("color")
                    .and_then(|v| v.as_str())
                    .unwrap_or("#00d2ff")
                    .to_string();
                let tab_id = val.get("tab_id").and_then(|v| v.as_u64());
                self.tabs.create_group(name, color, tab_id);
                self.sync_chrome();
            }
            "assign_group" => {
                if let Some(tid) = val.get("tab_id").and_then(|v| v.as_u64()) {
                    let gid = val.get("group_id").and_then(|v| v.as_u64());
                    self.tabs.assign_to_group(tid, gid);
                    self.sync_chrome();
                }
            }
            "toggle_group" => {
                if let Some(gid) = val.get("group_id").and_then(|v| v.as_u64()) {
                    self.tabs.toggle_group_collapsed(gid);
                    self.sync_chrome();
                }
            }
            "update_group" => {
                if let Some(gid) = val.get("group_id").and_then(|v| v.as_u64()) {
                    let name = val.get("name").and_then(|v| v.as_str()).map(ToString::to_string);
                    let color = val
                        .get("color")
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string);
                    self.tabs.update_group(gid, name, color);
                    self.sync_chrome();
                }
            }
            "ungroup" => {
                if let Some(gid) = val.get("group_id").and_then(|v| v.as_u64()) {
                    self.tabs.ungroup(gid);
                    self.sync_chrome();
                }
            }
            "back" => {
                if let Some(tab) = self.tabs.active_tab() {
                    if let Some(wv) = &tab.webview {
                        let _ = wv.evaluate_script("history.back()");
                    }
                }
            }
            "forward" => {
                if let Some(tab) = self.tabs.active_tab() {
                    if let Some(wv) = &tab.webview {
                        let _ = wv.evaluate_script("history.forward()");
                    }
                }
            }
            "reload" => self.reload_active_tab(),
            "stop_loading" => {
                if let Some(tab) = self.tabs.active_tab_mut() {
                    if let Some(wv) = &tab.webview {
                        let _ = wv.evaluate_script("window.stop()");
                    }
                    tab.is_loading = false;
                }
                self.sync_chrome();
            }
            "home" => {
                let hp = self.store.settings.homepage.clone();
                let tid = self.tabs.active_tab_id;
                if tid != 0 {
                    self.navigate_tab(tid, &hp);
                }
            }
            "toggle_bookmark" => {
                if let Some(tab) = self.tabs.active_tab() {
                    let url = tab.url.clone();
                    let title = tab.title.clone();
                    let fav = tab.favicon.clone();
                    self.store.toggle_bookmark(&url, &title, Some(&fav));
                    self.sync_chrome();
                    self.refresh_open_internal_pages(Some("duckling://newtab"));
                    self.refresh_open_internal_pages(Some("duckling://bookmarks"));
                    self.maybe_auto_push_account();
                }
            }
            "save_tab_as_favorite" => {
                let target_id = val
                    .get("id")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(self.tabs.active_tab_id);
                if let Some(tab) = self.tabs.tab(target_id) {
                    let url = tab.url.clone();
                    let title = tab.title.clone();
                    let fav = tab.favicon.clone();
                    self.store.ensure_bookmark(&url, &title, Some(&fav));
                    self.sync_chrome();
                    self.refresh_open_internal_pages(Some("duckling://newtab"));
                    self.refresh_open_internal_pages(Some("duckling://bookmarks"));
                    self.maybe_auto_push_account();
                }
            }
            "save_active_tab_favorite" => {
                if let Some(tab) = self.tabs.active_tab() {
                    let url = tab.url.clone();
                    let title = tab.title.clone();
                    let fav = tab.favicon.clone();
                    self.store.ensure_bookmark(&url, &title, Some(&fav));
                    self.sync_chrome();
                    self.refresh_open_internal_pages(Some("duckling://newtab"));
                    self.refresh_open_internal_pages(Some("duckling://bookmarks"));
                    self.maybe_auto_push_account();
                }
            }
            "save_session_collection" => {
                let refs: Vec<SavedTabRef> = self
                    .tabs
                    .tabs
                    .iter()
                    .filter(|t| !t.is_incognito && !t.url.starts_with("duckling://newtab"))
                    .map(|t| SavedTabRef {
                        title: t.title.clone(),
                        url: t.url.clone(),
                        favicon: t.favicon.clone(),
                    })
                    .collect();
                let refs = if refs.is_empty() {
                    self.tabs
                        .tabs
                        .iter()
                        .map(|t| SavedTabRef {
                            title: t.title.clone(),
                            url: t.url.clone(),
                            favicon: t.favicon.clone(),
                        })
                        .collect()
                } else {
                    refs
                };
                let raw_name = val.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let col_name = if raw_name.is_empty() {
                    format!(
                        "Session {} ({} Tabs)",
                        self.store.collections.len() + 1,
                        refs.len()
                    )
                } else {
                    raw_name.to_string()
                };
                self.store.save_collection(col_name, refs);
                self.refresh_open_internal_pages(Some("duckling://newtab"));
                self.refresh_open_internal_pages(Some("duckling://bookmarks"));
                self.maybe_auto_push_account();
            }
            "restore_collection" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(col) = self.store.collections.iter().find(|c| c.id == id).cloned() {
                        for (idx, tab_ref) in col.tabs.iter().enumerate() {
                            self.open_new_tab(&tab_ref.url, false, idx == 0);
                        }
                    }
                }
            }
            "delete_collection" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    self.store.delete_collection(id);
                    self.refresh_open_internal_pages(Some("duckling://newtab"));
                    self.refresh_open_internal_pages(Some("duckling://bookmarks"));
                    self.maybe_auto_push_account();
                }
            }
            "add_bookmark_manual" => {
                let title = val.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let raw_url = val.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let url = omnibox::resolve_input(raw_url, &self.store.settings.search_engine);
                self.store.ensure_bookmark(&url, title, None);
                self.sync_chrome();
                self.refresh_open_internal_pages(None);
                self.maybe_auto_push_account();
            }
            "update_bookmark" => {
                let id = val.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let title = val.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let raw_url = val.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let url = if !raw_url.is_empty() {
                    omnibox::resolve_input(raw_url, &self.store.settings.search_engine)
                } else {
                    String::new()
                };
                if !id.is_empty() && !url.is_empty() {
                    self.store.update_bookmark(id, title, &url);
                    self.sync_chrome();
                    self.refresh_open_internal_pages(None);
                    self.maybe_auto_push_account();
                }
            }
            "remove_bookmark" => {
                let id = val.get("id").and_then(|v| v.as_str());
                let url = val.get("url").and_then(|v| v.as_str());
                if let Some(target) = id.or(url) {
                    self.store.remove_bookmark(target);
                    self.sync_chrome();
                    self.refresh_open_internal_pages(None);
                    self.maybe_auto_push_account();
                }
            }
            "clear_history" => {
                self.store.clear_history();
                self.refresh_open_internal_pages(Some("duckling://history"));
                self.refresh_open_internal_pages(Some("duckling://bookmarks"));
            }
            "remove_history_entry" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    self.store.remove_history_entry(id);
                    self.refresh_open_internal_pages(Some("duckling://history"));
                }
            }
            "toggle_tracker_blocker" => {
                self.store.settings.tracker_blocker = !self.store.settings.tracker_blocker;
                self.apply_settings_side_effects();
            }
            "toggle_https_first" => {
                self.store.settings.https_first = !self.store.settings.https_first;
                self.apply_settings_side_effects();
            }
            "allow_http_host" => {
                if let Some(h) = val.get("host").and_then(|v| v.as_str()) {
                    let mut guard = self.privacy.write().unwrap_or_else(|e| e.into_inner());
                    guard.allow_http_host(h);
                }
            }
            "set_search_engine" => {
                if let Some(key) = val.get("key").and_then(|v| v.as_str()) {
                    self.store.settings.search_engine = key.to_string();
                    self.apply_settings_side_effects();
                }
            }
            "upload_custom_bg" => {
                let mime = val.get("mime").and_then(|v| v.as_str()).unwrap_or("image/png");
                if let Some(b64) = val.get("data_base64").and_then(|v| v.as_str()) {
                    if let Ok(bytes) = BASE64.decode(b64) {
                        self.store.save_custom_bg(&bytes, mime);
                        {
                            let mut guard = self.custom_bg_meta.write().unwrap_or_else(|e| e.into_inner());
                            *guard = (
                                self.store.custom_bg_path(),
                                self.store.settings.landing.custom_bg_mime.clone(),
                            );
                        }
                        self.refresh_open_internal_pages(Some("duckling://newtab"));
                    }
                }
            }
            "clear_custom_bg" => {
                self.store.clear_custom_bg();
                {
                    let mut guard = self.custom_bg_meta.write().unwrap_or_else(|e| e.into_inner());
                    guard.1.clear();
                }
                self.refresh_open_internal_pages(Some("duckling://newtab"));
            }
            "update_settings" => {
                if let Some(next_val) = val.get("settings") {
                    if let Ok(mut parsed) =
                        serde_json::from_value::<BrowserSettings>(next_val.clone())
                    {
                        parsed.total_blocked = self.store.settings.total_blocked;
                        parsed.total_https_upgraded = self.store.settings.total_https_upgraded;
                        self.store.settings = parsed;
                        self.apply_settings_side_effects();
                    }
                }
            }
            "sleep_tabs_now" => {
                let slept = self.tabs.sleep_inactive_tabs(1);
                if slept > 0 {
                    self.sync_chrome();
                }
                self.refresh_open_internal_pages(Some("duckling://settings"));
            }
            "detect_browsers" => {
                let list = importer::detect_browsers();
                if let Ok(json) = serde_json::to_string(&list) {
                    if let Some(tab) = self.tabs.active_tab() {
                        if let Some(wv) = &tab.webview {
                            let js = format!(
                                "window.__ducklingPage && window.__ducklingPage.setDetectedBrowsers({json});"
                            );
                            let _ = wv.evaluate_script(&js);
                        }
                    }
                }
            }
            "import_browser_profile" => {
                let kind = val.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                let path = val
                    .get("profile_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let want_bm = val.get("bookmarks").and_then(|v| v.as_bool()).unwrap_or(true);
                let want_hist = val.get("history").and_then(|v| v.as_bool()).unwrap_or(true);

                let extracted =
                    importer::extract_from_profile(std::path::Path::new(path), kind, want_bm, want_hist);
                let bm_added = self.store.import_bookmarks_dedup(extracted.bookmarks);
                let hist_added = self.store.import_history_dedup(extracted.history);
                self.last_import_msg = format!(
                    "Import abgeschlossen: {bm_added} neue Lesezeichen, {hist_added} neue Verlaufseintraege."
                );
                self.sync_chrome();
                self.refresh_open_internal_pages(None);
                self.maybe_auto_push_account();
                if let Ok(msg_json) = serde_json::to_string(&self.last_import_msg) {
                    if let Some(tab) = self.tabs.active_tab() {
                        if let Some(wv) = &tab.webview {
                            let _ = wv.evaluate_script(&format!(
                                "window.__ducklingPage && window.__ducklingPage.setImportResult({msg_json});"
                            ));
                        }
                    }
                }
            }
            "import_bookmarks_file" => {
                let filename = val.get("filename").and_then(|v| v.as_str()).unwrap_or("");
                let content = val.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let lower = filename.to_ascii_lowercase();
                let parsed = if lower.ends_with(".html") || lower.ends_with(".htm") || content.contains("<DL>") {
                    importer::parse_bookmarks_html(content)
                } else {
                    importer::parse_chromium_bookmarks_json(content)
                };
                let added = self.store.import_bookmarks_dedup(parsed);
                self.last_import_msg =
                    format!("Datei-Import abgeschlossen: {added} neue Lesezeichen hinzugefuegt.");
                self.sync_chrome();
                self.refresh_open_internal_pages(None);
                self.maybe_auto_push_account();
                if let Ok(msg_json) = serde_json::to_string(&self.last_import_msg) {
                    if let Some(tab) = self.tabs.active_tab() {
                        if let Some(wv) = &tab.webview {
                            let _ = wv.evaluate_script(&format!(
                                "window.__ducklingPage && window.__ducklingPage.setImportResult({msg_json});"
                            ));
                        }
                    }
                }
            }
            "install_extension_url" => {
                let url = val.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
                match self.extensions.install_from_url(url) {
                    Ok(ext) => {
                        self.last_ext_status = Some((
                            format!("Erweiterung '{}' (v{}) erfolgreich installiert.", ext.name, ext.version),
                            false,
                        ));
                        self.maybe_auto_push_account();
                    }
                    Err(e) => self.last_ext_status = Some((e, true)),
                }
                self.refresh_open_internal_pages(Some("duckling://extensions"));
            }
            "install_extension_bytes" => {
                let filename = val
                    .get("filename")
                    .and_then(|v| v.as_str())
                    .unwrap_or("extension.xpi");
                let b64 = val.get("base64").and_then(|v| v.as_str()).unwrap_or("");
                match BASE64.decode(b64) {
                    Ok(bytes) => match self.extensions.install_from_bytes(filename, &bytes) {
                        Ok(ext) => {
                            self.last_ext_status = Some((
                                format!("Erweiterung '{}' (v{}) installiert.", ext.name, ext.version),
                                false,
                            ));
                            self.maybe_auto_push_account();
                        }
                        Err(e) => self.last_ext_status = Some((e, true)),
                    },
                    Err(_) => {
                        self.last_ext_status = Some(("Ungueltige Base64-Dateidaten.".into(), true));
                    }
                }
                self.refresh_open_internal_pages(Some("duckling://extensions"));
            }
            "install_extension_dir" => {
                let p = val.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
                match self.extensions.install_from_directory(std::path::Path::new(p)) {
                    Ok(ext) => {
                        self.last_ext_status = Some((
                            format!("Ordner-Erweiterung '{}' geladen.", ext.name),
                            false,
                        ));
                    }
                    Err(e) => self.last_ext_status = Some((e, true)),
                }
                self.refresh_open_internal_pages(Some("duckling://extensions"));
            }
            "toggle_extension" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    self.extensions.toggle(id);
                    self.last_ext_status = Some(("Erweiterungsstatus aktualisiert.".into(), false));
                    self.refresh_open_internal_pages(Some("duckling://extensions"));
                    self.maybe_auto_push_account();
                }
            }
            "remove_extension" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    self.extensions.remove(id);
                    self.last_ext_status = Some(("Erweiterung entfernt.".into(), false));
                    self.refresh_open_internal_pages(Some("duckling://extensions"));
                    self.maybe_auto_push_account();
                }
            }
            "save_custom_extension" => {
                let existing_id = val.get("id").and_then(|v| v.as_str());
                let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let version = val.get("version").and_then(|v| v.as_str()).unwrap_or("1.0.0");
                let description = val.get("description").and_then(|v| v.as_str()).unwrap_or("");
                let run_at = val
                    .get("run_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or("document_idle");
                let js_code = val.get("js").and_then(|v| v.as_str()).unwrap_or("");
                let css_code = val.get("css").and_then(|v| v.as_str()).unwrap_or("");
                let matches: Vec<String> = val
                    .get("matches")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(ToString::to_string))
                            .collect()
                    })
                    .unwrap_or_default();

                match self.extensions.save_custom_extension(
                    existing_id,
                    name,
                    version,
                    description,
                    matches,
                    run_at,
                    js_code,
                    css_code,
                ) {
                    Ok(ext) => {
                        self.last_ext_status = Some((
                            format!(
                                "Eigene Erweiterung '{}' (v{}) gespeichert und aktiviert.",
                                ext.name, ext.version
                            ),
                            false,
                        ));
                        self.maybe_auto_push_account();
                    }
                    Err(e) => self.last_ext_status = Some((e, true)),
                }
                self.refresh_open_internal_pages(Some("duckling://extensions"));
            }
            // Optional Duckling Account & Clerk OAuth Cloud Sync (https://accounts.ducklingos.me)
            "duckling_account_login" => {
                let mode = val.get("mode").and_then(|v| v.as_str()).unwrap_or("portal");
                let is_signup = mode == "signup";
                let prefer_pkce = mode == "oauth_pkce";
                if prefer_pkce
                    && !self.account.state.client_id.trim().is_empty()
                    && self
                        .account
                        .state
                        .redirect_uri
                        .starts_with("http://127.0.0.1:")
                {
                    self.start_oauth_loopback_listener();
                }
                let target_url = self
                    .account
                    .build_oauth_or_portal_url(prefer_pkce, is_signup);
                self.account.state.last_sync_status =
                    "Anmeldung im Browser-Tab geöffnet…".into();
                self.account.state.last_sync_error = None;
                self.account.save();
                self.drawer_height = 0.0;
                if self.right_panel == RightPanelMode::VerticalMenu {
                    self.right_panel = RightPanelMode::None;
                }
                self.open_new_tab(&target_url, false, true);
                self.refresh_open_internal_pages(Some("duckling://settings"));
            }
            "duckling_account_open_portal" => {
                let url = if self.account.state.connected {
                    self.account.portal_profile_url()
                } else {
                    self.account.portal_sign_in_url()
                };
                self.drawer_height = 0.0;
                if self.right_panel == RightPanelMode::VerticalMenu {
                    self.right_panel = RightPanelMode::None;
                }
                self.open_new_tab(&url, false, true);
            }
            "duckling_account_sync_now" => {
                let direction = val
                    .get("direction")
                    .and_then(|v| v.as_str())
                    .unwrap_or("auto");
                if let Some(ck) = self.extract_clerk_cookie_from_any_tab() {
                    self.account.state.clerk_client_cookie = Some(ck);
                    self.account.save();
                }
                match direction {
                    "push" => self.trigger_account_push(),
                    "pull" => self.trigger_account_pull(false, None),
                    _ => {
                        if self.account.state.connected {
                            self.trigger_account_push();
                        } else {
                            self.trigger_account_pull(true, None);
                        }
                    }
                }
            }
            "duckling_account_update_prefs" => {
                if let Some(p_val) = val.get("sync_prefs") {
                    if let Ok(prefs) =
                        serde_json::from_value::<account::SyncPreferences>(p_val.clone())
                    {
                        self.account.update_sync_prefs(prefs);
                        self.maybe_auto_push_account();
                    }
                }
                self.sync_chrome();
                self.refresh_open_internal_pages(Some("duckling://settings"));
            }
            "duckling_account_configure" => {
                let endpoint = val.get("endpoint_url").and_then(|v| v.as_str()).unwrap_or("");
                let clerk_api = val.get("clerk_api_url").and_then(|v| v.as_str());
                let client_id = val.get("client_id").and_then(|v| v.as_str());
                let redirect_uri = val.get("redirect_uri").and_then(|v| v.as_str());
                self.account
                    .set_endpoint(endpoint, clerk_api, client_id, redirect_uri);
                self.sync_chrome();
                self.refresh_open_internal_pages(Some("duckling://settings"));
            }
            "duckling_account_callback_hit" => {
                let href = val.get("href").and_then(|v| v.as_str()).unwrap_or("");
                let tid = match source {
                    IpcSource::Tab(id) => id,
                    _ => self.tabs.active_tab_id,
                };
                self.handle_account_callback_url(tid, href);
            }
            "duckling_account_logout" => {
                self.account.disconnect();
                self.sync_chrome();
                self.refresh_open_internal_pages(None);
            }
            "duckling_account_status" => {
                let snap = self.account.status_snapshot();
                if let Some(tab) = self.tabs.active_tab() {
                    if let Some(wv) = &tab.webview {
                        let js = format!(
                            "window.__ducklingAccountStatus && window.__ducklingAccountStatus({});",
                            snap
                        );
                        let _ = wv.evaluate_script(&js);
                    }
                }
            }
            "set_ai_provider" => {
                if let Some(p) = val.get("provider").and_then(|v| v.as_str()) {
                    self.switch_ai_provider(p);
                }
            }
            "save_ai_config" => {
                if let Some(k) = val.get("gemini_api_key").and_then(|v| v.as_str()) {
                    if !k.trim().is_empty() {
                        self.store.settings.ai.gemini_api_key = k.trim().to_string();
                    }
                }
                if let Some(m) = val.get("gemini_model").and_then(|v| v.as_str()) {
                    if !m.trim().is_empty() {
                        self.store.settings.ai.gemini_model = m.trim().to_string();
                    }
                }
                self.store.save_settings();
                self.sync_side_panels_state();
            }
            "ai_grab_page_context" => {
                self.pending_ai_auto_prompt = val
                    .get("auto_prompt")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string);
                if let Some(tab) = self.tabs.active_tab() {
                    if let Some(wv) = &tab.webview {
                        let _ = wv.evaluate_script(
                            r#"(function(){ if(window.ipc){ window.ipc.postMessage(JSON.stringify({ cmd: "__ai_page_context", title: document.title || "", url: location.href || "", excerpt: (document.body ? (document.body.innerText || "") : "").slice(0, 6000) })); } })();"#,
                        );
                    }
                }
            }
            "ai_send_prompt" => {
                let request_id = val
                    .get("request_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("req")
                    .to_string();
                let prompt = val
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let api_key = self.store.settings.ai.gemini_api_key.trim().to_string();
                let model = if self.store.settings.ai.gemini_model.is_empty() {
                    "gemini-2.5-flash".to_string()
                } else {
                    self.store.settings.ai.gemini_model.clone()
                };

                if api_key.is_empty() {
                    self.handle_event(BrowserEvent::AiReply {
                        request_id,
                        ok: false,
                        text: "Kein Gemini API-Key eingetragen. Klicke oben auf 'API-Setup' oder wechsle per Klick zu 'Gemini Web'.".into(),
                    });
                } else {
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let (ok, text) = call_gemini_api(&api_key, &model, &prompt);
                        let _ = proxy.send_event(BrowserEvent::AiReply {
                            request_id,
                            ok,
                            text,
                        });
                    });
                }
            }
            "confirm_save_password" => {
                let save = val.get("save").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(pw) = self.pending_password.take() {
                    if save {
                        self.store.upsert_password(pw.origin, pw.username, pw.password);
                        self.refresh_open_internal_pages(Some("duckling://settings"));
                    }
                }
                self.sync_chrome();
            }
            "add_password" => {
                let origin = val.get("origin").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let username = val.get("username").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let password = val.get("password").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if !origin.is_empty() && !username.is_empty() && !password.is_empty() {
                    self.store.upsert_password(origin, username, password);
                    self.refresh_open_internal_pages(Some("duckling://settings"));
                }
            }
            "delete_password" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    self.store.delete_password(id);
                    self.refresh_open_internal_pages(Some("duckling://settings"));
                }
            }
            "download_action" => {
                self.handle_download_action(&val);
            }
            "zoom" => {
                let delta = val
                    .get("delta")
                    .and_then(|v| v.as_f64())
                    .or_else(|| val.get("delta").and_then(|v| v.as_i64()).map(|i| if i == 0 { 0.0 } else if i > 0 { 0.1 } else { -0.1 }))
                    .unwrap_or(0.0);
                if let Some(tab) = self.tabs.active_tab_mut() {
                    tab.zoom = if delta == 0.0 {
                        1.0
                    } else {
                        (tab.zoom + delta).clamp(0.5, 2.5)
                    };
                    if let Some(wv) = &tab.webview {
                        let _ = wv.zoom(tab.zoom);
                    }
                }
                self.sync_side_panels_state();
            }
            "zoom_reset" => {
                if let Some(tab) = self.tabs.active_tab_mut() {
                    tab.zoom = 1.0;
                    if let Some(wv) = &tab.webview {
                        let _ = wv.zoom(1.0);
                    }
                }
                self.sync_side_panels_state();
            }
            "open_devtools" => {
                if let Some(tab) = self.tabs.active_tab() {
                    if let Some(wv) = &tab.webview {
                        wv.open_devtools();
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_download_action(&mut self, val: &Value) {
        let action = val.get("action").and_then(|v| v.as_str()).unwrap_or("");
        match action {
            "start" => {
                if let Some(raw_url) = val.get("url").and_then(|v| v.as_str()) {
                    let url = raw_url.trim().to_string();
                    if url.starts_with("http://") || url.starts_with("https://") {
                        let dl_dir = self.store.settings.download_dir.clone();
                        let rec = self.downloads.start_managed(url, &dl_dir);
                        self.store.downloads.insert(0, rec);
                        self.store.save_downloads();
                        self.push_downloads_live();
                        self.sync_chrome();
                    }
                }
            }
            "pause" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if !self.downloads.pause(id) {
                        if let Some(rec) = self.store.downloads.iter_mut().find(|d| d.id == id) {
                            rec.status = DownloadStatus::Paused;
                        }
                        self.store.save_downloads();
                        self.push_downloads_live();
                    }
                }
            }
            "resume" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(rec) = self.store.downloads.iter_mut().find(|d| d.id == id) {
                        self.downloads.resume(rec);
                        self.store.save_downloads();
                        self.push_downloads_live();
                        self.sync_chrome();
                    }
                }
            }
            "cancel" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(rec) = self.store.downloads.iter_mut().find(|d| d.id == id) {
                        self.downloads.cancel(rec);
                    }
                    self.store.save_downloads();
                    self.push_downloads_live();
                    self.sync_chrome();
                }
            }
            "open" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(rec) = self.store.downloads.iter().find(|d| d.id == id) {
                        DownloadManager::open_file(&rec.path);
                    }
                }
            }
            "reveal" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(rec) = self.store.downloads.iter().find(|d| d.id == id) {
                        DownloadManager::reveal_in_folder(&rec.path);
                    }
                }
            }
            "remove" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    self.store.downloads.retain(|d| d.id != id);
                    self.store.save_downloads();
                    self.push_downloads_live();
                }
            }
            "clear_done" => {
                self.store.downloads.retain(|d| {
                    d.status == DownloadStatus::Downloading || d.status == DownloadStatus::Paused
                });
                self.store.save_downloads();
                self.push_downloads_live();
            }
            _ => {}
        }
    }

    fn execute_shortcut(&mut self, action: &str) {
        let bounds = self.content_bounds();
        match action {
            "new_tab" => self.open_new_tab("duckling://newtab", false, true),
            "new_incognito_tab" => self.open_new_tab("duckling://newtab", true, true),
            "close_tab" => {
                let id = self.tabs.active_tab_id;
                self.tabs.close_tab(id, &mut self.engine, bounds);
                self.sync_chrome();
            }
            "reopen_closed_tab" => {
                if self.tabs.reopen_closed_tab(&mut self.engine, bounds) {
                    self.sync_layout();
                    self.sync_chrome();
                }
            }
            "next_tab" => {
                self.tabs.cycle_tab(true, &mut self.engine, bounds);
                self.sync_chrome();
            }
            "prev_tab" => {
                self.tabs.cycle_tab(false, &mut self.engine, bounds);
                self.sync_chrome();
            }
            "quick_switch_tabs" => {
                let _ = self.chrome_webview.focus();
                let _ = self
                    .chrome_webview
                    .evaluate_script("window.__duckling && window.__duckling.openTabSwitcher();");
            }
            "toggle_ai_sidebar" => self.toggle_right_panel(RightPanelMode::AiSidebar),
            "focus_omnibox" => {
                let _ = self.chrome_webview.focus();
                let _ = self
                    .chrome_webview
                    .evaluate_script("window.__duckling && window.__duckling.focusOmnibox();");
            }
            "open_history" => self.navigate_tab(self.tabs.active_tab_id, "duckling://history"),
            "open_downloads" => self.navigate_tab(self.tabs.active_tab_id, "duckling://downloads"),
            "open_settings" => self.navigate_tab(self.tabs.active_tab_id, "duckling://settings"),
            "toggle_mute_active" => {
                let id = self.tabs.active_tab_id;
                self.tabs.toggle_mute(id);
                self.sync_chrome();
            }
            "zoom_in" => {
                if let Some(t) = self.tabs.active_tab_mut() {
                    t.zoom = (t.zoom + 0.1).min(2.5);
                    if let Some(wv) = &t.webview {
                        let _ = wv.zoom(t.zoom);
                    }
                }
                self.sync_side_panels_state();
            }
            "zoom_out" => {
                if let Some(t) = self.tabs.active_tab_mut() {
                    t.zoom = (t.zoom - 0.1).max(0.5);
                    if let Some(wv) = &t.webview {
                        let _ = wv.zoom(t.zoom);
                    }
                }
                self.sync_side_panels_state();
            }
            "zoom_reset" => {
                if let Some(t) = self.tabs.active_tab_mut() {
                    t.zoom = 1.0;
                    if let Some(wv) = &t.webview {
                        let _ = wv.zoom(1.0);
                    }
                }
                self.sync_side_panels_state();
            }
            "reload" => self.reload_active_tab(),
            "devtools" => {
                if let Some(t) = self.tabs.active_tab() {
                    if let Some(wv) = &t.webview {
                        wv.open_devtools();
                    }
                }
            }
            "back" => {
                if let Some(t) = self.tabs.active_tab() {
                    if let Some(wv) = &t.webview {
                        let _ = wv.evaluate_script("history.back()");
                    }
                }
            }
            "forward" => {
                if let Some(t) = self.tabs.active_tab() {
                    if let Some(wv) = &t.webview {
                        let _ = wv.evaluate_script("history.forward()");
                    }
                }
            }
            other if other.starts_with("tab_index_") => {
                if let Ok(idx) = other.trim_start_matches("tab_index_").parse::<usize>() {
                    self.tabs.activate_by_index(idx, &mut self.engine, bounds);
                    self.sync_chrome();
                }
            }
            _ => {}
        }
    }

    fn apply_settings_side_effects_no_push(&self) {
        {
            let mut p = self.privacy.write().unwrap_or_else(|e| e.into_inner());
            p.set_policies(
                self.store.settings.tracker_blocker,
                self.store.settings.https_first,
            );
        }
        {
            let mut d = self.download_dir.write().unwrap_or_else(|e| e.into_inner());
            *d = self.store.settings.download_dir.clone();
        }
        self.store.save_settings();
        self.sync_layout();
        self.sync_chrome();
        self.refresh_open_internal_pages(None);
    }

    fn apply_settings_side_effects(&mut self) {
        self.apply_settings_side_effects_no_push();
        self.maybe_auto_push_account();
    }

    fn extract_clerk_cookie_from_tab(&self, tab_id: u64) -> Option<String> {
        let tab = self.tabs.tab(tab_id)?;
        if tab.is_incognito {
            return None;
        }
        let wv = tab.webview.as_ref()?;
        let clerk_url = format!("{}/", self.account.clerk_api_base());
        if let Ok(cookies) = wv.cookies_for_url(&clerk_url) {
            for c in cookies {
                if c.name() == "__client" && !c.value().trim().is_empty() && c.value() != "0" {
                    return Some(c.value().trim().to_string());
                }
            }
        }
        None
    }

    fn extract_clerk_cookie_from_any_tab(&self) -> Option<String> {
        if self.tabs.active_tab_id != 0 {
            if let Some(ck) = self.extract_clerk_cookie_from_tab(self.tabs.active_tab_id) {
                return Some(ck);
            }
        }
        for t in &self.tabs.tabs {
            if !t.is_incognito && t.webview.is_some() {
                if let Some(ck) = self.extract_clerk_cookie_from_tab(t.id) {
                    return Some(ck);
                }
            }
        }
        None
    }

    fn trigger_account_pull(&mut self, is_initial_link: bool, source_tab_id: Option<u64>) {
        let fresh_cookie = source_tab_id
            .and_then(|tid| self.extract_clerk_cookie_from_tab(tid))
            .or_else(|| self.extract_clerk_cookie_from_any_tab());

        if let Some(ref ck) = fresh_cookie {
            self.account.state.clerk_client_cookie = Some(ck.clone());
            self.account.save();
        }

        let Some(cookie) = fresh_cookie
            .or_else(|| self.account.state.clerk_client_cookie.clone())
            .filter(|s| !s.is_empty())
        else {
            if !is_initial_link {
                self.account.state.last_sync_status =
                    "Keine aktive Sitzung gefunden – bitte zuerst über Clerk OAuth anmelden."
                        .into();
                self.account.save();
                self.sync_chrome();
                self.refresh_open_internal_pages(Some("duckling://settings"));
            }
            return;
        };

        let clerk_api = self.account.clerk_api_base();
        let proxy = self.proxy.clone();
        if !is_initial_link {
            self.account.state.last_sync_status = "Lade Cloud-Einstellungen…".into();
            self.sync_chrome();
        }

        std::thread::spawn(move || {
            match account::fetch_clerk_client_session(&clerk_api, &cookie) {
                Ok(sess) => {
                    let _ = proxy.send_event(BrowserEvent::AccountSessionFetched {
                        ok: true,
                        is_initial_link,
                        source_tab_id,
                        client_cookie: cookie,
                        session: Some(sess),
                        error: None,
                    });
                }
                Err(err) => {
                    let _ = proxy.send_event(BrowserEvent::AccountSessionFetched {
                        ok: false,
                        is_initial_link,
                        source_tab_id,
                        client_cookie: cookie,
                        session: None,
                        error: Some(err),
                    });
                }
            }
        });
    }

    fn trigger_account_push(&mut self) {
        if let Some(ck) = self.extract_clerk_cookie_from_any_tab() {
            self.account.state.clerk_client_cookie = Some(ck);
            self.account.save();
        }
        let Some(cookie) = self
            .account
            .state
            .clerk_client_cookie
            .clone()
            .filter(|s| !s.is_empty())
        else {
            return;
        };

        let bundle = account::build_local_sync_bundle(
            &self.store,
            &self.extensions,
            &self.account.state.sync_prefs,
        );
        let updated_at = bundle.updated_at;
        let clerk_api = self.account.clerk_api_base();
        let proxy = self.proxy.clone();

        self.account.state.last_sync_status = "Synchronisiere mit Duckling Cloud…".into();
        self.sync_chrome();

        std::thread::spawn(move || {
            match account::push_bundle_to_clerk(&clerk_api, &cookie, &bundle) {
                Ok(fetched) => {
                    let _ = proxy.send_event(BrowserEvent::AccountPushFinished {
                        ok: true,
                        updated_at,
                        rotated_cookie: fetched.rotated_client_cookie,
                        error: None,
                    });
                }
                Err(err) => {
                    let _ = proxy.send_event(BrowserEvent::AccountPushFinished {
                        ok: false,
                        updated_at,
                        rotated_cookie: None,
                        error: Some(err),
                    });
                }
            }
        });
    }

    fn maybe_auto_push_account(&mut self) {
        if self.account.state.connected
            && self.account.state.sync_prefs.auto_sync
            && self.account.state.clerk_client_cookie.is_some()
        {
            self.trigger_account_push();
        }
    }

    fn handle_account_callback_url(&mut self, tab_id: u64, raw_url: &str) {
        if let Ok(parsed) = url::Url::parse(raw_url) {
            let mut code_opt = None;
            let mut state_opt = String::new();
            for (k, v) in parsed.query_pairs() {
                if k == "code" && !v.is_empty() {
                    code_opt = Some(v.into_owned());
                } else if k == "state" {
                    state_opt = v.into_owned();
                }
            }
            if let Some(code) = code_opt {
                let _ = self.proxy.send_event(BrowserEvent::AccountOAuthCodeReceived {
                    code,
                    state: state_opt,
                });
                if tab_id != 0 {
                    self.navigate_tab(tab_id, "duckling://settings#account");
                }
                return;
            }
        }
        self.trigger_account_pull(true, if tab_id != 0 { Some(tab_id) } else { None });
    }

    fn start_oauth_loopback_listener(&self) {
        let Ok(parsed) = url::Url::parse(&self.account.state.redirect_uri) else {
            return;
        };
        let Some(port) = parsed.port() else {
            return;
        };
        let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", port)) else {
            return;
        };
        let _ = listener.set_nonblocking(true);
        let proxy = self.proxy.clone();

        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let deadline = std::time::Instant::now() + Duration::from_secs(180);
            while std::time::Instant::now() < deadline {
                if let Ok((mut stream, _)) = listener.accept() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let path_part = first_line.split_whitespace().nth(1).unwrap_or("/");
                    if let Ok(req_url) = url::Url::parse(&format!("http://127.0.0.1{path_part}")) {
                        let mut code_opt = None;
                        let mut state_opt = String::new();
                        for (k, v) in req_url.query_pairs() {
                            if k == "code" && !v.is_empty() {
                                code_opt = Some(v.into_owned());
                            } else if k == "state" {
                                state_opt = v.into_owned();
                            }
                        }
                        let html = "<!DOCTYPE html><html><head><meta charset='utf-8'><title>Duckling Account</title><style>body{background:#0c121e;color:#e7eef8;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0}</style></head><body><div><h2 style='color:#00d2ff'>Duckling Account verbunden!</h2><p>Du kannst zu ducklingWeb zurückkehren.</p></div></body></html>";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        if let Some(code) = code_opt {
                            let _ = proxy.send_event(BrowserEvent::AccountOAuthCodeReceived {
                                code,
                                state: state_opt,
                            });
                            break;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        });
    }
}

fn ai_provider_initial_url(provider: &str) -> String {
    match provider {
        "gemini_api" => "duckling://app/ai".into(),
        "duck_ai" => "https://duck.ai/".into(),
        "chatgpt" => "https://chatgpt.com/".into(),
        "claude" => "https://claude.ai/".into(),
        "perplexity" => "https://www.perplexity.ai/".into(),
        _ => "https://gemini.google.com/app".into(),
    }
}

fn ai_provider_loadable_url(provider: &str) -> String {
    match provider {
        "gemini_api" => ui::loadable_engine_url("duckling://ai"),
        other => ai_provider_initial_url(other),
    }
}

fn call_gemini_api(api_key: &str, model: &str, prompt: &str) -> (bool, String) {
    let endpoint = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
        model.trim(),
        api_key.trim()
    );
    let body = serde_json::json!({
        "contents": [{
            "parts": [{ "text": prompt }]
        }]
    });

    match ureq::post(&endpoint)
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
    {
        Ok(resp) => match serde_json::from_reader::<_, Value>(resp.into_reader()) {
            Ok(json) => {
                let text = json
                    .pointer("/candidates/0/content/parts/0/text")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string);
                match text {
                    Some(t) if !t.is_empty() => (true, t),
                    _ => (false, format!("Leere Antwort von Gemini API: {json}")),
                }
            }
            Err(e) => (false, format!("Fehler beim Lesen der API-Antwort: {e}")),
        },
        Err(ureq::Error::Status(code, resp)) => {
            let err_txt = resp.into_string().unwrap_or_default();
            (false, format!("Gemini API HTTP {code}: {err_txt}"))
        }
        Err(e) => (false, format!("Netzwerkfehler zur Gemini API: {e}")),
    }
}

fn apply_startup_hardware_acceleration(settings: &BrowserSettings) {
    if !settings.performance.hardware_acceleration {
        #[cfg(target_os = "windows")]
        {
            let cur = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
            if !cur.contains("--disable-gpu") {
                let next = format!("{cur} --disable-gpu --disable-gpu-compositing")
                    .trim()
                    .to_string();
                std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", next);
            }
        }
        #[cfg(target_os = "linux")]
        {
            std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }
}

fn calc_base_chrome_height(settings: &BrowserSettings) -> f64 {
    let accent = if settings.cyan_frame { 2.0 } else { 0.0 };
    let tab_h = if settings.compact_tabs { 32.0 } else { 38.0 };
    let bookmarks = if settings.show_bookmarks_bar { 30.0 } else { 0.0 };
    accent + tab_h + 42.0 + bookmarks
}

fn main() -> wry::Result<()> {
    let store = BrowserStore::load();
    apply_startup_hardware_acceleration(&store.settings);

    let event_loop: EventLoop<BrowserEvent> = EventLoopBuilder::<BrowserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let mut app = BrowserApp::new(&event_loop, proxy, store)?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if app.store.settings.clear_on_exit {
                    app.store.clear_history();
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. },
                ..
            } => {
                app.sync_layout();
            }
            Event::UserEvent(browser_event) => {
                app.handle_event(browser_event);
            }
            _ => {}
        }
    });
}
