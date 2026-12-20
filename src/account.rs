use crate::extensions::ExtensionManager;
use crate::store::{
    unix_now, Bookmark, BrowserSettings, BrowserStore, CustomColors, LandingPageSettings,
    PerformanceSettings, SavedTabCollection,
};
use base64::{
    engine::general_purpose::{STANDARD as BASE64, URL_SAFE_NO_PAD},
    Engine as _,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_PORTAL_URL: &str = "https://accounts.ducklingos.me";
pub const DEFAULT_CLERK_API_URL: &str = "https://clerk.ducklingos.me";
pub const DEFAULT_OAUTH_REDIRECT_URI: &str = "http://127.0.0.1:43821/auth/clerk/callback";
const CLERK_BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncPreferences {
    pub auto_sync: bool,
    pub sync_settings: bool,
    pub sync_bookmarks: bool,
    pub sync_collections: bool,
    pub sync_extensions: bool,
}

impl Default for SyncPreferences {
    fn default() -> Self {
        Self {
            auto_sync: true,
            sync_settings: true,
            sync_bookmarks: true,
            sync_collections: true,
            sync_extensions: true,
        }
    }
}

/// Platform-neutral subset of `BrowserSettings` synced across Windows, Arch Linux / DucklingOS & Android.
/// Local filesystem paths (`download_dir`) and local API secrets (`gemini_api_key`) never overwrite across devices.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncedBrowserSettings {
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
    pub custom_colors: CustomColors,
    pub landing: LandingPageSettings,
    pub performance: PerformanceSettings,
    pub ai_provider: String,
    pub ai_gemini_model: String,
    pub ai_sidebar_width: u32,
}

impl Default for SyncedBrowserSettings {
    fn default() -> Self {
        Self::from_browser_settings(&BrowserSettings::default())
    }
}

impl SyncedBrowserSettings {
    pub fn from_browser_settings(s: &BrowserSettings) -> Self {
        let mut landing = s.landing.clone();
        // Custom background binary image stays local per device unless uploaded there
        landing.custom_bg_enabled = false;
        landing.custom_bg_mime.clear();

        Self {
            search_engine: s.search_engine.clone(),
            homepage: s.homepage.clone(),
            tracker_blocker: s.tracker_blocker,
            https_first: s.https_first,
            clear_on_exit: s.clear_on_exit,
            save_passwords: s.save_passwords,
            show_bookmarks_bar: s.show_bookmarks_bar,
            show_browser_shortcut_buttons: s.show_browser_shortcut_buttons,
            cyan_frame: s.cyan_frame,
            compact_tabs: s.compact_tabs,
            theme: s.theme.clone(),
            custom_css: s.custom_css.clone(),
            custom_colors: s.custom_colors.clone(),
            landing,
            performance: s.performance.clone(),
            ai_provider: s.ai.provider.clone(),
            ai_gemini_model: s.ai.gemini_model.clone(),
            ai_sidebar_width: s.ai.sidebar_width,
        }
    }

    pub fn apply_to_browser_settings(&self, dest: &mut BrowserSettings) {
        let keep_bg_enabled = dest.landing.custom_bg_enabled;
        let keep_bg_mime = dest.landing.custom_bg_mime.clone();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let keep_mobile_bm_bar = dest.show_bookmarks_bar;

        dest.search_engine = self.search_engine.clone();
        dest.homepage = self.homepage.clone();
        dest.tracker_blocker = self.tracker_blocker;
        dest.https_first = self.https_first;
        dest.clear_on_exit = self.clear_on_exit;
        dest.save_passwords = self.save_passwords;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            dest.show_bookmarks_bar = self.show_bookmarks_bar;
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            // Keep mobile compact top bar preference if user turned it off on mobile,
            // or adopt synced setting cleanly
            dest.show_bookmarks_bar = keep_mobile_bm_bar || self.show_bookmarks_bar;
        }
        dest.show_browser_shortcut_buttons = self.show_browser_shortcut_buttons;
        dest.cyan_frame = self.cyan_frame;
        dest.compact_tabs = self.compact_tabs;
        dest.theme = self.theme.clone();
        dest.custom_css = self.custom_css.clone();
        dest.custom_colors = self.custom_colors.clone();

        dest.landing = self.landing.clone();
        dest.landing.custom_bg_enabled = keep_bg_enabled;
        dest.landing.custom_bg_mime = keep_bg_mime;

        dest.performance = self.performance.clone();
        dest.ai.provider = self.ai_provider.clone();
        if !self.ai_gemini_model.is_empty() {
            dest.ai.gemini_model = self.ai_gemini_model.clone();
        }
        if self.ai_sidebar_width >= 260 {
            dest.ai.sidebar_width = self.ai_sidebar_width;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncedExtensionItem {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source_kind: String,
    pub enabled: bool,
    pub matches: Vec<String>,
    pub run_at: String,
    pub js_code: String,
    pub css_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudSyncBundle {
    pub schema_version: u32,
    pub updated_at: u64,
    pub device_platform: String,
    pub settings: Option<SyncedBrowserSettings>,
    pub bookmarks: Option<Vec<Bookmark>>,
    pub collections: Option<Vec<SavedTabCollection>>,
    pub extensions: Option<Vec<SyncedExtensionItem>>,
}

impl Default for CloudSyncBundle {
    fn default() -> Self {
        Self {
            schema_version: 1,
            updated_at: 0,
            device_platform: current_platform_tag().to_string(),
            settings: None,
            bookmarks: None,
            collections: None,
            extensions: None,
        }
    }
}

/// Optional Duckling Account & Clerk OAuth state (`https://accounts.ducklingos.me` / `https://clerk.ducklingos.me`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DucklingAccountState {
    pub enabled: bool,
    pub connected: bool,
    pub auth_method: String,
    pub endpoint_url: String,
    pub clerk_api_url: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub user_id: Option<String>,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub session_id: Option<String>,
    pub clerk_client_cookie: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub linked_at: Option<u64>,
    pub last_sync_at: Option<u64>,
    pub last_synced_bundle_at: u64,
    pub last_sync_status: String,
    pub last_sync_error: Option<String>,
    pub sync_prefs: SyncPreferences,
}

impl Default for DucklingAccountState {
    fn default() -> Self {
        Self {
            enabled: true,
            connected: false,
            auth_method: "clerk_portal".into(),
            endpoint_url: DEFAULT_PORTAL_URL.into(),
            clerk_api_url: DEFAULT_CLERK_API_URL.into(),
            client_id: String::new(),
            redirect_uri: DEFAULT_OAUTH_REDIRECT_URI.into(),
            user_id: None,
            username: None,
            display_name: None,
            email: None,
            avatar_url: None,
            session_id: None,
            clerk_client_cookie: None,
            access_token: None,
            refresh_token: None,
            linked_at: None,
            last_sync_at: None,
            last_synced_bundle_at: 0,
            last_sync_status: "Nicht angemeldet (100% lokaler Modus)".into(),
            last_sync_error: None,
            sync_prefs: SyncPreferences::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClerkFetchedSession {
    pub user_id: String,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub session_id: Option<String>,
    pub session_jwt: Option<String>,
    pub rotated_client_cookie: Option<String>,
    pub raw_unsafe_metadata: Map<String, Value>,
    pub cloud_bundle: Option<CloudSyncBundle>,
}

pub struct DucklingAccountConnector {
    config_path: PathBuf,
    pub state: DucklingAccountState,
    pub pending_portal_auth: bool,
    pub pending_pkce_verifier: Option<String>,
    pub pending_pkce_state: Option<String>,
}

impl DucklingAccountConnector {
    pub fn load(base_dir: &Path) -> Self {
        let config_path = base_dir.join("duckling_account.json");
        let mut state = fs::read_to_string(&config_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<DucklingAccountState>(&raw).ok())
            .unwrap_or_default();

        // Migrate legacy placeholder endpoint if present
        if state.endpoint_url.is_empty()
            || state.endpoint_url == "https://account.duckling.group"
            || state.endpoint_url == "https://account.ducklingos.me"
        {
            state.endpoint_url = DEFAULT_PORTAL_URL.into();
        }
        if state.clerk_api_url.is_empty() {
            state.clerk_api_url = DEFAULT_CLERK_API_URL.into();
        }
        if state.client_id == "ducklingweb-desktop" {
            state.client_id.clear();
        }
        if state.redirect_uri.is_empty() {
            state.redirect_uri = DEFAULT_OAUTH_REDIRECT_URI.into();
        }
        state.enabled = true;

        Self {
            config_path,
            state,
            pending_portal_auth: false,
            pending_pkce_verifier: None,
            pending_pkce_state: None,
        }
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.state) {
            let _ = fs::write(&self.config_path, json);
        }
    }

    pub fn portal_base(&self) -> String {
        let trimmed = self.state.endpoint_url.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            DEFAULT_PORTAL_URL.to_string()
        } else {
            trimmed.to_string()
        }
    }

    pub fn clerk_api_base(&self) -> String {
        let trimmed = self.state.clerk_api_url.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            DEFAULT_CLERK_API_URL.to_string()
        } else {
            trimmed.to_string()
        }
    }

    pub fn portal_sign_in_url(&self) -> String {
        let base = self.portal_base();
        let profile_target = format!("{base}/user");
        let enc: String = url::form_urlencoded::byte_serialize(profile_target.as_bytes()).collect();
        format!("{base}/sign-in?redirect_url={enc}")
    }

    pub fn portal_sign_up_url(&self) -> String {
        let base = self.portal_base();
        let profile_target = format!("{base}/user");
        let enc: String = url::form_urlencoded::byte_serialize(profile_target.as_bytes()).collect();
        format!("{base}/sign-up?redirect_url={enc}")
    }

    pub fn portal_profile_url(&self) -> String {
        format!("{}/user", self.portal_base())
    }

    pub fn set_endpoint(
        &mut self,
        endpoint_url: &str,
        clerk_api_url: Option<&str>,
        client_id: Option<&str>,
        redirect_uri: Option<&str>,
    ) {
        let clean_ep = endpoint_url.trim().trim_end_matches('/').to_string();
        if !clean_ep.is_empty() {
            self.state.endpoint_url = clean_ep;
        }
        if let Some(api) = clerk_api_url.map(str::trim).filter(|s| !s.is_empty()) {
            self.state.clerk_api_url = api.trim_end_matches('/').to_string();
        }
        if let Some(cid) = client_id {
            self.state.client_id = cid.trim().to_string();
        }
        if let Some(redir) = redirect_uri.map(str::trim).filter(|s| !s.is_empty()) {
            self.state.redirect_uri = redir.to_string();
        }
        self.save();
    }

    pub fn update_sync_prefs(&mut self, prefs: SyncPreferences) {
        self.state.sync_prefs = prefs;
        self.save();
    }

    /// Builds a Clerk OAuth 2.0 Authorization Code + PKCE (S256) URL when a custom `client_id` is configured,
    /// or falls back to the Clerk Account Portal sign-in URL (`https://accounts.ducklingos.me/sign-in`).
    pub fn build_oauth_or_portal_url(&mut self, prefer_pkce: bool, is_signup: bool) -> String {
        self.pending_portal_auth = true;
        if prefer_pkce && !self.state.client_id.trim().is_empty() {
            let verifier = generate_random_token();
            let challenge = pkce_s256_challenge(&verifier);
            let state = generate_random_token();
            let issuer = self.clerk_api_base();
            let redirect = self.state.redirect_uri.trim();
            let enc_client: String =
                url::form_urlencoded::byte_serialize(self.state.client_id.trim().as_bytes())
                    .collect();
            let enc_redir: String =
                url::form_urlencoded::byte_serialize(redirect.as_bytes()).collect();
            let enc_state: String =
                url::form_urlencoded::byte_serialize(state.as_bytes()).collect();
            let enc_chal: String =
                url::form_urlencoded::byte_serialize(challenge.as_bytes()).collect();

            self.pending_pkce_verifier = Some(verifier);
            self.pending_pkce_state = Some(state);

            return format!(
                "{issuer}/oauth/authorize?response_type=code&client_id={enc_client}&redirect_uri={enc_redir}&scope=profile%20email&state={enc_state}&code_challenge={enc_chal}&code_challenge_method=S256"
            );
        }

        if is_signup {
            self.portal_sign_up_url()
        } else {
            self.portal_sign_in_url()
        }
    }

    pub fn apply_fetched_session(&mut self, fetched: &ClerkFetchedSession, client_cookie: Option<&str>) {
        self.state.user_id = Some(fetched.user_id.clone());
        if fetched.username.is_some() {
            self.state.username = fetched.username.clone();
        }
        if fetched.display_name.is_some() {
            self.state.display_name = fetched.display_name.clone();
        }
        if fetched.email.is_some() {
            self.state.email = fetched.email.clone();
        }
        if fetched.avatar_url.is_some() {
            self.state.avatar_url = fetched.avatar_url.clone();
        }
        if fetched.session_id.is_some() {
            self.state.session_id = fetched.session_id.clone();
        }
        if let Some(rot) = &fetched.rotated_client_cookie {
            if !rot.is_empty() {
                self.state.clerk_client_cookie = Some(rot.clone());
            }
        } else if let Some(ck) = client_cookie {
            if !ck.is_empty() {
                self.state.clerk_client_cookie = Some(ck.to_string());
            }
        }
        self.state.connected = true;
        self.state.linked_at.get_or_insert_with(unix_now);
        self.pending_portal_auth = false;
        self.state.last_sync_error = None;
        self.save();
    }

    /// Accepts a direct profile/portal payload from `window.Clerk` on `accounts.ducklingos.me`.
    pub fn apply_portal_js_payload(&mut self, val: &Value) -> Option<CloudSyncBundle> {
        let user_obj = val.get("user").unwrap_or(val);
        let uid = user_obj
            .get("id")
            .or_else(|| user_obj.get("user_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if uid.is_empty() {
            return None;
        }

        self.state.user_id = Some(uid.to_string());
        if let Some(uname) = user_obj
            .get("username")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            self.state.username = Some(uname.to_string());
        }
        if let Some(dname) = user_obj
            .get("fullName")
            .or_else(|| user_obj.get("display_name"))
            .or_else(|| user_obj.get("name"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            self.state.display_name = Some(dname.to_string());
        }
        if let Some(mail) = user_obj
            .get("email")
            .or_else(|| user_obj.get("primaryEmail"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            self.state.email = Some(mail.to_string());
        }
        if let Some(av) = user_obj
            .get("imageUrl")
            .or_else(|| user_obj.get("avatar_url"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            self.state.avatar_url = Some(av.to_string());
        }
        if let Some(sid) = val
            .get("session_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            self.state.session_id = Some(sid.to_string());
        }

        self.state.connected = true;
        self.state.auth_method = "clerk_portal".into();
        self.state.linked_at.get_or_insert_with(unix_now);
        self.pending_portal_auth = false;
        self.state.last_sync_status = "Mit Duckling Account verbunden".into();
        self.state.last_sync_error = None;
        self.save();

        val.get("unsafe_metadata")
            .or_else(|| user_obj.get("unsafeMetadata"))
            .or_else(|| user_obj.get("unsafe_metadata"))
            .and_then(|m| m.get("duckling_web"))
            .and_then(|dw| serde_json::from_value::<CloudSyncBundle>(dw.clone()).ok())
    }

    /// Disconnects the local Duckling Account session without deleting any local settings, passwords, or bookmarks.
    pub fn disconnect(&mut self) {
        self.state.connected = false;
        self.state.user_id = None;
        self.state.username = None;
        self.state.display_name = None;
        self.state.email = None;
        self.state.avatar_url = None;
        self.state.session_id = None;
        self.state.clerk_client_cookie = None;
        self.state.access_token = None;
        self.state.refresh_token = None;
        self.state.linked_at = None;
        self.state.last_sync_status = "Abgemeldet (lokale Daten behalten)".into();
        self.state.last_sync_error = None;
        self.pending_portal_auth = false;
        self.pending_pkce_verifier = None;
        self.pending_pkce_state = None;
        self.save();
    }

    /// Safe UI snapshot without exposing raw tokens or cookies to webviews.
    pub fn status_snapshot(&self) -> Value {
        let label = self
            .state
            .display_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.state.username.as_deref().filter(|s| !s.is_empty()))
            .or_else(|| self.state.email.as_deref().filter(|s| !s.is_empty()))
            .unwrap_or("Duckling User");

        serde_json::json!({
            "enabled": self.state.enabled,
            "connected": self.state.connected,
            "pending_auth": self.pending_portal_auth,
            "auth_method": self.state.auth_method,
            "endpoint_url": self.portal_base(),
            "clerk_api_url": self.clerk_api_base(),
            "client_id": self.state.client_id,
            "redirect_uri": self.state.redirect_uri,
            "user_id": self.state.user_id,
            "username": self.state.username,
            "display_name": self.state.display_name,
            "label": if self.state.connected { label } else { "" },
            "email": self.state.email,
            "avatar_url": self.state.avatar_url,
            "linked_at": self.state.linked_at,
            "last_sync_at": self.state.last_sync_at,
            "last_sync_status": self.state.last_sync_status,
            "last_sync_error": self.state.last_sync_error,
            "has_cloud_token": self.state.clerk_client_cookie.is_some(),
            "sync_prefs": self.state.sync_prefs,
        })
    }
}

pub fn current_platform_tag() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(target_os = "android")]
    {
        "android"
    }
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "ios")]
    {
        "ios"
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "android",
        target_os = "macos",
        target_os = "ios"
    )))]
    {
        "arch-linux"
    }
}

pub fn is_duckling_auth_host(raw_url: &str) -> bool {
    let Ok(u) = url::Url::parse(raw_url) else {
        return false;
    };
    matches!(
        u.host_str().map(|h| h.to_ascii_lowercase()).as_deref(),
        Some("accounts.ducklingos.me" | "account.ducklingos.me" | "clerk.ducklingos.me")
    )
}

pub fn is_dead_post_login_redirect(raw_url: &str) -> bool {
    let Ok(u) = url::Url::parse(raw_url) else {
        return false;
    };
    u.host_str()
        .map(|h| h.eq_ignore_ascii_case("account.ducklingos.me"))
        .unwrap_or(false)
}

/// Extracts `__client` value from a raw `Cookie` header string (e.g. from Android `CookieManager.getCookie`).
pub fn extract_client_cookie_from_header(cookie_header: &str) -> Option<String> {
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == "__client" && !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn extract_rotated_client_from_set_cookies(headers: &[String]) -> Option<String> {
    for h in headers {
        let first_seg = h.split(';').next().unwrap_or("").trim();
        if let Some(val) = first_seg.strip_prefix("__client=") {
            let clean = val.trim();
            if !clean.is_empty() && clean != "0" {
                return Some(clean.to_string());
            }
        }
    }
    None
}

/// Queries `GET https://clerk.ducklingos.me/v1/client` using the Clerk `__client` cookie
/// to retrieve the active user profile, fresh session JWT, and `unsafe_metadata.duckling_web`.
pub fn fetch_clerk_client_session(
    clerk_api_url: &str,
    client_cookie: &str,
) -> Result<ClerkFetchedSession, String> {
    let base = clerk_api_url.trim().trim_end_matches('/');
    let url = format!("{base}/v1/client");

    let resp = ureq::get(&url)
        .timeout(Duration::from_secs(12))
        .set("User-Agent", CLERK_BROWSER_UA)
        .set("Origin", DEFAULT_PORTAL_URL)
        .set("Accept", "application/json")
        .set("Cookie", &format!("__client={client_cookie}"))
        .call()
        .map_err(|e| format!("Clerk API nicht erreichbar: {e}"))?;

    let set_cookies: Vec<String> = resp
        .all("set-cookie")
        .into_iter()
        .map(ToString::to_string)
        .collect();
    let rotated_client_cookie = extract_rotated_client_from_set_cookies(&set_cookies);

    let json: Value = serde_json::from_reader(resp.into_reader())
        .map_err(|e| format!("Ungültige Clerk-Antwort: {e}"))?;

    let client_obj = json.get("response").or_else(|| json.get("client")).unwrap_or(&json);
    let last_active_id = client_obj
        .get("last_active_session_id")
        .and_then(|v| v.as_str());

    let sessions = client_obj
        .get("sessions")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Keine aktive Clerk-Sitzung gefunden.".to_string())?;

    let active_sess = sessions
        .iter()
        .find(|s| {
            let id_matches = last_active_id
                .and_then(|id| s.get("id").and_then(|v| v.as_str()).map(|sid| sid == id))
                .unwrap_or(false);
            let is_active = s.get("status").and_then(|v| v.as_str()) == Some("active");
            id_matches && is_active
        })
        .or_else(|| {
            sessions
                .iter()
                .find(|s| s.get("status").and_then(|v| v.as_str()) == Some("active"))
        })
        .ok_or_else(|| "Noch nicht bei Duckling Account angemeldet.".to_string())?;

    let session_id = active_sess
        .get("id")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let session_jwt = active_sess
        .pointer("/last_active_token/jwt")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);

    let user = active_sess
        .get("user")
        .ok_or_else(|| "Kein Benutzerprofil in der Clerk-Sitzung enthalten.".to_string())?;

    let user_id = user
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Fehlende Clerk User-ID.".to_string())?
        .to_string();

    let username = user
        .get("username")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let first = user
        .get("first_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let last = user
        .get("last_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let full = format!("{first} {last}").trim().to_string();
    let display_name = if !full.is_empty() {
        Some(full)
    } else {
        username.clone()
    };

    let primary_email_id = user
        .get("primary_email_address_id")
        .and_then(|v| v.as_str());
    let email = user
        .get("email_addresses")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|e| {
                    primary_email_id
                        .and_then(|pid| e.get("id").and_then(|v| v.as_str()).map(|id| id == pid))
                        .unwrap_or(false)
                })
                .or_else(|| arr.first())
        })
        .and_then(|e| e.get("email_address").and_then(|v| v.as_str()))
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let avatar_url = user
        .get("image_url")
        .or_else(|| user.get("profile_image_url"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let raw_unsafe_metadata = user
        .get("unsafe_metadata")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let cloud_bundle = raw_unsafe_metadata
        .get("duckling_web")
        .and_then(|dw| serde_json::from_value::<CloudSyncBundle>(dw.clone()).ok());

    Ok(ClerkFetchedSession {
        user_id,
        username,
        display_name,
        email,
        avatar_url,
        session_id,
        session_jwt,
        rotated_client_cookie,
        raw_unsafe_metadata,
        cloud_bundle,
    })
}

/// Pushes a `CloudSyncBundle` into the user's Clerk `unsafe_metadata.duckling_web` via `PATCH /v1/me`,
/// preserving all other keys in `unsafe_metadata` from other Duckling OS / ecosystem apps.
pub fn push_bundle_to_clerk(
    clerk_api_url: &str,
    client_cookie: &str,
    bundle: &CloudSyncBundle,
) -> Result<ClerkFetchedSession, String> {
    let mut fetched = fetch_clerk_client_session(clerk_api_url, client_cookie)?;
    let active_cookie = fetched
        .rotated_client_cookie
        .as_deref()
        .unwrap_or(client_cookie)
        .to_string();

    let mut meta_map = fetched.raw_unsafe_metadata.clone();
    let bundle_val = serde_json::to_value(bundle)
        .map_err(|e| format!("Sync-Paket konnte nicht serialisiert werden: {e}"))?;
    meta_map.insert("duckling_web".to_string(), bundle_val);

    let meta_json_str = serde_json::to_string(&Value::Object(meta_map.clone()))
        .map_err(|e| format!("Metadaten-JSON Fehler: {e}"))?;

    let base = clerk_api_url.trim().trim_end_matches('/');
    let patch_url = match fetched.session_id.as_deref() {
        Some(sid) if !sid.is_empty() => {
            let enc_sid: String = url::form_urlencoded::byte_serialize(sid.as_bytes()).collect();
            format!("{base}/v1/me?_clerk_session_id={enc_sid}")
        }
        _ => format!("{base}/v1/me"),
    };

    let cookie_hdr = match fetched.session_jwt.as_deref() {
        Some(jwt) if !jwt.is_empty() => format!("__client={active_cookie}; __session={jwt}"),
        _ => format!("__client={active_cookie}"),
    };

    let form_body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("unsafe_metadata", &meta_json_str)
        .finish();

    let res = ureq::request("PATCH", &patch_url)
        .timeout(Duration::from_secs(12))
        .set("User-Agent", CLERK_BROWSER_UA)
        .set("Origin", DEFAULT_PORTAL_URL)
        .set("Accept", "application/json")
        .set("Cookie", &cookie_hdr)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .send_string(&form_body);

    match res {
        Ok(resp) => {
            let set_cookies: Vec<String> = resp
                .all("set-cookie")
                .into_iter()
                .map(ToString::to_string)
                .collect();
            if let Some(rot) = extract_rotated_client_from_set_cookies(&set_cookies) {
                fetched.rotated_client_cookie = Some(rot);
            }
            fetched.raw_unsafe_metadata = meta_map;
            fetched.cloud_bundle = Some(bundle.clone());
            Ok(fetched)
        }
        Err(ureq::Error::Status(code, _)) if code == 400 || code == 422 => {
            // Fallback to application/json body if Clerk instance expects JSON PATCH
            let json_payload = serde_json::json!({
                "unsafe_metadata": Value::Object(meta_map.clone())
            });
            let resp2 = ureq::request("PATCH", &patch_url)
                .timeout(Duration::from_secs(12))
                .set("User-Agent", CLERK_BROWSER_UA)
                .set("Origin", DEFAULT_PORTAL_URL)
                .set("Accept", "application/json")
                .set("Cookie", &cookie_hdr)
                .set("Content-Type", "application/json")
                .send_string(&json_payload.to_string())
                .map_err(|e| format!("Clerk Cloud-Sync fehlgeschlagen: {e}"))?;

            let set_cookies: Vec<String> = resp2
                .all("set-cookie")
                .into_iter()
                .map(ToString::to_string)
                .collect();
            if let Some(rot) = extract_rotated_client_from_set_cookies(&set_cookies) {
                fetched.rotated_client_cookie = Some(rot);
            }
            fetched.raw_unsafe_metadata = meta_map;
            fetched.cloud_bundle = Some(bundle.clone());
            Ok(fetched)
        }
        Err(ureq::Error::Status(code, err_resp)) => {
            let body = err_resp.into_string().unwrap_or_default();
            Err(format!("Clerk Sync HTTP {code}: {}", body.chars().take(180).collect::<String>()))
        }
        Err(e) => Err(format!("Netzwerkfehler beim Cloud-Sync: {e}")),
    }
}

/// Exchanges an OAuth 2.0 Authorization Code using PKCE (`code_verifier`, no client_secret)
/// against `https://clerk.ducklingos.me/oauth/token` and fetches `/oauth/userinfo`.
pub fn exchange_oauth_pkce_code(
    clerk_api_url: &str,
    client_id: &str,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> Result<(ClerkFetchedSession, String, Option<String>), String> {
    let base = clerk_api_url.trim().trim_end_matches('/');
    let token_url = format!("{base}/oauth/token");
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("client_id", client_id.trim())
        .append_pair("redirect_uri", redirect_uri.trim())
        .append_pair("code", code.trim())
        .append_pair("code_verifier", code_verifier.trim())
        .finish();

    let resp = ureq::post(&token_url)
        .timeout(Duration::from_secs(12))
        .set("User-Agent", CLERK_BROWSER_UA)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .set("Accept", "application/json")
        .send_string(&form)
        .map_err(|e| format!("Clerk OAuth Token-Austausch fehlgeschlagen: {e}"))?;

    let tok_json: Value = serde_json::from_reader(resp.into_reader())
        .map_err(|e| format!("Ungültige OAuth Token-Antwort: {e}"))?;

    let access_token = tok_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Kein access_token von Clerk erhalten.".to_string())?
        .to_string();
    let refresh_token = tok_json
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let userinfo_url = format!("{base}/oauth/userinfo");
    let u_resp = ureq::get(&userinfo_url)
        .timeout(Duration::from_secs(12))
        .set("User-Agent", CLERK_BROWSER_UA)
        .set("Authorization", &format!("Bearer {access_token}"))
        .set("Accept", "application/json")
        .call()
        .map_err(|e| format!("Clerk Userinfo fehlgeschlagen: {e}"))?;

    let claims: Value = serde_json::from_reader(u_resp.into_reader())
        .map_err(|e| format!("Ungültige Userinfo-Antwort: {e}"))?;

    let user_id = claims
        .get("sub")
        .or_else(|| claims.get("user_id"))
        .and_then(|v| v.as_str())
        .unwrap_or("clerk_user")
        .to_string();
    let username = claims
        .get("preferred_username")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let display_name = claims
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| username.clone());
    let email = claims
        .get("email")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let avatar_url = claims
        .get("picture")
        .or_else(|| claims.get("image_url"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let session = ClerkFetchedSession {
        user_id,
        username,
        display_name,
        email,
        avatar_url,
        session_id: None,
        session_jwt: None,
        rotated_client_cookie: None,
        raw_unsafe_metadata: Map::new(),
        cloud_bundle: None,
    };

    Ok((session, access_token, refresh_token))
}

/// Builds a `CloudSyncBundle` from the user's current local `BrowserStore` & `ExtensionManager`.
pub fn build_local_sync_bundle(
    store: &BrowserStore,
    extensions: &ExtensionManager,
    prefs: &SyncPreferences,
) -> CloudSyncBundle {
    let settings = if prefs.sync_settings {
        Some(SyncedBrowserSettings::from_browser_settings(&store.settings))
    } else {
        None
    };

    let bookmarks = if prefs.sync_bookmarks {
        Some(store.bookmarks.iter().take(120).cloned().collect())
    } else {
        None
    };

    let collections = if prefs.sync_collections {
        Some(store.collections.iter().take(25).cloned().collect())
    } else {
        None
    };

    let ext_items = if prefs.sync_extensions {
        let mut items = Vec::new();
        for ext in &extensions.extensions {
            if ext.source_kind == "custom" || ext.source_kind == "userscript" {
                if let Some(first) = ext.content_scripts.first() {
                    let js_joined = first.js_contents.join("\n");
                    let css_joined = first.css_contents.join("\n");
                    // Keep individual synced scripts compact so Clerk metadata stays nimble
                    if js_joined.len() + css_joined.len() <= 20_000 {
                        items.push(SyncedExtensionItem {
                            id: ext.id.clone(),
                            name: ext.name.clone(),
                            version: ext.version.clone(),
                            description: ext.description.clone(),
                            source_kind: ext.source_kind.clone(),
                            enabled: ext.enabled,
                            matches: first.matches.clone(),
                            run_at: first.run_at.clone(),
                            js_code: js_joined,
                            css_code: css_joined,
                        });
                    }
                }
            }
            if items.len() >= 15 {
                break;
            }
        }
        Some(items)
    } else {
        None
    };

    CloudSyncBundle {
        schema_version: 1,
        updated_at: unix_now(),
        device_platform: current_platform_tag().to_string(),
        settings,
        bookmarks,
        collections,
        extensions: ext_items,
    }
}

/// Applies a `CloudSyncBundle` to the local `BrowserStore` & `ExtensionManager`.
/// When `merge_preserve_local` is true (used on initial sign-in), unique local bookmarks/sessions/extensions
/// are merged rather than discarded so the user loses nothing.
pub fn apply_cloud_sync_bundle(
    bundle: &CloudSyncBundle,
    store: &mut BrowserStore,
    extensions: &mut ExtensionManager,
    prefs: &SyncPreferences,
    merge_preserve_local: bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();

    if prefs.sync_settings {
        if let Some(s) = &bundle.settings {
            s.apply_to_browser_settings(&mut store.settings);
            store.save_settings();
            parts.push("Einstellungen & Theme".into());
        }
    }

    if prefs.sync_bookmarks {
        if let Some(cloud_bms) = &bundle.bookmarks {
            if merge_preserve_local {
                let mut merged = cloud_bms.clone();
                let mut seen: HashSet<String> = merged.iter().map(|b| b.url.clone()).collect();
                for local_bm in &store.bookmarks {
                    if seen.insert(local_bm.url.clone()) {
                        merged.push(local_bm.clone());
                    }
                }
                store.bookmarks = merged;
            } else {
                store.bookmarks = cloud_bms.clone();
            }
            store.save_bookmarks();
            parts.push(format!("{} Fav-Tabs", store.bookmarks.len()));
        }
    }

    if prefs.sync_collections {
        if let Some(cloud_cols) = &bundle.collections {
            if merge_preserve_local {
                let mut merged = cloud_cols.clone();
                let mut seen_ids: HashSet<String> = merged.iter().map(|c| c.id.clone()).collect();
                for local_col in &store.collections {
                    if seen_ids.insert(local_col.id.clone()) {
                        merged.push(local_col.clone());
                    }
                }
                store.collections = merged;
            } else {
                store.collections = cloud_cols.clone();
            }
            store.save_collections();
            if !store.collections.is_empty() {
                parts.push(format!("{} Sessions", store.collections.len()));
            }
        }
    }

    if prefs.sync_extensions {
        if let Some(cloud_exts) = &bundle.extensions {
            let mut synced_count = 0usize;
            for item in cloud_exts {
                if let Ok(saved) = extensions.save_custom_extension(
                    Some(&item.id),
                    &item.name,
                    &item.version,
                    &item.description,
                    item.matches.clone(),
                    &item.run_at,
                    &item.js_code,
                    &item.css_code,
                ) {
                    if !item.enabled && saved.enabled {
                        extensions.toggle(&saved.id);
                    }
                    synced_count += 1;
                }
            }
            if synced_count > 0 {
                parts.push(format!("{synced_count} Erweiterungen"));
            }
        }
    }

    if parts.is_empty() {
        "Synchronisiert".into()
    } else {
        format!("Synchronisiert: {}", parts.join(", "))
    }
}

/// Builds the lightweight Clerk Account Portal bridge injected ONLY on `accounts.ducklingos.me`.
/// Never forces login — auto-links only when the user initiated login (`pending_auth == true`),
/// or shows an optional "Mit ducklingWeb verbinden?" pill if the user visits the portal while signed out in ducklingWeb.
pub fn build_portal_bridge_script(
    pending_auth: bool,
    already_connected: bool,
    push_bundle_opt: Option<&CloudSyncBundle>,
) -> String {
    let push_json = push_bundle_opt
        .and_then(|b| serde_json::to_string(b).ok())
        .unwrap_or_else(|| "null".to_string());

    format!(
        r#"(function() {{
  if (window.__ducklingClerkBridgeActive) return;
  window.__ducklingClerkBridgeActive = true;
  const PENDING_AUTH = {pending_auth};
  const ALREADY_CONNECTED = {already_connected};
  const INITIAL_BUNDLE = {push_json};

  function postIpc(payload) {{
    try {{
      if (window.ipc) window.ipc.postMessage(JSON.stringify(payload));
      else if (window.DucklingBridge) window.DucklingBridge.postMessage(JSON.stringify(payload));
    }} catch (_) {{}}
  }}

  function extractClerkPayload(clerk) {{
    const u = clerk.user;
    if (!u) return null;
    let primaryEmail = "";
    if (u.primaryEmailAddress && u.primaryEmailAddress.emailAddress) {{
      primaryEmail = u.primaryEmailAddress.emailAddress;
    }} else if (Array.isArray(u.emailAddresses) && u.emailAddresses.length > 0) {{
      primaryEmail = u.emailAddresses[0].emailAddress || "";
    }}
    return {{
      user: {{
        id: u.id || "",
        username: u.username || "",
        fullName: u.fullName || [u.firstName, u.lastName].filter(Boolean).join(" ") || "",
        email: primaryEmail,
        imageUrl: u.imageUrl || ""
      }},
      session_id: (clerk.session && clerk.session.id) || "",
      unsafe_metadata: u.unsafeMetadata || {{}}
    }};
  }}

  async function syncAndFinish(clerk, redirectBack) {{
    const info = extractClerkPayload(clerk);
    if (!info) return;
    try {{
      const existingMeta = (clerk.user.unsafeMetadata && typeof clerk.user.unsafeMetadata === "object")
        ? clerk.user.unsafeMetadata
        : {{}};
      if (!existingMeta.duckling_web && INITIAL_BUNDLE && typeof clerk.user.update === "function") {{
        await clerk.user.update({{
          unsafeMetadata: Object.assign({{}}, existingMeta, {{ duckling_web: INITIAL_BUNDLE }})
        }});
        info.unsafe_metadata = clerk.user.unsafeMetadata || existingMeta;
      }}
    }} catch (_) {{}}
    postIpc(Object.assign({{
      cmd: "duckling_account_portal_linked",
      redirect_to_settings: !!redirectBack
    }}, info));
  }}

  function renderFloatingPill(clerk) {{
    if (document.getElementById("duckling-clerk-pill")) return;
    const bar = document.createElement("div");
    bar.id = "duckling-clerk-pill";
    bar.style.cssText = "position:fixed;right:16px;bottom:16px;z-index:2147483647;background:#111826;color:#e7eef8;border:1px solid #00d2ff;border-radius:12px;padding:11px 14px;font-family:system-ui,-apple-system,sans-serif;font-size:13px;box-shadow:0 12px 32px rgba(0,0,0,0.45);display:flex;align-items:center;gap:10px;max-width:calc(100vw - 32px);flex-wrap:wrap;";
    if (ALREADY_CONNECTED) {{
      bar.innerHTML = '<span style="color:#00d2ff;font-weight:700">ducklingWeb Sync aktiv</span>' +
        '<button id="dw-go-settings" style="background:#00d2ff;color:#06131c;border:none;border-radius:7px;padding:6px 11px;font-weight:700;font-size:12px;cursor:pointer">Zu Sync-Einstellungen</button>' +
        '<button id="dw-pill-close" style="background:transparent;color:#8ea0b8;border:none;font-size:16px;cursor:pointer;padding:0 4px">×</button>';
      document.body.appendChild(bar);
      document.getElementById("dw-go-settings").onclick = function() {{ syncAndFinish(clerk, true); }};
      document.getElementById("dw-pill-close").onclick = function() {{ bar.remove(); }};
    }} else {{
      bar.innerHTML = '<span>Mit <strong>ducklingWeb</strong> Browser verknüpfen (Sync)?</span>' +
        '<button id="dw-link-btn" style="background:#00d2ff;color:#06131c;border:none;border-radius:7px;padding:6px 12px;font-weight:700;font-size:12px;cursor:pointer">Verbinden</button>' +
        '<button id="dw-pill-close" style="background:transparent;color:#8ea0b8;border:none;font-size:16px;cursor:pointer;padding:0 4px">×</button>';
      document.body.appendChild(bar);
      document.getElementById("dw-link-btn").onclick = function() {{
        bar.innerHTML = '<span style="color:#00d2ff;font-weight:600">Verbinde &amp; synchronisiere...</span>';
        syncAndFinish(clerk, true);
      }};
      document.getElementById("dw-pill-close").onclick = function() {{ bar.remove(); }};
    }}
  }}

  let handled = false;
  let attempts = 0;
  const timer = setInterval(function() {{
    attempts++;
    if (attempts > 150) {{ clearInterval(timer); return; }}
    const clerk = window.Clerk;
    if (!clerk) return;
    if (clerk.user && !handled) {{
      handled = true;
      clearInterval(timer);
      if (PENDING_AUTH) {{
        syncAndFinish(clerk, true);
      }} else if (document.body) {{
        renderFloatingPill(clerk);
      }}
    }}
  }}, 350);
}})();"#,
    )
}

// ============================================================================
// Pure-Rust RFC 6234 SHA-256 & RFC 7636 PKCE (Zero external C dependencies)
// ============================================================================

pub fn generate_random_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let addr_entropy = (&nanos as *const u128 as usize) as u64;
    let seed1 = format!("duckling-pkce-{nanos}-{addr_entropy}-{}", std::process::id());
    let h1 = sha256(seed1.as_bytes());
    let seed2 = format!("duckling-salt-{addr_entropy}-{nanos}");
    let h2 = sha256(seed2.as_bytes());
    let mut raw = [0u8; 32];
    for i in 0..32 {
        raw[i] = h1[i] ^ h2[31 - i];
    }
    URL_SAFE_NO_PAD.encode(raw)
}

pub fn pkce_s256_challenge(verifier: &str) -> String {
    let digest = sha256(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            let j = i * 4;
            w[i] = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[allow(dead_code)]
fn _keep_base64_ref() -> usize {
    BASE64.encode(b"ok").len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_s256_matches_rfc7636_test_vector() {
        // RFC 7636 Appendix B official test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected_challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(pkce_s256_challenge(verifier), expected_challenge);
    }

    #[test]
    fn syncs_settings_without_overwriting_local_paths_or_secrets() {
        let mut src = BrowserSettings::default();
        src.theme = "dracula".into();
        src.search_engine = "startpage".into();
        src.custom_css = ".omnibox { border-radius: 99px; }".into();
        src.download_dir = "C:\\Users\\Alice\\Downloads".into();
        src.ai.gemini_api_key = "AIzaSecretLocalKey".into();
        src.ai.gemini_model = "gemini-2.5-pro".into();

        let synced = SyncedBrowserSettings::from_browser_settings(&src);

        let mut dest = BrowserSettings::default();
        dest.download_dir = "/storage/emulated/0/Download".into();
        dest.ai.gemini_api_key = String::new();

        synced.apply_to_browser_settings(&mut dest);
        assert_eq!(dest.theme, "dracula");
        assert_eq!(dest.search_engine, "startpage");
        assert_eq!(dest.ai.gemini_model, "gemini-2.5-pro");
        // Local download dir & API key must remain untouched!
        assert_eq!(dest.download_dir, "/storage/emulated/0/Download");
        assert_eq!(dest.ai.gemini_api_key, "");
    }

    #[test]
    fn extracts_clerk_client_cookie_cleanly() {
        let hdr = "__cf_bm=abc; __client=eyJhbGciOiJSUzI1NiJ9.payload.sig; __client_uat=1234";
        assert_eq!(
            extract_client_cookie_from_header(hdr).as_deref(),
            Some("eyJhbGciOiJSUzI1NiJ9.payload.sig")
        );
    }
}
