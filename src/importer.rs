use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize)]
pub struct DetectedBrowser {
    pub id: String,
    pub browser_name: String,
    pub profile_name: String,
    pub profile_path: String,
    pub kind: String, // "firefox" | "chromium"
    pub has_bookmarks: bool,
    pub has_history: bool,
}

pub struct ExtractedBrowserData {
    pub bookmarks: Vec<(String, String, Option<String>)>,
    pub history: Vec<(String, String, u64, u32)>,
}

pub fn detect_browsers() -> Vec<DetectedBrowser> {
    let mut found = Vec::new();
    detect_firefox_profiles(&mut found);
    detect_chromium_profiles(&mut found);
    found
}

fn detect_firefox_profiles(out: &mut Vec<DetectedBrowser>) {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    if let Some(roaming) = dirs::config_dir() {
        candidates.push(roaming.join("Mozilla").join("Firefox").join("Profiles"));
    }
    #[cfg(target_os = "macos")]
    if let Some(app_support) = dirs::data_dir() {
        candidates.push(app_support.join("Firefox").join("Profiles"));
        candidates.push(app_support.join("LibreWolf").join("Profiles"));
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".mozilla").join("firefox"));
        candidates.push(home.join(".librewolf"));
    }

    for root in candidates {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let places = p.join("places.sqlite");
            if places.exists() {
                let pname = entry.file_name().to_string_lossy().to_string();
                out.push(DetectedBrowser {
                    id: format!("ff-{}", out.len()),
                    browser_name: if root.to_string_lossy().to_lowercase().contains("librewolf") {
                        "LibreWolf".into()
                    } else {
                        "Mozilla Firefox".into()
                    },
                    profile_name: pname,
                    profile_path: p.to_string_lossy().to_string(),
                    kind: "firefox".into(),
                    has_bookmarks: true,
                    has_history: true,
                });
            }
        }
    }
}

fn detect_chromium_profiles(out: &mut Vec<DetectedBrowser>) {
    let mut roots: Vec<(&str, PathBuf)> = Vec::new();
    #[cfg(target_os = "windows")]
    if let Some(local) = dirs::data_local_dir() {
        roots.push(("Google Chrome", local.join("Google").join("Chrome").join("User Data")));
        roots.push(("Microsoft Edge", local.join("Microsoft").join("Edge").join("User Data")));
        roots.push(("Brave", local.join("BraveSoftware").join("Brave-Browser").join("User Data")));
        roots.push(("Vivaldi", local.join("Vivaldi").join("User Data")));
        roots.push(("Chromium", local.join("Chromium").join("User Data")));
    }
    #[cfg(target_os = "macos")]
    if let Some(app_support) = dirs::data_dir() {
        roots.push(("Google Chrome", app_support.join("Google").join("Chrome")));
        roots.push(("Microsoft Edge", app_support.join("Microsoft Edge")));
        roots.push(("Brave", app_support.join("BraveSoftware").join("Brave-Browser")));
        roots.push(("Vivaldi", app_support.join("Vivaldi")));
        roots.push(("Chromium", app_support.join("Chromium")));
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    if let Some(cfg) = dirs::config_dir() {
        roots.push(("Google Chrome", cfg.join("google-chrome")));
        roots.push(("Chromium", cfg.join("chromium")));
        roots.push(("Brave", cfg.join("BraveSoftware").join("Brave-Browser")));
        roots.push(("Vivaldi", cfg.join("vivaldi")));
        roots.push(("Microsoft Edge", cfg.join("microsoft-edge")));
    }

    for (browser_name, user_data) in roots {
        if !user_data.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&user_data) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let bm = p.join("Bookmarks");
            let hist = p.join("History");
            if bm.exists() || hist.exists() {
                let pname = entry.file_name().to_string_lossy().to_string();
                if pname == "Default" || pname.starts_with("Profile ") {
                    out.push(DetectedBrowser {
                        id: format!("chr-{}", out.len()),
                        browser_name: browser_name.to_string(),
                        profile_name: pname,
                        profile_path: p.to_string_lossy().to_string(),
                        kind: "chromium".into(),
                        has_bookmarks: bm.exists(),
                        has_history: hist.exists(),
                    });
                }
            }
        }
    }
}

pub fn extract_from_profile(
    profile_path: &Path,
    kind: &str,
    want_bookmarks: bool,
    want_history: bool,
) -> ExtractedBrowserData {
    let mut result = ExtractedBrowserData {
        bookmarks: Vec::new(),
        history: Vec::new(),
    };

    if kind == "firefox" {
        let places = profile_path.join("places.sqlite");
        if let Some(snap) = open_sqlite_snapshot(&places) {
            if want_bookmarks {
                if let Ok(mut stmt) = snap.conn().prepare(
                    "SELECT COALESCE(b.title, p.title, p.url), p.url \
                     FROM moz_bookmarks b JOIN moz_places p ON b.fk = p.id \
                     WHERE b.type = 1 AND (p.url LIKE 'http://%' OR p.url LIKE 'https://%')",
                ) {
                    if let Ok(rows) = stmt.query_map([], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    }) {
                        for r in rows.flatten() {
                            result.bookmarks.push((r.0, r.1, None));
                        }
                    }
                }
            }
            if want_history {
                if let Ok(mut stmt) = snap.conn().prepare(
                    "SELECT url, COALESCE(title, url), COALESCE(last_visit_date / 1000000, 0), visit_count \
                     FROM moz_places \
                     WHERE visit_count > 0 AND (url LIKE 'http://%' OR url LIKE 'https://%') \
                     ORDER BY last_visit_date DESC LIMIT 1000",
                ) {
                    if let Ok(rows) = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, i64>(2)?.max(0) as u64,
                            row.get::<_, i64>(3)?.max(1) as u32,
                        ))
                    }) {
                        for r in rows.flatten() {
                            result.history.push(r);
                        }
                    }
                }
            }
        }
    } else if kind == "chromium" {
        if want_bookmarks {
            let bm_path = profile_path.join("Bookmarks");
            if let Ok(raw) = fs::read_to_string(&bm_path) {
                result.bookmarks = parse_chromium_bookmarks_json(&raw);
            }
        }
        if want_history {
            let hist_path = profile_path.join("History");
            if let Some(snap) = open_sqlite_snapshot(&hist_path) {
                if let Ok(mut stmt) = snap.conn().prepare(
                    "SELECT url, COALESCE(title, url), \
                     CASE WHEN last_visit_time > 11644473600000000 THEN (last_visit_time - 11644473600000000) / 1000000 ELSE 0 END, \
                     visit_count FROM urls WHERE (url LIKE 'http://%' OR url LIKE 'https://%') \
                     ORDER BY last_visit_time DESC LIMIT 1000",
                ) {
                    if let Ok(rows) = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, i64>(2)?.max(0) as u64,
                            row.get::<_, i64>(3)?.max(1) as u32,
                        ))
                    }) {
                        for r in rows.flatten() {
                            result.history.push(r);
                        }
                    }
                }
            }
        }
    }

    result
}

pub fn parse_chromium_bookmarks_json(raw: &str) -> Vec<(String, String, Option<String>)> {
    let mut out = Vec::new();
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return out;
    };
    if let Some(roots) = val.get("roots").and_then(|r| r.as_object()) {
        for root_val in roots.values() {
            collect_chromium_nodes(root_val, &mut out);
        }
    }
    out
}

fn collect_chromium_nodes(node: &Value, out: &mut Vec<(String, String, Option<String>)>) {
    let typ = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if typ == "url" {
        if let Some(url) = node.get("url").and_then(|v| v.as_str()) {
            let title = node.get("name").and_then(|v| v.as_str()).unwrap_or(url);
            out.push((title.to_string(), url.to_string(), None));
        }
    } else if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for child in children {
            collect_chromium_nodes(child, out);
        }
    }
}

pub fn parse_bookmarks_html(raw: &str) -> Vec<(String, String, Option<String>)> {
    let mut out = Vec::new();
    let lower = raw.to_ascii_lowercase();
    let mut cursor = 0usize;

    while let Some(rel_start) = lower[cursor..].find("<a ") {
        let tag_start = cursor + rel_start;
        let Some(rel_end) = lower[tag_start..].find('>') else {
            break;
        };
        let attrs_end = tag_start + rel_end;
        let attrs = &raw[tag_start..attrs_end];

        let Some(rel_close) = lower[attrs_end + 1..].find("</a>") else {
            cursor = attrs_end + 1;
            continue;
        };
        let close_start = attrs_end + 1 + rel_close;
        let title = raw[attrs_end + 1..close_start].trim().to_string();

        if let Some(href) = extract_html_attr(attrs, "href") {
            let icon = extract_html_attr(attrs, "icon");
            out.push((title, href, icon));
        }
        cursor = close_start + 4;
    }
    out
}

fn extract_html_attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let needle = format!("{name}=\"");
    let start = lower.find(&needle)? + needle.len();
    let rest = &attrs[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

struct SnapshotDb {
    conn: Option<Connection>,
    tmp_path: PathBuf,
}

impl SnapshotDb {
    fn conn(&self) -> &Connection {
        self.conn.as_ref().expect("snapshot connection active")
    }
}

impl Drop for SnapshotDb {
    fn drop(&mut self) {
        self.conn.take();
        let _ = fs::remove_file(&self.tmp_path);
    }
}

fn open_sqlite_snapshot(db_path: &Path) -> Option<SnapshotDb> {
    if !db_path.exists() {
        return None;
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!("duckling_imp_{nonce}.sqlite"));
    fs::copy(db_path, &tmp).ok()?;
    match Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Ok(conn) => Some(SnapshotDb {
            conn: Some(conn),
            tmp_path: tmp,
        }),
        Err(_) => {
            let _ = fs::remove_file(&tmp);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_netscape_bookmarks_html() {
        let html = r#"
        <!DOCTYPE NETSCAPE-Bookmark-file-1>
        <DL><p>
            <DT><A HREF="https://wiki.archlinux.org/" ICON="https://wiki.archlinux.org/favicon.ico">ArchWiki</A>
            <DT><A HREF="https://doc.rust-lang.org/">Rust Docs</A>
        </DL><p>
        "#;
        let res = parse_bookmarks_html(html);
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].0, "ArchWiki");
        assert_eq!(res[0].1, "https://wiki.archlinux.org/");
        assert_eq!(res[0].2.as_deref(), Some("https://wiki.archlinux.org/favicon.ico"));
    }

    #[test]
    fn parses_chromium_bookmarks_json() {
        let json = r#"{
          "roots": {
            "bookmark_bar": {
              "children": [
                { "type": "url", "name": "GitHub", "url": "https://github.com" },
                { "type": "folder", "name": "Dev", "children": [
                  { "type": "url", "name": "crates.io", "url": "https://crates.io" }
                ]}
              ]
            }
          }
        }"#;
        let res = parse_chromium_bookmarks_json(json);
        assert_eq!(res.len(), 2);
        assert_eq!(res[1].1, "https://crates.io");
    }
}
