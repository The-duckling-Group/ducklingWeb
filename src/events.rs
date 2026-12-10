use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Identifies which WebView context originated an IPC message so external web
/// pages can never invoke privileged browser commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpcSource {
    Chrome,
    Tab(u64),
    Sidebar,
    AiView,
}

/// Lifecycle state of a managed file download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadStatus {
    Downloading,
    Paused,
    Completed,
    Cancelled,
    Failed,
}

/// Asynchronous browser events routed onto the `tao` main event loop via `EventLoopProxy`.
#[derive(Debug, Clone)]
pub enum BrowserEvent {
    IpcMessage {
        source: IpcSource,
        payload: String,
    },
    PageLoad {
        tab_id: u64,
        started: bool,
        url: String,
    },
    TitleChanged {
        tab_id: u64,
        title: String,
    },
    OpenInNewTab {
        url: String,
        incognito: bool,
    },
    TrackerBlocked {
        tab_id: u64,
        host: String,
    },
    HttpsUpgraded {
        tab_id: u64,
        to_url: String,
    },
    NativeDownloadStarted {
        url: String,
        file_path: PathBuf,
    },
    NativeDownloadFinished {
        url: String,
        file_path: Option<PathBuf>,
        success: bool,
    },
    DownloadProgress {
        id: String,
        received_bytes: u64,
        total_bytes: Option<u64>,
        speed_bps: u64,
        status: DownloadStatus,
        error: Option<String>,
    },
    FaviconUpdated {
        tab_id: u64,
        favicon: String,
    },
    PageContextForAi {
        title: String,
        url: String,
        excerpt: String,
    },
    AiReply {
        request_id: String,
        ok: bool,
        text: String,
    },
    AccountSessionFetched {
        ok: bool,
        is_initial_link: bool,
        source_tab_id: Option<u64>,
        client_cookie: String,
        session: Option<crate::account::ClerkFetchedSession>,
        error: Option<String>,
    },
    AccountPushFinished {
        ok: bool,
        updated_at: u64,
        rotated_cookie: Option<String>,
        error: Option<String>,
    },
    AccountOAuthCodeReceived {
        code: String,
        state: String,
    },
    SleepCheckTick,
}
