use crate::engine::WebEngine;
use crate::store::{favicon_url_for, unix_now};
use crate::ui;
use serde::Serialize;
use wry::{Rect, WebView};

pub struct BrowserTab {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub favicon: String,
    pub is_loading: bool,
    pub is_sleeping: bool,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_incognito: bool,
    pub https_upgraded: bool,
    pub blocked_hosts: Vec<String>,
    pub blocked_count: u64,
    pub group_id: Option<u64>,
    pub zoom: f64,
    pub last_active_at: u64,
    pub webview: Option<WebView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TabGroup {
    pub id: u64,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
}

#[derive(Debug, Clone)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub is_pinned: bool,
    pub is_incognito: bool,
    pub group_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TabSnapshot {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub favicon: String,
    pub is_loading: bool,
    pub is_sleeping: bool,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_incognito: bool,
    pub https_upgraded: bool,
    pub blocked_count: u64,
    pub blocked_hosts: Vec<String>,
    pub group_id: Option<u64>,
    pub zoom: f64,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TabStripState {
    pub tabs: Vec<TabSnapshot>,
    pub groups: Vec<TabGroup>,
    pub active_tab_id: u64,
    pub can_reopen_closed: bool,
}

pub struct TabManager {
    pub tabs: Vec<BrowserTab>,
    pub groups: Vec<TabGroup>,
    pub recently_closed: Vec<ClosedTab>,
    pub active_tab_id: u64,
    next_tab_id: u64,
    next_group_id: u64,
}

impl TabManager {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            groups: Vec::new(),
            recently_closed: Vec::new(),
            active_tab_id: 0,
            next_tab_id: 1,
            next_group_id: 1,
        }
    }

    pub fn active_tab(&self) -> Option<&BrowserTab> {
        self.tabs.iter().find(|t| t.id == self.active_tab_id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut BrowserTab> {
        self.tabs.iter_mut().find(|t| t.id == self.active_tab_id)
    }

    pub fn tab_mut(&mut self, id: u64) -> Option<&mut BrowserTab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn tab(&self, id: u64) -> Option<&BrowserTab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn open_tab(
        &mut self,
        engine: &mut WebEngine,
        url: &str,
        title: Option<&str>,
        favicon: Option<&str>,
        is_pinned: bool,
        is_incognito: bool,
        group_id: Option<u64>,
        content_bounds: Rect,
        activate: bool,
    ) -> wry::Result<u64> {
        let id = self.next_tab_id;
        self.next_tab_id += 1;

        if activate {
            for t in &self.tabs {
                if let Some(wv) = &t.webview {
                    engine.set_webview_visible(wv, false);
                }
            }
        }

        let webview = engine.build_tab_webview(id, url, is_incognito, content_bounds, activate)?;

        let resolved_title = title
            .map(ToString::to_string)
            .unwrap_or_else(|| default_title_for(url, is_incognito));
        let resolved_icon = favicon
            .map(ToString::to_string)
            .unwrap_or_else(|| favicon_url_for(url));

        let tab = BrowserTab {
            id,
            title: resolved_title,
            url: url.to_string(),
            favicon: resolved_icon,
            is_loading: !url.starts_with("duckling://"),
            is_sleeping: false,
            is_pinned,
            is_muted: false,
            is_incognito,
            https_upgraded: false,
            blocked_hosts: Vec::new(),
            blocked_count: 0,
            group_id,
            zoom: 1.0,
            last_active_at: unix_now(),
            webview: Some(webview),
        };

        if is_pinned {
            let insert_at = self
                .tabs
                .iter()
                .position(|t| !t.is_pinned)
                .unwrap_or(self.tabs.len());
            self.tabs.insert(insert_at, tab);
        } else {
            self.tabs.push(tab);
        }

        if activate || self.active_tab_id == 0 {
            self.active_tab_id = id;
            if let Some(t) = self.active_tab() {
                if let Some(wv) = &t.webview {
                    let _ = wv.focus();
                }
            }
        }

        Ok(id)
    }

    pub fn activate_tab(&mut self, id: u64, engine: &mut WebEngine, content_bounds: Rect) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };

        for t in &self.tabs {
            if t.id != id {
                if let Some(wv) = &t.webview {
                    engine.set_webview_visible(wv, false);
                }
            }
        }

        let now = unix_now();
        let needs_wake = self.tabs[pos].webview.is_none();
        if needs_wake {
            let tab_url = ui::initial_engine_url(&self.tabs[pos].url);
            let incog = self.tabs[pos].is_incognito;
            let zoom = self.tabs[pos].zoom;
            if let Ok(wv) = engine.build_tab_webview(id, &tab_url, incog, content_bounds, true) {
                let _ = wv.zoom(zoom);
                let _ = wv.focus();
                self.tabs[pos].webview = Some(wv);
                self.tabs[pos].is_sleeping = false;
                self.tabs[pos].is_loading = !self.tabs[pos].url.starts_with("duckling://");
            }
        } else if let Some(wv) = &self.tabs[pos].webview {
            engine.set_webview_bounds(wv, content_bounds);
            engine.set_webview_visible(wv, true);
            let _ = wv.focus();
        }

        self.tabs[pos].last_active_at = now;
        if let Some(gid) = self.tabs[pos].group_id {
            if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
                g.collapsed = false;
            }
        }
        self.active_tab_id = id;
    }

    pub fn cycle_tab(&mut self, forward: bool, engine: &mut WebEngine, content_bounds: Rect) {
        if self.tabs.len() <= 1 {
            return;
        }
        let cur = self
            .tabs
            .iter()
            .position(|t| t.id == self.active_tab_id)
            .unwrap_or(0);
        let next = if forward {
            (cur + 1) % self.tabs.len()
        } else if cur == 0 {
            self.tabs.len() - 1
        } else {
            cur - 1
        };
        let next_id = self.tabs[next].id;
        self.activate_tab(next_id, engine, content_bounds);
    }

    pub fn activate_by_index(&mut self, one_based: usize, engine: &mut WebEngine, content_bounds: Rect) {
        if self.tabs.is_empty() || one_based == 0 {
            return;
        }
        let target_idx = if one_based >= 9 {
            self.tabs.len() - 1
        } else {
            (one_based - 1).min(self.tabs.len() - 1)
        };
        let tid = self.tabs[target_idx].id;
        self.activate_tab(tid, engine, content_bounds);
    }

    pub fn sleep_inactive_tabs(&mut self, max_idle_secs: u64) -> usize {
        if max_idle_secs == 0 {
            return 0;
        }
        let now = unix_now();
        let mut count = 0usize;
        for t in &mut self.tabs {
            if t.id == self.active_tab_id
                || t.is_pinned
                || t.is_muted
                || t.is_incognito
                || t.url.starts_with("duckling://")
            {
                continue;
            }
            if t.webview.is_some() && now.saturating_sub(t.last_active_at) >= max_idle_secs {
                if let Some(wv) = t.webview.take() {
                    let _ = wv.set_visible(false);
                    drop(wv);
                    t.is_sleeping = true;
                    t.is_loading = false;
                    count += 1;
                }
            }
        }
        count
    }

    pub fn close_tab(&mut self, id: u64, engine: &mut WebEngine, content_bounds: Rect) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };

        let closing_url = self.tabs[pos].url.clone();
        if !closing_url.is_empty() && closing_url != "about:blank" {
            let t = &self.tabs[pos];
            if !t.is_incognito {
                self.recently_closed.push(ClosedTab {
                    url: t.url.clone(),
                    title: t.title.clone(),
                    favicon: t.favicon.clone(),
                    is_pinned: t.is_pinned,
                    is_incognito: false,
                    group_id: t.group_id,
                });
                if self.recently_closed.len() > 25 {
                    self.recently_closed.remove(0);
                }
            }
        }

        let mut removed = self.tabs.remove(pos);
        let removed_group = removed.group_id;
        if let Some(wv) = removed.webview.take() {
            let _ = wv.set_visible(false);
            if removed.is_incognito {
                let any_incognito_left = self.tabs.iter().any(|t| t.is_incognito);
                if !any_incognito_left {
                    let _ = wv.clear_all_browsing_data();
                }
            }
            drop(wv);
        }

        if let Some(gid) = removed_group {
            if !self.tabs.iter().any(|t| t.group_id == Some(gid)) {
                self.groups.retain(|g| g.id != gid);
            }
        }

        if self.tabs.is_empty() {
            let _ = self.open_tab(
                engine,
                "duckling://app/newtab",
                Some("Neuer Tab"),
                Some("/assets/Duck.png"),
                false,
                false,
                None,
                content_bounds,
                true,
            );
            if let Some(t) = self.tabs.first_mut() {
                t.url = "duckling://newtab".into();
            }
            return;
        }

        if self.active_tab_id == id {
            let next_pos = pos.min(self.tabs.len() - 1);
            let next_id = self.tabs[next_pos].id;
            self.activate_tab(next_id, engine, content_bounds);
        }
    }

    pub fn reopen_closed_tab(&mut self, engine: &mut WebEngine, content_bounds: Rect) -> bool {
        let Some(closed) = self.recently_closed.pop() else {
            return false;
        };
        let valid_group = closed
            .group_id
            .filter(|gid| self.groups.iter().any(|g| g.id == *gid));
        let engine_url = ui::initial_engine_url(&closed.url);
        let ok = self.open_tab(
            engine,
            &engine_url,
            Some(&closed.title),
            Some(&closed.favicon),
            closed.is_pinned,
            closed.is_incognito,
            valid_group,
            content_bounds,
            true,
        );
        if let Ok(id) = ok {
            if let Some(t) = self.tab_mut(id) {
                t.url = closed.url;
            }
            true
        } else {
            false
        }
    }

    pub fn toggle_pin(&mut self, id: u64) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let mut tab = self.tabs.remove(pos);
        tab.is_pinned = !tab.is_pinned;
        if tab.is_pinned {
            tab.group_id = None;
        }
        let insert_at = self
            .tabs
            .iter()
            .position(|t| !t.is_pinned)
            .unwrap_or(self.tabs.len());
        self.tabs.insert(insert_at, tab);
    }

    pub fn toggle_mute(&mut self, id: u64) {
        if let Some(tab) = self.tab_mut(id) {
            tab.is_muted = !tab.is_muted;
            if let Some(wv) = &tab.webview {
                let script = format!(
                    "window.__ducklingSetMuted && window.__ducklingSetMuted({});",
                    tab.is_muted
                );
                let _ = wv.evaluate_script(&script);
            }
        }
    }

    pub fn create_group(&mut self, name: String, color: String, tab_id: Option<u64>) -> u64 {
        let id = self.next_group_id;
        self.next_group_id += 1;
        let clean_name = if name.trim().is_empty() {
            format!("Gruppe {id}")
        } else {
            name.trim().to_string()
        };
        self.groups.push(TabGroup {
            id,
            name: clean_name,
            color,
            collapsed: false,
        });
        if let Some(tid) = tab_id {
            self.assign_to_group(tid, Some(id));
        }
        id
    }

    pub fn assign_to_group(&mut self, tab_id: u64, group_id: Option<u64>) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let mut tab = self.tabs.remove(pos);
        tab.is_pinned = false;
        tab.group_id = group_id;

        if let Some(gid) = group_id {
            if let Some(g) = self.groups.iter_mut().find(|g| g.id == gid) {
                g.collapsed = false;
            }
            let insert_at = self
                .tabs
                .iter()
                .rposition(|t| t.group_id == Some(gid))
                .map(|i| i + 1)
                .unwrap_or(self.tabs.len());
            self.tabs.insert(insert_at, tab);
        } else {
            self.tabs.push(tab);
        }
    }

    pub fn update_group(&mut self, group_id: u64, name: Option<String>, color: Option<String>) {
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == group_id) {
            if let Some(n) = name {
                if !n.trim().is_empty() {
                    g.name = n.trim().to_string();
                }
            }
            if let Some(c) = color {
                if !c.is_empty() {
                    g.color = c;
                }
            }
        }
    }

    pub fn toggle_group_collapsed(&mut self, group_id: u64) {
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == group_id) {
            g.collapsed = !g.collapsed;
        }
    }

    pub fn ungroup(&mut self, group_id: u64) {
        for tab in &mut self.tabs {
            if tab.group_id == Some(group_id) {
                tab.group_id = None;
            }
        }
        self.groups.retain(|g| g.id != group_id);
    }

    pub fn resize_visible(&self, engine: &WebEngine, content_bounds: Rect) {
        for t in &self.tabs {
            if t.id == self.active_tab_id {
                if let Some(wv) = &t.webview {
                    engine.set_webview_bounds(wv, content_bounds);
                }
            }
        }
    }

    pub fn snapshot(&self) -> TabStripState {
        let tabs = self
            .tabs
            .iter()
            .map(|t| TabSnapshot {
                id: t.id,
                title: t.title.clone(),
                url: t.url.clone(),
                favicon: t.favicon.clone(),
                is_loading: t.is_loading,
                is_sleeping: t.is_sleeping,
                is_pinned: t.is_pinned,
                is_muted: t.is_muted,
                is_incognito: t.is_incognito,
                https_upgraded: t.https_upgraded,
                blocked_count: t.blocked_count,
                blocked_hosts: t.blocked_hosts.iter().take(12).cloned().collect(),
                group_id: t.group_id,
                zoom: t.zoom,
                active: t.id == self.active_tab_id,
            })
            .collect();

        TabStripState {
            tabs,
            groups: self.groups.clone(),
            active_tab_id: self.active_tab_id,
            can_reopen_closed: !self.recently_closed.is_empty(),
        }
    }
}

pub fn default_title_for(url: &str, is_incognito: bool) -> String {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    if is_incognito && base == "duckling://newtab" {
        return "Privater Tab".into();
    }
    match base {
        "duckling://newtab" => "Neuer Tab".into(),
        "duckling://settings" => "Einstellungen".into(),
        "duckling://downloads" => "Downloads".into(),
        "duckling://history" => "Chronik".into(),
        "duckling://bookmarks" => "Lesezeichen & Fav-Tabs".into(),
        "duckling://extensions" => "Erweiterungen".into(),
        "duckling://ai" => "Duckling Side-KI".into(),
        other => other
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("Tab")
            .to_string(),
    }
}
