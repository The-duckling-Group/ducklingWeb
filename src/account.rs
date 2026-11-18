use crate::store::unix_now;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Background connector state for the future official Duckling Account service.
/// Kept completely silent/invisible in the UI until the external account backend is linked.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DucklingAccountState {
    pub enabled: bool,
    pub connected: bool,
    pub endpoint_url: String,
    pub client_id: String,
    pub user_id: Option<String>,
    pub username: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub linked_at: Option<u64>,
    pub last_sync_at: Option<u64>,
}

impl Default for DucklingAccountState {
    fn default() -> Self {
        Self {
            enabled: false,
            connected: false,
            endpoint_url: "https://account.duckling.group".into(),
            client_id: "ducklingweb-desktop".into(),
            user_id: None,
            username: None,
            email: None,
            avatar_url: None,
            access_token: None,
            refresh_token: None,
            linked_at: None,
            last_sync_at: None,
        }
    }
}

pub struct DucklingAccountConnector {
    config_path: PathBuf,
    pub state: DucklingAccountState,
}

impl DucklingAccountConnector {
    pub fn load(base_dir: &Path) -> Self {
        let config_path = base_dir.join("duckling_account.json");
        let state = fs::read_to_string(&config_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<DucklingAccountState>(&raw).ok())
            .unwrap_or_default();

        Self { config_path, state }
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.state) {
            let _ = fs::write(&self.config_path, json);
        }
    }

    /// Configures the remote Duckling Account endpoint URL for future integration.
    pub fn set_endpoint(&mut self, endpoint_url: &str, client_id: Option<&str>) {
        let clean = endpoint_url.trim().trim_end_matches('/').to_string();
        if !clean.is_empty() {
            self.state.endpoint_url = clean;
        }
        if let Some(cid) = client_id.map(str::trim).filter(|s| !s.is_empty()) {
            self.state.client_id = cid.to_string();
        }
        self.save();
    }

    /// Builds the external OAuth / SSO authorization URL once the Duckling Account portal is live.
    pub fn build_authorize_url(&self, redirect_uri: &str) -> String {
        let base = self.state.endpoint_url.trim_end_matches('/');
        let encoded_redirect: String =
            url::form_urlencoded::byte_serialize(redirect_uri.as_bytes()).collect();
        let encoded_client: String =
            url::form_urlencoded::byte_serialize(self.state.client_id.as_bytes()).collect();
        format!(
            "{base}/oauth/authorize?client_id={encoded_client}&response_type=code&redirect_uri={encoded_redirect}"
        )
    }

    /// Connects a session using a token issued by the Duckling Account backend.
    /// Attempts to fetch profile metadata from `{endpoint_url}/api/v1/me` if reachable,
    /// or stores the token ready for deferred verification.
    pub fn connect_with_token(
        &mut self,
        access_token: &str,
        refresh_token: Option<&str>,
    ) -> Result<(), String> {
        let token = access_token.trim();
        if token.is_empty() {
            return Err("Kein gueltiges Token uebergeben.".into());
        }

        self.state.access_token = Some(token.to_string());
        if let Some(rt) = refresh_token.map(str::trim).filter(|s| !s.is_empty()) {
            self.state.refresh_token = Some(rt.to_string());
        }
        self.state.connected = true;
        self.state.linked_at = Some(unix_now());

        // Optional non-blocking profile handshake if endpoint is already online
        let profile_url = format!(
            "{}/api/v1/me",
            self.state.endpoint_url.trim_end_matches('/')
        );
        if let Ok(resp) = ureq::get(&profile_url)
            .timeout(Duration::from_secs(3))
            .set("Authorization", &format!("Bearer {token}"))
            .call()
        {
            if let Ok(val) = serde_json::from_reader::<_, Value>(resp.into_reader()) {
                self.apply_profile_payload(&val);
            }
        }

        self.save();
        Ok(())
    }

    /// Accepts a callback/session payload from the future Duckling Account service.
    pub fn apply_profile_payload(&mut self, val: &Value) {
        if let Some(uid) = val.get("id").or_else(|| val.get("user_id")).and_then(|v| v.as_str()) {
            self.state.user_id = Some(uid.to_string());
        }
        if let Some(name) = val
            .get("username")
            .or_else(|| val.get("display_name"))
            .and_then(|v| v.as_str())
        {
            self.state.username = Some(name.to_string());
        }
        if let Some(mail) = val.get("email").and_then(|v| v.as_str()) {
            self.state.email = Some(mail.to_string());
        }
        if let Some(avatar) = val.get("avatar_url").and_then(|v| v.as_str()) {
            self.state.avatar_url = Some(avatar.to_string());
        }
        if let Some(tok) = val.get("access_token").and_then(|v| v.as_str()) {
            if !tok.is_empty() {
                self.state.access_token = Some(tok.to_string());
                self.state.connected = true;
                self.state.linked_at.get_or_insert_with(unix_now);
            }
        }
        if let Some(rt) = val.get("refresh_token").and_then(|v| v.as_str()) {
            if !rt.is_empty() {
                self.state.refresh_token = Some(rt.to_string());
            }
        }
        self.save();
    }

    /// Disconnects the current Duckling Account session without affecting local browser data.
    pub fn disconnect(&mut self) {
        self.state.connected = false;
        self.state.user_id = None;
        self.state.username = None;
        self.state.email = None;
        self.state.avatar_url = None;
        self.state.access_token = None;
        self.state.refresh_token = None;
        self.state.linked_at = None;
        self.save();
    }

    /// Public safe status snapshot (never exposes raw tokens to webviews).
    pub fn status_snapshot(&self) -> Value {
        serde_json::json!({
            "enabled": self.state.enabled,
            "connected": self.state.connected,
            "endpoint_url": self.state.endpoint_url,
            "client_id": self.state.client_id,
            "user_id": self.state.user_id,
            "username": self.state.username,
            "email": self.state.email,
            "avatar_url": self.state.avatar_url,
            "linked_at": self.state.linked_at,
            "last_sync_at": self.state.last_sync_at,
        })
    }
}
