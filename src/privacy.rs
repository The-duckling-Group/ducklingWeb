use std::collections::HashSet;
use std::net::IpAddr;
use url::Url;

const TRACKER_HOSTS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "connect.facebook.net",
    "pixel.facebook.com",
    "an.facebook.com",
    "analytics.tiktok.com",
    "analytics.twitter.com",
    "ads-twitter.com",
    "ads.linkedin.com",
    "px.ads.linkedin.com",
    "bat.bing.com",
    "clarity.ms",
    "amazon-adsystem.com",
    "adnxs.com",
    "criteo.com",
    "criteo.net",
    "outbrain.com",
    "taboola.com",
    "scorecardresearch.com",
    "quantserve.com",
    "rubiconproject.com",
    "pubmatic.com",
    "openx.net",
    "casalemedia.com",
    "hotjar.com",
    "hotjar.io",
    "mixpanel.com",
    "segment.io",
    "segment.com",
    "amplitude.com",
    "heapanalytics.com",
    "fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "app-measurement.com",
    "appsflyer.com",
    "adjust.com",
    "kochava.com",
    "moatads.com",
    "chartbeat.com",
    "onesignal.com",
    "bounceexchange.com",
    "sharethis.com",
    "addthis.com",
];

/// Result of evaluating a URL under HTTPS-First rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpsDecision {
    Unchanged(String),
    Upgraded { from: String, to: String },
}

/// Thread-safe / cloneable privacy & tracking protection policy engine.
#[derive(Debug, Clone)]
pub struct PrivacyManager {
    pub tracker_blocker_enabled: bool,
    pub https_first_enabled: bool,
    tracker_hosts: HashSet<&'static str>,
    http_exceptions: HashSet<String>,
}

impl Default for PrivacyManager {
    fn default() -> Self {
        Self::new(true, true)
    }
}

impl PrivacyManager {
    pub fn new(tracker_blocker_enabled: bool, https_first_enabled: bool) -> Self {
        let tracker_hosts = TRACKER_HOSTS.iter().copied().collect();
        Self {
            tracker_blocker_enabled,
            https_first_enabled,
            tracker_hosts,
            http_exceptions: HashSet::new(),
        }
    }

    pub fn set_policies(&mut self, tracker_blocker_enabled: bool, https_first_enabled: bool) {
        self.tracker_blocker_enabled = tracker_blocker_enabled;
        self.https_first_enabled = https_first_enabled;
    }

    pub fn allow_http_host(&mut self, host: &str) {
        self.http_exceptions.insert(host.to_ascii_lowercase());
    }

    /// Returns the matched tracker host if `raw_url` belongs to a known tracker/ad host.
    pub fn match_tracker(&self, raw_url: &str) -> Option<String> {
        if !self.tracker_blocker_enabled {
            return None;
        }
        let parsed = Url::parse(raw_url).ok()?;
        let host = parsed.host_str()?.to_ascii_lowercase();

        // Check exact host and each parent domain label boundary.
        let mut slice = host.as_str();
        loop {
            if self.tracker_hosts.contains(slice) {
                return Some(slice.to_string());
            }
            match slice.split_once('.') {
                Some((_, rest)) if rest.contains('.') => slice = rest,
                _ => break,
            }
        }
        None
    }

    /// Unwraps ad/click-redirect URLs (e.g., DuckDuckGo/Bing/Google sponsored links to Netflix)
    /// so top-level clicks navigate straight to the target site instead of hitting ERR_ABORTED.
    pub fn extract_redirect_destination(&self, raw_url: &str) -> Option<String> {
        let parsed = Url::parse(raw_url).ok()?;
        let keys = [
            "adurl",
            "ds_dest_url",
            "u3",
            "ulp",
            "dest",
            "redirect",
            "url",
            "u",
            "target",
        ];
        for (k, v) in parsed.query_pairs() {
            if keys.iter().any(|cand| k.eq_ignore_ascii_case(cand)) {
                let trimmed = v.trim();
                if (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
                    && self.match_tracker(trimmed).is_none()
                {
                    return Some(trimmed.to_string());
                }
            }
        }
        // Doubleclick semicolon-style redirect: ...;https://www.netflix.com/...
        if let Some(idx) = raw_url.rfind(";https://") {
            let candidate = &raw_url[idx + 1..];
            if self.match_tracker(candidate).is_none() {
                return Some(candidate.to_string());
            }
        }
        None
    }

    /// Upgrades plain `http://` URLs to `https://` when HTTPS-First is active,
    /// exempting loopback, `.local`, private LAN IP ranges, and explicit overrides.
    pub fn apply_https_first(&self, raw_url: &str) -> HttpsDecision {
        if !self.https_first_enabled {
            return HttpsDecision::Unchanged(raw_url.to_string());
        }
        let Ok(mut parsed) = Url::parse(raw_url) else {
            return HttpsDecision::Unchanged(raw_url.to_string());
        };
        if parsed.scheme() != "http" {
            return HttpsDecision::Unchanged(raw_url.to_string());
        }
        let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
            return HttpsDecision::Unchanged(raw_url.to_string());
        };

        if Self::is_local_or_lan(&host) || self.http_exceptions.contains(&host) {
            return HttpsDecision::Unchanged(raw_url.to_string());
        }

        if parsed.set_scheme("https").is_ok() {
            let upgraded = parsed.to_string();
            return HttpsDecision::Upgraded {
                from: raw_url.to_string(),
                to: upgraded,
            };
        }
        HttpsDecision::Unchanged(raw_url.to_string())
    }

    /// Lightweight JS snippet injected into web tabs to block common tracker APIs
    /// (third-party `navigator.sendBeacon` to known tracker hosts, `fetch` tracker domains).
    pub fn build_content_shield_script(&self) -> String {
        if !self.tracker_blocker_enabled {
            return String::new();
        }
        let hosts_json = serde_json::to_string(TRACKER_HOSTS).unwrap_or_else(|_| "[]".to_string());
        format!(
            r#"(function() {{
  if (window.__ducklingShieldInstalled) return;
  window.__ducklingShieldInstalled = true;
  const blocked = new Set({hosts_json});
  function isBlocked(u) {{
    try {{
      const host = new URL(u, location.href).hostname.toLowerCase();
      let cur = host;
      while (cur) {{
        if (blocked.has(cur)) return cur;
        const dot = cur.indexOf('.');
        if (dot === -1) break;
        cur = cur.slice(dot + 1);
      }}
    }} catch (_) {{}}
    return null;
  }}
  function reportBlocked(host) {{
    try {{
      if (window.ipc) {{
        window.ipc.postMessage(JSON.stringify({{ cmd: "tracker_blocked", host }}));
      }}
    }} catch (_) {{}}
  }}
  if (navigator.sendBeacon) {{
    const origBeacon = navigator.sendBeacon.bind(navigator);
    navigator.sendBeacon = function(url, data) {{
      const h = isBlocked(url);
      if (h) {{ reportBlocked(h); return true; }}
      return origBeacon(url, data);
    }};
  }}
  if (window.fetch) {{
    const origFetch = window.fetch.bind(window);
    window.fetch = function(input, init) {{
      const url = typeof input === "string" ? input : (input && input.url) || "";
      const h = isBlocked(url);
      if (h) {{
        reportBlocked(h);
        return Promise.resolve(new Response("{{}}", {{
          status: 200,
          headers: {{ "Content-Type": "application/json" }}
        }}));
      }}
      return origFetch(input, init);
    }};
  }}
}})();"#,
        )
    }

    fn is_local_or_lan(host: &str) -> bool {
        let stripped = host.trim_start_matches('[').trim_end_matches(']');
        if stripped == "localhost"
            || stripped.ends_with(".localhost")
            || stripped.ends_with(".local")
            || stripped.ends_with(".internal")
            || stripped.ends_with(".lan")
        {
            return true;
        }
        if let Ok(ip) = stripped.parse::<IpAddr>() {
            return match ip {
                IpAddr::V4(v4) => {
                    v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
                }
                IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
            };
        }
        false
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_tracker_subdomains_without_false_positives() {
        let pm = PrivacyManager::new(true, true);
        assert_eq!(
            pm.match_tracker("https://stats.g.doubleclick.net/r/collect"),
            Some("doubleclick.net".to_string())
        );
        assert_eq!(pm.match_tracker("https://wiki.archlinux.org/title/Rust"), None);
        assert_eq!(
            pm.extract_redirect_destination(
                "https://www.googleadservices.com/pagead/aclk?sa=L&adurl=https%3A%2F%2Fwww.netflix.com%2Fde%2F"
            ),
            Some("https://www.netflix.com/de/".to_string())
        );
    }

    #[test]
    fn upgrades_public_http_and_exempts_localhost_or_lan() {
        let mut pm = PrivacyManager::new(true, true);
        assert_eq!(
            pm.apply_https_first("http://example.org/docs"),
            HttpsDecision::Upgraded {
                from: "http://example.org/docs".to_string(),
                to: "https://example.org/docs".to_string()
            }
        );
        assert_eq!(
            pm.apply_https_first("http://localhost:3000/app"),
            HttpsDecision::Unchanged("http://localhost:3000/app".to_string())
        );
        assert_eq!(
            pm.apply_https_first("http://192.168.1.10/status"),
            HttpsDecision::Unchanged("http://192.168.1.10/status".to_string())
        );
        pm.allow_http_host("legacy.example");
        assert_eq!(
            pm.apply_https_first("http://legacy.example/page"),
            HttpsDecision::Unchanged("http://legacy.example/page".to_string())
        );
    }
}
