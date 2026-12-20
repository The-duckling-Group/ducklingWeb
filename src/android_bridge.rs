use crate::account::{self, DucklingAccountConnector};
use crate::events::DownloadStatus;
use crate::extensions::ExtensionManager;
use crate::importer;
use crate::omnibox::{self, SEARCH_ENGINES};
use crate::privacy::{HttpsDecision, PrivacyManager};
use crate::store::{
    favicon_url_for, unix_now, BrowserSettings, BrowserStore, DownloadRecord, SavedTabRef,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
#[cfg(target_os = "android")]
use jni::objects::{JClass, JString};
#[cfg(target_os = "android")]
use jni::sys::jstring;
#[cfg(target_os = "android")]
use jni::JNIEnv;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const THEMES_CSS: &str = include_str!("ui/themes.css");
const THEME_RUNTIME_JS: &str = include_str!("ui/theme_runtime.js");
const MOBILE_RESPONSIVE_CSS: &str = include_str!("ui/mobile_responsive.css");
const CHROME_ANDROID_HTML_TMPL: &str = include_str!("ui/chrome_android.html");
const NEWTAB_HTML_TMPL: &str = include_str!("ui/newtab.html");
const SETTINGS_HTML_TMPL: &str = include_str!("ui/settings.html");
const DOWNLOADS_HTML_TMPL: &str = include_str!("ui/downloads.html");
const LIBRARY_HTML_TMPL: &str = include_str!("ui/library.html");
const EXTENSIONS_HTML_TMPL: &str = include_str!("ui/extensions.html");
const SIDEMENU_HTML_TMPL: &str = include_str!("ui/sidemenu.html");
const AIHEADER_HTML_TMPL: &str = include_str!("ui/aiheader.html");
const AI_HTML_TMPL: &str = include_str!("ui/ai.html");

const DUCK_LOGO_PNG: &[u8] = include_bytes!("../assets/Duck.png");
const DUCK_POND_PNG: &[u8] = include_bytes!("../assets/Duck_20260627114158.png");

const CONTENT_INIT_SCRIPT_ANDROID: &str = r#"(function() {
  if (!window.ipc) {
    if (window.DucklingBridge) {
      window.ipc = {
        postMessage: function(msg) {
          try { window.DucklingBridge.postMessage(String(msg)); } catch (_) {}
        }
      };
    } else if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.duckling) {
      window.ipc = {
        postMessage: function(msg) {
          try { window.webkit.messageHandlers.duckling.postMessage(String(msg)); } catch (_) {}
        }
      };
    }
  }
  if (window.__ducklingInitDone) return;
  window.__ducklingInitDone = true;

  // --- Audio Mute Controller ---
  window.__ducklingMuted = false;
  const audioContexts = new Set();
  const OrigAC = window.AudioContext || window.webkitAudioContext;
  if (OrigAC && !OrigAC.__ducklingWrapped) {
    const WrappedAC = function(...args) {
      const ctx = new OrigAC(...args);
      audioContexts.add(ctx);
      if (window.__ducklingMuted && ctx.state === "running") {
        ctx.suspend().catch(() => {});
      }
      return ctx;
    };
    WrappedAC.prototype = OrigAC.prototype;
    WrappedAC.__ducklingWrapped = true;
    if (window.AudioContext) window.AudioContext = WrappedAC;
    if (window.webkitAudioContext) window.webkitAudioContext = WrappedAC;
  }

  function applyMuteToElement(el) {
    if (!el || typeof el.muted !== "boolean") return;
    if (window.__ducklingMuted) {
      if (!el.dataset.ducklingPrevMuted) {
        el.dataset.ducklingPrevMuted = el.muted ? "1" : "0";
      }
      el.muted = true;
    } else if (el.dataset.ducklingPrevMuted !== undefined) {
      el.muted = el.dataset.ducklingPrevMuted === "1";
      delete el.dataset.ducklingPrevMuted;
    }
  }

  window.__ducklingSetMuted = function(muted) {
    window.__ducklingMuted = !!muted;
    document.querySelectorAll("audio, video").forEach(applyMuteToElement);
    audioContexts.forEach((ctx) => {
      try {
        if (window.__ducklingMuted) ctx.suspend().catch(() => {});
        else ctx.resume().catch(() => {});
      } catch (_) {}
    });
  };

  if (typeof HTMLMediaElement !== "undefined") {
    const origPlay = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function(...args) {
      applyMuteToElement(this);
      return origPlay.apply(this, args);
    };
  }

  // --- Real Favicon Extraction ---
  let lastReportedIcon = "";
  function reportBestFavicon() {
    try {
      if (location.protocol === "duckling:" || location.hostname === "duckling.app") return;
      const links = Array.from(document.querySelectorAll('link[rel*="icon"]'));
      let bestHref = "";
      let bestScore = -1;
      for (const link of links) {
        const href = link.getAttribute("href");
        if (!href) continue;
        const rel = (link.getAttribute("rel") || "").toLowerCase();
        const type = (link.getAttribute("type") || "").toLowerCase();
        let score = 1;
        if (type.includes("svg") || href.endsWith(".svg")) score += 5;
        if (rel === "icon" || rel === "shortcut icon") score += 3;
        const sizes = link.getAttribute("sizes") || "";
        const m = sizes.match(/(\d+)x\d+/);
        if (m) score += Math.min(parseInt(m[1], 10) / 16, 4);
        if (score > bestScore) {
          bestScore = score;
          bestHref = new URL(href, document.baseURI).href;
        }
      }
      if (!bestHref && location.origin && location.origin !== "null") {
        bestHref = location.origin + "/favicon.ico";
      }
      if (bestHref && bestHref !== lastReportedIcon && window.ipc) {
        lastReportedIcon = bestHref;
        window.ipc.postMessage(JSON.stringify({ cmd: "favicon_detected", favicon: bestHref }));
      }
    } catch (_) {}
  }

  const headObserver = new MutationObserver(() => {
    if (window.__ducklingMuted) {
      document.querySelectorAll("audio, video").forEach(applyMuteToElement);
    }
    reportBestFavicon();
  });

  if (document.documentElement) {
    headObserver.observe(document.documentElement, { childList: true, subtree: true });
  }
  window.addEventListener("DOMContentLoaded", () => {
    reportBestFavicon();
    if (window.__ducklingMuted) window.__ducklingSetMuted(true);
  });
  window.addEventListener("load", reportBestFavicon);
  reportBestFavicon();

  // --- Password Submit Detection ---
  window.addEventListener("submit", (e) => {
    try {
      if (!e.isTrusted || location.protocol !== "https:") return;
      const form = e.target;
      if (!form || !form.querySelector) return;
      const pwInput = form.querySelector('input[type="password"]');
      if (!pwInput || !pwInput.value) return;
      const userInput = form.querySelector('input[type="email"], input[type="text"], input[name*="user"], input[name*="mail"]');
      const username = userInput ? (userInput.value || "").trim() : "";
      if (username && window.ipc) {
        window.ipc.postMessage(JSON.stringify({
          cmd: "password_submitted",
          origin: location.origin,
          username,
          password: pwInput.value
        }));
      }
    } catch (_) {}
  }, true);
})();"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidTab {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub favicon: String,
    pub is_loading: bool,
    pub is_sleeping: bool,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_incognito: bool,
    pub is_desktop_mode: bool,
    pub https_upgraded: bool,
    pub blocked_hosts: Vec<String>,
    pub blocked_count: u64,
    pub group_id: Option<u64>,
    pub zoom: f64,
    pub last_active_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidTabGroup {
    pub id: u64,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AndroidTabSnapshot {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub favicon: String,
    pub is_loading: bool,
    pub is_sleeping: bool,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_incognito: bool,
    pub is_desktop_mode: bool,
    pub https_upgraded: bool,
    pub blocked_count: u64,
    pub blocked_hosts: Vec<String>,
    pub group_id: Option<u64>,
    pub zoom: f64,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct ClosedAndroidTab {
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub is_pinned: bool,
    pub is_incognito: bool,
    pub group_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingPasswordPrompt {
    pub origin: String,
    pub username: String,
    #[serde(skip_serializing)]
    pub password: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AndroidCommand {
    EvalView {
        view: String,
        tab_id: u64,
        script: String,
    },
    CreateTabView {
        tab_id: u64,
        url: String,
        incognito: bool,
        desktop_mode: bool,
        activate: bool,
    },
    ActivateTabView {
        tab_id: u64,
    },
    CloseTabView {
        tab_id: u64,
        clear_incognito: bool,
    },
    SleepTabView {
        tab_id: u64,
    },
    LoadTabUrl {
        tab_id: u64,
        url: String,
    },
    TabNavAction {
        tab_id: u64,
        action: String, // "back" | "forward" | "reload" | "stop"
    },
    SetTabZoom {
        tab_id: u64,
        zoom: f64,
    },
    SetDesktopMode {
        tab_id: u64,
        enabled: bool,
    },
    SetRightPanel {
        mode: String, // "none" | "menu" | "ai"
        ai_url: Option<String>,
    },
    SetChromeDrawerHeight {
        height: f64,
    },
    UpdateChromeLayout {
        show_bookmarks_bar: bool,
        compact_tabs: bool,
        cyan_frame: bool,
    },
    OpenExternalFile {
        path: String,
        reveal: bool,
    },
    ShareUrl {
        title: String,
        url: String,
    },
    HarvestClerkCookies {
        is_initial_link: bool,
        source_tab_id: u64,
    },
}

struct DownloadControl {
    paused: std::sync::atomic::AtomicBool,
    cancelled: std::sync::atomic::AtomicBool,
}

pub struct AndroidCore {
    pub store: BrowserStore,
    pub account: DucklingAccountConnector,
    pub extensions: ExtensionManager,
    pub privacy: PrivacyManager,
    pub tabs: Vec<AndroidTab>,
    pub groups: Vec<AndroidTabGroup>,
    pub recently_closed: Vec<ClosedAndroidTab>,
    pub active_tab_id: u64,
    pub next_tab_id: u64,
    pub next_group_id: u64,
    pub right_panel: String,
    pub ai_provider: String,
    pub pending_ai_auto_prompt: Option<String>,
    pub pending_password: Option<PendingPasswordPrompt>,
    pub last_import_msg: String,
    pub last_ext_status: Option<(String, bool)>,
    pub outbox: Vec<AndroidCommand>,
    download_signals: std::collections::HashMap<String, Arc<DownloadControl>>,
}

static CORE: OnceLock<Arc<Mutex<AndroidCore>>> = OnceLock::new();

fn inject_assets(template: &str, include_mobile_patch: bool) -> Vec<u8> {
    let combined_css = if include_mobile_patch {
        format!("{THEMES_CSS}\n{MOBILE_RESPONSIVE_CSS}")
    } else {
        THEMES_CSS.to_string()
    };
    let bridge_bootstrap = r#"if (!window.ipc) {
  if (window.DucklingBridge) {
    window.ipc = {
      postMessage: function(msg) {
        try { window.DucklingBridge.postMessage(String(msg)); } catch (_) {}
      }
    };
  } else if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.duckling) {
    window.ipc = {
      postMessage: function(msg) {
        try { window.webkit.messageHandlers.duckling.postMessage(String(msg)); } catch (_) {}
      }
    };
  }
}
"#;
    let combined_js = format!("{bridge_bootstrap}\n{THEME_RUNTIME_JS}");
    let with_css = template.replace("/*__THEMES_CSS__*/", &combined_css);
    let with_js = with_css.replace("/*__THEME_JS__*/", &combined_js);
    with_js.into_bytes()
}

pub fn canonical_url(raw: &str) -> String {
    if raw.starts_with("http://duckling.app/")
        || raw.starts_with("https://duckling.app/")
        || raw.starts_with("duckling://app/")
    {
        let route = raw
            .trim_start_matches("http://duckling.app/")
            .trim_start_matches("https://duckling.app/")
            .trim_start_matches("duckling://app/")
            .trim_matches('/');
        let route = if route.is_empty() { "newtab" } else { route };
        return format!("duckling://{route}");
    }
    raw.to_string()
}

pub fn loadable_android_url(canonical_or_web: &str) -> String {
    if let Some(rest) = canonical_or_web.strip_prefix("duckling://") {
        let route = rest.trim_start_matches("app/").trim_matches('/');
        let route = if route.is_empty() { "newtab" } else { route };
        #[cfg(target_os = "ios")]
        {
            return format!("duckling://app/{route}");
        }
        #[cfg(not(target_os = "ios"))]
        {
            return format!("https://duckling.app/{route}");
        }
    }
    canonical_or_web.to_string()
}

pub fn default_title_for(url: &str, is_incognito: bool) -> String {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    if is_incognito && base == "duckling://newtab" {
        return "Privater Tab".into();
    }
    match base {
        "duckling://newtab" => "Neuer Tab".into(),
        "duckling://settings" => "Einstellungen".into(),
        "duckling://downloads" => "Downloads".into(),
        "duckling://history" => "Chronik".into(),
        "duckling://bookmarks" => "Lesezeichen & Fav-Tabs".into(),
        "duckling://extensions" => "Erweiterungen".into(),
        "duckling://ai" => "Duckling Side-KI".into(),
        other => other
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("Tab")
            .to_string(),
    }
}

fn ai_provider_url(provider: &str) -> String {
    match provider {
        "gemini_api" => loadable_android_url("duckling://ai"),
        "duck_ai" => "https://duck.ai/".into(),
        "chatgpt" => "https://chatgpt.com/".into(),
        "claude" => "https://claude.ai/".into(),
        "perplexity" => "https://www.perplexity.ai/".into(),
        _ => "https://gemini.google.com/app".into(),
    }
}

impl AndroidCore {
    pub fn init(data_dir: PathBuf, download_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let _ = fs::create_dir_all(&download_dir);

        let mut store = BrowserStore::load_from_dir(data_dir, Some(download_dir));
        // Default compact mobile settings if first launch
        if !store.base_dir.join(".android_initialized").exists() {
            store.settings.show_bookmarks_bar = false;
            store.save_settings();
            let _ = fs::write(store.base_dir.join(".android_initialized"), b"1");
        }

        let account = DucklingAccountConnector::load(&store.base_dir);
        let extensions = ExtensionManager::load(&store.base_dir);
        let privacy = PrivacyManager::new(
            store.settings.tracker_blocker,
            store.settings.https_first,
        );
        let ai_provider = store.settings.ai.provider.clone();
        let homepage = store.settings.homepage.clone();

        let mut core = Self {
            store,
            account,
            extensions,
            privacy,
            tabs: Vec::new(),
            groups: Vec::new(),
            recently_closed: Vec::new(),
            active_tab_id: 0,
            next_tab_id: 1,
            next_group_id: 1,
            right_panel: "none".into(),
            ai_provider,
            pending_ai_auto_prompt: None,
            pending_password: None,
            last_import_msg: String::new(),
            last_ext_status: None,
            outbox: Vec::new(),
            download_signals: std::collections::HashMap::new(),
        };

        core.outbox.push(AndroidCommand::UpdateChromeLayout {
            show_bookmarks_bar: core.store.settings.show_bookmarks_bar,
            compact_tabs: core.store.settings.compact_tabs,
            cyan_frame: core.store.settings.cyan_frame,
        });
        core.open_tab(&homepage, false, false, None, true);
        if core.account.state.connected && core.account.state.sync_prefs.auto_sync {
            core.trigger_account_pull(false, None);
        }
        core
    }

    pub fn drain_commands_json(&mut self) -> String {
        if self.outbox.is_empty() {
            return "[]".into();
        }
        let cmds: Vec<AndroidCommand> = self.outbox.drain(..).collect();
        serde_json::to_string(&cmds).unwrap_or_else(|_| "[]".into())
    }

    pub fn resolve_internal_resource(&self, uri: &str) -> (u16, &'static str, Cow<'static, [u8]>) {
        let without_query = uri.split(['?', '#']).next().unwrap_or(uri);
        let route = without_query
            .trim_start_matches("http://duckling.app")
            .trim_start_matches("https://duckling.app")
            .trim_start_matches("duckling://app")
            .trim_start_matches("duckling://")
            .trim_matches('/');

        match route {
            "chrome" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(CHROME_ANDROID_HTML_TMPL, false)),
            ),
            "" | "newtab" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(NEWTAB_HTML_TMPL, true)),
            ),
            "settings" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(SETTINGS_HTML_TMPL, true)),
            ),
            "downloads" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(DOWNLOADS_HTML_TMPL, true)),
            ),
            "history" | "bookmarks" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(LIBRARY_HTML_TMPL, true)),
            ),
            "extensions" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(EXTENSIONS_HTML_TMPL, true)),
            ),
            "sidemenu" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(SIDEMENU_HTML_TMPL, true)),
            ),
            "aiheader" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(AIHEADER_HTML_TMPL, true)),
            ),
            "ai" => (
                200,
                "text/html",
                Cow::Owned(inject_assets(AI_HTML_TMPL, true)),
            ),
            "account/callback" | "auth/clerk/callback" => {
                const CALLBACK_HTML: &str = r#"<!DOCTYPE html><html lang="de"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Duckling Account</title><style>body{background:#0c121e;color:#e7eef8;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;padding:16px;text-align:center}.box{background:#161f30;border:1px solid #202c42;border-radius:14px;padding:24px 20px;max-width:400px}h2{color:#00d2ff;margin:0 0 8px;font-size:18px}p{color:#8ea0b8;font-size:13.5px;margin:0}</style></head><body><div class="box"><h2>Duckling Account wird synchronisiert…</h2><p>Deine Anmeldung über Clerk OAuth wird abgeschlossen.</p></div><script>/*__THEME_JS__*/(function(){try{if(window.ipc){window.ipc.postMessage(JSON.stringify({cmd:"duckling_account_callback_hit",href:location.href}));}}catch(_){}setTimeout(function(){if(window.ipc){window.ipc.postMessage(JSON.stringify({cmd:"open_internal",url:"duckling://settings#account"}));}},900);})();</script></body></html>"#;
                (
                    200,
                    "text/html",
                    Cow::Owned(inject_assets(CALLBACK_HTML, true)),
                )
            }
            "custom-bg" => {
                let bg_path = self.store.custom_bg_path();
                if let Ok(bytes) = fs::read(&bg_path) {
                    let mime = match self.store.settings.landing.custom_bg_mime.as_str() {
                        "image/jpeg" | "image/jpg" => "image/jpeg",
                        "image/webp" => "image/webp",
                        "image/gif" => "image/gif",
                        "image/svg+xml" => "image/svg+xml",
                        _ => "image/png",
                    };
                    (200, mime, Cow::Owned(bytes))
                } else {
                    (404, "text/plain", Cow::Borrowed(b"No custom background"))
                }
            }
            "assets/Duck.png" | "Duck.png" => (200, "image/png", Cow::Borrowed(DUCK_LOGO_PNG)),
            "assets/Duck_pond.png" | "Duck_pond.png" => {
                (200, "image/png", Cow::Borrowed(DUCK_POND_PNG))
            }
            _ => (404, "text/plain", Cow::Borrowed(b"Not Found")),
        }
    }

    pub fn active_tab(&self) -> Option<&AndroidTab> {
        self.tabs.iter().find(|t| t.id == self.active_tab_id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut AndroidTab> {
        let id = self.active_tab_id;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn tab(&self, id: u64) -> Option<&AndroidTab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn tab_mut(&mut self, id: u64) -> Option<&mut AndroidTab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn open_tab(
        &mut self,
        raw_url: &str,
        is_pinned: bool,
        is_incognito: bool,
        group_id: Option<u64>,
        activate: bool,
    ) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;

        let canonical = canonical_url(raw_url);
        let load_url = loadable_android_url(&canonical);
        let title = default_title_for(&canonical, is_incognito);
        let favicon = favicon_url_for(&canonical);

        let tab = AndroidTab {
            id,
            title,
            url: canonical.clone(),
            favicon,
            is_loading: !canonical.starts_with("duckling://"),
            is_sleeping: false,
            is_pinned,
            is_muted: false,
            is_incognito,
            is_desktop_mode: false,
            https_upgraded: false,
            blocked_hosts: Vec::new(),
            blocked_count: 0,
            group_id,
            zoom: 1.0,
            last_active_at: unix_now(),
        };

        if is_pinned {
            let pos = self
                .tabs
                .iter()
                .position(|t| !t.is_pinned)
                .unwrap_or(self.tabs.len());
            self.tabs.insert(pos, tab);
        } else {
            self.tabs.push(tab);
        }

        if activate || self.active_tab_id == 0 {
            self.active_tab_id = id;
        }

        self.outbox.push(AndroidCommand::CreateTabView {
            tab_id: id,
            url: load_url,
            incognito: is_incognito,
            desktop_mode: false,
            activate,
        });
        self.sync_chrome();
        id
    }

    pub fn activate_tab(&mut self, id: u64) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let was_sleeping = self.tabs[pos].is_sleeping;
        let url = loadable_android_url(&self.tabs[pos].url);
        let incog = self.tabs[pos].is_incognito;
        let desktop = self.tabs[pos].is_desktop_mode;
        let zoom = self.tabs[pos].zoom;

        self.tabs[pos].last_active_at = unix_now();
        self.tabs[pos].is_sleeping = false;
        if let Some(gid) = self.tabs[pos].group_id {
            if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
                g.collapsed = false;
            }
        }
        self.active_tab_id = id;

        if was_sleeping {
            self.outbox.push(AndroidCommand::CreateTabView {
                tab_id: id,
                url,
                incognito: incog,
                desktop_mode: desktop,
                activate: true,
            });
            if (zoom - 1.0).abs() > 0.01 {
                self.outbox.push(AndroidCommand::SetTabZoom { tab_id: id, zoom });
            }
        } else {
            self.outbox.push(AndroidCommand::ActivateTabView { tab_id: id });
        }
        self.sync_chrome();
    }

    pub fn close_tab(&mut self, id: u64) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let removed = self.tabs.remove(pos);
        if !removed.is_incognito && !removed.url.is_empty() && removed.url != "about:blank" {
            self.recently_closed.push(ClosedAndroidTab {
                url: removed.url.clone(),
                title: removed.title.clone(),
                favicon: removed.favicon.clone(),
                is_pinned: removed.is_pinned,
                is_incognito: false,
                group_id: removed.group_id,
            });
            if self.recently_closed.len() > 25 {
                self.recently_closed.remove(0);
            }
        }

        let clear_incognito = removed.is_incognito && !self.tabs.iter().any(|t| t.is_incognito);
        self.outbox.push(AndroidCommand::CloseTabView {
            tab_id: id,
            clear_incognito,
        });

        if let Some(gid) = removed.group_id {
            if !self.tabs.iter().any(|t| t.group_id == Some(gid)) {
                self.groups.retain(|g| g.id != gid);
            }
        }

        if self.tabs.is_empty() {
            self.open_tab("duckling://newtab", false, false, None, true);
            return;
        }

        if self.active_tab_id == id {
            let next_pos = pos.min(self.tabs.len() - 1);
            let next_id = self.tabs[next_pos].id;
            self.activate_tab(next_id);
        } else {
            self.sync_chrome();
        }
    }

    pub fn reopen_closed_tab(&mut self) {
        let Some(closed) = self.recently_closed.pop() else {
            return;
        };
        let valid_group = closed
            .group_id
            .filter(|gid| self.groups.iter().any(|g| g.id == *gid));
        let id = self.open_tab(
            &closed.url,
            closed.is_pinned,
            closed.is_incognito,
            valid_group,
            true,
        );
        if let Some(t) = self.tab_mut(id) {
            t.title = closed.title;
            t.favicon = closed.favicon;
        }
        self.sync_chrome();
    }

    pub fn navigate_tab(&mut self, tab_id: u64, raw_input: &str) {
        self.activate_tab(tab_id);
        let mut target = omnibox::resolve_input(raw_input, &self.store.settings.search_engine);
        let mut was_upgraded = false;

        if !target.starts_with("duckling://") {
            if let HttpsDecision::Upgraded { to, .. } = self.privacy.apply_https_first(&target) {
                target = to;
                was_upgraded = true;
            }
        }

        if was_upgraded {
            self.store.settings.total_https_upgraded += 1;
            self.store.save_settings();
        }

        let load_url = loadable_android_url(&target);
        if let Some(tab) = self.tab_mut(tab_id) {
            tab.url = target.clone();
            tab.title = default_title_for(&target, tab.is_incognito);
            tab.favicon = favicon_url_for(&target);
            tab.is_loading = !target.starts_with("duckling://");
            tab.https_upgraded = was_upgraded;
            tab.blocked_count = 0;
            tab.blocked_hosts.clear();
        }

        self.outbox
            .push(AndroidCommand::SetChromeDrawerHeight { height: 0.0 });
        self.outbox.push(AndroidCommand::LoadTabUrl {
            tab_id,
            url: load_url,
        });
        self.sync_chrome();
    }

    pub fn sleep_inactive_tabs(&mut self, max_idle_secs: u64) -> usize {
        if max_idle_secs == 0 {
            return 0;
        }
        let now = unix_now();
        let mut slept_ids = Vec::new();
        for t in &mut self.tabs {
            if t.id == self.active_tab_id
                || t.is_sleeping
                || t.is_pinned
                || t.is_muted
                || t.is_incognito
                || t.url.starts_with("duckling://")
            {
                continue;
            }
            if now.saturating_sub(t.last_active_at) >= max_idle_secs {
                t.is_sleeping = true;
                t.is_loading = false;
                slept_ids.push(t.id);
            }
        }
        let count = slept_ids.len();
        for tid in slept_ids {
            self.outbox.push(AndroidCommand::SleepTabView { tab_id: tid });
        }
        if count > 0 {
            self.sync_chrome();
            self.refresh_open_internal_pages(Some("duckling://settings"));
        }
        count
    }

    pub fn sync_chrome(&mut self) {
        let snapshots: Vec<AndroidTabSnapshot> = self
            .tabs
            .iter()
            .map(|t| AndroidTabSnapshot {
                id: t.id,
                title: t.title.clone(),
                url: t.url.clone(),
                favicon: t.favicon.clone(),
                is_loading: t.is_loading,
                is_sleeping: t.is_sleeping,
                is_pinned: t.is_pinned,
                is_muted: t.is_muted,
                is_incognito: t.is_incognito,
                is_desktop_mode: t.is_desktop_mode,
                https_upgraded: t.https_upgraded,
                blocked_count: t.blocked_count,
                blocked_hosts: t.blocked_hosts.iter().take(12).cloned().collect(),
                group_id: t.group_id,
                zoom: t.zoom,
                active: t.id == self.active_tab_id,
            })
            .collect();

        let active_downloads = self
            .store
            .downloads
            .iter()
            .filter(|d| d.status == DownloadStatus::Downloading)
            .count();

        let payload = serde_json::json!({
            "tabs": snapshots,
            "groups": self.groups,
            "active_tab_id": self.active_tab_id,
            "can_reopen_closed": !self.recently_closed.is_empty(),
            "bookmarks": self.store.bookmarks,
            "settings": self.store.settings,
            "engines": SEARCH_ENGINES,
            "active_downloads": active_downloads,
            "right_panel": self.right_panel,
            "pending_password": self.pending_password,
            "account": self.account.status_snapshot(),
        });

        if let Ok(json) = serde_json::to_string(&payload) {
            self.outbox.push(AndroidCommand::EvalView {
                view: "chrome".into(),
                tab_id: 0,
                script: format!("window.__duckling && window.__duckling.syncState({json});"),
            });
        }
        self.sync_side_panels();
    }

    pub fn sync_side_panels(&mut self) {
        let is_incog = self.active_tab().map(|t| t.is_incognito).unwrap_or(false);
        let zoom = self.active_tab().map(|t| t.zoom).unwrap_or(1.0);
        let is_desktop = self.active_tab().map(|t| t.is_desktop_mode).unwrap_or(false);

        let payload = serde_json::json!({
            "settings": self.store.settings,
            "is_incognito": is_incog,
            "zoom": zoom,
            "is_desktop_mode": is_desktop,
            "account": self.account.status_snapshot(),
        });
        let Ok(json) = serde_json::to_string(&payload) else {
            return;
        };

        if self.right_panel == "menu" {
            self.outbox.push(AndroidCommand::EvalView {
                view: "menu".into(),
                tab_id: 0,
                script: format!("window.__ducklingMenu && window.__ducklingMenu.syncState({json});"),
            });
        } else if self.right_panel == "ai" {
            self.outbox.push(AndroidCommand::EvalView {
                view: "aiheader".into(),
                tab_id: 0,
                script: format!(
                    "window.__ducklingAiHeader && window.__ducklingAiHeader.syncState({json});"
                ),
            });
            if self.ai_provider == "gemini_api" {
                self.outbox.push(AndroidCommand::EvalView {
                    view: "ai".into(),
                    tab_id: 0,
                    script: format!("window.__ducklingAi && window.__ducklingAi.syncState({json});"),
                });
            }
        }
    }

    pub fn push_page_data(&mut self, tab_id: u64) {
        let Some(tab) = self.tab(tab_id).cloned() else {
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
                let awake = self.tabs.iter().filter(|t| !t.is_sleeping).count();
                let sleeping = self.tabs.iter().filter(|t| t.is_sleeping).count();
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
            self.outbox.push(AndroidCommand::EvalView {
                view: "tab".into(),
                tab_id,
                script: format!("window.__ducklingPage && window.__ducklingPage.init({json});"),
            });
        }
    }

    pub fn refresh_open_internal_pages(&mut self, route: Option<&str>) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| {
                let base = t.url.split(['?', '#']).next().unwrap_or(t.url.as_str());
                !t.is_sleeping
                    && t.url.starts_with("duckling://")
                    && route.map(|r| base == r).unwrap_or(true)
            })
            .map(|t| t.id)
            .collect();
        for id in ids {
            self.push_page_data(id);
        }
    }

    pub fn push_downloads_live(&mut self) {
        let Ok(json) = serde_json::to_string(&self.store.downloads) else {
            return;
        };
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| !t.is_sleeping && t.url.starts_with("duckling://downloads"))
            .map(|t| t.id)
            .collect();
        for tid in ids {
            self.outbox.push(AndroidCommand::EvalView {
                view: "tab".into(),
                tab_id: tid,
                script: format!(
                    "window.__ducklingPage && window.__ducklingPage.updateDownloads({json});"
                ),
            });
        }
    }

    pub fn on_navigation_check(&mut self, tab_id: u64, url: &str, is_main_frame: bool) -> Value {
        if url.starts_with("duckling://")
            || url.starts_with("http://duckling.app")
            || url.starts_with("https://duckling.app")
            || url.starts_with("about:")
            || url.starts_with("data:")
            || url.starts_with("blob:")
            || url.starts_with("javascript:")
        {
            return serde_json::json!({ "action": "allow" });
        }

        if is_main_frame && account::is_dead_post_login_redirect(url) {
            return serde_json::json!({
                "action": "redirect",
                "url": loadable_android_url("duckling://account/callback")
            });
        }

        if let Some(host) = self.privacy.match_tracker(url) {
            if let Some(tab) = self.tab_mut(tab_id) {
                tab.blocked_count += 1;
                if !tab.blocked_hosts.contains(&host) {
                    tab.blocked_hosts.push(host);
                }
            }
            self.store.settings.total_blocked += 1;
            self.store.save_settings();
            self.sync_chrome();

            if is_main_frame {
                if let Some(clean_dest) = self.privacy.extract_redirect_destination(url) {
                    return serde_json::json!({ "action": "redirect", "url": clean_dest });
                }
                return serde_json::json!({ "action": "allow" });
            } else {
                return serde_json::json!({ "action": "block" });
            }
        }

        if is_main_frame {
            if let HttpsDecision::Upgraded { to, .. } = self.privacy.apply_https_first(url) {
                self.store.settings.total_https_upgraded += 1;
                self.store.save_settings();
                if let Some(tab) = self.tab_mut(tab_id) {
                    tab.https_upgraded = true;
                    tab.url = to.clone();
                }
                self.sync_chrome();
                return serde_json::json!({ "action": "redirect", "url": to });
            }
        }

        serde_json::json!({ "action": "allow" })
    }

    pub fn on_page_load(&mut self, tab_id: u64, started: bool, raw_url: &str) {
        let canon = canonical_url(raw_url);
        let is_muted = self.tab(tab_id).map(|t| t.is_muted).unwrap_or(false);
        let is_incog = self.tab(tab_id).map(|t| t.is_incognito).unwrap_or(false);
        let shield_js = self.privacy.build_content_shield_script();
        let mut record_history = None;

        if let Some(tab) = self.tab_mut(tab_id) {
            tab.url = canon.clone();
            tab.is_loading = started && !canon.starts_with("duckling://");
            if tab.favicon.is_empty() || started {
                tab.favicon = favicon_url_for(&canon);
            }
            if !started && !tab.is_incognito {
                record_history = Some((canon.clone(), tab.title.clone(), tab.favicon.clone()));
            }
        }

        // Inject core bridge + mute + favicon + shield + extensions + Clerk Account Portal bridge
        let mut script = String::from(CONTENT_INIT_SCRIPT_ANDROID);
        if !shield_js.is_empty() && !canon.starts_with("duckling://") {
            script.push('\n');
            script.push_str(&shield_js);
        }
        if started {
            let ext_start = self
                .extensions
                .build_script_for_url_stage(&canon, "document_start");
            if !ext_start.is_empty() {
                script.push('\n');
                script.push_str(&ext_start);
            }
        } else {
            if is_muted {
                script.push_str("\nwindow.__ducklingSetMuted && window.__ducklingSetMuted(true);");
            }
            let ext_all = self.extensions.build_script_for_url(&canon);
            if !ext_all.is_empty() {
                script.push('\n');
                script.push_str(&ext_all);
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
                script.push('\n');
                script.push_str(&bridge_js);
            }
        }

        self.outbox.push(AndroidCommand::EvalView {
            view: "tab".into(),
            tab_id,
            script,
        });

        if let Some((u, t, f)) = record_history {
            self.store.add_history(&u, &t, Some(&f));
        }
        if !started {
            if canon.starts_with("duckling://account/callback")
                || canon.starts_with("duckling://auth/clerk/callback")
            {
                self.handle_account_callback_url(tab_id, raw_url);
            } else if !is_incog
                && account::is_duckling_auth_host(&canon)
                && self.account.pending_portal_auth
            {
                self.outbox.push(AndroidCommand::HarvestClerkCookies {
                    is_initial_link: true,
                    source_tab_id: tab_id,
                });
            } else if canon.starts_with("duckling://") {
                self.push_page_data(tab_id);
            }
        }
        self.sync_chrome();
    }

    pub fn on_title_changed(&mut self, tab_id: u64, title: &str) {
        let clean = title.trim();
        if clean.is_empty() {
            return;
        }
        let mut hist_update = None;
        if let Some(tab) = self.tab_mut(tab_id) {
            if !tab.url.starts_with("duckling://") {
                tab.title = clean.to_string();
                if !tab.is_incognito {
                    hist_update = Some((tab.url.clone(), tab.title.clone(), tab.favicon.clone()));
                }
            }
        }
        if let Some((u, t, f)) = hist_update {
            self.store.add_history(&u, &t, Some(&f));
        }
        self.sync_chrome();
    }

    pub fn handle_ipc(&mut self, source: &str, tab_id: u64, payload: &str) {
        let Ok(val) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        let Some(cmd) = val.get("cmd").and_then(|v| v.as_str()) else {
            return;
        };

        let is_privileged = match source {
            "chrome" | "menu" | "aiheader" => true,
            "ai" => self.ai_provider == "gemini_api",
            "tab" => self
                .tab(tab_id)
                .map(|t| t.url.starts_with("duckling://"))
                .unwrap_or(false),
            _ => false,
        };

        // Non-privileged content messages
        match cmd {
            "favicon_detected" => {
                if source == "tab" {
                    if let Some(fav) = val.get("favicon").and_then(|v| v.as_str()) {
                        let mut page_url = None;
                        if let Some(tab) = self.tab_mut(tab_id) {
                            if !tab.url.starts_with("duckling://") && !fav.is_empty() {
                                tab.favicon = fav.to_string();
                                if !tab.is_incognito {
                                    page_url = Some(tab.url.clone());
                                }
                            }
                        }
                        if let Some(u) = page_url {
                            self.store.update_history_favicon(&u, fav);
                        }
                        self.sync_chrome();
                    }
                }
                return;
            }
            "tracker_blocked" => {
                if source == "tab" {
                    if let Some(host) = val.get("host").and_then(|v| v.as_str()) {
                        if let Some(tab) = self.tab_mut(tab_id) {
                            tab.blocked_count += 1;
                            if !tab.blocked_hosts.iter().any(|h| h == host) {
                                tab.blocked_hosts.push(host.to_string());
                            }
                        }
                        self.store.settings.total_blocked += 1;
                        self.store.save_settings();
                        self.sync_chrome();
                    }
                }
                return;
            }
            "password_submitted" => {
                if source == "tab" {
                    let is_incog = self.tab(tab_id).map(|t| t.is_incognito).unwrap_or(true);
                    if !is_incog && self.store.settings.save_passwords {
                        let origin = val
                            .get("origin")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let username = val
                            .get("username")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let password = val
                            .get("password")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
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
            "open_in_new_tab" => {
                if let Some(url) = val.get("url").and_then(|v| v.as_str()) {
                    let incog = self.active_tab().map(|t| t.is_incognito).unwrap_or(false);
                    if self.privacy.match_tracker(url).is_none() {
                        self.open_tab(url, false, incog, None, true);
                    }
                }
                return;
            }
            "__ai_page_context" => {
                if source == "tab" {
                    let title = val
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let url = val
                        .get("url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let excerpt: String = val
                        .get("excerpt")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .chars()
                        .take(6000)
                        .collect();
                    self.deliver_page_context_to_ai(title, url, excerpt);
                }
                return;
            }
            "duckling_account_portal_linked" => {
                if source == "tab" {
                    let allowed = self
                        .tab(tab_id)
                        .map(|t| !t.is_incognito && account::is_duckling_auth_host(&t.url))
                        .unwrap_or(false);
                    if allowed {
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
                        self.outbox.push(AndroidCommand::HarvestClerkCookies {
                            is_initial_link: true,
                            source_tab_id: tab_id,
                        });
                        if val
                            .get("redirect_to_settings")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            self.navigate_tab(tab_id, "duckling://settings#account");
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
                self.outbox.push(AndroidCommand::UpdateChromeLayout {
                    show_bookmarks_bar: self.store.settings.show_bookmarks_bar,
                    compact_tabs: self.store.settings.compact_tabs,
                    cyan_frame: self.store.settings.cyan_frame,
                });
                self.sync_chrome();
            }
            "sidemenu_ready" | "ai_header_ready" => {
                self.sync_side_panels();
            }
            "set_drawer_height" => {
                let h = val.get("height").and_then(|v| v.as_f64()).unwrap_or(0.0);
                self.outbox.push(AndroidCommand::SetChromeDrawerHeight {
                    height: h.clamp(0.0, 560.0),
                });
            }
            "toggle_right_panel" => {
                let mode = val.get("mode").and_then(|v| v.as_str()).unwrap_or("none");
                if self.right_panel == mode {
                    self.right_panel = "none".into();
                } else {
                    self.right_panel = mode.to_string();
                }
                let ai_url = if self.right_panel == "ai" {
                    Some(ai_provider_url(&self.ai_provider))
                } else {
                    None
                };
                self.outbox.push(AndroidCommand::SetRightPanel {
                    mode: self.right_panel.clone(),
                    ai_url,
                });
                self.sync_chrome();
            }
            "close_right_panel" => {
                if self.right_panel != "none" {
                    self.right_panel = "none".into();
                    self.outbox.push(AndroidCommand::SetRightPanel {
                        mode: "none".into(),
                        ai_url: None,
                    });
                    self.sync_chrome();
                }
            }
            "open_tab_switcher" => {
                self.outbox.push(AndroidCommand::EvalView {
                    view: "chrome".into(),
                    tab_id: 0,
                    script: "window.__duckling && window.__duckling.openTabSwitcher();".into(),
                });
            }
            "get_page_data" => {
                if source == "tab" {
                    self.push_page_data(tab_id);
                } else if source == "ai" {
                    self.sync_side_panels();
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
                    self.outbox.push(AndroidCommand::EvalView {
                        view: "chrome".into(),
                        tab_id: 0,
                        script: format!(
                            "window.__duckling && window.__duckling.showSuggestions({json});"
                        ),
                    });
                }
            }
            "navigate" => {
                let input = val.get("input").and_then(|v| v.as_str()).unwrap_or("");
                let target_tab = if source == "tab" && tab_id != 0 {
                    tab_id
                } else {
                    self.active_tab_id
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
                if self.right_panel != "none" {
                    self.right_panel = "none".into();
                    self.outbox.push(AndroidCommand::SetRightPanel {
                        mode: "none".into(),
                        ai_url: None,
                    });
                }
                let tid = self.active_tab_id;
                if tid != 0 {
                    self.navigate_tab(tid, url);
                }
            }
            "new_tab" => {
                let incog = val
                    .get("incognito")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                self.open_tab("duckling://newtab", false, incog, None, true);
            }
            "switch_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    self.activate_tab(id);
                }
            }
            "close_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    self.close_tab(id);
                }
            }
            "reopen_closed_tab" => {
                self.reopen_closed_tab();
            }
            "pin_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                        let mut tab = self.tabs.remove(pos);
                        tab.is_pinned = !tab.is_pinned;
                        if tab.is_pinned {
                            tab.group_id = None;
                        }
                        let insert_at = self
                            .tabs
                            .iter()
                            .position(|t| !t.is_pinned)
                            .unwrap_or(self.tabs.len());
                        self.tabs.insert(insert_at, tab);
                        self.sync_chrome();
                    }
                }
            }
            "mute_tab" => {
                let target_id = val
                    .get("id")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(self.active_tab_id);
                if let Some(tab) = self.tab_mut(target_id) {
                    tab.is_muted = !tab.is_muted;
                    let muted = tab.is_muted;
                    self.outbox.push(AndroidCommand::EvalView {
                        view: "tab".into(),
                        tab_id: target_id,
                        script: format!(
                            "window.__ducklingSetMuted && window.__ducklingSetMuted({muted});"
                        ),
                    });
                    self.sync_chrome();
                }
            }
            "toggle_desktop_mode" => {
                let target_id = val
                    .get("id")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(self.active_tab_id);
                if let Some(tab) = self.tab_mut(target_id) {
                    tab.is_desktop_mode = !tab.is_desktop_mode;
                    let enabled = tab.is_desktop_mode;
                    self.outbox.push(AndroidCommand::SetDesktopMode {
                        tab_id: target_id,
                        enabled,
                    });
                    self.sync_chrome();
                }
            }
            "share_active_tab" => {
                if let Some(tab) = self.active_tab() {
                    self.outbox.push(AndroidCommand::ShareUrl {
                        title: tab.title.clone(),
                        url: tab.url.clone(),
                    });
                }
            }
            "duplicate_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    if let Some(src) = self.tab(id).cloned() {
                        self.open_tab(&src.url, false, src.is_incognito, src.group_id, true);
                    }
                }
            }
            "create_group" => {
                let name = val
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Gruppe")
                    .trim();
                let color = val
                    .get("color")
                    .and_then(|v| v.as_str())
                    .unwrap_or("#00d2ff")
                    .to_string();
                let tid = val.get("tab_id").and_then(|v| v.as_u64());
                let gid = self.next_group_id;
                self.next_group_id += 1;
                self.groups.push(AndroidTabGroup {
                    id: gid,
                    name: if name.is_empty() {
                        format!("Gruppe {gid}")
                    } else {
                        name.to_string()
                    },
                    color,
                    collapsed: false,
                });
                if let Some(t) = tid {
                    self.assign_to_group(t, Some(gid));
                }
                self.sync_chrome();
            }
            "assign_group" => {
                if let Some(tid) = val.get("tab_id").and_then(|v| v.as_u64()) {
                    let gid = val.get("group_id").and_then(|v| v.as_u64());
                    self.assign_to_group(tid, gid);
                    self.sync_chrome();
                }
            }
            "toggle_group" => {
                if let Some(gid) = val.get("group_id").and_then(|v| v.as_u64()) {
                    if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
                        g.collapsed = !g.collapsed;
                    }
                    self.sync_chrome();
                }
            }
            "update_group" => {
                if let Some(gid) = val.get("group_id").and_then(|v| v.as_u64()) {
                    if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
                        if let Some(n) = val.get("name").and_then(|v| v.as_str()) {
                            if !n.trim().is_empty() {
                                g.name = n.trim().to_string();
                            }
                        }
                        if let Some(c) = val.get("color").and_then(|v| v.as_str()) {
                            if !c.is_empty() {
                                g.color = c.to_string();
                            }
                        }
                    }
                    self.sync_chrome();
                }
            }
            "ungroup" => {
                if let Some(gid) = val.get("group_id").and_then(|v| v.as_u64()) {
                    for t in &mut self.tabs {
                        if t.group_id == Some(gid) {
                            t.group_id = None;
                        }
                    }
                    self.groups.retain(|g| g.id != gid);
                    self.sync_chrome();
                }
            }
            "back" | "forward" | "reload" | "stop_loading" => {
                let tid = self.active_tab_id;
                if tid != 0 {
                    let act = match cmd {
                        "stop_loading" => "stop",
                        other => other,
                    };
                    if act == "stop" {
                        if let Some(t) = self.tab_mut(tid) {
                            t.is_loading = false;
                        }
                    } else if act == "reload" {
                        if let Some(t) = self.tab_mut(tid) {
                            t.is_loading = !t.url.starts_with("duckling://");
                        }
                    }
                    self.outbox.push(AndroidCommand::TabNavAction {
                        tab_id: tid,
                        action: act.to_string(),
                    });
                    self.sync_chrome();
                }
            }
            "home" => {
                let hp = self.store.settings.homepage.clone();
                let tid = self.active_tab_id;
                if tid != 0 {
                    self.navigate_tab(tid, &hp);
                }
            }
            "toggle_bookmark" => {
                if let Some(tab) = self.active_tab().cloned() {
                    self.store
                        .toggle_bookmark(&tab.url, &tab.title, Some(&tab.favicon));
                    self.sync_chrome();
                    self.refresh_open_internal_pages(Some("duckling://newtab"));
                    self.refresh_open_internal_pages(Some("duckling://bookmarks"));
                    self.maybe_auto_push_account();
                }
            }
            "save_tab_as_favorite" | "save_active_tab_favorite" => {
                let target_id = val
                    .get("id")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(self.active_tab_id);
                if let Some(tab) = self.tab(target_id).cloned() {
                    self.store
                        .ensure_bookmark(&tab.url, &tab.title, Some(&tab.favicon));
                    self.sync_chrome();
                    self.refresh_open_internal_pages(Some("duckling://newtab"));
                    self.refresh_open_internal_pages(Some("duckling://bookmarks"));
                    self.maybe_auto_push_account();
                }
            }
            "save_session_collection" => {
                let mut refs: Vec<SavedTabRef> = self
                    .tabs
                    .iter()
                    .filter(|t| !t.is_incognito && !t.url.starts_with("duckling://newtab"))
                    .map(|t| SavedTabRef {
                        title: t.title.clone(),
                        url: t.url.clone(),
                        favicon: t.favicon.clone(),
                    })
                    .collect();
                if refs.is_empty() {
                    refs = self
                        .tabs
                        .iter()
                        .map(|t| SavedTabRef {
                            title: t.title.clone(),
                            url: t.url.clone(),
                            favicon: t.favicon.clone(),
                        })
                        .collect();
                }
                let raw_name = val
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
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
                        for (idx, tr) in col.tabs.iter().enumerate() {
                            self.open_tab(&tr.url, false, false, None, idx == 0);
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
                if !id.is_empty() && !raw_url.is_empty() {
                    let url = omnibox::resolve_input(raw_url, &self.store.settings.search_engine);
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
                    self.privacy.allow_http_host(h);
                }
            }
            "set_search_engine" => {
                if let Some(key) = val.get("key").and_then(|v| v.as_str()) {
                    self.store.settings.search_engine = key.to_string();
                    self.apply_settings_side_effects();
                }
            }
            "upload_custom_bg" => {
                let mime = val
                    .get("mime")
                    .and_then(|v| v.as_str())
                    .unwrap_or("image/png");
                if let Some(b64) = val.get("data_base64").and_then(|v| v.as_str()) {
                    if let Ok(bytes) = BASE64.decode(b64) {
                        self.store.save_custom_bg(&bytes, mime);
                        self.refresh_open_internal_pages(Some("duckling://newtab"));
                    }
                }
            }
            "clear_custom_bg" => {
                self.store.clear_custom_bg();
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
                self.sleep_inactive_tabs(1);
            }
            "detect_browsers" => {
                let tid = if source == "tab" && tab_id != 0 {
                    tab_id
                } else {
                    self.active_tab_id
                };
                if tid != 0 {
                    self.last_import_msg = "Hinweis: Android isoliert App-Speicher anderer Browser. Nutze den HTML/JSON Lesezeichen-Import unten oder den Duckling Account Cloud-Sync.".into();
                    self.outbox.push(AndroidCommand::EvalView {
                        view: "tab".into(),
                        tab_id: tid,
                        script: "window.__ducklingPage && window.__ducklingPage.setDetectedBrowsers([]); window.__ducklingPage && window.__ducklingPage.setImportResult('Hinweis: Android isoliert App-Speicher anderer Browser. Nutze unten den HTML/JSON Datei-Import oder den Duckling Account Cloud-Sync.');".into(),
                    });
                }
            }
            "import_bookmarks_file" => {
                let filename = val.get("filename").and_then(|v| v.as_str()).unwrap_or("");
                let content = val.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let lower = filename.to_ascii_lowercase();
                let parsed = if lower.ends_with(".html")
                    || lower.ends_with(".htm")
                    || content.contains("<DL>")
                {
                    importer::parse_bookmarks_html(content)
                } else {
                    importer::parse_chromium_bookmarks_json(content)
                };
                let added = self.store.import_bookmarks_dedup(parsed);
                self.last_import_msg =
                    format!("Datei-Import abgeschlossen: {added} neue Lesezeichen hinzugefügt.");
                self.sync_chrome();
                self.refresh_open_internal_pages(None);
                self.maybe_auto_push_account();
                if let Ok(msg_json) = serde_json::to_string(&self.last_import_msg) {
                    let tid = if source == "tab" && tab_id != 0 {
                        tab_id
                    } else {
                        self.active_tab_id
                    };
                    if tid != 0 {
                        self.outbox.push(AndroidCommand::EvalView {
                            view: "tab".into(),
                            tab_id: tid,
                            script: format!(
                                "window.__ducklingPage && window.__ducklingPage.setImportResult({msg_json});"
                            ),
                        });
                    }
                }
            }
            "install_extension_url" => {
                let url = val
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !url.is_empty() {
                    spawn_extension_url_install(self.store.base_dir.clone(), url);
                }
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
                                format!(
                                    "Erweiterung '{}' (v{}) installiert.",
                                    ext.name, ext.version
                                ),
                                false,
                            ));
                            self.maybe_auto_push_account();
                        }
                        Err(e) => self.last_ext_status = Some((e, true)),
                    },
                    Err(_) => {
                        self.last_ext_status =
                            Some(("Ungültige Base64-Dateidaten.".into(), true));
                    }
                }
                self.refresh_open_internal_pages(Some("duckling://extensions"));
            }
            "install_extension_dir" => {
                let p = val.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
                match self.extensions.install_from_directory(Path::new(p)) {
                    Ok(ext) => {
                        self.last_ext_status =
                            Some((format!("Ordner-Erweiterung '{}' geladen.", ext.name), false));
                    }
                    Err(e) => self.last_ext_status = Some((e, true)),
                }
                self.refresh_open_internal_pages(Some("duckling://extensions"));
            }
            "toggle_extension" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    self.extensions.toggle(id);
                    self.last_ext_status =
                        Some(("Erweiterungsstatus aktualisiert.".into(), false));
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
                let version = val
                    .get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or("1.0.0");
                let description = val
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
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
                self.outbox
                    .push(AndroidCommand::SetChromeDrawerHeight { height: 0.0 });
                if self.right_panel != "none" {
                    self.right_panel = "none".into();
                    self.outbox.push(AndroidCommand::SetRightPanel {
                        mode: "none".into(),
                        ai_url: None,
                    });
                }
                self.open_tab(&target_url, false, false, None, true);
                self.refresh_open_internal_pages(Some("duckling://settings"));
            }
            "duckling_account_open_portal" => {
                let url = if self.account.state.connected {
                    self.account.portal_profile_url()
                } else {
                    self.account.portal_sign_in_url()
                };
                self.outbox
                    .push(AndroidCommand::SetChromeDrawerHeight { height: 0.0 });
                if self.right_panel != "none" {
                    self.right_panel = "none".into();
                    self.outbox.push(AndroidCommand::SetRightPanel {
                        mode: "none".into(),
                        ai_url: None,
                    });
                }
                self.open_tab(&url, false, false, None, true);
            }
            "duckling_account_sync_now" => {
                let direction = val
                    .get("direction")
                    .and_then(|v| v.as_str())
                    .unwrap_or("auto");
                match direction {
                    "push" => {
                        if self.account.state.clerk_client_cookie.is_some() {
                            self.trigger_account_push();
                        } else {
                            self.outbox.push(AndroidCommand::HarvestClerkCookies {
                                is_initial_link: true,
                                source_tab_id: self.active_tab_id,
                            });
                        }
                    }
                    "pull" => {
                        if self.account.state.clerk_client_cookie.is_some() {
                            self.trigger_account_pull(false, None);
                        } else {
                            self.outbox.push(AndroidCommand::HarvestClerkCookies {
                                is_initial_link: false,
                                source_tab_id: self.active_tab_id,
                            });
                        }
                    }
                    _ => {
                        if self.account.state.connected
                            && self.account.state.clerk_client_cookie.is_some()
                        {
                            self.trigger_account_push();
                        } else {
                            self.outbox.push(AndroidCommand::HarvestClerkCookies {
                                is_initial_link: true,
                                source_tab_id: self.active_tab_id,
                            });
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
                let endpoint = val
                    .get("endpoint_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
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
                let tid = if source == "tab" && tab_id != 0 {
                    tab_id
                } else {
                    self.active_tab_id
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
                let tid = self.active_tab_id;
                if tid != 0 {
                    self.outbox.push(AndroidCommand::EvalView {
                        view: "tab".into(),
                        tab_id: tid,
                        script: format!(
                            "window.__ducklingAccountStatus && window.__ducklingAccountStatus({snap});"
                        ),
                    });
                }
            }
            "set_ai_provider" => {
                if let Some(p) = val.get("provider").and_then(|v| v.as_str()) {
                    self.store.settings.ai.provider = p.to_string();
                    self.store.save_settings();
                    self.ai_provider = p.to_string();
                    self.outbox.push(AndroidCommand::SetRightPanel {
                        mode: "ai".into(),
                        ai_url: Some(ai_provider_url(p)),
                    });
                    self.sync_side_panels();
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
                self.sync_side_panels();
            }
            "ai_grab_page_context" => {
                self.pending_ai_auto_prompt = val
                    .get("auto_prompt")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string);
                let tid = self.active_tab_id;
                if tid != 0 {
                    self.outbox.push(AndroidCommand::EvalView {
                        view: "tab".into(),
                        tab_id: tid,
                        script: r#"(function(){ if(window.ipc){ window.ipc.postMessage(JSON.stringify({ cmd: "__ai_page_context", title: document.title || "", url: location.href || "", excerpt: (document.body ? (document.body.innerText || "") : "").slice(0, 6000) })); } })();"#.into(),
                    });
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
                    let payload = serde_json::json!({
                        "request_id": request_id,
                        "ok": false,
                        "text": "Kein Gemini API-Key eingetragen. Tippe oben auf 'API-Setup' oder wechsle zu 'Gemini Web'.",
                    });
                    if let Ok(json) = serde_json::to_string(&payload) {
                        self.outbox.push(AndroidCommand::EvalView {
                            view: "ai".into(),
                            tab_id: 0,
                            script: format!(
                                "window.__ducklingAi && window.__ducklingAi.receiveReply({json});"
                            ),
                        });
                    }
                } else {
                    spawn_gemini_request(request_id, api_key, model, prompt);
                }
            }
            "confirm_save_password" => {
                let save = val.get("save").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(pw) = self.pending_password.take() {
                    if save {
                        self.store
                            .upsert_password(pw.origin, pw.username, pw.password);
                        self.refresh_open_internal_pages(Some("duckling://settings"));
                    }
                }
                self.sync_chrome();
            }
            "add_password" => {
                let origin = val
                    .get("origin")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let username = val
                    .get("username")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let password = val
                    .get("password")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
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
                let delta = val.get("delta").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let tid = self.active_tab_id;
                if let Some(tab) = self.tab_mut(tid) {
                    tab.zoom = if delta == 0.0 {
                        1.0
                    } else {
                        (tab.zoom + delta).clamp(0.5, 2.5)
                    };
                    let z = tab.zoom;
                    self.outbox
                        .push(AndroidCommand::SetTabZoom { tab_id: tid, zoom: z });
                }
                self.sync_side_panels();
            }
            "zoom_reset" => {
                let tid = self.active_tab_id;
                if let Some(tab) = self.tab_mut(tid) {
                    tab.zoom = 1.0;
                    self.outbox.push(AndroidCommand::SetTabZoom {
                        tab_id: tid,
                        zoom: 1.0,
                    });
                }
                self.sync_side_panels();
            }
            "open_devtools" => {
                if self.right_panel != "none" {
                    self.right_panel = "none".into();
                    self.outbox.push(AndroidCommand::SetRightPanel {
                        mode: "none".into(),
                        ai_url: None,
                    });
                    self.sync_chrome();
                }
                let tid = self.active_tab_id;
                if tid != 0 {
                    self.outbox.push(AndroidCommand::EvalView {
                        view: "tab".into(),
                        tab_id: tid,
                        script: MOBILE_DEVTOOLS_TOGGLE_JS.into(),
                    });
                }
            }
            _ => {}
        }
    }

    fn assign_to_group(&mut self, tab_id: u64, group_id: Option<u64>) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let mut tab = self.tabs.remove(pos);
        tab.is_pinned = false;
        tab.group_id = group_id;
        if let Some(gid) = group_id {
            if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
                g.collapsed = false;
            }
            let insert_at = self
                .tabs
                .iter()
                .rposition(|t| t.group_id == Some(gid))
                .map(|i| i + 1)
                .unwrap_or(self.tabs.len());
            self.tabs.insert(insert_at, tab);
        } else {
            self.tabs.push(tab);
        }
    }

    pub fn apply_settings_side_effects_no_push(&mut self) {
        self.privacy.set_policies(
            self.store.settings.tracker_blocker,
            self.store.settings.https_first,
        );
        self.store.save_settings();
        self.outbox.push(AndroidCommand::UpdateChromeLayout {
            show_bookmarks_bar: self.store.settings.show_bookmarks_bar,
            compact_tabs: self.store.settings.compact_tabs,
            cyan_frame: self.store.settings.cyan_frame,
        });
        self.sync_chrome();
        self.refresh_open_internal_pages(None);
    }

    fn apply_settings_side_effects(&mut self) {
        self.apply_settings_side_effects_no_push();
        self.maybe_auto_push_account();
    }

    pub fn on_clerk_cookies_harvested(
        &mut self,
        tab_id: u64,
        cookie_header: &str,
        is_initial_link: bool,
    ) {
        if let Some(ck) = account::extract_client_cookie_from_header(cookie_header) {
            self.account.state.clerk_client_cookie = Some(ck);
            self.account.save();
            self.trigger_account_pull(
                is_initial_link,
                if tab_id > 0 { Some(tab_id) } else { None },
            );
        } else if !is_initial_link {
            self.account.state.last_sync_status =
                "Keine aktive Clerk-Sitzung gefunden – bitte zuerst anmelden.".into();
            self.account.save();
            self.sync_chrome();
            self.refresh_open_internal_pages(Some("duckling://settings"));
        }
    }

    pub fn trigger_account_pull(&mut self, is_initial_link: bool, source_tab_id: Option<u64>) {
        let Some(cookie) = self
            .account
            .state
            .clerk_client_cookie
            .clone()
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
        if !is_initial_link {
            self.account.state.last_sync_status = "Lade Cloud-Einstellungen…".into();
            self.sync_chrome();
        }
        spawn_android_account_pull(clerk_api, cookie, is_initial_link, source_tab_id);
    }

    pub fn trigger_account_push(&mut self) {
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
        let clerk_api = self.account.clerk_api_base();
        self.account.state.last_sync_status = "Synchronisiere mit Duckling Cloud…".into();
        self.sync_chrome();
        spawn_android_account_push(clerk_api, cookie, bundle);
    }

    pub fn maybe_auto_push_account(&mut self) {
        if self.account.state.connected
            && self.account.state.sync_prefs.auto_sync
            && self.account.state.clerk_client_cookie.is_some()
        {
            self.trigger_account_push();
        }
    }

    pub fn handle_account_callback_url(&mut self, tab_id: u64, raw_url: &str) {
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
                self.on_oauth_code_received(code, state_opt);
                if tab_id != 0 {
                    self.navigate_tab(tab_id, "duckling://settings#account");
                }
                return;
            }
        }
        self.outbox.push(AndroidCommand::HarvestClerkCookies {
            is_initial_link: true,
            source_tab_id: tab_id,
        });
    }

    pub fn on_oauth_code_received(&mut self, code: String, state: String) {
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
        let existing_cookie = self.account.state.clerk_client_cookie.clone().unwrap_or_default();

        std::thread::spawn(move || {
            let res = account::exchange_oauth_pkce_code(
                &clerk_api,
                &client_id,
                &redirect_uri,
                &code,
                &verifier,
            );
            if let Some(lock) = CORE.get() {
                if let Ok(mut core) = lock.lock() {
                    match res {
                        Ok((sess, _access, _refresh)) => {
                            core.account.apply_fetched_session(&sess, Some(&existing_cookie));
                            core.account.state.last_sync_status =
                                "Über Clerk OAuth PKCE angemeldet".into();
                            core.account.save();
                            let active_tid = core.active_tab_id;
                            core.outbox.push(AndroidCommand::HarvestClerkCookies {
                                is_initial_link: true,
                                source_tab_id: active_tid,
                            });
                        }
                        Err(err) => {
                            core.account.state.last_sync_error = Some(err.clone());
                            core.account.state.last_sync_status = format!("OAuth-Fehler: {err}");
                            core.account.save();
                        }
                    }
                    core.sync_chrome();
                    core.refresh_open_internal_pages(None);
                }
            }
        });
    }

    pub fn start_oauth_loopback_listener(&self) {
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

        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(180);
            while Instant::now() < deadline {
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
                        let html = "<!DOCTYPE html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>Duckling Account</title><style>body{background:#0c121e;color:#e7eef8;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0;padding:16px;text-align:center}</style></head><body><div><h2 style='color:#00d2ff'>Duckling Account verbunden!</h2><p>Deine Sitzung wird synchronisiert…</p></div></body></html>";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        if let Some(code) = code_opt {
                            if let Some(lock) = CORE.get() {
                                if let Ok(mut core) = lock.lock() {
                                    core.on_oauth_code_received(code, state_opt);
                                    let tid = core.active_tab_id;
                                    if tid != 0 {
                                        core.navigate_tab(tid, "duckling://settings#account");
                                    }
                                }
                            }
                            break;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        });
    }

    fn deliver_page_context_to_ai(&mut self, title: String, url: String, excerpt: String) {
        let auto_prompt = self.pending_ai_auto_prompt.take();
        if self.right_panel != "ai" {
            self.right_panel = "ai".into();
            self.outbox.push(AndroidCommand::SetRightPanel {
                mode: "ai".into(),
                ai_url: Some(ai_provider_url(&self.ai_provider)),
            });
            self.sync_chrome();
        }
        if self.ai_provider == "gemini_api" {
            let ctx = serde_json::json!({
                "title": title,
                "url": url,
                "excerpt": excerpt,
                "auto_prompt": auto_prompt,
            });
            if let Ok(json) = serde_json::to_string(&ctx) {
                self.outbox.push(AndroidCommand::EvalView {
                    view: "ai".into(),
                    tab_id: 0,
                    script: format!(
                        "window.__ducklingAi && window.__ducklingAi.attachPageContext({json});"
                    ),
                });
            }
        } else {
            let formatted = format!(
                "Bitte analysiere folgende Webseite ({} - {}):\n\n{}",
                title, url, excerpt
            );
            if let Ok(text_json) = serde_json::to_string(&formatted) {
                self.outbox.push(AndroidCommand::EvalView {
                    view: "ai".into(),
                    tab_id: 0,
                    script: format!(
                        r#"(function(){{
                          const t = {text_json};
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
                        }})();"#
                    ),
                });
            }
        }
    }

    pub fn start_managed_download(&mut self, url: String, suggested_filename: Option<&str>) {
        let dl_dir = self.store.settings.download_dir.clone();
        let filename = suggested_filename
            .filter(|s| !s.trim().is_empty())
            .map(sanitize_filename)
            .unwrap_or_else(|| derive_filename_from_url(&url));
        let target_path = unique_target_path(&dl_dir, &filename);
        let base_id = format!("dl-{}", unix_now());
        let id = if self.download_signals.contains_key(&base_id) {
            format!("{base_id}-{}", self.download_signals.len())
        } else {
            base_id
        };

        let record = DownloadRecord {
            id: id.clone(),
            filename: target_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&filename)
                .to_string(),
            url,
            path: target_path.to_string_lossy().to_string(),
            total_bytes: None,
            received_bytes: 0,
            speed_bps: 0,
            status: DownloadStatus::Downloading,
            started_at: unix_now(),
            error: None,
        };

        let sig = Arc::new(DownloadControl {
            paused: std::sync::atomic::AtomicBool::new(false),
            cancelled: std::sync::atomic::AtomicBool::new(false),
        });
        self.download_signals.insert(id, Arc::clone(&sig));
        self.store.downloads.insert(0, record.clone());
        self.store.save_downloads();
        self.push_downloads_live();
        self.sync_chrome();

        spawn_download_worker(record, false, sig);
    }

    fn handle_download_action(&mut self, val: &Value) {
        use std::sync::atomic::Ordering;
        let action = val.get("action").and_then(|v| v.as_str()).unwrap_or("");
        match action {
            "start" => {
                if let Some(raw_url) = val.get("url").and_then(|v| v.as_str()) {
                    let u = raw_url.trim().to_string();
                    if u.starts_with("http://") || u.starts_with("https://") {
                        self.start_managed_download(u, None);
                    }
                }
            }
            "pause" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(sig) = self.download_signals.get(id) {
                        sig.paused.store(true, Ordering::SeqCst);
                    } else if let Some(rec) = self.store.downloads.iter_mut().find(|d| d.id == id) {
                        rec.status = DownloadStatus::Paused;
                        self.store.save_downloads();
                        self.push_downloads_live();
                    }
                }
            }
            "resume" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(rec) = self.store.downloads.iter_mut().find(|d| d.id == id) {
                        if rec.status == DownloadStatus::Paused
                            || rec.status == DownloadStatus::Failed
                        {
                            rec.status = DownloadStatus::Downloading;
                            rec.error = None;
                            let cloned = rec.clone();
                            let sig = Arc::new(DownloadControl {
                                paused: std::sync::atomic::AtomicBool::new(false),
                                cancelled: std::sync::atomic::AtomicBool::new(false),
                            });
                            self.download_signals
                                .insert(cloned.id.clone(), Arc::clone(&sig));
                            self.store.save_downloads();
                            self.push_downloads_live();
                            self.sync_chrome();
                            spawn_download_worker(cloned, true, sig);
                        }
                    }
                }
            }
            "cancel" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(sig) = self.download_signals.remove(id) {
                        sig.cancelled.store(true, Ordering::SeqCst);
                    }
                    if let Some(rec) = self.store.downloads.iter_mut().find(|d| d.id == id) {
                        let _ = fs::remove_file(format!("{}.part", rec.path));
                        rec.status = DownloadStatus::Cancelled;
                        rec.speed_bps = 0;
                    }
                    self.store.save_downloads();
                    self.push_downloads_live();
                    self.sync_chrome();
                }
            }
            "open" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(rec) = self.store.downloads.iter().find(|d| d.id == id) {
                        self.outbox.push(AndroidCommand::OpenExternalFile {
                            path: rec.path.clone(),
                            reveal: false,
                        });
                    }
                }
            }
            "reveal" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                    if let Some(rec) = self.store.downloads.iter().find(|d| d.id == id) {
                        self.outbox.push(AndroidCommand::OpenExternalFile {
                            path: rec.path.clone(),
                            reveal: true,
                        });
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
}

const MOBILE_DEVTOOLS_TOGGLE_JS: &str = r##"(function() {
  const existing = document.getElementById("__duckling-mobile-devtools");
  if (existing) { existing.remove(); return; }

  if (!window.__ducklingConsoleLogs) {
    window.__ducklingConsoleLogs = [];
    ["log", "warn", "error", "info"].forEach(function(lvl) {
      const orig = console[lvl];
      console[lvl] = function() {
        const msg = Array.from(arguments).map(function(a) {
          try { return typeof a === "object" ? JSON.stringify(a) : String(a); }
          catch (_) { return String(a); }
        }).join(" ");
        window.__ducklingConsoleLogs.push({ lvl: lvl, msg: msg });
        if (window.__ducklingConsoleLogs.length > 150) window.__ducklingConsoleLogs.shift();
        if (window.__ducklingRenderConsole) window.__ducklingRenderConsole();
        if (orig) return orig.apply(console, arguments);
      };
    });
    window.addEventListener("error", function(ev) {
      window.__ducklingConsoleLogs.push({ lvl: "error", msg: (ev.message || "Error") + " (" + (ev.filename || "") + ":" + (ev.lineno || 0) + ")" });
      if (window.__ducklingRenderConsole) window.__ducklingRenderConsole();
    });
  }

  const box = document.createElement("div");
  box.id = "__duckling-mobile-devtools";
  box.style.cssText = "position:fixed;left:0;right:0;bottom:0;height:52vh;z-index:2147483647;background:#0c121e;color:#e7eef8;border-top:2px solid #00d2ff;display:flex;flex-direction:column;font-family:ui-monospace,monospace;font-size:12px;box-shadow:0 -10px 30px rgba(0,0,0,0.6)";
  box.innerHTML = '<div style="display:flex;align-items:center;justify-content:space-between;padding:8px 12px;background:#161f30;border-bottom:1px solid #202c42;font-family:system-ui,sans-serif">' +
    '<strong style="color:#00d2ff;font-size:13px">ducklingWeb Mobile DevTools</strong>' +
    '<div style="display:flex;gap:8px">' +
      '<button id="__dw-dt-info" style="background:#1c273b;color:#e7eef8;border:1px solid #2a3954;border-radius:6px;padding:4px 9px;font-size:11px">DOM Info</button>' +
      '<button id="__dw-dt-clear" style="background:#1c273b;color:#e7eef8;border:1px solid #2a3954;border-radius:6px;padding:4px 9px;font-size:11px">Clear</button>' +
      '<button id="__dw-dt-close" style="background:#ff5c7c;color:#fff;border:none;border-radius:6px;padding:4px 10px;font-weight:700;font-size:12px">×</button>' +
    '</div></div>' +
    '<div id="__dw-dt-out" style="flex:1;overflow-y:auto;padding:8px 10px;display:flex;flex-direction:column;gap:4px;word-break:break-word"></div>' +
    '<form id="__dw-dt-form" style="display:flex;gap:6px;padding:8px;background:#111826;border-top:1px solid #202c42">' +
      '<input id="__dw-dt-in" type="text" placeholder="JavaScript ausführen (z.B. document.title)…" autocapitalize="off" autocomplete="off" style="flex:1;background:#090e17;color:#e7eef8;border:1px solid #2a3954;border-radius:7px;padding:8px 10px;font-family:ui-monospace,monospace;font-size:12px;outline:none" />' +
      '<button type="submit" style="background:#00d2ff;color:#05131d;border:none;border-radius:7px;padding:8px 13px;font-weight:700;font-size:12px">Run</button>' +
    '</form>';
  document.documentElement.appendChild(box);

  const out = document.getElementById("__dw-dt-out");
  window.__ducklingRenderConsole = function() {
    if (!out) return;
    out.innerHTML = "";
    if (!window.__ducklingConsoleLogs.length) {
      out.innerHTML = '<div style="color:#8ea0b8">Konsole bereit. Tippe unten JS-Befehle ein oder klicke auf DOM Info.</div>';
      return;
    }
    window.__ducklingConsoleLogs.forEach(function(item) {
      const row = document.createElement("div");
      const col = item.lvl === "error" ? "#ff5c7c" : (item.lvl === "warn" ? "#ffb84d" : "#a9d1ff");
      row.style.cssText = "padding:4px 6px;border-bottom:1px solid rgba(255,255,255,0.06);color:" + col;
      row.textContent = "[" + item.lvl + "] " + item.msg;
      out.appendChild(row);
    });
    out.scrollTop = out.scrollHeight;
  };
  window.__ducklingRenderConsole();

  document.getElementById("__dw-dt-close").onclick = function() { box.remove(); };
  document.getElementById("__dw-dt-clear").onclick = function() {
    window.__ducklingConsoleLogs = [];
    window.__ducklingRenderConsole();
  };
  document.getElementById("__dw-dt-info").onclick = function() {
    console.info("URL:", location.href, "| Elemente:", document.querySelectorAll("*").length, "| LocalStorage Keys:", Object.keys(localStorage || {}).length, "| UA:", navigator.userAgent);
  };
  document.getElementById("__dw-dt-form").onsubmit = function(e) {
    e.preventDefault();
    const inp = document.getElementById("__dw-dt-in");
    const code = (inp.value || "").trim();
    if (!code) return;
    inp.value = "";
    console.log("> " + code);
    try {
      const res = (0, eval)(code);
      console.log("<-", res);
    } catch (err) {
      console.error(String(err));
    }
  };
})();"##;

fn spawn_android_account_pull(
    clerk_api: String,
    cookie: String,
    is_initial_link: bool,
    source_tab_id: Option<u64>,
) {
    std::thread::spawn(move || {
        let res = account::fetch_clerk_client_session(&clerk_api, &cookie);
        if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                match res {
                    Ok(fetched) => {
                        let was_connected = core.account.state.connected;
                        core.account.apply_fetched_session(&fetched, Some(&cookie));
                        let mut should_push_back = false;

                        if let Some(bundle) = &fetched.cloud_bundle {
                            if is_initial_link
                                || bundle.updated_at > core.account.state.last_synced_bundle_at
                            {
                                let prefs = core.account.state.sync_prefs.clone();
                                let c = &mut *core;
                                let summary = account::apply_cloud_sync_bundle(
                                    bundle,
                                    &mut c.store,
                                    &mut c.extensions,
                                    &prefs,
                                    is_initial_link,
                                );
                                core.account.state.last_synced_bundle_at = bundle.updated_at;
                                core.account.state.last_sync_at = Some(unix_now());
                                core.account.state.last_sync_status = summary;
                                core.account.save();
                                core.apply_settings_side_effects_no_push();
                                if is_initial_link {
                                    should_push_back = true;
                                }
                            } else {
                                core.account.state.last_sync_at = Some(unix_now());
                                core.account.state.last_sync_status =
                                    "Cloud-Stand ist aktuell".into();
                                core.account.save();
                            }
                        } else {
                            core.account.state.last_sync_status =
                                "Verbunden – erstelle initiales Cloud-Backup…".into();
                            core.account.save();
                            should_push_back = true;
                        }

                        if should_push_back {
                            core.trigger_account_push();
                        }

                        if is_initial_link || !was_connected {
                            if let Some(tid) = source_tab_id {
                                let should_redirect = core
                                    .tab(tid)
                                    .map(|t| {
                                        account::is_duckling_auth_host(&t.url)
                                            || t.url.starts_with("duckling://account/callback")
                                            || t.url.starts_with("duckling://auth/clerk/callback")
                                    })
                                    .unwrap_or(false);
                                if should_redirect {
                                    core.navigate_tab(tid, "duckling://settings#account");
                                }
                            }
                        }
                    }
                    Err(err) => {
                        if is_initial_link
                            && core.account.pending_portal_auth
                            && !core.account.state.connected
                        {
                            core.account.state.last_sync_status =
                                "Warte auf Anmeldung im Duckling Account Portal…".into();
                            core.account.state.last_sync_error = None;
                            core.account.save();
                        } else {
                            core.account.state.last_sync_error = Some(err.clone());
                            core.account.state.last_sync_status = format!("Sync-Hinweis: {err}");
                            core.account.save();
                        }
                    }
                }
                core.sync_chrome();
                core.refresh_open_internal_pages(None);
            }
        }
    });
}

fn spawn_android_account_push(
    clerk_api: String,
    cookie: String,
    bundle: account::CloudSyncBundle,
) {
    let updated_at = bundle.updated_at;
    std::thread::spawn(move || {
        let res = account::push_bundle_to_clerk(&clerk_api, &cookie, &bundle);
        if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                match res {
                    Ok(fetched) => {
                        if let Some(rot) = fetched.rotated_client_cookie.filter(|s| !s.is_empty()) {
                            core.account.state.clerk_client_cookie = Some(rot);
                        }
                        core.account.state.last_synced_bundle_at = updated_at;
                        core.account.state.last_sync_at = Some(unix_now());
                        core.account.state.last_sync_status =
                            "Mit Duckling Cloud synchronisiert".into();
                        core.account.state.last_sync_error = None;
                        core.account.save();
                    }
                    Err(err) => {
                        core.account.state.last_sync_error = Some(err.clone());
                        core.account.state.last_sync_status = format!("Sync-Fehler: {err}");
                        core.account.save();
                    }
                }
                core.sync_chrome();
                core.refresh_open_internal_pages(Some("duckling://settings"));
                core.refresh_open_internal_pages(Some("duckling://newtab"));
            }
        }
    });
}

fn spawn_extension_url_install(base_dir: PathBuf, url: String) {
    std::thread::spawn(move || {
        let tmp_dir = base_dir.join("tmp_ext_dl");
        let _ = fs::create_dir_all(&tmp_dir);
        let mut temp_mgr = ExtensionManager::load(&tmp_dir);
        let res = temp_mgr.install_from_url(&url);
        if let Some(core_lock) = CORE.get() {
            if let Ok(mut core) = core_lock.lock() {
                match res {
                    Ok(ext) => {
                        if let Some(pos) = core
                            .extensions
                            .extensions
                            .iter()
                            .position(|e| e.id == ext.id || e.name == ext.name)
                        {
                            core.extensions.extensions[pos] = ext.clone();
                        } else {
                            core.extensions.extensions.insert(0, ext.clone());
                        }
                        core.extensions.save();
                        core.last_ext_status = Some((
                            format!(
                                "Erweiterung '{}' (v{}) erfolgreich installiert.",
                                ext.name, ext.version
                            ),
                            false,
                        ));
                        core.maybe_auto_push_account();
                    }
                    Err(e) => {
                        core.last_ext_status = Some((e, true));
                    }
                }
                core.refresh_open_internal_pages(Some("duckling://extensions"));
            }
        }
    });
}

fn spawn_gemini_request(request_id: String, api_key: String, model: String, prompt: String) {
    std::thread::spawn(move || {
        let endpoint = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
            model.trim(),
            api_key.trim()
        );
        let body = serde_json::json!({
            "contents": [{ "parts": [{ "text": prompt }] }]
        });
        let (ok, text) = match ureq::post(&endpoint)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
        {
            Ok(resp) => match serde_json::from_reader::<_, Value>(resp.into_reader()) {
                Ok(json) => match json
                    .pointer("/candidates/0/content/parts/0/text")
                    .and_then(|v| v.as_str())
                {
                    Some(t) if !t.is_empty() => (true, t.to_string()),
                    _ => (false, format!("Leere Antwort von Gemini API: {json}")),
                },
                Err(e) => (false, format!("Fehler beim Lesen der API-Antwort: {e}")),
            },
            Err(ureq::Error::Status(code, resp)) => {
                let err_txt = resp.into_string().unwrap_or_default();
                (false, format!("Gemini API HTTP {code}: {err_txt}"))
            }
            Err(e) => (false, format!("Netzwerkfehler zur Gemini API: {e}")),
        };

        if let Some(core_lock) = CORE.get() {
            if let Ok(mut core) = core_lock.lock() {
                let payload = serde_json::json!({
                    "request_id": request_id,
                    "ok": ok,
                    "text": text,
                });
                if let Ok(json) = serde_json::to_string(&payload) {
                    core.outbox.push(AndroidCommand::EvalView {
                        view: "ai".into(),
                        tab_id: 0,
                        script: format!(
                            "window.__ducklingAi && window.__ducklingAi.receiveReply({json});"
                        ),
                    });
                }
            }
        }
    });
}

fn spawn_download_worker(record: DownloadRecord, is_resume: bool, signal: Arc<DownloadControl>) {
    use std::sync::atomic::Ordering;
    std::thread::spawn(move || {
        let id = record.id.clone();
        let final_path = PathBuf::from(&record.path);
        let part_path = PathBuf::from(format!("{}.part", record.path));

        let mut existing_bytes = if is_resume && part_path.exists() {
            fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0)
        } else {
            0
        };

        let mut req = ureq::get(&record.url)
            .set("User-Agent", "Mozilla/5.0 (Linux; Android 15) DucklingWeb/1.1")
            .timeout(Duration::from_secs(30));

        if existing_bytes > 0 {
            req = req.set("Range", &format!("bytes={existing_bytes}-"));
        }

        let update_progress = |received: u64,
                               total: Option<u64>,
                               speed: u64,
                               status: DownloadStatus,
                               err: Option<String>| {
            if let Some(core_lock) = CORE.get() {
                if let Ok(mut core) = core_lock.lock() {
                    let mut terminal = false;
                    let mut completed_info = None;
                    if let Some(rec) = core.store.downloads.iter_mut().find(|d| d.id == id) {
                        terminal = rec.status != status;
                        rec.received_bytes = received;
                        if total.is_some() {
                            rec.total_bytes = total;
                        }
                        rec.speed_bps = speed;
                        rec.status = status;
                        rec.error = err;
                        if status == DownloadStatus::Completed {
                            completed_info = Some((rec.filename.clone(), rec.path.clone()));
                        }
                    }
                    if let Some((fname, fpath)) = completed_info {
                        let lower = fname.to_ascii_lowercase();
                        if lower.ends_with(".xpi")
                            || lower.ends_with(".crx")
                            || lower.ends_with(".user.js")
                        {
                            if let Ok(bytes) = fs::read(&fpath) {
                                if let Ok(ext) = core.extensions.install_from_bytes(&fname, &bytes)
                                {
                                    core.last_ext_status = Some((
                                        format!(
                                            "Erweiterung '{}' (v{}) automatisch installiert.",
                                            ext.name, ext.version
                                        ),
                                        false,
                                    ));
                                    core.refresh_open_internal_pages(Some("duckling://extensions"));
                                }
                            }
                        }
                    }
                    if terminal {
                        core.store.save_downloads();
                        core.sync_chrome();
                    }
                    core.push_downloads_live();
                }
            }
        };

        let resp = match req.call() {
            Ok(r) => r,
            Err(err) => {
                update_progress(
                    existing_bytes,
                    record.total_bytes,
                    0,
                    DownloadStatus::Failed,
                    Some(err.to_string()),
                );
                return;
            }
        };

        let status_code = resp.status();
        let content_len = resp
            .header("Content-Length")
            .and_then(|v| v.parse::<u64>().ok());

        let append_mode = existing_bytes > 0 && status_code == 206;
        if !append_mode {
            existing_bytes = 0;
        }
        let total_bytes = content_len
            .map(|c| c.saturating_add(existing_bytes))
            .or(record.total_bytes);

        if let Some(parent) = final_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let file_res = if append_mode {
            OpenOptions::new().create(true).append(true).open(&part_path)
        } else {
            File::create(&part_path)
        };

        let mut file = match file_res {
            Ok(f) => f,
            Err(err) => {
                update_progress(
                    existing_bytes,
                    total_bytes,
                    0,
                    DownloadStatus::Failed,
                    Some(err.to_string()),
                );
                return;
            }
        };

        let mut reader = resp.into_reader();
        let mut buf = [0u8; 32 * 1024];
        let mut received = existing_bytes;
        let mut last_tick = Instant::now();
        let mut window_bytes = 0u64;

        loop {
            if signal.cancelled.load(Ordering::SeqCst) {
                drop(file);
                let _ = fs::remove_file(&part_path);
                update_progress(0, total_bytes, 0, DownloadStatus::Cancelled, None);
                return;
            }
            if signal.paused.load(Ordering::SeqCst) {
                let _ = file.flush();
                update_progress(received, total_bytes, 0, DownloadStatus::Paused, None);
                return;
            }
            match reader.read(&mut buf) {
                Ok(0) => {
                    let _ = file.flush();
                    drop(file);
                    if final_path.exists() {
                        let _ = fs::remove_file(&final_path);
                    }
                    if let Err(err) = fs::rename(&part_path, &final_path) {
                        update_progress(
                            received,
                            Some(received),
                            0,
                            DownloadStatus::Failed,
                            Some(err.to_string()),
                        );
                        return;
                    }
                    update_progress(
                        received,
                        total_bytes.or(Some(received)),
                        0,
                        DownloadStatus::Completed,
                        None,
                    );
                    return;
                }
                Ok(n) => {
                    if let Err(err) = file.write_all(&buf[..n]) {
                        update_progress(
                            received,
                            total_bytes,
                            0,
                            DownloadStatus::Failed,
                            Some(err.to_string()),
                        );
                        return;
                    }
                    received = received.saturating_add(n as u64);
                    window_bytes = window_bytes.saturating_add(n as u64);
                    let elapsed = last_tick.elapsed();
                    if elapsed >= Duration::from_millis(220) {
                        let speed = ((window_bytes as f64) / elapsed.as_secs_f64()) as u64;
                        update_progress(received, total_bytes, speed, DownloadStatus::Downloading, None);
                        last_tick = Instant::now();
                        window_bytes = 0;
                    }
                }
                Err(err) => {
                    let _ = file.flush();
                    update_progress(
                        received,
                        total_bytes,
                        0,
                        DownloadStatus::Failed,
                        Some(err.to_string()),
                    );
                    return;
                }
            }
        }
    });
}

fn unique_target_path(download_dir: &str, filename: &str) -> PathBuf {
    let dir = PathBuf::from(download_dir);
    let _ = fs::create_dir_all(&dir);
    let clean_name = sanitize_filename(filename);
    let base = Path::new(&clean_name);
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = base.extension().and_then(|s| s.to_str());

    let mut candidate = dir.join(&clean_name);
    let mut idx = 1u32;
    while candidate.exists() {
        let next_name = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({idx}).{e}"),
            _ => format!("{stem} ({idx})"),
        };
        candidate = dir.join(next_name);
        idx += 1;
    }
    candidate
}

fn derive_filename_from_url(raw: &str) -> String {
    if let Ok(parsed) = url::Url::parse(raw) {
        if let Some(last) = parsed
            .path_segments()
            .and_then(|mut s| s.rfind(|seg| !seg.is_empty()))
        {
            return sanitize_filename(last);
        }
        if let Some(host) = parsed.host_str() {
            return sanitize_filename(&format!("{host}.bin"));
        }
    }
    "download.bin".to_string()
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "download.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

// ============================================================================
// JNI Exports for `group.duckling.web.NativeBridge` (Android)
// ============================================================================

#[cfg(target_os = "android")]
pub mod jni_exports {
use super::*;

fn jstr_to_string(env: &mut JNIEnv, s: JString) -> String {
    env.get_string(&s)
        .map(|js| js.into())
        .unwrap_or_default()
}

fn string_to_jstr(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s)
        .map(|js| js.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeInit(
    mut env: JNIEnv,
    _class: JClass,
    data_dir: JString,
    download_dir: JString,
) -> jstring {
    let data_path = PathBuf::from(jstr_to_string(&mut env, data_dir));
    let dl_path = PathBuf::from(jstr_to_string(&mut env, download_dir));

    let lock = CORE.get_or_init(|| Arc::new(Mutex::new(AndroidCore::init(data_path, dl_path))));
    let out = if let Ok(mut core) = lock.lock() {
        core.drain_commands_json()
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativePollCommands(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            let mins = core.store.settings.performance.tab_sleep_minutes as u64;
            if mins > 0 {
                core.sleep_inactive_tabs(mins * 60);
            }
            core.drain_commands_json()
        } else {
            "[]".into()
        }
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeHandleIpc(
    mut env: JNIEnv,
    _class: JClass,
    source: JString,
    tab_id: i64,
    payload: JString,
) -> jstring {
    let src = jstr_to_string(&mut env, source);
    let body = jstr_to_string(&mut env, payload);
    let out = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            core.handle_ipc(&src, tab_id.max(0) as u64, &body);
            core.drain_commands_json()
        } else {
            "[]".into()
        }
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeResolveInternalUrl(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
) -> jni::sys::jbyteArray {
    let u = jstr_to_string(&mut env, url);
    let (status, mime, body) = if let Some(lock) = CORE.get() {
        if let Ok(core) = lock.lock() {
            core.resolve_internal_resource(&u)
        } else {
            (500, "text/plain", Cow::Borrowed(&b"Lock Error"[..]))
        }
    } else {
        (503, "text/plain", Cow::Borrowed(&b"Not Initialized"[..]))
    };

    // Pack header `<status>\n<mime>\n` followed by raw bytes for zero-base64 overhead
    let header = format!("{status}\n{mime}\n");
    let mut packed = Vec::with_capacity(header.len() + body.len());
    packed.extend_from_slice(header.as_bytes());
    packed.extend_from_slice(&body);

    env.byte_array_from_slice(&packed)
        .map(|arr| arr.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeCheckNavigation(
    mut env: JNIEnv,
    _class: JClass,
    tab_id: i64,
    url: JString,
    is_main_frame: jni::sys::jboolean,
) -> jstring {
    let u = jstr_to_string(&mut env, url);
    let main_frame = is_main_frame != 0;
    let res = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            core.on_navigation_check(tab_id.max(0) as u64, &u, main_frame)
                .to_string()
        } else {
            r#"{"action":"allow"}"#.into()
        }
    } else {
        r#"{"action":"allow"}"#.into()
    };
    string_to_jstr(&mut env, &res)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeOnPageLoad(
    mut env: JNIEnv,
    _class: JClass,
    tab_id: i64,
    started: jni::sys::jboolean,
    url: JString,
) -> jstring {
    let u = jstr_to_string(&mut env, url);
    let out = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            core.on_page_load(tab_id.max(0) as u64, started != 0, &u);
            core.drain_commands_json()
        } else {
            "[]".into()
        }
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeOnTitleChanged(
    mut env: JNIEnv,
    _class: JClass,
    tab_id: i64,
    title: JString,
) -> jstring {
    let t = jstr_to_string(&mut env, title);
    let out = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            core.on_title_changed(tab_id.max(0) as u64, &t);
            core.drain_commands_json()
        } else {
            "[]".into()
        }
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeOnNewWindowRequest(
    mut env: JNIEnv,
    _class: JClass,
    tab_id: i64,
    url: JString,
) -> jstring {
    let u = jstr_to_string(&mut env, url);
    let out = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            if core.privacy.match_tracker(&u).is_none() {
                let incog = core
                    .tab(tab_id.max(0) as u64)
                    .map(|t| t.is_incognito)
                    .unwrap_or(false);
                let mut target = u;
                if let HttpsDecision::Upgraded { to, .. } = core.privacy.apply_https_first(&target) {
                    target = to;
                }
                core.open_tab(&target, false, incog, None, true);
            }
            core.drain_commands_json()
        } else {
            "[]".into()
        }
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeOnDownloadRequested(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
    suggested_filename: JString,
) -> jstring {
    let u = jstr_to_string(&mut env, url);
    let fname = jstr_to_string(&mut env, suggested_filename);
    let out = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            if u.starts_with("http://") || u.starts_with("https://") {
                core.start_managed_download(u, Some(&fname));
            }
            core.drain_commands_json()
        } else {
            "[]".into()
        }
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeOnExternalIntentUrl(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
) -> jstring {
    let u = jstr_to_string(&mut env, url);
    let out = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            let trimmed = u.trim();
            if !trimmed.is_empty() {
                if trimmed.starts_with("duckling://account/callback")
                    || trimmed.starts_with("duckling://auth/clerk/callback")
                {
                    let tid = core.active_tab_id;
                    core.handle_account_callback_url(tid, trimmed);
                } else {
                    core.open_tab(trimmed, false, false, None, true);
                }
            }
            core.drain_commands_json()
        } else {
            "[]".into()
        }
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeOnClerkCookies(
    mut env: JNIEnv,
    _class: JClass,
    tab_id: i64,
    cookie_header: JString,
    is_initial_link: jni::sys::jboolean,
) -> jstring {
    let hdr = jstr_to_string(&mut env, cookie_header);
    let out = if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            core.on_clerk_cookies_harvested(
                tab_id.max(0) as u64,
                &hdr,
                is_initial_link != 0,
            );
            core.drain_commands_json()
        } else {
            "[]".into()
        }
    } else {
        "[]".into()
    };
    string_to_jstr(&mut env, &out)
}

#[no_mangle]
pub extern "system" fn Java_group_duckling_web_NativeBridge_nativeOnAppClosing(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(lock) = CORE.get() {
        if let Ok(mut core) = lock.lock() {
            if core.store.settings.clear_on_exit {
                core.store.clear_history();
            }
        }
    }
}
} // mod jni_exports

// ============================================================================
// C-ABI FFI Exports for Native iOS / iPadOS Swift App (`libducklingweb.a`)
// ============================================================================

#[cfg(target_os = "ios")]
pub mod ios_ffi {
    use super::*;
    use std::ffi::{CStr, CString};
    use std::os::raw::c_char;

    unsafe fn cstr_to_string(ptr: *const c_char) -> String {
        if ptr.is_null() {
            return String::new();
        }
        CStr::from_ptr(ptr).to_string_lossy().into_owned()
    }

    fn string_to_cstr(s: &str) -> *mut c_char {
        CString::new(s)
            .or_else(|_| CString::new(s.replace('\0', "")))
            .map(|cs| cs.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_free_string(ptr: *mut c_char) {
        if !ptr.is_null() {
            let _ = CString::from_raw(ptr);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_free_bytes(ptr: *mut u8, len: usize) {
        if !ptr.is_null() && len > 0 {
            let _ = Vec::from_raw_parts(ptr, len, len);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_init(
        data_dir: *const c_char,
        download_dir: *const c_char,
    ) -> *mut c_char {
        let data_path = PathBuf::from(cstr_to_string(data_dir));
        let dl_path = PathBuf::from(cstr_to_string(download_dir));
        let lock = CORE.get_or_init(|| Arc::new(Mutex::new(AndroidCore::init(data_path, dl_path))));
        let out = if let Ok(mut core) = lock.lock() {
            core.drain_commands_json()
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub extern "C" fn duckling_ios_poll_commands() -> *mut c_char {
        let out = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                let mins = core.store.settings.performance.tab_sleep_minutes as u64;
                if mins > 0 {
                    core.sleep_inactive_tabs(mins * 60);
                }
                core.drain_commands_json()
            } else {
                "[]".into()
            }
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_handle_ipc(
        source: *const c_char,
        tab_id: i64,
        payload: *const c_char,
    ) -> *mut c_char {
        let src = cstr_to_string(source);
        let body = cstr_to_string(payload);
        let out = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                core.handle_ipc(&src, tab_id.max(0) as u64, &body);
                core.drain_commands_json()
            } else {
                "[]".into()
            }
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_resolve_internal_url(
        url: *const c_char,
        out_len: *mut usize,
    ) -> *mut u8 {
        let u = cstr_to_string(url);
        let (status, mime, body) = if let Some(lock) = CORE.get() {
            if let Ok(core) = lock.lock() {
                core.resolve_internal_resource(&u)
            } else {
                (500, "text/plain", Cow::Borrowed(&b"Lock Error"[..]))
            }
        } else {
            (503, "text/plain", Cow::Borrowed(&b"Not Initialized"[..]))
        };
        let header = format!("{status}\n{mime}\n");
        let mut packed = Vec::with_capacity(header.len() + body.len());
        packed.extend_from_slice(header.as_bytes());
        packed.extend_from_slice(&body);
        let mut boxed = packed.into_boxed_slice();
        let len = boxed.len();
        let ptr = boxed.as_mut_ptr();
        std::mem::forget(boxed);
        if !out_len.is_null() {
            *out_len = len;
        }
        ptr
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_check_navigation(
        tab_id: i64,
        url: *const c_char,
        is_main_frame: u8,
    ) -> *mut c_char {
        let u = cstr_to_string(url);
        let res = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                let v = core.on_navigation_check(tab_id.max(0) as u64, &u, is_main_frame != 0);
                serde_json::to_string(&v).unwrap_or_else(|_| r#"{"action":"allow"}"#.into())
            } else {
                r#"{"action":"allow"}"#.into()
            }
        } else {
            r#"{"action":"allow"}"#.into()
        };
        string_to_cstr(&res)
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_on_page_load(
        tab_id: i64,
        started: u8,
        url: *const c_char,
    ) -> *mut c_char {
        let u = cstr_to_string(url);
        let out = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                core.on_page_load(tab_id.max(0) as u64, started != 0, &u);
                core.drain_commands_json()
            } else {
                "[]".into()
            }
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_on_title_changed(
        tab_id: i64,
        title: *const c_char,
    ) -> *mut c_char {
        let t = cstr_to_string(title);
        let out = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                core.on_title_changed(tab_id.max(0) as u64, &t);
                core.drain_commands_json()
            } else {
                "[]".into()
            }
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_on_new_window_request(
        tab_id: i64,
        url: *const c_char,
    ) -> *mut c_char {
        let u = cstr_to_string(url);
        let out = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                if core.privacy.match_tracker(&u).is_none() {
                    let incog = core
                        .tab(tab_id.max(0) as u64)
                        .map(|t| t.is_incognito)
                        .unwrap_or(false);
                    let mut target = u;
                    if let HttpsDecision::Upgraded { to, .. } =
                        core.privacy.apply_https_first(&target)
                    {
                        target = to;
                    }
                    core.open_tab(&target, false, incog, None, true);
                }
                core.drain_commands_json()
            } else {
                "[]".into()
            }
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_on_download_requested(
        url: *const c_char,
        suggested_filename: *const c_char,
    ) -> *mut c_char {
        let u = cstr_to_string(url);
        let fname = cstr_to_string(suggested_filename);
        let out = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                if u.starts_with("http://") || u.starts_with("https://") {
                    core.start_managed_download(u, Some(&fname));
                }
                core.drain_commands_json()
            } else {
                "[]".into()
            }
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_on_external_url(url: *const c_char) -> *mut c_char {
        let u = cstr_to_string(url);
        let out = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                let trimmed = u.trim();
                if !trimmed.is_empty() {
                    if trimmed.starts_with("duckling://account/callback")
                        || trimmed.starts_with("duckling://auth/clerk/callback")
                    {
                        let tid = core.active_tab_id;
                        core.handle_account_callback_url(tid, trimmed);
                    } else {
                        core.open_tab(trimmed, false, false, None, true);
                    }
                }
                core.drain_commands_json()
            } else {
                "[]".into()
            }
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub unsafe extern "C" fn duckling_ios_on_clerk_cookies(
        tab_id: i64,
        cookie_header: *const c_char,
        is_initial_link: u8,
    ) -> *mut c_char {
        let hdr = cstr_to_string(cookie_header);
        let out = if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                core.on_clerk_cookies_harvested(
                    tab_id.max(0) as u64,
                    &hdr,
                    is_initial_link != 0,
                );
                core.drain_commands_json()
            } else {
                "[]".into()
            }
        } else {
            "[]".into()
        };
        string_to_cstr(&out)
    }

    #[no_mangle]
    pub extern "C" fn duckling_ios_on_app_closing() {
        if let Some(lock) = CORE.get() {
            if let Ok(mut core) = lock.lock() {
                if core.store.settings.clear_on_exit {
                    core.store.clear_history();
                }
            }
        }
    }
} // mod ios_ffi
