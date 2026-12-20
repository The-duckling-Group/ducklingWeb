pub mod account;
pub mod events;
pub mod extensions;
pub mod importer;
pub mod omnibox;
pub mod privacy;
pub mod store;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod downloads;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod engine;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod tabs;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod ui;

#[cfg(any(target_os = "android", target_os = "ios"))]
pub mod android_bridge;
