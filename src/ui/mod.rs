use crate::engine::protocol_response;
use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;
use wry::http::Response;

const THEMES_CSS: &str = include_str!("themes.css");
const THEME_RUNTIME_JS: &str = include_str!("theme_runtime.js");
const CHROME_HTML_TMPL: &str = include_str!("chrome.html");
const NEWTAB_HTML_TMPL: &str = include_str!("newtab.html");
const SETTINGS_HTML_TMPL: &str = include_str!("settings.html");
const DOWNLOADS_HTML_TMPL: &str = include_str!("downloads.html");
const LIBRARY_HTML_TMPL: &str = include_str!("library.html");
const EXTENSIONS_HTML_TMPL: &str = include_str!("extensions.html");
const SIDEMENU_HTML_TMPL: &str = include_str!("sidemenu.html");
const AIHEADER_HTML_TMPL: &str = include_str!("aiheader.html");
const AI_HTML_TMPL: &str = include_str!("ai.html");

const DUCK_LOGO_PNG: &[u8] = include_bytes!("../../assets/Duck.png");
const DUCK_POND_PNG: &[u8] = include_bytes!("../../assets/Duck_20260627114158.png");

fn inject_assets(template: &str) -> Cow<'static, [u8]> {
    let with_css = template.replace("/*__THEMES_CSS__*/", THEMES_CSS);
    let with_js = with_css.replace("/*__THEME_JS__*/", THEME_RUNTIME_JS);
    Cow::Owned(with_js.into_bytes())
}

#[cfg(test)]
pub fn resolve_duckling_protocol(uri: &str) -> Response<Cow<'static, [u8]>> {
    resolve_duckling_protocol_with_bg(uri, None)
}

pub fn resolve_duckling_protocol_with_bg(
    uri: &str,
    custom_bg: Option<&(PathBuf, String)>,
) -> Response<Cow<'static, [u8]>> {
    let without_query = uri.split(['?', '#']).next().unwrap_or(uri);
    let route = without_query
        .trim_start_matches("http://duckling.app")
        .trim_start_matches("https://duckling.app")
        .trim_start_matches("duckling://app")
        .trim_start_matches("duckling://")
        .trim_matches('/');

    match route {
        "chrome" => protocol_response(200, "text/html; charset=utf-8", inject_assets(CHROME_HTML_TMPL)),
        "" | "newtab" => {
            protocol_response(200, "text/html; charset=utf-8", inject_assets(NEWTAB_HTML_TMPL))
        }
        "settings" => {
            protocol_response(200, "text/html; charset=utf-8", inject_assets(SETTINGS_HTML_TMPL))
        }
        "downloads" => protocol_response(
            200,
            "text/html; charset=utf-8",
            inject_assets(DOWNLOADS_HTML_TMPL),
        ),
        "history" | "bookmarks" => {
            protocol_response(200, "text/html; charset=utf-8", inject_assets(LIBRARY_HTML_TMPL))
        }
        "extensions" => {
            protocol_response(200, "text/html; charset=utf-8", inject_assets(EXTENSIONS_HTML_TMPL))
        }
        "sidemenu" => {
            protocol_response(200, "text/html; charset=utf-8", inject_assets(SIDEMENU_HTML_TMPL))
        }
        "aiheader" => {
            protocol_response(200, "text/html; charset=utf-8", inject_assets(AIHEADER_HTML_TMPL))
        }
        "ai" => protocol_response(200, "text/html; charset=utf-8", inject_assets(AI_HTML_TMPL)),
        "custom-bg" => {
            if let Some((path, mime)) = custom_bg {
                if let Ok(bytes) = fs::read(path) {
                    let mime_static = match mime.as_str() {
                        "image/jpeg" | "image/jpg" => "image/jpeg",
                        "image/webp" => "image/webp",
                        "image/gif" => "image/gif",
                        "image/svg+xml" => "image/svg+xml",
                        _ => "image/png",
                    };
                    return protocol_response(200, mime_static, Cow::Owned(bytes));
                }
            }
            protocol_response(404, "text/plain; charset=utf-8", Cow::Borrowed(b"No custom background"))
        }
        "assets/Duck.png" | "Duck.png" => {
            protocol_response(200, "image/png", Cow::Borrowed(DUCK_LOGO_PNG))
        }
        "assets/Duck_pond.png" | "Duck_pond.png" => {
            protocol_response(200, "image/png", Cow::Borrowed(DUCK_POND_PNG))
        }
        _ => protocol_response(404, "text/plain; charset=utf-8", Cow::Borrowed(b"Not Found")),
    }
}

/// Normalizes internal URLs from OS-specific custom protocol origins back to canonical `duckling://<page>`.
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
        return format!("duckling://{route}");
    }
    raw.to_string()
}

/// Translates canonical `duckling://<page>` into a loadable URL for `WebView::with_url` at tab creation.
pub fn initial_engine_url(canonical_or_web: &str) -> String {
    if let Some(rest) = canonical_or_web.strip_prefix("duckling://") {
        let route = rest.trim_start_matches("app/").trim_matches('/');
        let route = if route.is_empty() { "newtab" } else { route };
        return format!("duckling://app/{route}");
    }
    canonical_or_web.to_string()
}

/// Translates canonical `duckling://<page>` into a URL accepted by `WebView::load_url`.
pub fn loadable_engine_url(canonical_or_web: &str) -> String {
    if let Some(rest) = canonical_or_web.strip_prefix("duckling://") {
        let route = rest.trim_start_matches("app/").trim_matches('/');
        let route = if route.is_empty() { "newtab" } else { route };
        #[cfg(target_os = "windows")]
        {
            return format!("http://duckling.app/{route}");
        }
        #[cfg(not(target_os = "windows"))]
        {
            return format!("duckling://app/{route}");
        }
    }
    canonical_or_web.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_internal_duckling_routes() {
        assert_eq!(canonical_url("http://duckling.app/settings"), "duckling://settings");
        assert_eq!(canonical_url("duckling://app/newtab"), "duckling://newtab");
        assert_eq!(initial_engine_url("duckling://downloads"), "duckling://app/downloads");
        let resp = resolve_duckling_protocol("http://duckling.app/assets/Duck.png");
        assert_eq!(resp.status().as_u16(), 200);
        assert!(!resp.body().is_empty());
        assert_eq!(resolve_duckling_protocol("http://duckling.app/extensions").status().as_u16(), 200);
        assert_eq!(resolve_duckling_protocol("http://duckling.app/sidemenu").status().as_u16(), 200);
        assert_eq!(resolve_duckling_protocol("http://duckling.app/ai").status().as_u16(), 200);
    }
}
