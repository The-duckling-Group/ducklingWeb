use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use url::Url;
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentScriptRule {
    pub matches: Vec<String>,
    #[serde(default)]
    pub exclude_matches: Vec<String>,
    #[serde(default)]
    pub js_contents: Vec<String>,
    #[serde(default)]
    pub css_contents: Vec<String>,
    #[serde(default = "default_run_at")]
    pub run_at: String,
}

fn default_run_at() -> String {
    "document_idle".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source_kind: String, // "firefox_xpi" | "chrome_crx" | "unpacked" | "userscript"
    pub manifest_version: u8,
    pub enabled: bool,
    pub permissions: Vec<String>,
    pub content_scripts: Vec<ContentScriptRule>,
    #[serde(default)]
    pub storage: HashMap<String, Value>,
    #[serde(default)]
    pub locales: HashMap<String, String>,
}

pub struct ExtensionManager {
    base_dir: PathBuf,
    pub extensions: Vec<BrowserExtension>,
}

impl ExtensionManager {
    pub fn load(app_data_dir: &Path) -> Self {
        let base_dir = app_data_dir.join("extensions");
        let _ = fs::create_dir_all(&base_dir);
        let index_path = base_dir.join("extensions.json");
        let extensions: Vec<BrowserExtension> = fs::read_to_string(&index_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        Self {
            base_dir,
            extensions,
        }
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.extensions) {
            let _ = fs::write(self.base_dir.join("extensions.json"), json);
        }
    }

    pub fn toggle(&mut self, id: &str) {
        if let Some(ext) = self.extensions.iter_mut().find(|e| e.id == id) {
            ext.enabled = !ext.enabled;
            self.save();
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.extensions.retain(|e| e.id != id);
        self.save();
    }

    pub fn set_storage_item(&mut self, ext_id: &str, key: String, val: Value) {
        if let Some(ext) = self.extensions.iter_mut().find(|e| e.id == ext_id) {
            ext.storage.insert(key, val);
            self.save();
        }
    }

    pub fn install_from_url(&mut self, raw_url: &str) -> Result<BrowserExtension, String> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return Err("Keine URL angegeben.".into());
        }

        let download_url = if trimmed.contains("addons.mozilla.org/") && !trimmed.ends_with(".xpi") {
            if let Some(slug) = extract_amo_slug(trimmed) {
                format!("https://addons.mozilla.org/firefox/downloads/latest/{slug}/latest.xpi")
            } else {
                trimmed.to_string()
            }
        } else {
            trimmed.to_string()
        };

        let resp = ureq::get(&download_url)
            .set(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:128.0) Gecko/20100101 Firefox/128.0",
            )
            .call()
            .map_err(|e| format!("Download fehlgeschlagen ({download_url}): {e}"))?;

        let final_url = resp.get_url().to_string();
        let mut bytes = Vec::new();
        resp.into_reader()
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Konnte Dateidaten nicht lesen: {e}"))?;

        let inferred_filename = final_url
            .rsplit('/')
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or("addon.xpi");

        self.install_from_bytes(inferred_filename, &bytes)
    }

    pub fn install_from_bytes(&mut self, filename: &str, bytes: &[u8]) -> Result<BrowserExtension, String> {
        let lower = filename.to_ascii_lowercase();
        if lower.ends_with(".user.js") || lower.ends_with(".js") {
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|_| "Userscript ist kein gueltiges UTF-8".to_string())?;
            let ext = parse_userscript(filename, &text)?;
            self.upsert(ext.clone());
            return Ok(ext);
        }

        let (source_kind, zip_slice) = if lower.ends_with(".crx") {
            ("chrome_crx", strip_crx_header(bytes)?)
        } else {
            ("firefox_xpi", bytes)
        };

        let mut archive = ZipArchive::new(Cursor::new(zip_slice))
            .map_err(|e| format!("Archiv konnte nicht gelesen werden: {e}"))?;

        let manifest_raw = read_zip_text(&mut archive, "manifest.json")
            .ok_or_else(|| "Keine manifest.json im Erweiterungspaket gefunden.".to_string())?;

        let ext = build_extension_from_manifest(
            filename,
            source_kind,
            &manifest_raw,
            |rel_path| read_zip_text(&mut archive, rel_path),
        )?;

        self.upsert(ext.clone());
        Ok(ext)
    }

    pub fn install_from_directory(&mut self, raw_path: &Path) -> Result<BrowserExtension, String> {
        let cleaned_str = raw_path
            .to_string_lossy()
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_string();
        let candidate = PathBuf::from(&cleaned_str);
        let dir_path = if candidate.is_file() {
            candidate
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or(candidate)
        } else {
            candidate
        };

        if !dir_path.is_dir() {
            return Err("Pfad ist kein gueltiges Verzeichnis.".into());
        }
        let manifest_path = dir_path.join("manifest.json");
        let manifest_raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("manifest.json nicht lesbar: {e}"))?;

        let dir_name = dir_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("extension");

        let ext = build_extension_from_manifest(
            dir_name,
            "unpacked",
            &manifest_raw,
            |rel_path| {
                let cleaned = rel_path
                    .replace('\\', "/")
                    .trim_start_matches('/')
                    .trim_start_matches("./")
                    .to_string();
                fs::read_to_string(dir_path.join(cleaned))
                    .ok()
                    .map(|s| s.trim_start_matches('\u{feff}').to_string())
            },
        )?;

        self.upsert(ext.clone());
        Ok(ext)
    }

    pub fn save_custom_extension(
        &mut self,
        existing_id: Option<&str>,
        name: &str,
        version: &str,
        description: &str,
        matches: Vec<String>,
        run_at: &str,
        js_code: &str,
        css_code: &str,
    ) -> Result<BrowserExtension, String> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err("Bitte gib einen Namen fuer die eigene Erweiterung an.".into());
        }
        if js_code.trim().is_empty() && css_code.trim().is_empty() {
            return Err("Bitte gib mindestens JavaScript- oder CSS-Code an.".into());
        }
        let clean_matches: Vec<String> = matches
            .into_iter()
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .collect();
        let final_matches = if clean_matches.is_empty() {
            vec!["<all_urls>".to_string()]
        } else {
            clean_matches
        };

        let id = existing_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| slugify(&format!("custom-{clean_name}")));

        let existing_storage = self
            .extensions
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.storage.clone())
            .unwrap_or_default();

        let ext = BrowserExtension {
            id: id.clone(),
            name: clean_name.to_string(),
            version: if version.trim().is_empty() {
                "1.0.0".into()
            } else {
                version.trim().to_string()
            },
            description: description.trim().to_string(),
            source_kind: "custom".into(),
            manifest_version: 3,
            enabled: true,
            permissions: vec!["content_scripts".into(), "storage".into(), "tabs".into()],
            content_scripts: vec![ContentScriptRule {
                matches: final_matches,
                exclude_matches: Vec::new(),
                js_contents: if js_code.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![js_code.to_string()]
                },
                css_contents: if css_code.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![css_code.to_string()]
                },
                run_at: if run_at.trim().is_empty() {
                    "document_idle".into()
                } else {
                    run_at.trim().to_string()
                },
            }],
            storage: existing_storage,
            locales: HashMap::new(),
        };

        if let Some(pos) = self.extensions.iter().position(|e| e.id == id || e.name == ext.name) {
            self.extensions[pos] = ext.clone();
            self.save();
        } else {
            self.upsert(ext.clone());
        }
        Ok(ext)
    }

    fn upsert(&mut self, ext: BrowserExtension) {
        if let Some(pos) = self.extensions.iter().position(|e| e.name == ext.name) {
            self.extensions[pos] = ext;
        } else {
            self.extensions.insert(0, ext);
        }
        self.save();
    }

    /// Generates JS+CSS injection script for all enabled extensions whose `content_scripts` match `url`.
    pub fn build_script_for_url(&self, url: &str) -> String {
        self.build_script_for_url_filter(url, |_| true)
    }

    pub fn build_script_for_url_stage(&self, url: &str, stage: &str) -> String {
        self.build_script_for_url_filter(url, |run_at| run_at == stage)
    }

    pub fn build_script_for_url_filter<F>(&self, url: &str, mut rule_filter: F) -> String
    where
        F: FnMut(&str) -> bool,
    {
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return String::new();
        }
        let mut out = String::new();
        for ext in &self.extensions {
            if !ext.enabled {
                continue;
            }
            let matching_rules: Vec<&ContentScriptRule> = ext
                .content_scripts
                .iter()
                .filter(|rule| {
                    rule_filter(&rule.run_at)
                        && rule.matches.iter().any(|p| matches_url_pattern(p, url))
                        && !rule
                            .exclude_matches
                            .iter()
                            .any(|ex| matches_url_pattern(ex, url))
                })
                .collect();

            if matching_rules.is_empty() {
                continue;
            }

            let storage_json =
                serde_json::to_string(&ext.storage).unwrap_or_else(|_| "{}".to_string());
            let locales_json =
                serde_json::to_string(&ext.locales).unwrap_or_else(|_| "{}".to_string());
            let ext_id_json = serde_json::to_string(&ext.id).unwrap_or_else(|_| "\"ext\"".into());
            let ext_name_json =
                serde_json::to_string(&ext.name).unwrap_or_else(|_| "\"Ext\"".into());
            let ext_ver_json =
                serde_json::to_string(&ext.version).unwrap_or_else(|_| "\"1.0\"".into());

            out.push_str(&format!(
                r##"(function() {{
  const __extId = {ext_id_json};
  const __extName = {ext_name_json};
  const __extVer = {ext_ver_json};
  const __extStore = {storage_json};
  const __extLocales = {locales_json};

  const __storageLocal = {{
    get(keys, cb) {{
      let res = {{}};
      if (!keys) {{
        res = {{ ...__extStore }};
      }} else if (typeof keys === "string") {{
        if (keys in __extStore) res[keys] = __extStore[keys];
      }} else if (Array.isArray(keys)) {{
        keys.forEach(k => {{ if (k in __extStore) res[k] = __extStore[k]; }});
      }} else if (typeof keys === "object") {{
        Object.keys(keys).forEach(k => {{
          res[k] = (k in __extStore) ? __extStore[k] : keys[k];
        }});
      }}
      if (typeof cb === "function") cb(res);
      return Promise.resolve(res);
    }},
    set(items, cb) {{
      Object.entries(items || {{}}).forEach(([k, v]) => {{
        __extStore[k] = v;
        try {{
          if (window.ipc) {{
            window.ipc.postMessage(JSON.stringify({{
              cmd: "ext_storage_set", ext_id: __extId, key: k, value: v
            }}));
          }}
        }} catch (_) {{}}
      }});
      if (typeof cb === "function") cb();
      return Promise.resolve();
    }},
    remove(keys, cb) {{
      const arr = Array.isArray(keys) ? keys : [keys];
      arr.forEach(k => delete __extStore[k]);
      if (typeof cb === "function") cb();
      return Promise.resolve();
    }},
    clear(cb) {{
      Object.keys(__extStore).forEach(k => delete __extStore[k]);
      if (typeof cb === "function") cb();
      return Promise.resolve();
    }},
    getBytesInUse(keys, cb) {{
      const size = JSON.stringify(__extStore).length;
      if (typeof cb === "function") cb(size);
      return Promise.resolve(size);
    }}
  }};

  const __storageListeners = new Set();
  const __onChanged = {{
    addListener(fn) {{ __storageListeners.add(fn); }},
    removeListener(fn) {{ __storageListeners.delete(fn); }},
    hasListener(fn) {{ return __storageListeners.has(fn); }}
  }};

  const __runtimeListeners = new Set();
  const __onMessage = {{
    addListener(fn) {{ __runtimeListeners.add(fn); }},
    removeListener(fn) {{ __runtimeListeners.delete(fn); }},
    hasListener(fn) {{ return __runtimeListeners.has(fn); }}
  }};

  const __connectListeners = new Set();
  const __onConnect = {{
    addListener(fn) {{ __connectListeners.add(fn); }},
    removeListener(fn) {{ __connectListeners.delete(fn); }},
    hasListener(fn) {{ return __connectListeners.has(fn); }}
  }};

  const __api = {{
    runtime: {{
      id: __extId,
      lastError: null,
      getManifest: () => ({{ name: __extName, version: __extVer, manifest_version: 2 }}),
      getURL: (p) => (p && typeof p === "string" && !p.startsWith("http") ? `moz-extension://${{__extId}}/${{p.replace(/^\//, "")}}` : (p || "")),
      sendMessage(msg, optOrCb, maybeCb) {{
        const cb = typeof optOrCb === "function" ? optOrCb : maybeCb;
        try {{
          if (window.ipc) {{
            window.ipc.postMessage(JSON.stringify({{
              cmd: "ext_runtime_send_message", ext_id: __extId, message: msg
            }}));
          }}
        }} catch (_) {{}}
        let responded = false;
        let responseVal = undefined;
        __runtimeListeners.forEach(listener => {{
          try {{
            listener(msg, {{ id: __extId, tab: {{ id: 1, url: location.href }} }}, (res) => {{
              responded = true;
              responseVal = res;
              if (typeof cb === "function") cb(res);
            }});
          }} catch (_) {{}}
        }});
        if (msg && (msg.type === "cs-bg-document-connect" || msg.type === "cs-bg-document-resume")) {{
          setTimeout(() => {{
            const drMsg = {{
              type: "bg-cs-add-dynamic-theme",
              data: {{
                theme: {{
                  mode: 1,
                  brightness: 100,
                  contrast: 100,
                  grayscale: 0,
                  sepia: 0,
                  useFont: false,
                  fontFamily: "",
                  textStroke: 0,
                  engine: "dynamicTheme",
                  stylesheet: "",
                  darkSchemeBackgroundColor: "#181a1b",
                  darkSchemeTextColor: "#e8e6e3",
                  lightSchemeBackgroundColor: "#dcdad7",
                  lightSchemeTextColor: "#181a1b",
                  scrollbarColor: "auto",
                  selectionColor: "auto",
                  styleSystemControls: true,
                  lightColorScheme: "Default",
                  darkColorScheme: "Default",
                  immediateModify: true
                }},
                fixes: null,
                isIFrame: window !== window.top,
                detectDarkTheme: false,
                detectorHints: null
              }}
            }};
            __runtimeListeners.forEach(fn => {{ try {{ fn(drMsg, {{ id: __extId }}, () => {{}}); }} catch (_) {{}} }});
          }}, 12);
        }}
        if (typeof cb === "function" && !responded) cb(undefined);
        return Promise.resolve(responseVal);
      }},
      onMessage: __onMessage,
      onConnect: __onConnect,
      connect: () => ({{
        name: "",
        postMessage: () => {{}},
        disconnect: () => {{}},
        onMessage: {{ addListener: () => {{}}, removeListener: () => {{}} }},
        onDisconnect: {{ addListener: () => {{}}, removeListener: () => {{}} }}
      }})
    }},
    i18n: {{
      getMessage(msgKey, subs) {{
        if (!msgKey) return "";
        let val = __extLocales[msgKey] || __extLocales[msgKey.toLowerCase()] || msgKey;
        if (subs) {{
          const list = Array.isArray(subs) ? subs : [subs];
          list.forEach((s, idx) => {{
            val = val.replace(new RegExp(`\\$${{idx + 1}}|\\$${{idx + 1}}\\$`, "g"), String(s));
          }});
        }}
        return val;
      }},
      getUILanguage: () => "de",
      getAcceptLanguages: (cb) => {{
        const langs = ["de", "de-DE", "en", "en-US"];
        if (typeof cb === "function") cb(langs);
        return Promise.resolve(langs);
      }}
    }},
    storage: {{
      local: __storageLocal,
      sync: __storageLocal,
      managed: __storageLocal,
      onChanged: __onChanged
    }},
    extension: {{
      getURL: (p) => (p && typeof p === "string" && !p.startsWith("http") ? `moz-extension://${{__extId}}/${{p.replace(/^\//, "")}}` : (p || "")),
      inIncognitoContext: false,
      isAllowedIncognitoAccess: (cb) => {{ if (typeof cb === "function") cb(true); return Promise.resolve(true); }},
      isAllowedFileSchemeAccess: (cb) => {{ if (typeof cb === "function") cb(true); return Promise.resolve(true); }}
    }},
    tabs: {{
      query: (q, cb) => {{
        const res = [{{ id: 1, url: location.href, active: true }}];
        if (typeof cb === "function") cb(res);
        return Promise.resolve(res);
      }},
      sendMessage: (id, msg, cb) => {{
        if (typeof cb === "function") cb();
        return Promise.resolve();
      }},
      create: (props, cb) => {{
        if (props && props.url) {{
          try {{
            window.ipc && window.ipc.postMessage(JSON.stringify({{ cmd: "open_in_new_tab", url: props.url }}));
          }} catch (_) {{}}
        }}
        if (typeof cb === "function") cb({{}});
        return Promise.resolve({{}});
      }}
    }},
    webNavigation: {{
      onCommitted: {{ addListener: () => {{}}, removeListener: () => {{}} }},
      onCompleted: {{ addListener: () => {{}}, removeListener: () => {{}} }}
    }},
    alarms: {{
      create: () => {{}},
      clear: () => {{}},
      onAlarm: {{ addListener: () => {{}}, removeListener: () => {{}} }}
    }},
    contextMenus: {{
      create: () => {{}},
      update: () => {{}},
      remove: () => {{}},
      removeAll: () => {{}}
    }}
  }};

  try {{
    if (!window.browser) window.browser = __api;
    if (!window.chrome) window.chrome = __api;
    if (typeof self !== "undefined") {{
      if (!self.browser) self.browser = __api;
      if (!self.chrome) self.chrome = __api;
    }}
    if (typeof globalThis !== "undefined") {{
      if (!globalThis.browser) globalThis.browser = __api;
      if (!globalThis.chrome) globalThis.chrome = __api;
    }}
  }} catch (_) {{}}

  window.GM_getValue = (k, defVal) => (k in __extStore ? __extStore[k] : defVal);
  window.GM_setValue = (k, v) => __storageLocal.set({{ [k]: v }});
  window.GM_deleteValue = (k) => __storageLocal.remove(k);
  window.GM_listValues = () => Object.keys(__extStore);
  window.GM_addStyle = (css) => {{
    try {{
      const st = document.createElement("style");
      st.textContent = css;
      (document.head || document.documentElement).appendChild(st);
      return st;
    }} catch (_) {{ return null; }}
  }};
  if (!window.__ducklingExtRan) window.__ducklingExtRan = {{}};
"##
            ));

            for (rule_idx, rule) in matching_rules.into_iter().enumerate() {
                let guard_key_json = serde_json::to_string(&format!("{}:{}:{}", ext.id, rule.run_at, rule_idx))
                    .unwrap_or_else(|_| "\"ext_rule\"".into());
                out.push_str(&format!(
                    "  if (!window.__ducklingExtRan[{guard_key_json}]) {{\n    window.__ducklingExtRan[{guard_key_json}] = true;\n"
                ));
                for css in &rule.css_contents {
                    let css_json = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".into());
                    out.push_str(&format!(
                        r#"    try {{
      const __st = document.createElement("style");
      __st.setAttribute("data-duckling-ext", __extId);
      __st.textContent = {css_json};
      (document.head || document.documentElement).appendChild(__st);
    }} catch (_) {{}}
"#
                    ));
                }
                if !rule.js_contents.is_empty() {
                    out.push_str("    try {\n");
                    for js in &rule.js_contents {
                        out.push_str(js);
                        out.push_str(";\n");
                    }
                    out.push_str("\n    } catch (e) { console.warn('[Duckling Ext ' + __extId + ' error]', e); }\n");
                }
                out.push_str("  }\n");
            }
            out.push_str("})();\n");
        }
        out
    }
}

pub fn extract_amo_slug(url: &str) -> Option<String> {
    let after_addon = url.split("/addon/").nth(1)?;
    let slug = after_addon.split(&['/', '?', '#'][..]).next()?.trim();
    if slug.is_empty() {
        None
    } else {
        Some(slug.to_string())
    }
}

fn load_locales_for_manifest<F>(val: &Value, mut read_asset: F) -> HashMap<String, String>
where
    F: FnMut(&str) -> Option<String>,
{
    let mut locales = HashMap::new();
    let def_locale = val
        .get("default_locale")
        .and_then(|v| v.as_str())
        .unwrap_or("en");

    let candidates = [
        format!("_locales/{def_locale}/messages.json"),
        "_locales/en/messages.json".to_string(),
        "_locales/en_US/messages.json".to_string(),
        "_locales/de/messages.json".to_string(),
    ];

    for path in candidates {
        if let Some(content) = read_asset(&path) {
            let clean = content.trim_start_matches('\u{feff}');
            if let Ok(json) = serde_json::from_str::<Value>(clean) {
                if let Some(obj) = json.as_object() {
                    for (k, v) in obj {
                        if let Some(msg) = v.get("message").and_then(|m| m.as_str()) {
                            locales.insert(k.clone(), msg.to_string());
                            locales.insert(k.to_lowercase(), msg.to_string());
                        }
                    }
                    if !locales.is_empty() {
                        break;
                    }
                }
            }
        }
    }
    locales
}

fn resolve_msg(text: &str, locales: &HashMap<String, String>) -> String {
    if text.starts_with("__MSG_") && text.ends_with("__") && text.len() > 8 {
        let key = &text[6..text.len() - 2];
        if let Some(msg) = locales.get(key).or_else(|| locales.get(&key.to_lowercase())) {
            return msg.clone();
        }
    }
    text.to_string()
}

fn build_extension_from_manifest<F>(
    fallback_name: &str,
    source_kind: &str,
    manifest_raw: &str,
    mut read_asset: F,
) -> Result<BrowserExtension, String>
where
    F: FnMut(&str) -> Option<String>,
{
    let clean_manifest = manifest_raw.trim_start_matches('\u{feff}');
    let val: Value = serde_json::from_str(clean_manifest)
        .map_err(|e| format!("Ungueltige manifest.json: {e}"))?;

    let locales = load_locales_for_manifest(&val, &mut read_asset);

    let raw_name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(fallback_name);
    let name = {
        let res = resolve_msg(raw_name, &locales);
        if res.is_empty() || res.starts_with("__MSG_") {
            fallback_name.to_string()
        } else {
            res
        }
    };

    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("1.0")
        .to_string();

    let raw_desc = val
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let description = resolve_msg(raw_desc, &locales);

    let manifest_version = val
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(2) as u8;

    let permissions: Vec<String> = val
        .get("permissions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();

    let mut content_scripts = Vec::new();
    if let Some(arr) = val.get("content_scripts").and_then(|v| v.as_array()) {
        for item in arr {
            let mut matches: Vec<String> = item
                .get("matches")
                .and_then(|v| v.as_array())
                .map(|m| m.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
                .unwrap_or_default();
            if matches.is_empty() {
                matches.push("<all_urls>".to_string());
            }
            let exclude_matches: Vec<String> = item
                .get("exclude_matches")
                .and_then(|v| v.as_array())
                .map(|m| m.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
                .unwrap_or_default();
            let run_at = item
                .get("run_at")
                .and_then(|v| v.as_str())
                .unwrap_or("document_idle")
                .to_string();

            let mut js_contents = Vec::new();
            if let Some(js_files) = item.get("js").and_then(|v| v.as_array()) {
                for f in js_files {
                    if let Some(path) = f.as_str() {
                        if let Some(code) = read_asset(path) {
                            js_contents.push(code);
                        }
                    }
                }
            }

            let mut css_contents = Vec::new();
            if let Some(css_files) = item.get("css").and_then(|v| v.as_array()) {
                for f in css_files {
                    if let Some(path) = f.as_str() {
                        if let Some(css) = read_asset(path) {
                            css_contents.push(css);
                        }
                    }
                }
            }

            if !js_contents.is_empty() || !css_contents.is_empty() {
                content_scripts.push(ContentScriptRule {
                    matches,
                    exclude_matches,
                    js_contents,
                    css_contents,
                    run_at,
                });
            }
        }
    }

    // Fallback for custom extensions that only specify background.scripts without content_scripts
    if content_scripts.is_empty() {
        if let Some(bg_scripts) = val
            .get("background")
            .and_then(|b| b.get("scripts"))
            .and_then(|s| s.as_array())
        {
            let mut js_contents = Vec::new();
            for f in bg_scripts {
                if let Some(path) = f.as_str() {
                    if let Some(code) = read_asset(path) {
                        js_contents.push(code);
                    }
                }
            }
            if !js_contents.is_empty() {
                content_scripts.push(ContentScriptRule {
                    matches: vec!["<all_urls>".to_string()],
                    exclude_matches: Vec::new(),
                    js_contents,
                    css_contents: Vec::new(),
                    run_at: "document_idle".to_string(),
                });
            }
        }
    }

    let gecko_id = val
        .get("browser_specific_settings")
        .and_then(|b| b.get("gecko"))
        .and_then(|g| g.get("id"))
        .and_then(|i| i.as_str())
        .or_else(|| {
            val.get("applications")
                .and_then(|a| a.get("gecko"))
                .and_then(|g| g.get("id"))
                .and_then(|i| i.as_str())
        });

    let id = gecko_id
        .map(slugify)
        .unwrap_or_else(|| slugify(&format!("{source_kind}-{name}")));

    Ok(BrowserExtension {
        id,
        name,
        version,
        description,
        source_kind: source_kind.to_string(),
        manifest_version,
        enabled: true,
        permissions,
        content_scripts,
        storage: HashMap::new(),
        locales,
    })
}

fn parse_userscript(filename: &str, code: &str) -> Result<BrowserExtension, String> {
    let mut name = filename.trim_end_matches(".user.js").trim_end_matches(".js").to_string();
    let mut version = "1.0".to_string();
    let mut description = String::new();
    let mut matches = Vec::new();
    let mut run_at = "document_idle".to_string();

    for line in code.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("// @name") {
            let v = trimmed.trim_start_matches("// @name").trim();
            if !v.is_empty() {
                name = v.to_string();
            }
        } else if trimmed.starts_with("// @version") {
            let v = trimmed.trim_start_matches("// @version").trim();
            if !v.is_empty() {
                version = v.to_string();
            }
        } else if trimmed.starts_with("// @description") {
            description = trimmed.trim_start_matches("// @description").trim().to_string();
        } else if trimmed.starts_with("// @match") || trimmed.starts_with("// @include") {
            let pat = trimmed
                .trim_start_matches("// @match")
                .trim_start_matches("// @include")
                .trim();
            if !pat.is_empty() {
                matches.push(pat.to_string());
            }
        } else if trimmed.starts_with("// @run-at") {
            let r = trimmed.trim_start_matches("// @run-at").trim().replace('-', "_");
            if !r.is_empty() {
                run_at = r;
            }
        }
        if trimmed == "// ==/UserScript==" {
            break;
        }
    }

    if matches.is_empty() {
        matches.push("<all_urls>".to_string());
    }

    let id = slugify(&format!("userscript-{name}"));
    Ok(BrowserExtension {
        id,
        name,
        version,
        description,
        source_kind: "userscript".into(),
        manifest_version: 3,
        enabled: true,
        permissions: vec!["content_scripts".into(), "storage".into()],
        content_scripts: vec![ContentScriptRule {
            matches,
            exclude_matches: Vec::new(),
            js_contents: vec![code.to_string()],
            css_contents: Vec::new(),
            run_at,
        }],
        storage: HashMap::new(),
        locales: HashMap::new(),
    })
}

/// Strips Google Chrome CRX2 / CRX3 binary header leaving the embedded ZIP payload.
pub fn strip_crx_header(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.len() < 16 || &bytes[..4] != b"Cr24" {
        // Fallback: maybe user renamed a plain zip to .crx
        if bytes.starts_with(b"PK\x03\x04") {
            return Ok(bytes);
        }
        return Err("Ungueltige CRX-Signatur (erwartet Cr24).".into());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let offset = match version {
        2 => {
            let pubkey_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            let sig_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
            16usize.saturating_add(pubkey_len).saturating_add(sig_len)
        }
        3 => {
            let header_size = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            12usize.saturating_add(header_size)
        }
        other => return Err(format!("Nicht unterstuetzte CRX-Version {other}.")),
    };
    bytes
        .get(offset..)
        .ok_or_else(|| "CRX-Header groesser als Dateilaenge.".into())
}

fn read_zip_text(archive: &mut ZipArchive<Cursor<&[u8]>>, target_path: &str) -> Option<String> {
    let normalized = target_path
        .replace('\\', "/")
        .trim_start_matches('/')
        .trim_start_matches("./")
        .to_string();
    let idx_match = (0..archive.len()).find(|&i| {
        archive
            .by_index(i)
            .map(|f| {
                let name = f.name().replace('\\', "/");
                name.eq_ignore_ascii_case(&normalized)
                    || name.ends_with(&format!("/{normalized}"))
            })
            .unwrap_or(false)
    })?;
    let mut file = archive.by_index(idx_match).ok()?;
    let mut s = String::new();
    file.read_to_string(&mut s).ok()?;
    Some(s.trim_start_matches('\u{feff}').to_string())
}

pub fn matches_url_pattern(pattern: &str, url: &str) -> bool {
    if pattern == "<all_urls>" || pattern == "*" {
        return url.starts_with("http://") || url.starts_with("https://");
    }
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    let Some((pat_scheme, rest)) = pattern.split_once("://") else {
        return glob_match(pattern, url);
    };

    if pat_scheme != "*" && pat_scheme != parsed.scheme() {
        return false;
    }

    let (pat_host, pat_path) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{p}")),
        None => (rest, "/*".to_string()),
    };

    let host = parsed.host_str().unwrap_or("");
    let host_ok = if pat_host == "*" {
        true
    } else if let Some(domain) = pat_host.strip_prefix("*.") {
        host == domain || host.ends_with(&format!(".{domain}"))
    } else {
        host.eq_ignore_ascii_case(pat_host)
    };

    if !host_ok {
        return false;
    }

    let path_and_q = match parsed.query() {
        Some(q) => format!("{}?{}", parsed.path(), q),
        None => parsed.path().to_string(),
    };
    glob_match(&pat_path, &path_and_q)
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            if !text.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if i == parts.len() - 1 {
            return text[pos..].ends_with(part);
        } else if let Some(found) = text[pos..].find(part) {
            pos += found + part.len();
        } else {
            return false;
        }
    }
    true
}

fn slugify(s: &str) -> String {
    let out: String = s
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    out.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn matches_webextension_patterns() {
        assert!(matches_url_pattern("<all_urls>", "https://github.com/rust-lang/rust"));
        assert!(matches_url_pattern("*://*.github.com/*", "https://gist.github.com/user"));
        assert!(!matches_url_pattern("https://example.org/*", "https://other.org/home"));
    }

    #[test]
    fn parses_crx3_and_xpi_archives() {
        let mut zip_buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut zip_buf));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("manifest.json", opts).unwrap();
            zw.write_all(
                br#"{
                  "manifest_version": 3,
                  "name": "Dark Reader Test",
                  "version": "1.2.0",
                  "content_scripts": [{
                    "matches": ["https://*.example.com/*"],
                    "js": ["content.js"]
                  }]
                }"#,
            )
            .unwrap();
            zw.start_file("content.js", opts).unwrap();
            zw.write_all(b"document.documentElement.dataset.test='1';")
                .unwrap();
            zw.finish().unwrap();
        }

        // Simulate Chrome CRX3 header
        let mut crx = Vec::from(&b"Cr24"[..]);
        crx.extend_from_slice(&3u32.to_le_bytes());
        crx.extend_from_slice(&4u32.to_le_bytes());
        crx.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
        crx.extend_from_slice(&zip_buf);

        let stripped = strip_crx_header(&crx).unwrap();
        assert!(stripped.starts_with(b"PK\x03\x04"));

        let tmp = std::env::temp_dir().join("duckling_ext_test");
        let mut mgr = ExtensionManager::load(&tmp);
        let ext = mgr.install_from_bytes("dark_test.crx", &crx).unwrap();
        assert_eq!(ext.name, "Dark Reader Test");
        assert_eq!(ext.source_kind, "chrome_crx");

        let bundle = mgr.build_script_for_url("https://sub.example.com/hello");
        assert!(bundle.contains("Dark Reader Test"));
        assert!(bundle.contains("dataset.test"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_real_firefox_darkreader_and_ublock() {
        assert_eq!(
            extract_amo_slug("https://addons.mozilla.org/de/firefox/addon/darkreader/"),
            Some("darkreader".to_string())
        );
        assert_eq!(
            extract_amo_slug("https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/?utm=source"),
            Some("ublock-origin".to_string())
        );

        let mut zip_buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut zip_buf));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("manifest.json", opts).unwrap();
            zw.write_all(
                br#"{
                  "manifest_version": 2,
                  "name": "__MSG_extension_name__",
                  "description": "__MSG_extension_desc__",
                  "default_locale": "en",
                  "browser_specific_settings": {
                    "gecko": { "id": "test-addon@duckling.org" }
                  },
                  "content_scripts": [{
                    "matches": ["*://*.mozilla.org/*"],
                    "js": ["/lib/util.js", "/content.js"]
                  }]
                }"#,
            )
            .unwrap();
            zw.start_file("_locales/en/messages.json", opts).unwrap();
            zw.write_all(
                br#"{
                  "extension_name": { "message": "Firefox Extension Real" },
                  "extension_desc": { "message": "Echte Firefox-Erweiterung fuer Duckling" }
                }"#,
            )
            .unwrap();
            zw.start_file("lib/util.js", opts).unwrap();
            zw.write_all(b"const Helper = { val: 42 };").unwrap();
            zw.start_file("content.js", opts).unwrap();
            zw.write_all(b"window.__testHelper = Helper.val;").unwrap();
            zw.finish().unwrap();
        }

        let tmp = std::env::temp_dir().join("duckling_ff_test");
        let mut mgr = ExtensionManager::load(&tmp);
        let ext = mgr.install_from_bytes("ff_ext.xpi", &zip_buf).unwrap();

        assert_eq!(ext.id, "test-addon-duckling-org");
        assert_eq!(ext.name, "Firefox Extension Real");
        assert_eq!(ext.description, "Echte Firefox-Erweiterung fuer Duckling");

        let bundle = mgr.build_script_for_url("https://www.mozilla.org/de/");
        assert!(bundle.contains("self.browser"));
        assert!(bundle.contains("window.browser"));
        assert!(bundle.contains("Firefox Extension Real"));
        assert!(bundle.contains("window.__testHelper = Helper.val;"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
