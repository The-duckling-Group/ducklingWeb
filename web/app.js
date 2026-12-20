(() => {
  "use strict";

  const STORAGE_KEY = "ducklingweb_pwa_state_v1";

  const SEARCH_ENGINES = {
    duckduckgo: { name: "DuckDuckGo", url: "https://duckduckgo.com/?q=%s" },
    google: { name: "Google", url: "https://www.google.com/search?q=%s" },
    startpage: { name: "Startpage", url: "https://www.startpage.com/sp/search?query=%s" },
    brave: { name: "Brave Search", url: "https://search.brave.com/search?q=%s" },
    ecosia: { name: "Ecosia", url: "https://www.ecosia.org/search?q=%s" },
    wikipedia: { name: "Wikipedia (DE)", url: "https://de.wikipedia.org/wiki/Special:Search?search=%s" },
    youtube: { name: "YouTube", url: "https://www.youtube.com/results?search_query=%s" }
  };

  const THEMES = [
    ["duckling", "Duckling Cyan"],
    ["midnight", "Midnight"],
    ["nord", "Nord"],
    ["catppuccin", "Catppuccin"],
    ["dracula", "Dracula"],
    ["tokyo-night", "Tokyo Night"],
    ["gruvbox", "Gruvbox"],
    ["solarized-dark", "Solarized Dark"],
    ["rose-pine", "Rosé Pine"],
    ["monokai", "Monokai"],
    ["forest", "Forest"],
    ["paper", "Paper (Hell)"],
    ["warm-sand", "Warm Sand (Hell)"]
  ];

  const TRACKER_PARAMS = new Set([
    "utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content",
    "fbclid", "gclid", "dclid", "msclkid", "mc_eid", "ref_src", "si", "yclid"
  ]);

  const DEFAULT_STATE = () => ({
    settings: {
      theme: "duckling",
      customAccent: "",
      cyanFrame: true,
      compactTabs: false,
      showBookmarksBar: true,
      searchEngine: "duckduckgo",
      homepage: "duckling://newtab",
      trackerBlocker: true,
      httpsFirst: true,
      clearOnExit: false,
      waterRipple: true,
      customBg: "",
      userChromeCss: "",
      aiProvider: "gemini_api",
      geminiApiKey: "",
      geminiModel: "gemini-2.5-flash",
      totalBlocked: 0
    },
    bookmarks: [
      { id: "bm1", title: "Duckling GitHub", url: "https://github.com/The-duckling-Group/ducklingWeb" },
      { id: "bm2", title: "Wikipedia", url: "https://de.wikipedia.org" },
      { id: "bm3", title: "DuckDuckGo", url: "https://duckduckgo.com" },
      { id: "bm4", title: "YouTube", url: "https://www.youtube.com" },
      { id: "bm5", title: "Duckling Account", url: "https://accounts.ducklingos.me" }
    ],
    history: [],
    passwords: [],
    downloads: [],
    sessions: [],
    extensions: [
      {
        id: "ext-focus",
        name: "Duckling Focus Reader",
        enabled: false,
        css: ".internal-page .page-container { max-width: 780px; line-height: 1.7; }",
        js: ""
      }
    ],
    groups: [],
    tabs: [
      { id: 1, title: "Neuer Tab", url: "duckling://newtab", pinned: false, incognito: false, groupId: null, backStack: [], forwardStack: [] }
    ],
    activeTabId: 1,
    nextTabId: 2,
    nextGroupId: 1,
    recentlyClosed: [],
    aiChat: []
  });

  function loadState() {
    try {
      const raw = localStorage.getItem(STORAGE_KEY);
      if (!raw) return DEFAULT_STATE();
      const parsed = JSON.parse(raw);
      const def = DEFAULT_STATE();
      return {
        ...def,
        ...parsed,
        settings: { ...def.settings, ...(parsed.settings || {}) },
        tabs: Array.isArray(parsed.tabs) && parsed.tabs.length ? parsed.tabs : def.tabs
      };
    } catch (_) {
      return DEFAULT_STATE();
    }
  }

  let state = loadState();
  let drawerMode = null; // null | "menu" | "ai"
  let activeSettingsTab = "appearance";
  let rippleAnimId = null;

  function saveState() {
    try {
      const toSave = {
        ...state,
        tabs: state.tabs.filter((t) => !t.incognito)
      };
      if (!toSave.tabs.length) {
        toSave.tabs = [{ id: 1, title: "Neuer Tab", url: "duckling://newtab", pinned: false, incognito: false, groupId: null, backStack: [], forwardStack: [] }];
        toSave.activeTabId = 1;
      }
      localStorage.setItem(STORAGE_KEY, JSON.stringify(toSave));
    } catch (_) {}
  }

  function esc(str) {
    return String(str || "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function activeTab() {
    return state.tabs.find((t) => t.id === state.activeTabId) || state.tabs[0];
  }

  function cleanAndResolveUrl(input) {
    let raw = (input || "").trim();
    if (!raw) return "duckling://newtab";
    if (raw.startsWith("duckling://")) return raw;

    const looksLikeUrl = /^https?:\/\//i.test(raw) || (/^[\w-]+(\.[\w-]+)+(\/.*)?$/i.test(raw) && !raw.includes(" "));
    if (!looksLikeUrl) {
      return "duckling://search?q=" + encodeURIComponent(raw);
    }
    if (!/^https?:\/\//i.test(raw)) {
      raw = (state.settings.httpsFirst ? "https://" : "http://") + raw;
    } else if (state.settings.httpsFirst && raw.startsWith("http://") && !raw.startsWith("http://localhost") && !raw.startsWith("http://127.")) {
      raw = "https://" + raw.slice(7);
    }

    if (state.settings.trackerBlocker) {
      try {
        const u = new URL(raw);
        let removed = 0;
        for (const key of [...u.searchParams.keys()]) {
          if (TRACKER_PARAMS.has(key.toLowerCase()) || key.toLowerCase().startsWith("utm_")) {
            u.searchParams.delete(key);
            removed++;
          }
        }
        if (removed > 0) {
          state.settings.totalBlocked += removed;
          raw = u.toString();
        }
      } catch (_) {}
    }
    return raw;
  }

  function titleForUrl(url, incognito) {
    if (url === "duckling://newtab") return incognito ? "Privater Tab" : "Neuer Tab";
    if (url.startsWith("duckling://search?q=")) {
      const q = decodeURIComponent(url.slice("duckling://search?q=".length));
      return "🔍 " + q;
    }
    if (url.startsWith("duckling://settings")) return "Einstellungen";
    if (url === "duckling://bookmarks") return "Lesezeichen & Fav-Tabs";
    if (url === "duckling://history") return "Chronik";
    if (url === "duckling://extensions") return "Erweiterungen";
    if (url === "duckling://downloads") return "Downloads";
    if (url === "duckling://ai") return "Duckling Side-KI";
    try {
      return new URL(url).hostname.replace(/^www\./, "");
    } catch (_) {
      return url;
    }
  }

  function applyThemeAndCss() {
    const root = document.documentElement;
    const tab = activeTab();
    root.setAttribute("data-theme", state.settings.theme || "duckling");
    root.setAttribute("data-incognito", tab && tab.incognito ? "true" : "false");
    if (state.settings.customAccent) {
      root.style.setProperty("--accent", state.settings.customAccent);
    } else {
      root.style.removeProperty("--accent");
    }
    document.getElementById("cyan-line").classList.toggle("hidden", !state.settings.cyanFrame);
    document.getElementById("tab-strip").classList.toggle("compact-tabs", !!state.settings.compactTabs);
    document.getElementById("bookmarks-bar").classList.toggle("hidden", !state.settings.showBookmarksBar);
    document.getElementById("shield-count").textContent = String(state.settings.totalBlocked || 0);

    const extCss = state.extensions.filter((e) => e.enabled && e.css).map((e) => e.css).join("\n");
    document.getElementById("duckling-user-chrome").textContent = (state.settings.userChromeCss || "") + "\n" + extCss;
  }

  function openTab(url = "duckling://newtab", opts = {}) {
    const resolved = cleanAndResolveUrl(url);
    const id = state.nextTabId++;
    const tab = {
      id,
      title: titleForUrl(resolved, !!opts.incognito),
      url: resolved,
      pinned: !!opts.pinned,
      incognito: !!opts.incognito,
      groupId: opts.groupId || null,
      backStack: [],
      forwardStack: []
    };
    state.tabs.push(tab);
    if (opts.activate !== false) state.activeTabId = id;
    recordHistory(tab);
    saveState();
    renderAll();
  }

  function closeTab(id) {
    const idx = state.tabs.findIndex((t) => t.id === id);
    if (idx === -1) return;
    const [removed] = state.tabs.splice(idx, 1);
    if (!removed.incognito) {
      state.recentlyClosed.unshift({ title: removed.title, url: removed.url });
      state.recentlyClosed = state.recentlyClosed.slice(0, 15);
    }
    if (!state.tabs.length) {
      openTab("duckling://newtab");
      return;
    }
    if (state.activeTabId === id) {
      const next = state.tabs[Math.min(idx, state.tabs.length - 1)];
      state.activeTabId = next.id;
    }
    saveState();
    renderAll();
  }

  function navigateTab(tab, rawUrl, pushHistory = true) {
    const resolved = cleanAndResolveUrl(rawUrl);
    if (pushHistory && tab.url && tab.url !== resolved) {
      tab.backStack = tab.backStack || [];
      tab.backStack.push(tab.url);
      tab.forwardStack = [];
    }
    tab.url = resolved;
    tab.title = titleForUrl(resolved, tab.incognito);
    recordHistory(tab);
    saveState();
    renderAll();
  }

  function recordHistory(tab) {
    if (tab.incognito || tab.url.startsWith("duckling://")) return;
    state.history.unshift({
      title: tab.title,
      url: tab.url,
      time: new Date().toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit" })
    });
    state.history = state.history.slice(0, 200);
  }

  function renderTabs() {
    const strip = document.getElementById("tab-strip");
    let html = "";
    for (const g of state.groups) {
      html += `<div class="tab-group-pill" data-group-toggle="${g.id}" style="background:${esc(g.color)}">${esc(g.name)} ${g.collapsed ? "▸" : "▾"}</div>`;
    }
    const ordered = [...state.tabs].sort((a, b) => (b.pinned ? 1 : 0) - (a.pinned ? 1 : 0));
    for (const t of ordered) {
      const grp = state.groups.find((g) => g.id === t.groupId);
      if (grp && grp.collapsed && t.id !== state.activeTabId) continue;
      const cls = ["tab-item", t.id === state.activeTabId ? "active" : "", t.pinned ? "pinned" : "", t.incognito ? "incognito" : ""].filter(Boolean).join(" ");
      const borderStyle = grp ? `border-top:2px solid ${esc(grp.color)};` : "";
      const iconHtml = t.incognito
        ? `<span>🕶</span>`
        : `<img class="tab-favicon" src="./assets/Duck.png" alt="" />`;
      html += `
        <div class="${cls}" data-tab-id="${t.id}" style="${borderStyle}" title="${esc(t.title)} — Rechtsklick zum Anpinnen">
          ${iconHtml}
          <span class="tab-title">${esc(t.title)}</span>
          <button class="tab-close" data-tab-close="${t.id}" title="Tab schließen">×</button>
        </div>`;
    }
    html += `<button class="tab-add-btn" id="btn-new-tab" title="Neuer Tab (Cmd/Ctrl+T)">+</button>`;
    strip.innerHTML = html;

    strip.querySelectorAll("[data-tab-id]").forEach((el) => {
      const id = Number(el.dataset.tabId);
      el.addEventListener("click", (e) => {
        if (e.target.closest("[data-tab-close]")) return;
        state.activeTabId = id;
        saveState();
        renderAll();
      });
      el.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        const t = state.tabs.find((x) => x.id === id);
        if (t) {
          t.pinned = !t.pinned;
          saveState();
          renderTabs();
        }
      });
    });
    strip.querySelectorAll("[data-tab-close]").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        closeTab(Number(btn.dataset.tabClose));
      });
    });
    strip.querySelectorAll("[data-group-toggle]").forEach((el) => {
      el.addEventListener("click", () => {
        const g = state.groups.find((x) => x.id === Number(el.dataset.groupToggle));
        if (g) {
          g.collapsed = !g.collapsed;
          saveState();
          renderTabs();
        }
      });
    });
    document.getElementById("btn-new-tab").addEventListener("click", () => openTab("duckling://newtab"));
  }

  function renderBookmarksBar() {
    const bar = document.getElementById("bookmarks-bar");
    bar.innerHTML = state.bookmarks
      .map((b) => `<button class="bm-chip" data-bm-url="${esc(b.url)}">★ ${esc(b.title)}</button>`)
      .join("");
    bar.querySelectorAll("[data-bm-url]").forEach((btn) => {
      btn.addEventListener("click", () => navigateTab(activeTab(), btn.dataset.bmUrl));
    });
  }

  function syncOmnibox() {
    const tab = activeTab();
    const input = document.getElementById("omnibox");
    if (document.activeElement !== input) {
      input.value = tab.url === "duckling://newtab" ? "" : tab.url;
    }
    const isBm = state.bookmarks.some((b) => b.url === tab.url);
    document.getElementById("btn-bookmark").textContent = isBm ? "★" : "☆";
  }

  function stopRipple() {
    if (rippleAnimId) {
      cancelAnimationFrame(rippleAnimId);
      rippleAnimId = null;
    }
  }

  function startRipple(canvas) {
    stopRipple();
    const ctx = canvas.getContext("2d");
    const ripples = [];
    const resize = () => {
      canvas.width = window.innerWidth;
      canvas.height = window.innerHeight;
    };
    resize();
    window.addEventListener("resize", resize);
    const spawn = (x, y) => ripples.push({ x, y, r: 4, a: 0.45 });
    const onMove = (e) => {
      if (Math.random() < 0.25) spawn(e.clientX, e.clientY);
    };
    window.addEventListener("pointermove", onMove, { passive: true });
    let tick = 0;
    function frame() {
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      tick++;
      if (tick % 90 === 0) spawn(Math.random() * canvas.width, Math.random() * canvas.height);
      for (let i = ripples.length - 1; i >= 0; i--) {
        const rp = ripples[i];
        rp.r += 1.4;
        rp.a *= 0.975;
        if (rp.a < 0.015) {
          ripples.splice(i, 1);
          continue;
        }
        ctx.beginPath();
        ctx.arc(rp.x, rp.y, rp.r, 0, Math.PI * 2);
        ctx.strokeStyle = `rgba(0, 210, 255, ${rp.a.toFixed(3)})`;
        ctx.lineWidth = 1.5;
        ctx.stroke();
      }
      rippleAnimId = requestAnimationFrame(frame);
    }
    frame();
  }

  function renderViewport() {
    stopRipple();
    const vp = document.getElementById("viewport");
    const tab = activeTab();
    const url = tab.url || "duckling://newtab";

    if (url === "duckling://newtab") {
      renderNewtab(vp, tab);
    } else if (url.startsWith("duckling://search?q=")) {
      renderSearchView(vp, tab, decodeURIComponent(url.slice("duckling://search?q=".length)));
    } else if (url.startsWith("duckling://settings")) {
      renderSettings(vp);
    } else if (url === "duckling://bookmarks" || url === "duckling://history") {
      renderLibrary(vp, url === "duckling://history" ? "history" : "bookmarks");
    } else if (url === "duckling://extensions") {
      renderExtensions(vp);
    } else if (url === "duckling://downloads") {
      renderDownloads(vp);
    } else {
      renderWebFrame(vp, tab);
    }
  }

  function renderNewtab(vp, tab) {
    const now = new Date();
    const timeStr = now.toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit" });
    const bgStyle = state.settings.customBg
      ? `background-image: linear-gradient(rgba(10,15,24,0.62), rgba(10,15,24,0.82)), url('${state.settings.customBg}');`
      : `background-image: radial-gradient(circle at 50% 18%, rgba(0,210,255,0.14), transparent 55%);`;
    const isApple = /iPhone|iPad|iPod|Macintosh/i.test(navigator.userAgent);
    const isStandalone = window.matchMedia("(display-mode: standalone)").matches || window.navigator.standalone;

    vp.innerHTML = `
      <div class="newtab-wrap" style="${bgStyle}">
        ${state.settings.waterRipple ? '<canvas id="ripple-canvas"></canvas>' : ""}
        <div class="newtab-inner">
          <div class="newtab-brand">
            <img src="./assets/Duck.png" alt="ducklingWeb" />
            <div>
              <div class="newtab-clock">${timeStr}</div>
              <div class="muted">${tab.incognito ? "Privater Modus — Keine Chronik gespeichert" : "ducklingWeb Apple & Web Edition"}</div>
            </div>
          </div>

          <form class="newtab-search" id="nt-search-form">
            <input id="nt-search-input" type="text" placeholder="Mit ${esc((SEARCH_ENGINES[state.settings.searchEngine] || SEARCH_ENGINES.duckduckgo).name)} suchen oder URL eingeben..." />
            <button class="btn primary" type="submit">Los</button>
          </form>

          ${isApple && !isStandalone ? `
            <div class="apple-banner">
              <div>
                <strong>Als Apple App installieren (ohne App Store)</strong>
                <div class="muted">In Safari auf <b>Teilen (□↑) → „Zum Home-Bildschirm“</b> tippen — oder auf dem Mac im Dock sichern.</div>
              </div>
              <button class="btn" id="nt-open-apple-help">Anleitung</button>
            </div>` : ""}

          <div class="speed-dial">
            ${state.bookmarks.map((b) => `
              <div class="dial-card" data-dial-url="${esc(b.url)}">
                <div class="dial-icon">${esc(b.title.charAt(0).toUpperCase())}</div>
                <div class="dial-label">${esc(b.title)}</div>
              </div>`).join("")}
            <div class="dial-card" id="nt-add-dial">
              <div class="dial-icon">+</div>
              <div class="dial-label">Fav-Tab +</div>
            </div>
          </div>

          <div class="row" style="justify-content:center;margin-top:6px;">
            <button class="btn" data-nav="duckling://settings">⚙ Einstellungen</button>
            <button class="btn" data-nav="duckling://extensions">🧩 Extension Studio</button>
            <button class="btn" data-nav="duckling://bookmarks">★ Lesezeichen &amp; Sessions</button>
            <button class="btn" id="nt-open-ai">✦ Duckling Side-KI</button>
          </div>
        </div>
      </div>`;

    if (state.settings.waterRipple) {
      const c = document.getElementById("ripple-canvas");
      if (c) startRipple(c);
    }
    document.getElementById("nt-search-form").addEventListener("submit", (e) => {
      e.preventDefault();
      const q = document.getElementById("nt-search-input").value.trim();
      if (q) navigateTab(tab, q);
    });
    vp.querySelectorAll("[data-dial-url]").forEach((el) => {
      el.addEventListener("click", () => navigateTab(tab, el.dataset.dialUrl));
    });
    vp.querySelectorAll("[data-nav]").forEach((el) => {
      el.addEventListener("click", () => navigateTab(tab, el.dataset.nav));
    });
    const addDial = document.getElementById("nt-add-dial");
    if (addDial) {
      addDial.addEventListener("click", () => {
        const title = prompt("Name des Fav-Tabs:");
        const url = prompt("URL (z. B. https://github.com):");
        if (title && url) {
          state.bookmarks.push({ id: "bm-" + Date.now(), title, url: cleanAndResolveUrl(url) });
          saveState();
          renderAll();
        }
      });
    }
    const aiBtn = document.getElementById("nt-open-ai");
    if (aiBtn) aiBtn.addEventListener("click", () => openDrawer("ai"));
    const appleHelp = document.getElementById("nt-open-apple-help");
    if (appleHelp) {
      appleHelp.addEventListener("click", () => {
        activeSettingsTab = "apple";
        navigateTab(tab, "duckling://settings");
      });
    }
  }

  const NON_EMBEDDABLE_HOSTS = [
    "google.com", "duckduckgo.com", "github.com", "youtube.com", "youtu.be",
    "instagram.com", "tiktok.com", "facebook.com", "x.com", "twitter.com",
    "reddit.com", "netflix.com", "disneyplus.com", "amazon.de", "amazon.com",
    "twitch.tv", "discord.com", "chatgpt.com", "claude.ai", "apple.com", "icloud.com"
  ];

  function extractYouTubeId(rawUrl) {
    try {
      const u = new URL(rawUrl);
      const host = u.hostname.replace(/^www\./, "").toLowerCase();
      if (host === "youtu.be") return u.pathname.slice(1).split("/")[0] || null;
      if (host === "youtube.com" || host === "m.youtube.com") {
        if (u.pathname === "/watch") return u.searchParams.get("v");
        if (u.pathname.startsWith("/shorts/")) return u.pathname.split("/")[2] || null;
      }
    } catch (_) {}
    return null;
  }

  function isKnownNonEmbeddable(rawUrl) {
    try {
      const host = new URL(rawUrl).hostname.replace(/^www\./, "").toLowerCase();
      return NON_EMBEDDABLE_HOSTS.some((h) => host === h || host.endsWith("." + h));
    } catch (_) {
      return false;
    }
  }

  async function renderSearchView(vp, tab, query) {
    const primary = SEARCH_ENGINES[state.settings.searchEngine] || SEARCH_ENGINES.duckduckgo;
    const primaryUrl = primary.url.replace("%s", encodeURIComponent(query));
    vp.innerHTML = `
      <div class="internal-page">
        <div class="page-container">
          <div class="card">
            <div class="between">
              <div>
                <h2 style="margin:0 0 6px;">🔍 Suche: „${esc(query)}“</h2>
                <div class="muted">Direkte Web-Suche in ducklingWeb (inkl. Wikipedia-Soforttreffer)</div>
              </div>
              <a class="btn primary" href="${esc(primaryUrl)}" target="_blank" rel="noopener noreferrer">Auf ${esc(primary.name)} öffnen ↗</a>
            </div>
            <div class="row" style="margin-top:12px;">
              ${Object.entries(SEARCH_ENGINES).map(([k, v]) => `
                <a class="btn" href="${esc(v.url.replace("%s", encodeURIComponent(query)))}" target="_blank" rel="noopener noreferrer">${esc(v.name)} ↗</a>
              `).join("")}
            </div>
          </div>
          <div class="card" id="wiki-results-card">
            <h3>📚 Wikipedia-Sofortergebnisse (direkt hier lesbar)</h3>
            <div class="muted" id="wiki-results-list">Lade Ergebnisse…</div>
          </div>
        </div>
      </div>`;

    try {
      const resp = await fetch(`https://de.wikipedia.org/w/api.php?action=opensearch&search=${encodeURIComponent(query)}&limit=8&namespace=0&format=json&origin=*`);
      const data = await resp.json();
      const titles = data[1] || [];
      const descs = data[2] || [];
      const links = data[3] || [];
      const list = document.getElementById("wiki-results-list");
      if (!list) return;
      if (!titles.length) {
        list.innerHTML = `<p class="muted">Keine direkten Wikipedia-Treffer. Nutze oben eine der Suchmaschinen mit 1 Klick.</p>`;
        return;
      }
      list.innerHTML = titles.map((t, i) => `
        <div class="between" style="padding:10px 0;border-top:1px solid var(--border);">
          <div>
            <a href="#" data-wiki-open="${esc(links[i])}" style="color:var(--accent);text-decoration:none;font-weight:600;">${esc(t)}</a>
            <div class="muted">${esc(descs[i] || links[i])}</div>
          </div>
          <a class="btn" href="${esc(links[i])}" target="_blank" rel="noopener noreferrer">↗</a>
        </div>`).join("");
      list.querySelectorAll("[data-wiki-open]").forEach((a) => {
        a.onclick = (e) => { e.preventDefault(); navigateTab(tab, a.dataset.wikiOpen); };
      });
    } catch (_) {
      const list = document.getElementById("wiki-results-list");
      if (list) list.innerHTML = `<p class="muted">Konnte Wikipedia-API gerade nicht erreichen. Öffne deine Suche oben direkt in ${esc(primary.name)}.</p>`;
    }
  }

  function renderWebFrame(vp, tab, forceIframe = false) {
    const ytId = extractYouTubeId(tab.url);
    if (ytId) {
      vp.innerHTML = `
        <div class="web-frame-wrap">
          <div class="web-frame-banner">
            <span>▶ <b>YouTube Player</b> — Eingebettet über <code>youtube-nocookie.com</code></span>
            <div class="row">
              <a class="btn primary" href="${esc(tab.url)}" target="_blank" rel="noopener noreferrer">Auf YouTube öffnen ↗</a>
              <button class="btn" id="wf-ai-ctx">✦ Side-KI</button>
            </div>
          </div>
          <iframe class="web-frame" src="https://www.youtube-nocookie.com/embed/${encodeURIComponent(ytId)}" allowfullscreen allow="autoplay; encrypted-media; picture-in-picture"></iframe>
        </div>`;
      document.getElementById("wf-ai-ctx").onclick = () => {
        openDrawer("ai");
        const inp = document.getElementById("ai-prompt-input");
        if (inp) inp.value = `Worum geht es in diesem Video: ${tab.url}`;
      };
      return;
    }

    if (!forceIframe && isKnownNonEmbeddable(tab.url)) {
      vp.innerHTML = `
        <div class="internal-page">
          <div class="page-container">
            <div class="card" style="text-align:center;padding:28px 20px;">
              <h2 style="margin:0 0 8px;">🌐 ${esc(tab.title)}</h2>
              <p class="muted" style="max-width:560px;margin:0 auto 18px;">
                Diese Website verbietet aus Sicherheitsgründen (<code>X-Frame-Options</code> / <code>CSP</code>) das Einbetten innerhalb einer Web-App (PWA).
                In der <b>nativen iOS-App (.ipa)</b> und <b>macOS-App (.dmg)</b> werden alle Websites direkt im Browser gerendert.
              </p>
              <div class="row" style="justify-content:center;">
                <a class="btn primary" href="${esc(tab.url)}" target="_blank" rel="noopener noreferrer">Seite direkt öffnen ↗</a>
                <button class="btn" id="wf-force-embed">Trotzdem eingebettet versuchen</button>
                <button class="btn" id="wf-ai-ctx">✦ Mit Side-KI analysieren</button>
              </div>
              <div class="muted" style="margin-top:14px;font-size:12px;word-break:break-all;">${esc(tab.url)}</div>
            </div>
          </div>
        </div>`;
      document.getElementById("wf-force-embed").onclick = () => renderWebFrame(vp, tab, true);
      document.getElementById("wf-ai-ctx").onclick = () => {
        openDrawer("ai");
        const inp = document.getElementById("ai-prompt-input");
        if (inp) inp.value = `Erkläre kurz diese Website/URL: ${tab.url}`;
      };
      return;
    }

    vp.innerHTML = `
      <div class="web-frame-wrap">
        <div class="web-frame-banner">
          <span>🌐 <b>${esc(tab.title)}</b> — Falls die Seite weiß bleibt (X-Frame-Options):</span>
          <div class="row">
            <a class="btn primary" href="${esc(tab.url)}" target="_blank" rel="noopener noreferrer">In Safari öffnen ↗</a>
            <button class="btn" id="wf-ai-ctx">✦ Side-KI</button>
          </div>
        </div>
        <iframe class="web-frame" id="active-web-frame" src="${esc(tab.url)}" sandbox="allow-same-origin allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox" referrerpolicy="no-referrer"></iframe>
      </div>`;
    document.getElementById("wf-ai-ctx").addEventListener("click", () => {
      openDrawer("ai");
      const inp = document.getElementById("ai-prompt-input");
      if (inp) inp.value = `Fasse diese Seite / URL kurz zusammen und erkläre das Thema: ${tab.url}`;
    });
  }

  function renderSettings(vp) {
    const s = state.settings;
    vp.innerHTML = `
      <div class="internal-page">
        <div class="page-container">
          <div class="between" style="margin-bottom:14px;">
            <h2 style="margin:0;">⚙ ducklingWeb Einstellungen</h2>
            <span class="muted">v1.3.0 Apple &amp; Web Edition</span>
          </div>
          <div class="pill-nav">
            <button class="${activeSettingsTab === "appearance" ? "active" : ""}" data-stab="appearance">🎨 Design &amp; CSS</button>
            <button class="${activeSettingsTab === "general" ? "active" : ""}" data-stab="general">🔍 Suche &amp; KI</button>
            <button class="${activeSettingsTab === "privacy" ? "active" : ""}" data-stab="privacy">🛡 Datenschutz &amp; Tresor</button>
            <button class="${activeSettingsTab === "account" ? "active" : ""}" data-stab="account">☁ Duckling Account &amp; Backup</button>
            <button class="${activeSettingsTab === "apple" ? "active" : ""}" data-stab="apple"> Apple Installation</button>
          </div>
          <div id="settings-body"></div>
        </div>
      </div>`;

    vp.querySelectorAll("[data-stab]").forEach((b) => {
      b.addEventListener("click", () => {
        activeSettingsTab = b.dataset.stab;
        renderSettings(vp);
      });
    });

    const body = document.getElementById("settings-body");
    if (activeSettingsTab === "appearance") {
      body.innerHTML = `
        <div class="card">
          <h3>13 Duckling Themes</h3>
          <div class="theme-grid">
            ${THEMES.map(([id, label]) => `<button class="theme-pill ${s.theme === id ? "active" : ""}" data-set-theme="${id}">${label}</button>`).join("")}
          </div>
        </div>
        <div class="card">
          <h3>Oberfläche &amp; Startseite</h3>
          <div class="row" style="margin-bottom:10px;">
            <label><input type="checkbox" id="set-cyan" ${s.cyanFrame ? "checked" : ""}/> Cyan-Rahmen</label>
            <label><input type="checkbox" id="set-compact" ${s.compactTabs ? "checked" : ""}/> Kompakte Tabs</label>
            <label><input type="checkbox" id="set-bmbar" ${s.showBookmarksBar ? "checked" : ""}/> Lesezeichenleiste</label>
            <label><input type="checkbox" id="set-ripple" ${s.waterRipple ? "checked" : ""}/> Wasser-Ripple Startseite</label>
          </div>
          <div class="row">
            <label class="muted">Eigene Akzentfarbe:</label>
            <input type="color" id="set-accent" value="${s.customAccent || "#00d2ff"}" />
            <button class="btn" id="set-accent-reset">Zurücksetzen</button>
            <label class="btn">🖼 Startseiten-Hintergrund wählen <input type="file" id="set-bg-file" accept="image/*" style="display:none;" /></label>
            ${s.customBg ? '<button class="btn danger" id="set-bg-clear">Hintergrund entfernen</button>' : ""}
          </div>
        </div>
        <div class="card">
          <h3>Live userChrome.css</h3>
          <textarea class="textarea" id="set-userchrome" placeholder="/* Eigenes CSS für die Browser-Oberfläche... */">${esc(s.userChromeCss)}</textarea>
          <div style="margin-top:8px;"><button class="btn primary" id="set-save-css">CSS live anwenden</button></div>
        </div>`;

      body.querySelectorAll("[data-set-theme]").forEach((btn) => {
        btn.addEventListener("click", () => {
          s.theme = btn.dataset.setTheme;
          saveState();
          applyThemeAndCss();
          renderSettings(vp);
        });
      });
      document.getElementById("set-cyan").onchange = (e) => { s.cyanFrame = e.target.checked; saveState(); applyThemeAndCss(); };
      document.getElementById("set-compact").onchange = (e) => { s.compactTabs = e.target.checked; saveState(); applyThemeAndCss(); };
      document.getElementById("set-bmbar").onchange = (e) => { s.showBookmarksBar = e.target.checked; saveState(); applyThemeAndCss(); };
      document.getElementById("set-ripple").onchange = (e) => { s.waterRipple = e.target.checked; saveState(); };
      document.getElementById("set-accent").oninput = (e) => { s.customAccent = e.target.value; saveState(); applyThemeAndCss(); };
      document.getElementById("set-accent-reset").onclick = () => { s.customAccent = ""; saveState(); applyThemeAndCss(); };
      document.getElementById("set-bg-file").onchange = (e) => {
        const f = e.target.files[0];
        if (!f) return;
        const r = new FileReader();
        r.onload = () => { s.customBg = r.result; saveState(); renderSettings(vp); };
        r.readAsDataURL(f);
      };
      const clrBg = document.getElementById("set-bg-clear");
      if (clrBg) clrBg.onclick = () => { s.customBg = ""; saveState(); renderSettings(vp); };
      document.getElementById("set-save-css").onclick = () => {
        s.userChromeCss = document.getElementById("set-userchrome").value;
        saveState();
        applyThemeAndCss();
      };
    } else if (activeSettingsTab === "general") {
      body.innerHTML = `
        <div class="card">
          <h3>Standard-Suchmaschine</h3>
          <select class="select" id="set-engine">
            ${Object.entries(SEARCH_ENGINES).map(([k, v]) => `<option value="${k}" ${s.searchEngine === k ? "selected" : ""}>${v.name}</option>`).join("")}
          </select>
        </div>
        <div class="card">
          <h3>Duckling Side-KI (Gemini Direct API)</h3>
          <p class="muted">Dein API-Key bleibt 100 % lokal auf diesem Gerät und wird niemals an Dritte gesendet.</p>
          <div class="grid-2">
            <div>
              <label class="muted">Gemini API-Key</label>
              <input class="input" type="password" id="set-gemini-key" value="${esc(s.geminiApiKey)}" placeholder="AIza..." />
            </div>
            <div>
              <label class="muted">Modell</label>
              <select class="select" id="set-gemini-model">
                <option value="gemini-2.5-flash" ${s.geminiModel === "gemini-2.5-flash" ? "selected" : ""}>gemini-2.5-flash</option>
                <option value="gemini-2.5-pro" ${s.geminiModel === "gemini-2.5-pro" ? "selected" : ""}>gemini-2.5-pro</option>
                <option value="gemini-2.0-flash" ${s.geminiModel === "gemini-2.0-flash" ? "selected" : ""}>gemini-2.0-flash</option>
              </select>
            </div>
          </div>
          <div style="margin-top:10px;"><button class="btn primary" id="set-save-ai">Speichern</button></div>
        </div>`;
      document.getElementById("set-engine").onchange = (e) => { s.searchEngine = e.target.value; saveState(); };
      document.getElementById("set-save-ai").onclick = () => {
        s.geminiApiKey = document.getElementById("set-gemini-key").value.trim();
        s.geminiModel = document.getElementById("set-gemini-model").value;
        saveState();
        alert("KI-Einstellungen lokal gespeichert.");
      };
    } else if (activeSettingsTab === "privacy") {
      body.innerHTML = `
        <div class="card">
          <h3>Duckling Shield &amp; HTTPS-First</h3>
          <div class="row">
            <label><input type="checkbox" id="set-shield" ${s.trackerBlocker ? "checked" : ""}/> Tracker-Parameter (UTM, fbclid, gclid) automatisch entfernen</label>
            <label><input type="checkbox" id="set-https" ${s.httpsFirst ? "checked" : ""}/> HTTPS-First aktivieren</label>
          </div>
          <p class="muted" style="margin-top:8px;">Bisher bereinigte Tracker: <b>${s.totalBlocked}</b></p>
        </div>
        <div class="card">
          <h3>Lokaler Passwort-Tresor</h3>
          <div class="row" style="margin-bottom:10px;">
            <input class="input" id="pw-site" placeholder="Website (z. B. github.com)" style="flex:1;" />
            <input class="input" id="pw-user" placeholder="Benutzername" style="flex:1;" />
            <input class="input" id="pw-pass" type="password" placeholder="Passwort" style="flex:1;" />
            <button class="btn primary" id="pw-add">Speichern</button>
          </div>
          ${state.passwords.length ? state.passwords.map((p, idx) => `
            <div class="between" style="padding:8px 0;border-top:1px solid var(--border);">
              <div><b>${esc(p.site)}</b> — <span class="muted">${esc(p.user)}</span></div>
              <div class="row">
                <button class="btn" data-pw-copy="${idx}">Kopieren</button>
                <button class="btn danger" data-pw-del="${idx}">Löschen</button>
              </div>
            </div>`).join("") : '<p class="muted">Noch keine lokalen Zugangsdaten gespeichert.</p>'}
        </div>`;
      document.getElementById("set-shield").onchange = (e) => { s.trackerBlocker = e.target.checked; saveState(); };
      document.getElementById("set-https").onchange = (e) => { s.httpsFirst = e.target.checked; saveState(); };
      document.getElementById("pw-add").onclick = () => {
        const site = document.getElementById("pw-site").value.trim();
        const user = document.getElementById("pw-user").value.trim();
        const pass = document.getElementById("pw-pass").value;
        if (!site || !user || !pass) return;
        state.passwords.push({ site, user, pass });
        saveState();
        renderSettings(vp);
      };
      body.querySelectorAll("[data-pw-copy]").forEach((b) => {
        b.onclick = () => navigator.clipboard && navigator.clipboard.writeText(state.passwords[Number(b.dataset.pwCopy)].pass);
      });
      body.querySelectorAll("[data-pw-del]").forEach((b) => {
        b.onclick = () => { state.passwords.splice(Number(b.dataset.pwDel), 1); saveState(); renderSettings(vp); };
      });
    } else if (activeSettingsTab === "account") {
      body.innerHTML = `
        <div class="card">
          <h3>☁ Optionales Duckling Account System (Clerk OAuth)</h3>
          <p class="muted">Melde dich freiwillig über <b>accounts.ducklingos.me</b> an oder exportiere/importiere dein Profil direkt als JSON-Datei zwischen macOS, iOS, Windows, Arch Linux, Android und Web.</p>
          <div class="row">
            <a class="btn primary" href="https://accounts.ducklingos.me/sign-in" target="_blank" rel="noopener noreferrer">Mit Duckling Account anmelden ↗</a>
            <button class="btn" id="prof-export">⬇ Profil als JSON exportieren</button>
            <label class="btn">⬆ Profil importieren <input type="file" id="prof-import" accept="application/json" style="display:none;" /></label>
          </div>
        </div>`;
      document.getElementById("prof-export").onclick = () => {
        const blob = new Blob([JSON.stringify(state, null, 2)], { type: "application/json" });
        const a = document.createElement("a");
        a.href = URL.createObjectURL(blob);
        a.download = "ducklingweb-profile-backup.json";
        a.click();
      };
      document.getElementById("prof-import").onchange = (e) => {
        const f = e.target.files[0];
        if (!f) return;
        const r = new FileReader();
        r.onload = () => {
          try {
            const imported = JSON.parse(r.result);
            state = { ...DEFAULT_STATE(), ...imported };
            saveState();
            renderAll();
            alert("Profil erfolgreich importiert!");
          } catch (_) {
            alert("Ungültige JSON-Profildatei.");
          }
        };
        r.readAsText(f);
      };
    } else if (activeSettingsTab === "apple") {
      body.innerHTML = `
        <div class="card">
          <h3> iPhone &amp; iPad — Ohne App Store nutzen</h3>
          <p><b>Methode 1 (Web App / PWA — sofort, ohne PC):</b><br/>Öffne diese Seite in Safari → tippe auf <b>Teilen (□↑)</b> → <b>„Zum Home-Bildschirm“</b>. ducklingWeb läuft dann im echten Vollbild-App-Modus inkl. Offline-Cache.</p>
          <p><b>Methode 2 (Native iOS App <code>.ipa</code> — voller nativer Rust-Browser):</b><br/>Lade <code>ducklingWeb-ios-universal.ipa</code> aus den GitHub Releases herunter und installiere sie kostenlos über <b>AltStore</b>, <b>SideStore</b>, <b>Sideloadly</b> oder <b>TrollStore</b>.</p>
        </div>
        <div class="card">
          <h3> macOS (Apple Silicon M1–M4 &amp; Intel) — Ohne App Store</h3>
          <p>Lade <code>ducklingWeb-macos-universal.dmg</code> (oder <code>.zip</code>) aus den GitHub Releases herunter, ziehe <code>ducklingWeb.app</code> in <b>Programme</b> und starte sie per Rechtsklick → <b>Öffnen</b>.</p>
        </div>`;
    }
  }

  function renderLibrary(vp, mode) {
    vp.innerHTML = `
      <div class="internal-page">
        <div class="page-container">
          <div class="between" style="margin-bottom:14px;">
            <h2 style="margin:0;">${mode === "history" ? "🕒 Chronik" : "★ Lesezeichen &amp; Tab-Sessions"}</h2>
            <div class="row">
              <button class="btn" id="lib-save-session">💾 Aktuelle Tabs als Session sichern</button>
              ${mode === "history" ? '<button class="btn danger" id="lib-clear-hist">Chronik leeren</button>' : ""}
            </div>
          </div>
          ${mode === "bookmarks" ? `
            <div class="card">
              <h3>Gespeicherte Lesezeichen / Fav-Tabs</h3>
              ${state.bookmarks.map((b, i) => `
                <div class="between" style="padding:8px 0;border-top:1px solid var(--border);">
                  <a href="#" data-open-url="${esc(b.url)}" style="color:var(--accent);text-decoration:none;"><b>${esc(b.title)}</b> <span class="muted">${esc(b.url)}</span></a>
                  <button class="btn danger" data-del-bm="${i}">Entfernen</button>
                </div>`).join("")}
            </div>
            <div class="card">
              <h3>Gespeicherte Tab-Sessions</h3>
              ${state.sessions.length ? state.sessions.map((ses, i) => `
                <div class="between" style="padding:8px 0;border-top:1px solid var(--border);">
                  <div><b>${esc(ses.name)}</b> <span class="muted">(${ses.tabs.length} Tabs)</span></div>
                  <div class="row">
                    <button class="btn primary" data-restore-ses="${i}">Wiederherstellen</button>
                    <button class="btn danger" data-del-ses="${i}">Löschen</button>
                  </div>
                </div>`).join("") : '<p class="muted">Noch keine Sessions gespeichert.</p>'}
            </div>` : `
            <div class="card">
              ${state.history.length ? state.history.map((h) => `
                <div class="between" style="padding:8px 0;border-top:1px solid var(--border);">
                  <a href="#" data-open-url="${esc(h.url)}" style="color:var(--text);text-decoration:none;"><b>${esc(h.title)}</b> <span class="muted">${esc(h.url)}</span></a>
                  <span class="muted">${esc(h.time)}</span>
                </div>`).join("") : '<p class="muted">Noch keine Chronik vorhanden.</p>'}
            </div>`}
        </div>
      </div>`;

    document.getElementById("lib-save-session").onclick = () => {
      const name = prompt("Name der Session:", "Session " + new Date().toLocaleDateString("de-DE"));
      if (!name) return;
      state.sessions.unshift({ name, tabs: state.tabs.filter((t) => !t.incognito).map((t) => ({ title: t.title, url: t.url })) });
      saveState();
      renderLibrary(vp, "bookmarks");
    };
    const clr = document.getElementById("lib-clear-hist");
    if (clr) clr.onclick = () => { state.history = []; saveState(); renderLibrary(vp, "history"); };
    vp.querySelectorAll("[data-open-url]").forEach((a) => {
      a.onclick = (e) => { e.preventDefault(); navigateTab(activeTab(), a.dataset.openUrl); };
    });
    vp.querySelectorAll("[data-del-bm]").forEach((b) => {
      b.onclick = () => { state.bookmarks.splice(Number(b.dataset.delBm), 1); saveState(); renderAll(); };
    });
    vp.querySelectorAll("[data-restore-ses]").forEach((b) => {
      b.onclick = () => {
        const ses = state.sessions[Number(b.dataset.restoreSes)];
        if (ses) ses.tabs.forEach((t) => openTab(t.url, { activate: false }));
      };
    });
    vp.querySelectorAll("[data-del-ses]").forEach((b) => {
      b.onclick = () => { state.sessions.splice(Number(b.dataset.delSes), 1); saveState(); renderLibrary(vp, "bookmarks"); };
    });
  }

  function renderExtensions(vp) {
    vp.innerHTML = `
      <div class="internal-page">
        <div class="page-container">
          <h2 style="margin-top:0;">🧩 Extension Studio</h2>
          <div class="card">
            <h3>Neue eigene Erweiterung erstellen (CSS / JS)</h3>
            <input class="input" id="ext-name" placeholder="Name der Erweiterung" style="margin-bottom:8px;" />
            <textarea class="textarea" id="ext-css" placeholder="CSS-Code (wird live auf ducklingWeb angewendet)..."></textarea>
            <div style="margin-top:8px;"><button class="btn primary" id="ext-create">Erweiterung installieren</button></div>
          </div>
          <div class="card">
            <h3>Installierte Erweiterungen</h3>
            ${state.extensions.map((ext, i) => `
              <div class="between" style="padding:10px 0;border-top:1px solid var(--border);">
                <div><b>${esc(ext.name)}</b> <span class="muted">${ext.enabled ? "Aktiv" : "Deaktiviert"}</span></div>
                <div class="row">
                  <button class="btn" data-ext-toggle="${i}">${ext.enabled ? "Deaktivieren" : "Aktivieren"}</button>
                  <button class="btn danger" data-ext-del="${i}">Entfernen</button>
                </div>
              </div>`).join("")}
          </div>
        </div>
      </div>`;
    document.getElementById("ext-create").onclick = () => {
      const name = document.getElementById("ext-name").value.trim();
      const css = document.getElementById("ext-css").value;
      if (!name) return;
      state.extensions.push({ id: "ext-" + Date.now(), name, enabled: true, css, js: "" });
      saveState();
      applyThemeAndCss();
      renderExtensions(vp);
    };
    vp.querySelectorAll("[data-ext-toggle]").forEach((b) => {
      b.onclick = () => {
        const ext = state.extensions[Number(b.dataset.extToggle)];
        ext.enabled = !ext.enabled;
        saveState();
        applyThemeAndCss();
        renderExtensions(vp);
      };
    });
    vp.querySelectorAll("[data-ext-del]").forEach((b) => {
      b.onclick = () => { state.extensions.splice(Number(b.dataset.extDel), 1); saveState(); applyThemeAndCss(); renderExtensions(vp); };
    });
  }

  function renderDownloads(vp) {
    vp.innerHTML = `
      <div class="internal-page">
        <div class="page-container">
          <h2 style="margin-top:0;">⬇ Downloads</h2>
          <div class="card">
            <div class="row">
              <input class="input" id="dl-url" placeholder="Direkte Download-URL eingeben (https://...)" style="flex:1;" />
              <button class="btn primary" id="dl-start">Herunterladen</button>
            </div>
          </div>
          <div class="card">
            ${state.downloads.length ? state.downloads.map((d) => `
              <div class="between" style="padding:8px 0;border-top:1px solid var(--border);">
                <div><b>${esc(d.name)}</b><div class="muted">${esc(d.url)}</div></div>
                <a class="btn" href="${esc(d.url)}" target="_blank" rel="noopener noreferrer">Öffnen ↗</a>
              </div>`).join("") : '<p class="muted">Noch keine Downloads gestartet.</p>'}
          </div>
        </div>
      </div>`;
    document.getElementById("dl-start").onclick = () => {
      const u = document.getElementById("dl-url").value.trim();
      if (!u) return;
      const name = u.split("/").pop() || "download";
      state.downloads.unshift({ name, url: u, time: new Date().toLocaleTimeString("de-DE") });
      saveState();
      window.open(u, "_blank", "noopener");
      renderDownloads(vp);
    };
  }

  function openDrawer(mode) {
    drawerMode = drawerMode === mode ? null : mode;
    const scrim = document.getElementById("drawer-scrim");
    const drawer = document.getElementById("side-drawer");
    const title = document.getElementById("drawer-title");
    const body = document.getElementById("drawer-body");

    if (!drawerMode) {
      scrim.classList.remove("open");
      drawer.classList.remove("open");
      return;
    }
    scrim.classList.add("open");
    drawer.classList.add("open");

    if (drawerMode === "menu") {
      title.textContent = "ducklingWeb Menü";
      body.innerHTML = `
        <button class="menu-item" id="m-new-tab"><span>＋ Neuer Tab</span><span class="muted">Cmd/Ctrl+T</span></button>
        <button class="menu-item" id="m-incog"><span>🕶 Neuer Privater Tab</span><span class="muted">Shift+N</span></button>
        <button class="menu-item" id="m-group"><span>🗂 Neue Tab-Gruppe</span><span></span></button>
        <button class="menu-item" id="m-reopen"><span>↩ Geschlossenen Tab öffnen</span><span class="muted">${state.recentlyClosed.length}</span></button>
        <button class="menu-item" id="m-bm"><span>★ Lesezeichen &amp; Sessions</span><span></span></button>
        <button class="menu-item" id="m-hist"><span>🕒 Chronik</span><span></span></button>
        <button class="menu-item" id="m-dl"><span>⬇ Downloads</span><span></span></button>
        <button class="menu-item" id="m-ext"><span>🧩 Extension Studio</span><span></span></button>
        <button class="menu-item" id="m-ai"><span>✦ Duckling Side-KI</span><span></span></button>
        <button class="menu-item" id="m-settings"><span>⚙ Einstellungen</span><span></span></button>
        <button class="menu-item" id="m-apple"><span> Apple App-Anleitung</span><span></span></button>`;

      document.getElementById("m-new-tab").onclick = () => { openDrawer(null); openTab("duckling://newtab"); };
      document.getElementById("m-incog").onclick = () => { openDrawer(null); openTab("duckling://newtab", { incognito: true }); };
      document.getElementById("m-group").onclick = () => {
        const name = prompt("Name der Tab-Gruppe:", "Arbeit");
        if (!name) return;
        const colors = ["#00d2ff", "#10b981", "#f59e0b", "#a78bfa", "#f43f5e"];
        const gid = state.nextGroupId++;
        state.groups.push({ id: gid, name, color: colors[gid % colors.length], collapsed: false });
        activeTab().groupId = gid;
        saveState();
        openDrawer(null);
        renderTabs();
      };
      document.getElementById("m-reopen").onclick = () => {
        const last = state.recentlyClosed.shift();
        openDrawer(null);
        if (last) openTab(last.url);
      };
      document.getElementById("m-bm").onclick = () => { openDrawer(null); navigateTab(activeTab(), "duckling://bookmarks"); };
      document.getElementById("m-hist").onclick = () => { openDrawer(null); navigateTab(activeTab(), "duckling://history"); };
      document.getElementById("m-dl").onclick = () => { openDrawer(null); navigateTab(activeTab(), "duckling://downloads"); };
      document.getElementById("m-ext").onclick = () => { openDrawer(null); navigateTab(activeTab(), "duckling://extensions"); };
      document.getElementById("m-ai").onclick = () => { drawerMode = null; openDrawer("ai"); };
      document.getElementById("m-settings").onclick = () => { openDrawer(null); navigateTab(activeTab(), "duckling://settings"); };
      document.getElementById("m-apple").onclick = () => { activeSettingsTab = "apple"; openDrawer(null); navigateTab(activeTab(), "duckling://settings"); };
    } else if (drawerMode === "ai") {
      title.textContent = "✦ Duckling Side-KI";
      body.innerHTML = `
        <div class="row">
          <a class="btn" href="https://gemini.google.com/app" target="_blank" rel="noopener">Gemini Web ↗</a>
          <a class="btn" href="https://duck.ai" target="_blank" rel="noopener">Duck.ai ↗</a>
          <a class="btn" href="https://chatgpt.com" target="_blank" rel="noopener">ChatGPT ↗</a>
          <a class="btn" href="https://claude.ai" target="_blank" rel="noopener">Claude ↗</a>
        </div>
        <div class="ai-chat-log" id="ai-chat-log">
          ${state.aiChat.length ? state.aiChat.map((m) => `<div class="ai-msg ${m.role}">${esc(m.text)}</div>`).join("") : '<div class="muted">Stelle eine Frage an die Gemini Direct API (API-Key unter Einstellungen → Suche &amp; KI hinterlegen).</div>'}
        </div>
        <div class="row">
          <input class="input" id="ai-prompt-input" placeholder="Frage an Duckling KI..." style="flex:1;" />
          <button class="btn primary" id="ai-send-btn">Senden</button>
        </div>`;

      const send = async () => {
        const inp = document.getElementById("ai-prompt-input");
        const promptText = inp.value.trim();
        if (!promptText) return;
        inp.value = "";
        state.aiChat.push({ role: "user", text: promptText });
        drawerMode = null;
        openDrawer("ai");

        const key = state.settings.geminiApiKey;
        if (!key) {
          state.aiChat.push({ role: "assistant", text: "Bitte hinterlege zuerst deinen kostenlosen Gemini API-Key unter Einstellungen → Suche & KI (bleibt 100 % lokal)." });
          saveState();
          drawerMode = null;
          openDrawer("ai");
          return;
        }
        try {
          const model = state.settings.geminiModel || "gemini-2.5-flash";
          const resp = await fetch(`https://generativelanguage.googleapis.com/v1beta/models/${encodeURIComponent(model)}:generateContent?key=${encodeURIComponent(key)}`, {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ contents: [{ parts: [{ text: promptText }] }] })
          });
          const data = await resp.json();
          const answer = data?.candidates?.[0]?.content?.parts?.[0]?.text || data?.error?.message || "Keine Antwort erhalten.";
          state.aiChat.push({ role: "assistant", text: answer });
        } catch (err) {
          state.aiChat.push({ role: "assistant", text: "Netzwerkfehler zur Gemini API: " + err.message });
        }
        saveState();
        drawerMode = null;
        openDrawer("ai");
      };
      document.getElementById("ai-send-btn").onclick = send;
      document.getElementById("ai-prompt-input").addEventListener("keydown", (e) => { if (e.key === "Enter") send(); });
    }
  }

  function renderAll() {
    applyThemeAndCss();
    renderTabs();
    renderBookmarksBar();
    syncOmnibox();
    renderViewport();
  }

  // Event wiring
  const omnibox = document.getElementById("omnibox");
  const suggBox = document.getElementById("omnibox-suggestions");

  omnibox.addEventListener("input", () => {
    const q = omnibox.value.trim().toLowerCase();
    if (!q) { suggBox.classList.remove("open"); return; }
    const items = [];
    for (const b of state.bookmarks) {
      if (b.title.toLowerCase().includes(q) || b.url.toLowerCase().includes(q)) {
        items.push({ title: "★ " + b.title, url: b.url });
      }
    }
    for (const h of state.history.slice(0, 10)) {
      if (h.title.toLowerCase().includes(q) || h.url.toLowerCase().includes(q)) {
        items.push({ title: "🕒 " + h.title, url: h.url });
      }
    }
    if (!items.length) { suggBox.classList.remove("open"); return; }
    suggBox.innerHTML = items.slice(0, 6).map((it) => `
      <div class="sugg-row" data-sugg-url="${esc(it.url)}">
        <div style="min-width:0;">
          <div class="sugg-title">${esc(it.title)}</div>
          <div class="sugg-url">${esc(it.url)}</div>
        </div>
      </div>`).join("");
    suggBox.classList.add("open");
    suggBox.querySelectorAll("[data-sugg-url]").forEach((row) => {
      row.onmousedown = () => {
        suggBox.classList.remove("open");
        navigateTab(activeTab(), row.dataset.suggUrl);
      };
    });
  });

  omnibox.addEventListener("blur", () => setTimeout(() => suggBox.classList.remove("open"), 150));
  omnibox.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      suggBox.classList.remove("open");
      navigateTab(activeTab(), omnibox.value);
      omnibox.blur();
    }
  });

  document.getElementById("btn-back").onclick = () => {
    const t = activeTab();
    if (t.backStack && t.backStack.length) {
      t.forwardStack = t.forwardStack || [];
      t.forwardStack.push(t.url);
      navigateTab(t, t.backStack.pop(), false);
    }
  };
  document.getElementById("btn-forward").onclick = () => {
    const t = activeTab();
    if (t.forwardStack && t.forwardStack.length) {
      t.backStack = t.backStack || [];
      t.backStack.push(t.url);
      navigateTab(t, t.forwardStack.pop(), false);
    }
  };
  document.getElementById("btn-reload").onclick = () => renderViewport();
  document.getElementById("btn-home").onclick = () => navigateTab(activeTab(), state.settings.homepage || "duckling://newtab");
  document.getElementById("btn-bookmark").onclick = () => {
    const t = activeTab();
    const idx = state.bookmarks.findIndex((b) => b.url === t.url);
    if (idx >= 0) state.bookmarks.splice(idx, 1);
    else state.bookmarks.push({ id: "bm-" + Date.now(), title: t.title, url: t.url });
    saveState();
    renderAll();
  };
  document.getElementById("btn-shield").onclick = () => { activeSettingsTab = "privacy"; navigateTab(activeTab(), "duckling://settings"); };
  document.getElementById("btn-ai").onclick = () => openDrawer("ai");
  document.getElementById("btn-ext").onclick = () => navigateTab(activeTab(), "duckling://extensions");
  document.getElementById("btn-account").onclick = () => { activeSettingsTab = "account"; navigateTab(activeTab(), "duckling://settings"); };
  document.getElementById("btn-menu").onclick = () => openDrawer("menu");
  document.getElementById("drawer-close").onclick = () => openDrawer(null);
  document.getElementById("drawer-scrim").onclick = () => openDrawer(null);

  window.addEventListener("keydown", (e) => {
    const mod = e.metaKey || e.ctrlKey;
    if (!mod) return;
    if (e.shiftKey && e.key.toLowerCase() === "t") {
      e.preventDefault();
      const last = state.recentlyClosed.shift();
      if (last) openTab(last.url);
    } else if (e.shiftKey && e.key.toLowerCase() === "n") {
      e.preventDefault();
      openTab("duckling://newtab", { incognito: true });
    } else if (e.shiftKey && e.key.toLowerCase() === "a") {
      e.preventDefault();
      openDrawer("ai");
    } else if (e.key.toLowerCase() === "t") {
      e.preventDefault();
      openTab("duckling://newtab");
    } else if (e.key.toLowerCase() === "w") {
      e.preventDefault();
      closeTab(activeTab().id);
    } else if (e.key.toLowerCase() === "l") {
      e.preventDefault();
      omnibox.focus();
      omnibox.select();
    } else if (e.key === ",") {
      e.preventDefault();
      navigateTab(activeTab(), "duckling://settings");
    }
  });

  if ("serviceWorker" in navigator) {
    window.addEventListener("load", () => {
      navigator.serviceWorker.register("./sw.js").catch(() => {});
    });
  }

  renderAll();
})();
