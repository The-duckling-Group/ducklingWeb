use crate::downloads::DownloadManager;
use crate::events::{BrowserEvent, IpcSource};
use crate::privacy::{HttpsDecision, PrivacyManager};
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::{EventLoop, EventLoopProxy};
use tao::window::{Icon, Window, WindowBuilder};
use wry::http::Response;
use wry::{PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix;
#[cfg(target_os = "linux")]
use wry::{WebViewBuilderExtUnix, WebViewExtUnix};

pub type ProtocolResponder =
    Arc<dyn Fn(&str) -> Response<Cow<'static, [u8]>> + Send + Sync + 'static>;

pub fn default_browser_user_agent() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0"
    }
    #[cfg(target_os = "linux")]
    {
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
}

const CONTENT_INIT_SCRIPT: &str = r#"(function() {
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

  window.addEventListener("DOMContentLoaded", () => {
    reportBestFavicon();
    if (document.documentElement) {
      headObserver.observe(document.documentElement, { childList: true, subtree: true });
    }
    if (window.__ducklingMuted) {
      window.__ducklingSetMuted(true);
    }
  });
  window.addEventListener("load", reportBestFavicon);

  // --- Password Submit Detection (trusted user submits only) ---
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

  // --- Trusted Browser Keyboard Shortcuts ---
  window.addEventListener("keydown", (e) => {
    if (!e.isTrusted) return;
    const ctrl = e.ctrlKey || e.metaKey;
    let action = null;
    if (ctrl && e.shiftKey && (e.key === "T" || e.key === "t")) action = "reopen_closed_tab";
    else if (ctrl && e.shiftKey && (e.key === "N" || e.key === "n")) action = "new_incognito_tab";
    else if (ctrl && e.shiftKey && (e.key === "A" || e.key === "a")) action = "toggle_ai_sidebar";
    else if (ctrl && e.shiftKey && e.key === "Tab") action = "prev_tab";
    else if (ctrl && !e.shiftKey && e.key === "Tab") action = "next_tab";
    else if (ctrl && !e.shiftKey && (e.key === "t" || e.key === "T")) action = "new_tab";
    else if (ctrl && !e.shiftKey && (e.key === "w" || e.key === "W")) action = "close_tab";
    else if (ctrl && !e.shiftKey && (e.key === "k" || e.key === "K")) action = "quick_switch_tabs";
    else if (ctrl && (e.key === "l" || e.key === "L")) action = "focus_omnibox";
    else if (ctrl && (e.key === "h" || e.key === "H")) action = "open_history";
    else if (ctrl && (e.key === "j" || e.key === "J")) action = "open_downloads";
    else if (ctrl && e.key === ",") action = "open_settings";
    else if (ctrl && (e.key === "m" || e.key === "M")) action = "toggle_mute_active";
    else if (ctrl && !e.shiftKey && !e.altKey && e.key >= "1" && e.key <= "9") action = "tab_index_" + e.key;
    else if (ctrl && (e.key === "=" || e.key === "+")) action = "zoom_in";
    else if (ctrl && (e.key === "-" || e.key === "_")) action = "zoom_out";
    else if (ctrl && e.key === "0") action = "zoom_reset";
    else if (e.key === "F5" || (ctrl && (e.key === "r" || e.key === "R"))) action = "reload";
    else if (e.key === "F12") action = "devtools";
    else if (e.altKey && e.key === "ArrowLeft") action = "back";
    else if (e.altKey && e.key === "ArrowRight") action = "forward";
    else if (e.metaKey && e.key === "[") action = "back";
    else if (e.metaKey && e.key === "]") action = "forward";

    if (action && window.ipc) {
      e.preventDefault();
      window.ipc.postMessage(JSON.stringify({ cmd: "shortcut", action }));
    }
  }, true);
})();"#;

pub struct WebEngine {
    pub window: Window,
    proxy: EventLoopProxy<BrowserEvent>,
    chrome_context: WebContext,
    normal_context: WebContext,
    incognito_context: WebContext,
    #[cfg(target_os = "linux")]
    normal_protocol_registered: bool,
    #[cfg(target_os = "linux")]
    gtk_fixed: gtk::Fixed,
    privacy: Arc<RwLock<PrivacyManager>>,
    download_dir: Arc<RwLock<String>>,
    protocol_handler: ProtocolResponder,
}

impl WebEngine {
    pub fn new(
        event_loop: &EventLoop<BrowserEvent>,
        chrome_dir: PathBuf,
        normal_dir: PathBuf,
        incognito_dir: PathBuf,
        privacy: Arc<RwLock<PrivacyManager>>,
        download_dir: Arc<RwLock<String>>,
        protocol_handler: ProtocolResponder,
    ) -> wry::Result<Self> {
        let mut builder = WindowBuilder::new()
            .with_title("Duckling Web")
            .with_inner_size(LogicalSize::new(1360.0, 880.0))
            .with_min_inner_size(LogicalSize::new(720.0, 520.0));

        if let Some(icon) = load_window_icon() {
            builder = builder.with_window_icon(Some(icon));
        }

        let window = builder
            .build(event_loop)
            .map_err(|_| wry::Error::InitScriptError)?;

        #[cfg(target_os = "linux")]
        let gtk_fixed = {
            use gtk::prelude::{BoxExt, WidgetExt};
            let fixed = gtk::Fixed::new();
            fixed.show_all();
            if let Some(vbox) = window.default_vbox() {
                vbox.pack_start(&fixed, true, true, 0);
            }
            fixed
        };

        Ok(Self {
            window,
            proxy: event_loop.create_proxy(),
            chrome_context: WebContext::new(Some(chrome_dir)),
            normal_context: WebContext::new(Some(normal_dir)),
            incognito_context: WebContext::new(Some(incognito_dir)),
            #[cfg(target_os = "linux")]
            normal_protocol_registered: false,
            #[cfg(target_os = "linux")]
            gtk_fixed,
            privacy,
            download_dir,
            protocol_handler,
        })
    }

    pub fn logical_window_size(&self) -> (f64, f64) {
        let scale = self.window.scale_factor();
        let phys = self.window.inner_size();
        let logical = phys.to_logical::<f64>(scale);
        (logical.width.max(320.0), logical.height.max(240.0))
    }

    pub fn make_rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            position: LogicalPosition::new(x, y).into(),
            size: LogicalSize::new(width.max(1.0), height.max(1.0)).into(),
        }
    }

    /// Cross-platform 1:1 bounds updater (fixes gtk::Fixed child repositioning & resizing on Linux/KDE).
    pub fn set_webview_bounds(&self, webview: &WebView, bounds: Rect) {
        let _ = webview.set_bounds(bounds);
        #[cfg(target_os = "linux")]
        {
            use gtk::prelude::{FixedExt, WidgetExt};
            let wk = webview.webview();
            let scale = wk.scale_factor() as f64;
            let (w, h): (i32, i32) = bounds.size.to_logical::<i32>(scale).into();
            let (x, y): (i32, i32) = bounds.position.to_logical::<i32>(scale).into();
            wk.set_size_request(w.max(1), h.max(1));
            self.gtk_fixed.move_(&wk, x, y);
        }
    }

    /// Cross-platform 1:1 visibility toggle (ensures GTK widgets don't re-show on container layout passes).
    pub fn set_webview_visible(&self, webview: &WebView, visible: bool) {
        #[cfg(target_os = "linux")]
        {
            use gtk::prelude::WidgetExt;
            let wk = webview.webview();
            wk.set_no_show_all(!visible);
        }
        let _ = webview.set_visible(visible);
    }

    pub fn build_chrome_webview(&mut self, height: f64) -> wry::Result<WebView> {
        let (win_w, _) = self.logical_window_size();
        let proxy = self.proxy.clone();
        let proto = Arc::clone(&self.protocol_handler);

        let builder = WebViewBuilder::with_web_context(&mut self.chrome_context)
            .with_bounds(Self::make_rect(0.0, 0.0, win_w, height))
            .with_custom_protocol("duckling".into(), move |_id, req| {
                let uri = req.uri().to_string();
                (proto)(&uri)
            })
            .with_url("duckling://app/chrome")
            .with_ipc_handler(move |req| {
                let _ = proxy.send_event(BrowserEvent::IpcMessage {
                    source: IpcSource::Chrome,
                    payload: req.body().clone(),
                });
            })
            .with_devtools(true);

        #[cfg(target_os = "linux")]
        return build_child_gtk(&self.gtk_fixed, builder);
        #[cfg(not(target_os = "linux"))]
        build_child_window(&self.window, builder)
    }

    /// Builds an auxiliary UI child WebView (vertical right menu or AI header strip) sharing `chrome_context`.
    pub fn build_chrome_panel_webview(
        &mut self,
        initial_url: &str,
        bounds: Rect,
        visible: bool,
    ) -> wry::Result<WebView> {
        let proxy = self.proxy.clone();
        #[cfg(not(target_os = "linux"))]
        let proto = Arc::clone(&self.protocol_handler);

        #[allow(unused_mut)]
        let mut builder = WebViewBuilder::with_web_context(&mut self.chrome_context)
            .with_bounds(bounds)
            .with_visible(visible)
            .with_url(initial_url)
            .with_ipc_handler(move |req| {
                let _ = proxy.send_event(BrowserEvent::IpcMessage {
                    source: IpcSource::Sidebar,
                    payload: req.body().clone(),
                });
            })
            .with_devtools(true);

        #[cfg(not(target_os = "linux"))]
        {
            builder = builder.with_custom_protocol("duckling".into(), move |_id, req| {
                let uri = req.uri().to_string();
                (proto)(&uri)
            });
        }

        #[cfg(target_os = "linux")]
        return build_child_gtk(&self.gtk_fixed, builder);
        #[cfg(not(target_os = "linux"))]
        build_child_window(&self.window, builder)
    }

    /// Builds the integrated Side-AI WebView sharing `normal_context` so Gemini/AI logins persist.
    pub fn build_ai_webview(
        &mut self,
        initial_url: &str,
        bounds: Rect,
        visible: bool,
    ) -> wry::Result<WebView> {
        let proxy = self.proxy.clone();
        let proto = Arc::clone(&self.protocol_handler);

        #[cfg(target_os = "linux")]
        let register_protocol = if !self.normal_protocol_registered {
            self.normal_protocol_registered = true;
            true
        } else {
            false
        };
        #[cfg(not(target_os = "linux"))]
        let register_protocol = true;

        let mut builder = WebViewBuilder::with_web_context(&mut self.normal_context)
            .with_bounds(bounds)
            .with_visible(visible)
            .with_url(initial_url)
            .with_user_agent(default_browser_user_agent())
            .with_autoplay(true)
            .with_clipboard(true)
            .with_ipc_handler(move |req| {
                let _ = proxy.send_event(BrowserEvent::IpcMessage {
                    source: IpcSource::AiView,
                    payload: req.body().clone(),
                });
            })
            .with_devtools(true);

        if register_protocol {
            builder = builder.with_custom_protocol("duckling".into(), move |_id, req| {
                let uri = req.uri().to_string();
                (proto)(&uri)
            });
        }

        #[cfg(target_os = "linux")]
        return build_child_gtk(&self.gtk_fixed, builder);
        #[cfg(not(target_os = "linux"))]
        build_child_window(&self.window, builder)
    }

    pub fn build_tab_webview(
        &mut self,
        tab_id: u64,
        initial_url: &str,
        incognito: bool,
        bounds: Rect,
        visible: bool,
    ) -> wry::Result<WebView> {
        let proto = Arc::clone(&self.protocol_handler);
        let proxy_ipc = self.proxy.clone();
        let proxy_title = self.proxy.clone();
        let proxy_load = self.proxy.clone();
        let proxy_new = self.proxy.clone();
        let proxy_nav = self.proxy.clone();
        let proxy_dl_start = self.proxy.clone();
        let proxy_dl_done = self.proxy.clone();
        let privacy_nav = Arc::clone(&self.privacy);
        let dl_dir = Arc::clone(&self.download_dir);

        let shield_js = {
            let guard = self.privacy.read().unwrap_or_else(|e| e.into_inner());
            guard.build_content_shield_script()
        };
        let combined_init = if shield_js.is_empty() {
            CONTENT_INIT_SCRIPT.to_string()
        } else {
            format!("{CONTENT_INIT_SCRIPT}\n{shield_js}")
        };

        #[cfg(target_os = "linux")]
        let register_protocol = if incognito {
            true
        } else if !self.normal_protocol_registered {
            self.normal_protocol_registered = true;
            true
        } else {
            false
        };
        #[cfg(not(target_os = "linux"))]
        let register_protocol = true;

        let ctx = if incognito {
            &mut self.incognito_context
        } else {
            &mut self.normal_context
        };

        let mut builder = WebViewBuilder::with_web_context(ctx)
            .with_incognito(incognito)
            .with_bounds(bounds)
            .with_visible(visible)
            .with_user_agent(default_browser_user_agent())
            .with_autoplay(true)
            .with_clipboard(true)
            .with_initialization_script(&combined_init)
            .with_url(initial_url)
            .with_devtools(true)
            .with_ipc_handler(move |req| {
                let _ = proxy_ipc.send_event(BrowserEvent::IpcMessage {
                    source: IpcSource::Tab(tab_id),
                    payload: req.body().clone(),
                });
            })
            .with_document_title_changed_handler(move |title| {
                let _ = proxy_title.send_event(BrowserEvent::TitleChanged { tab_id, title });
            })
            .with_on_page_load_handler(move |ev, url| {
                let started = matches!(ev, PageLoadEvent::Started);
                let _ = proxy_load.send_event(BrowserEvent::PageLoad {
                    tab_id,
                    started,
                    url,
                });
            })
            .with_new_window_req_handler(move |url| {
                let _ = proxy_new.send_event(BrowserEvent::OpenInNewTab { url, incognito });
                false
            })
            .with_navigation_handler(move |url| {
                if url.starts_with("duckling://")
                    || url.starts_with("http://duckling.app")
                    || url.starts_with("https://duckling.app")
                    || url.starts_with("about:")
                    || url.starts_with("data:")
                    || url.starts_with("blob:")
                    || url.starts_with("javascript:")
                {
                    return true;
                }
                if crate::account::is_dead_post_login_redirect(&url) {
                    let cb = crate::ui::loadable_engine_url("duckling://account/callback");
                    let _ = proxy_nav.send_event(BrowserEvent::HttpsUpgraded {
                        tab_id,
                        to_url: cb,
                    });
                    return false;
                }
                let guard = privacy_nav.read().unwrap_or_else(|e| e.into_inner());
                if let Some(host) = guard.match_tracker(&url) {
                    let _ = proxy_nav.send_event(BrowserEvent::TrackerBlocked { tab_id, host });
                    if let Some(clean_dest) = guard.extract_redirect_destination(&url) {
                        let _ = proxy_nav.send_event(BrowserEvent::HttpsUpgraded {
                            tab_id,
                            to_url: clean_dest,
                        });
                        return false;
                    }
                    // Allow top-level click-through redirects (e.g. search engine -> Netflix)
                    // so the main frame completes navigation instead of showing ERR_ABORTED.
                    return true;
                }
                if let HttpsDecision::Upgraded { to, .. } = guard.apply_https_first(&url) {
                    let _ = proxy_nav.send_event(BrowserEvent::HttpsUpgraded {
                        tab_id,
                        to_url: to,
                    });
                    return false;
                }
                true
            })
            .with_download_started_handler(move |url, dest_path| {
                let dir = dl_dir
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let filename = dest_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("download.bin")
                    .to_string();
                let resolved = DownloadManager::unique_target_path(&dir, &filename);
                *dest_path = resolved.clone();
                let _ = proxy_dl_start.send_event(BrowserEvent::NativeDownloadStarted {
                    url,
                    file_path: resolved,
                });
                true
            })
            .with_download_completed_handler(move |url, path, success| {
                let _ = proxy_dl_done.send_event(BrowserEvent::NativeDownloadFinished {
                    url,
                    file_path: path,
                    success,
                });
            });

        if register_protocol {
            builder = builder.with_custom_protocol("duckling".into(), move |_id, req| {
                let uri = req.uri().to_string();
                (proto)(&uri)
            });
        }

        #[cfg(target_os = "linux")]
        return build_child_gtk(&self.gtk_fixed, builder);
        #[cfg(not(target_os = "linux"))]
        build_child_window(&self.window, builder)
    }
}

#[cfg(target_os = "linux")]
fn build_child_gtk<'a>(fixed: &'a gtk::Fixed, builder: WebViewBuilder<'a>) -> wry::Result<WebView> {
    use webkit2gtk::{SettingsExt, WebViewExt as WkWebViewExt};
    let wv = builder.build_gtk(fixed)?;
    let wk = wv.webview();
    if let Some(settings) = WkWebViewExt::settings(&wk) {
        settings.set_enable_encrypted_media(true);
        settings.set_enable_mediasource(true);
        settings.set_enable_media(true);
        settings.set_enable_media_capabilities(true);
        settings.set_enable_media_stream(true);
        settings.set_enable_site_specific_quirks(true);
        settings.set_enable_smooth_scrolling(true);
        settings.set_enable_dns_prefetching(true);
        settings.set_enable_fullscreen(true);
        settings.set_enable_accelerated_2d_canvas(true);
        settings.set_enable_webgl(true);
        settings.set_enable_webaudio(true);
    }
    Ok(wv)
}

#[cfg(not(target_os = "linux"))]
fn build_child_window(window: &Window, builder: WebViewBuilder<'_>) -> wry::Result<WebView> {
    builder.build_as_child(window)
}

pub fn load_window_icon() -> Option<Icon> {
    let bytes = include_bytes!("../assets/Duck.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Icon::from_rgba(img.into_raw(), width, height).ok()
}

pub fn protocol_response(status: u16, mime: &str, body: Cow<'static, [u8]>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .body(body)
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"")))
}
