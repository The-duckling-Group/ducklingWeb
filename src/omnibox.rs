use crate::store::{favicon_url_for, Bookmark, HistoryEntry};
use serde::Serialize;
use std::collections::HashSet;
use url::{form_urlencoded, Url};

#[derive(Debug, Clone, Serialize)]
pub struct SearchEngineInfo {
    pub key: &'static str,
    pub shortcut: &'static str,
    pub name: &'static str,
    pub template: &'static str,
    pub favicon: &'static str,
}

pub const SEARCH_ENGINES: &[SearchEngineInfo] = &[
    SearchEngineInfo {
        key: "duckduckgo",
        shortcut: "@ddg",
        name: "DuckDuckGo",
        template: "https://duckduckgo.com/?q={q}",
        favicon: "https://duckduckgo.com/favicon.ico",
    },
    SearchEngineInfo {
        key: "startpage",
        shortcut: "@sp",
        name: "Startpage",
        template: "https://www.startpage.com/sp/search?query={q}",
        favicon: "https://www.startpage.com/favicon.ico",
    },
    SearchEngineInfo {
        key: "google",
        shortcut: "@g",
        name: "Google",
        template: "https://www.google.com/search?q={q}",
        favicon: "https://www.google.com/favicon.ico",
    },
    SearchEngineInfo {
        key: "ecosia",
        shortcut: "@eco",
        name: "Ecosia",
        template: "https://www.ecosia.org/search?q={q}",
        favicon: "https://www.ecosia.org/favicon.ico",
    },
    SearchEngineInfo {
        key: "archwiki",
        shortcut: "@arch",
        name: "Arch Wiki",
        template: "https://wiki.archlinux.org/index.php?search={q}",
        favicon: "https://wiki.archlinux.org/favicon.ico",
    },
    SearchEngineInfo {
        key: "github",
        shortcut: "@gh",
        name: "GitHub",
        template: "https://github.com/search?q={q}",
        favicon: "https://github.githubassets.com/favicons/favicon.svg",
    },
    SearchEngineInfo {
        key: "wikipedia",
        shortcut: "@wiki",
        name: "Wikipedia",
        template: "https://de.wikipedia.org/w/index.php?search={q}",
        favicon: "https://de.wikipedia.org/static/favicon/wikipedia.ico",
    },
    SearchEngineInfo {
        key: "crates",
        shortcut: "@crates",
        name: "crates.io",
        template: "https://crates.io/search?q={q}",
        favicon: "https://crates.io/favicon.ico",
    },
    SearchEngineInfo {
        key: "youtube",
        shortcut: "@yt",
        name: "YouTube",
        template: "https://www.youtube.com/results?search_query={q}",
        favicon: "https://www.youtube.com/favicon.ico",
    },
];

#[derive(Debug, Clone, Serialize)]
pub struct OmniboxSuggestion {
    pub kind: String,
    pub title: String,
    pub url: String,
    pub display_url: String,
    pub favicon: String,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SuggestionBatch {
    pub query: String,
    pub inline_completion: Option<String>,
    pub suggestions: Vec<OmniboxSuggestion>,
}

pub fn find_engine(key: &str) -> &'static SearchEngineInfo {
    SEARCH_ENGINES
        .iter()
        .find(|e| e.key.eq_ignore_ascii_case(key))
        .unwrap_or(&SEARCH_ENGINES[0])
}

pub fn search_url_for(engine: &SearchEngineInfo, query: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(query.as_bytes()).collect();
    engine.template.replace("{q}", &encoded)
}

/// Resolves raw user input from the Omnibox into a concrete navigable URL.
pub fn resolve_input(raw: &str, default_engine_key: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "duckling://newtab".into();
    }

    if trimmed.starts_with("duckling://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("file://")
        || trimmed.starts_with("about:")
    {
        return trimmed.to_string();
    }

    // Check explicit @shortcut prefixes (e.g., "@arch hyprland", "@gh wry")
    if trimmed.starts_with('@') {
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let bang = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();
        if let Some(engine) = SEARCH_ENGINES
            .iter()
            .find(|e| e.shortcut.eq_ignore_ascii_case(bang))
        {
            if rest.is_empty() {
                if let Ok(u) = Url::parse(engine.template) {
                    return format!("{}://{}", u.scheme(), u.host_str().unwrap_or(""));
                }
            }
            return search_url_for(engine, rest);
        }
    }

    // Check bare host/domain/IP/localhost URLs without spaces.
    if !trimmed.contains(char::is_whitespace) && looks_like_host_or_url(trimmed) {
        let host_part = trimmed.split('/').next().unwrap_or(trimmed);
        let host_only = host_part.split(':').next().unwrap_or(host_part);
        let use_http = host_only.eq_ignore_ascii_case("localhost")
            || host_only.starts_with("127.")
            || host_only.starts_with("192.168.")
            || host_only.starts_with("10.")
            || host_only.ends_with(".local");
        let scheme = if use_http { "http" } else { "https" };
        return format!("{scheme}://{trimmed}");
    }

    let engine = find_engine(default_engine_key);
    search_url_for(engine, trimmed)
}

/// Produces ranked autocomplete suggestions across shortcuts, URLs, bookmarks, history, and search.
pub fn suggest(
    query: &str,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    default_engine_key: &str,
) -> SuggestionBatch {
    let trimmed = query.trim();
    let lower = trimmed.to_ascii_lowercase();
    let mut suggestions: Vec<OmniboxSuggestion> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut inline_completion: Option<String> = None;

    if trimmed.is_empty() {
        // Return global search & browsing history sorted by most recent timestamp
        let mut sorted_hist: Vec<&HistoryEntry> = history.iter().collect();
        sorted_hist.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));

        for h in sorted_hist.into_iter().take(10) {
            if seen_urls.insert(h.url.clone()) {
                suggestions.push(OmniboxSuggestion {
                    kind: "history".into(),
                    title: h.title.clone(),
                    url: h.url.clone(),
                    display_url: clean_display_url(&h.url),
                    favicon: if h.favicon.is_empty() {
                        favicon_url_for(&h.url)
                    } else {
                        h.favicon.clone()
                    },
                    badge: Some("Suchverlauf".into()),
                });
            }
        }

        // If history has few entries, fill up with bookmarks
        if suggestions.len() < 10 {
            for bm in bookmarks.iter().take(10 - suggestions.len()) {
                if seen_urls.insert(bm.url.clone()) {
                    suggestions.push(OmniboxSuggestion {
                        kind: "bookmark".into(),
                        title: bm.title.clone(),
                        url: bm.url.clone(),
                        display_url: clean_display_url(&bm.url),
                        favicon: bm.favicon.clone(),
                        badge: Some("Lesezeichen".into()),
                    });
                }
            }
        }

        return SuggestionBatch {
            query: trimmed.to_string(),
            inline_completion: None,
            suggestions,
        };
    }

    // 1. Search engine shortcuts when starting with '@'
    if lower.starts_with('@') {
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let bang = parts.next().unwrap_or("").to_ascii_lowercase();
        let rest = parts.next().unwrap_or("").trim();

        for eng in SEARCH_ENGINES {
            if eng.shortcut.starts_with(&bang) || eng.name.to_ascii_lowercase().contains(&bang[1..]) {
                let target_url = if rest.is_empty() {
                    format!("{} ", eng.shortcut)
                } else {
                    search_url_for(eng, rest)
                };
                let title = if rest.is_empty() {
                    format!("Mit {} suchen (Eingabe nach Leerzeichen)", eng.name)
                } else {
                    format!("{}: {}", eng.name, rest)
                };
                suggestions.push(OmniboxSuggestion {
                    kind: "shortcut".into(),
                    title,
                    url: target_url,
                    display_url: eng.shortcut.to_string(),
                    favicon: eng.favicon.to_string(),
                    badge: Some(eng.shortcut.to_string()),
                });
            }
        }
        return SuggestionBatch {
            query: trimmed.to_string(),
            inline_completion: None,
            suggestions: suggestions.into_iter().take(7).collect(),
        };
    }

    // 2. Direct URL suggestion if it looks like a host/URL
    if !trimmed.contains(char::is_whitespace) && looks_like_host_or_url(trimmed) {
        let resolved = resolve_input(trimmed, default_engine_key);
        if seen_urls.insert(resolved.clone()) {
            suggestions.push(OmniboxSuggestion {
                kind: "url".into(),
                title: trimmed.to_string(),
                url: resolved.clone(),
                display_url: clean_display_url(&resolved),
                favicon: favicon_url_for(&resolved),
                badge: Some("Website oeffnen".into()),
            });
        }
    } else if !trimmed.contains(char::is_whitespace) && lower.len() >= 3 {
        const POPULAR_SITES: &[(&str, &str, &str)] = &[
            ("netflix", "Netflix", "https://www.netflix.com"),
            ("youtube", "YouTube", "https://www.youtube.com"),
            ("twitch", "Twitch", "https://www.twitch.tv"),
            ("spotify", "Spotify", "https://open.spotify.com"),
            ("disneyplus", "Disney+", "https://www.disneyplus.com"),
            ("reddit", "Reddit", "https://www.reddit.com"),
            ("github", "GitHub", "https://github.com"),
            ("amazon", "Amazon", "https://www.amazon.de"),
        ];
        for (kw, title, target) in POPULAR_SITES {
            if kw.starts_with(&lower) && seen_urls.insert((*target).to_string()) {
                if inline_completion.is_none() {
                    inline_completion = compute_inline_completion(&lower, target);
                }
                suggestions.push(OmniboxSuggestion {
                    kind: "url".into(),
                    title: (*title).to_string(),
                    url: (*target).to_string(),
                    display_url: clean_display_url(target),
                    favicon: favicon_url_for(target),
                    badge: Some("Website oeffnen".into()),
                });
                break;
            }
        }
    }

    // 3. Primary default search action (placed early for non-URL queries)
    let default_engine = find_engine(default_engine_key);
    let search_target = search_url_for(default_engine, trimmed);
    if !looks_like_host_or_url(trimmed) || trimmed.contains(char::is_whitespace) {
        suggestions.push(OmniboxSuggestion {
            kind: "search".into(),
            title: trimmed.to_string(),
            url: search_target,
            display_url: format!("Suche mit {}", default_engine.name),
            favicon: default_engine.favicon.to_string(),
            badge: Some(default_engine.shortcut.to_string()),
        });
    }

    // 4. Ranked Bookmarks & History matches
    let mut scored: Vec<(i32, OmniboxSuggestion)> = Vec::new();

    for bm in bookmarks {
        let score = score_match(&lower, &bm.title, &bm.url, 40);
        if score > 0 && seen_urls.insert(bm.url.clone()) {
            if inline_completion.is_none() {
                inline_completion = compute_inline_completion(&lower, &bm.url);
            }
            scored.push((
                score,
                OmniboxSuggestion {
                    kind: "bookmark".into(),
                    title: bm.title.clone(),
                    url: bm.url.clone(),
                    display_url: clean_display_url(&bm.url),
                    favicon: bm.favicon.clone(),
                    badge: Some("Lesezeichen".into()),
                },
            ));
        }
    }

    for h in history {
        let boost = (h.visit_count.min(20) as i32) * 2;
        let score = score_match(&lower, &h.title, &h.url, boost);
        if score > 0 && seen_urls.insert(h.url.clone()) {
            if inline_completion.is_none() {
                inline_completion = compute_inline_completion(&lower, &h.url);
            }
            scored.push((
                score,
                OmniboxSuggestion {
                    kind: "history".into(),
                    title: h.title.clone(),
                    url: h.url.clone(),
                    display_url: clean_display_url(&h.url),
                    favicon: if h.favicon.is_empty() {
                        favicon_url_for(&h.url)
                    } else {
                        h.favicon.clone()
                    },
                    badge: Some("Chronik".into()),
                },
            ));
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, item) in scored.into_iter().take(6) {
        if suggestions.len() >= 8 {
            break;
        }
        suggestions.push(item);
    }

    SuggestionBatch {
        query: trimmed.to_string(),
        inline_completion,
        suggestions,
    }
}

fn looks_like_host_or_url(s: &str) -> bool {
    if s.starts_with("localhost") {
        return true;
    }
    if let Some((host, _)) = s.split_once(':') {
        if host == "localhost" || host.parse::<std::net::IpAddr>().is_ok() {
            return true;
        }
    }
    if s.contains('.') && !s.starts_with('.') && !s.ends_with('.') {
        let domain_part = s.split('/').next().unwrap_or(s);
        let tld = domain_part.rsplit('.').next().unwrap_or("");
        let tld_host = tld.split(':').next().unwrap_or(tld);
        return tld_host.len() >= 2 && tld_host.chars().all(|c| c.is_ascii_alphanumeric());
    }
    false
}

fn clean_display_url(raw: &str) -> String {
    raw.trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string()
}

fn score_match(query_lower: &str, title: &str, url: &str, base_boost: i32) -> i32 {
    let title_l = title.to_ascii_lowercase();
    let url_l = clean_display_url(url).to_ascii_lowercase();
    let mut score = 0;

    if url_l.starts_with(query_lower) {
        score += 120;
    } else if url_l.contains(query_lower) {
        score += 60;
    }

    if title_l.starts_with(query_lower) {
        score += 90;
    } else if title_l.contains(query_lower) {
        score += 50;
    }

    if score > 0 {
        score + base_boost
    } else {
        0
    }
}

fn compute_inline_completion(query_lower: &str, full_url: &str) -> Option<String> {
    if query_lower.len() < 2 || query_lower.contains(char::is_whitespace) {
        return None;
    }
    let clean = clean_display_url(full_url);
    let clean_lower = clean.to_ascii_lowercase();
    let candidate = clean_lower.strip_prefix("www.").unwrap_or(&clean_lower);
    let orig_trimmed = if clean_lower.starts_with("www.") {
        &clean[4..]
    } else {
        clean.as_str()
    };

    if candidate.starts_with(query_lower) && candidate.len() > query_lower.len() {
        return Some(orig_trimmed.to_string());
    }
    None
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_urls_shortcuts_and_searches() {
        assert_eq!(resolve_input("", "duckduckgo"), "duckling://newtab");
        assert_eq!(
            resolve_input("archlinux.org", "duckduckgo"),
            "https://archlinux.org"
        );
        assert_eq!(
            resolve_input("localhost:8080/api", "duckduckgo"),
            "http://localhost:8080/api"
        );
        assert_eq!(
            resolve_input("@gh wry rust", "duckduckgo"),
            "https://github.com/search?q=wry+rust"
        );
        assert_eq!(
            resolve_input("rust async runtime", "duckduckgo"),
            "https://duckduckgo.com/?q=rust+async+runtime"
        );
    }

    #[test]
    fn suggests_bookmarks_history_and_inline_completion() {
        let bookmarks = vec![Bookmark {
            id: "1".into(),
            title: "Arch Wiki".into(),
            url: "https://wiki.archlinux.org".into(),
            favicon: "".into(),
            folder: "Toolbar".into(),
        }];
        let history = vec![HistoryEntry {
            id: "h1".into(),
            title: "Rust Language".into(),
            url: "https://www.rust-lang.org/learn".into(),
            favicon: "".into(),
            timestamp: 100,
            visit_count: 5,
        }];
        let batch = suggest("wiki", &bookmarks, &history, "duckduckgo");
        assert_eq!(
            batch.inline_completion.as_deref(),
            Some("wiki.archlinux.org")
        );
        assert!(batch
            .suggestions
            .iter()
            .any(|s| s.kind == "bookmark" && s.url == "https://wiki.archlinux.org"));
    }
}
