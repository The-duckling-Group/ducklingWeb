window.__ducklingApplyTheme = function(settings, isIncognito) {
  const root = document.documentElement;
  const s = settings || {};
  root.setAttribute("data-theme", s.theme || "duckling-cyan");
  root.setAttribute("data-incognito", isIncognito ? "true" : "false");
  root.setAttribute("data-reduce-motion", s.performance && s.performance.reduce_animations ? "true" : "false");
  const cc = s.custom_colors;
  if (cc && cc.enabled && !isIncognito) {
    root.style.setProperty("--bg-tabstrip", cc.bg_tabstrip);
    root.style.setProperty("--bg-chrome", cc.bg_chrome);
    root.style.setProperty("--bg-surface", cc.bg_surface);
    root.style.setProperty("--bg-page", cc.bg_page);
    root.style.setProperty("--text", cc.text);
    root.style.setProperty("--accent", cc.accent);
    root.style.setProperty("--accent-soft", cc.accent + "24");
  } else {
    ["--bg-tabstrip", "--bg-chrome", "--bg-surface", "--bg-page", "--text", "--accent", "--accent-soft"]
      .forEach(p => root.style.removeProperty(p));
  }
};
