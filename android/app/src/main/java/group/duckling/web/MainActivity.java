package group.duckling.web;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;
import android.util.DisplayMetrics;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.webkit.CookieManager;
import android.webkit.DownloadListener;
import android.webkit.JavascriptInterface;
import android.webkit.PermissionRequest;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebStorage;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayInputStream;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;

public class MainActivity extends Activity {
    private static final int FILE_CHOOSER_REQ = 4201;

    private static final String MOBILE_UA =
            "Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";
    private static final String DESKTOP_UA =
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

    private FrameLayout rootLayout;
    private FrameLayout tabContainer;
    private View drawerBackdropView;
    private WebView chromeWebView;
    private FrameLayout rightPanelOverlay;
    private WebView menuWebView;
    private LinearLayout aiPanelContainer;
    private WebView aiHeaderWebView;
    private WebView aiWebView;
    private FrameLayout fullscreenVideoContainer;
    private View customVideoView;
    private WebChromeClient.CustomViewCallback customViewCallback;

    private final Map<Long, WebView> tabViews = new HashMap<>();
    private long activeTabId = 0;
    private String currentRightPanel = "none";
    private String currentAiLoadedUrl = "";

    private boolean showBookmarksBar = false;
    private boolean compactTabs = false;
    private boolean cyanFrame = true;
    private double drawerHeightDp = 0.0;

    private ValueCallback<Uri[]> pendingFileCallback;
    private final Handler mainHandler = new Handler(Looper.getMainLooper());

    private final Runnable pollRunnable = new Runnable() {
        @Override
        public void run() {
            try {
                String cmdsJson = NativeBridge.nativePollCommands();
                dispatchCommands(cmdsJson);
            } catch (Throwable ignored) {
            }
            mainHandler.postDelayed(this, 320);
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        Window win = getWindow();
        if (win != null) {
            int barBg = Color.parseColor("#0C121E");
            win.setStatusBarColor(barBg);
            win.setNavigationBarColor(barBg);
        }

        WebView.setWebContentsDebuggingEnabled(true);

        rootLayout = new FrameLayout(this);
        rootLayout.setBackgroundColor(Color.parseColor("#0C121E"));

        // Handle Android 15 (targetSdk 35) mandatory edge-to-edge status bar, cutout, nav bar & IME insets
        rootLayout.setOnApplyWindowInsetsListener((v, insets) -> {
            if (fullscreenVideoContainer != null && fullscreenVideoContainer.getVisibility() == View.VISIBLE) {
                v.setPadding(0, 0, 0, 0);
                return insets;
            }
            int left;
            int top;
            int right;
            int bottom;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                Insets ime = insets.getInsets(WindowInsets.Type.ime());
                left = bars.left;
                top = bars.top;
                right = bars.right;
                bottom = Math.max(bars.bottom, ime.bottom);
            } else {
                left = insets.getSystemWindowInsetLeft();
                top = insets.getSystemWindowInsetTop();
                right = insets.getSystemWindowInsetRight();
                bottom = insets.getSystemWindowInsetBottom();
            }
            v.setPadding(left, top, right, bottom);
            return insets;
        });

        // 1. Tab WebViews stack (padded below base chrome height)
        tabContainer = new FrameLayout(this);
        FrameLayout.LayoutParams tabLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        );
        tabLp.topMargin = dpToPx(calcBaseChromeDp());
        rootLayout.addView(tabContainer, tabLp);

        // 2. Outside-tap backdrop when a top chrome drawer (Suggestions / Shield / Tab Menu / Account) is open
        drawerBackdropView = new View(this);
        drawerBackdropView.setVisibility(View.GONE);
        drawerBackdropView.setBackgroundColor(Color.parseColor("#55000000"));
        drawerBackdropView.setOnClickListener(v -> {
            if (chromeWebView != null) {
                chromeWebView.evaluateJavascript("window.__duckling && window.__duckling.closeDrawer();", null);
            }
        });
        FrameLayout.LayoutParams drawerBgLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        );
        drawerBgLp.topMargin = dpToPx(calcBaseChromeDp());
        rootLayout.addView(drawerBackdropView, drawerBgLp);

        // 3. Right Panel Overlay (Side-Menu or Side-AI)
        rightPanelOverlay = new FrameLayout(this);
        rightPanelOverlay.setVisibility(View.GONE);
        rightPanelOverlay.setBackgroundColor(Color.parseColor("#99000000"));
        rightPanelOverlay.setOnClickListener(v -> {
            String cmds = NativeBridge.nativeHandleIpc("chrome", 0, "{\"cmd\":\"close_right_panel\"}");
            dispatchCommands(cmds);
        });
        FrameLayout.LayoutParams overlayLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        );
        overlayLp.topMargin = dpToPx(calcBaseChromeDp());
        rootLayout.addView(rightPanelOverlay, overlayLp);

        // 4. Top Chrome Bar + Expandable Omnibox / Tab Switcher / Account Drawer
        chromeWebView = createConfiguredWebView("chrome", 0, false, false);
        chromeWebView.setBackgroundColor(Color.TRANSPARENT);
        FrameLayout.LayoutParams chromeLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dpToPx(calcBaseChromeDp())
        );
        chromeLp.gravity = Gravity.TOP;
        rootLayout.addView(chromeWebView, chromeLp);

        // 5. HTML5 Fullscreen Video Layer (YouTube / Netflix / Twitch)
        fullscreenVideoContainer = new FrameLayout(this);
        fullscreenVideoContainer.setBackgroundColor(Color.BLACK);
        fullscreenVideoContainer.setVisibility(View.GONE);
        rootLayout.addView(fullscreenVideoContainer, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        ));

        setContentView(rootLayout);
        rootLayout.requestApplyInsets();

        File dataDir = new File(getFilesDir(), "ducklingweb");
        File dlDir = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
        if (dlDir == null) {
            dlDir = new File(dataDir, "downloads");
        }

        String initCmds = NativeBridge.nativeInit(dataDir.getAbsolutePath(), dlDir.getAbsolutePath());
        chromeWebView.loadUrl("https://duckling.app/chrome");
        dispatchCommands(initCmds);

        handleIncomingIntent(getIntent());
        mainHandler.postDelayed(pollRunnable, 350);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleIncomingIntent(intent);
    }

    private void handleIncomingIntent(Intent intent) {
        if (intent == null) return;
        String action = intent.getAction();
        Uri data = intent.getData();
        if (Intent.ACTION_VIEW.equals(action) && data != null) {
            String url = data.toString();
            if (!url.isEmpty()) {
                String cmds = NativeBridge.nativeOnExternalIntentUrl(url);
                dispatchCommands(cmds);
            }
        }
    }

    private int calcBaseChromeDp() {
        int accent = cyanFrame ? 2 : 0;
        int tabs = compactTabs ? 34 : 38;
        int navbar = 48;
        int bm = showBookmarksBar ? 32 : 0;
        return accent + tabs + navbar + bm;
    }

    private void updateLayoutBounds() {
        int basePx = dpToPx(calcBaseChromeDp());
        int totalChromePx = dpToPx(calcBaseChromeDp() + (int) Math.ceil(drawerHeightDp));

        FrameLayout.LayoutParams tabLp = (FrameLayout.LayoutParams) tabContainer.getLayoutParams();
        if (tabLp.topMargin != basePx) {
            tabLp.topMargin = basePx;
            tabContainer.setLayoutParams(tabLp);
        }

        FrameLayout.LayoutParams overlayLp = (FrameLayout.LayoutParams) rightPanelOverlay.getLayoutParams();
        if (overlayLp.topMargin != basePx) {
            overlayLp.topMargin = basePx;
            rightPanelOverlay.setLayoutParams(overlayLp);
        }

        FrameLayout.LayoutParams chromeLp = (FrameLayout.LayoutParams) chromeWebView.getLayoutParams();
        if (chromeLp.height != totalChromePx) {
            chromeLp.height = totalChromePx;
            chromeWebView.setLayoutParams(chromeLp);
        }

        if (drawerBackdropView != null) {
            boolean showBackdrop = drawerHeightDp > 1.0;
            FrameLayout.LayoutParams bgLp = (FrameLayout.LayoutParams) drawerBackdropView.getLayoutParams();
            if (bgLp.topMargin != totalChromePx) {
                bgLp.topMargin = totalChromePx;
                drawerBackdropView.setLayoutParams(bgLp);
            }
            drawerBackdropView.setVisibility(showBackdrop ? View.VISIBLE : View.GONE);
        }
    }

    private int dpToPx(int dp) {
        DisplayMetrics dm = getResources().getDisplayMetrics();
        return Math.max(1, Math.round(dp * dm.density));
    }

    private int computeSidePanelWidthPx(boolean isAi) {
        DisplayMetrics dm = getResources().getDisplayMetrics();
        int screenW = dm.widthPixels;
        int desiredDp = isAi ? 390 : 300;
        int desiredPx = Math.round(desiredDp * dm.density);
        if (screenW < dpToPx(520)) {
            return Math.min(screenW, Math.round(screenW * 0.92f));
        }
        return Math.min(desiredPx, Math.round(screenW * 0.85f));
    }

    @SuppressLint({"SetJavaScriptEnabled", "JavascriptInterface"})
    private WebView createConfiguredWebView(final String role, final long tabId, final boolean incognito, boolean desktopMode) {
        final WebView wv = new WebView(this);
        WebSettings s = wv.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setDatabaseEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setAllowFileAccess(true);
        s.setAllowContentAccess(true);
        s.setJavaScriptCanOpenWindowsAutomatically(true);
        s.setSupportMultipleWindows(true);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE);

        if ("tab".equals(role) || "ai".equals(role)) {
            s.setSupportZoom(true);
            s.setBuiltInZoomControls(true);
            s.setDisplayZoomControls(false);
            s.setUseWideViewPort(true);
            s.setLoadWithOverviewMode(true);
            s.setUserAgentString(desktopMode ? DESKTOP_UA : MOBILE_UA);
        } else {
            s.setSupportZoom(false);
            s.setBuiltInZoomControls(false);
        }

        if (incognito) {
            s.setCacheMode(WebSettings.LOAD_NO_CACHE);
            s.setSaveFormData(false);
        } else {
            s.setCacheMode(WebSettings.LOAD_DEFAULT);
        }

        CookieManager cm = CookieManager.getInstance();
        cm.setAcceptCookie(true);
        cm.setAcceptThirdPartyCookies(wv, !incognito);

        wv.addJavascriptInterface(new Object() {
            @JavascriptInterface
            public void postMessage(final String payload) {
                mainHandler.post(() -> {
                    String cmds = NativeBridge.nativeHandleIpc(role, tabId, payload != null ? payload : "");
                    dispatchCommands(cmds);
                });
            }
        }, "DucklingBridge");

        wv.setWebViewClient(new WebViewClient() {
            @Override
            public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
                Uri uri = request.getUrl();
                if (uri == null) return null;
                String raw = uri.toString();
                String host = uri.getHost() != null ? uri.getHost().toLowerCase() : "";
                String scheme = uri.getScheme() != null ? uri.getScheme().toLowerCase() : "";

                if ("duckling".equals(scheme) || "duckling.app".equals(host)) {
                    return serveInternalResource(raw);
                }

                if ("tab".equals(role) && !request.isForMainFrame()) {
                    try {
                        String decisionStr = NativeBridge.nativeCheckNavigation(tabId, raw, false);
                        if (decisionStr != null && decisionStr.contains("\"block\"")) {
                            mainHandler.post(() -> dispatchCommands(NativeBridge.nativePollCommands()));
                            return new WebResourceResponse(
                                    "text/plain",
                                    "UTF-8",
                                    204,
                                    "Blocked by Duckling Shield",
                                    new HashMap<>(),
                                    new ByteArrayInputStream(new byte[0])
                            );
                        }
                    } catch (Throwable ignored) {
                    }
                }
                return null;
            }

            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                Uri uri = request.getUrl();
                if (uri == null) return false;
                String raw = uri.toString();
                String scheme = uri.getScheme() != null ? uri.getScheme().toLowerCase() : "";

                if ("duckling".equals(scheme)) {
                    String route = raw.replaceFirst("^duckling://(app/)?", "");
                    if (route.isEmpty()) route = "newtab";
                    view.loadUrl("https://duckling.app/" + route);
                    return true;
                }

                if (!"http".equals(scheme) && !"https".equals(scheme)
                        && !"about".equals(scheme) && !"data".equals(scheme)
                        && !"blob".equals(scheme) && !"javascript".equals(scheme)) {
                    try {
                        Intent ext = new Intent(Intent.ACTION_VIEW, uri);
                        startActivity(ext);
                    } catch (ActivityNotFoundException ignored) {
                    }
                    return true;
                }

                if ("tab".equals(role) && request.isForMainFrame()) {
                    try {
                        String decisionJson = NativeBridge.nativeCheckNavigation(tabId, raw, true);
                        JSONObject obj = new JSONObject(decisionJson);
                        String act = obj.optString("action", "allow");
                        dispatchCommands(NativeBridge.nativePollCommands());
                        if ("block".equals(act)) {
                            return true;
                        } else if ("redirect".equals(act)) {
                            String toUrl = obj.optString("url", "");
                            if (!toUrl.isEmpty()) {
                                view.loadUrl(toUrl);
                                return true;
                            }
                        }
                    } catch (Throwable ignored) {
                    }
                }
                return false;
            }

            @Override
            public void onPageStarted(WebView view, String url, Bitmap favicon) {
                super.onPageStarted(view, url, favicon);
                if ("tab".equals(role) && url != null) {
                    String cmds = NativeBridge.nativeOnPageLoad(tabId, true, url);
                    dispatchCommands(cmds);
                }
            }

            @Override
            public void onPageFinished(WebView view, String url) {
                super.onPageFinished(view, url);
                if ("tab".equals(role) && url != null) {
                    String cmds = NativeBridge.nativeOnPageLoad(tabId, false, url);
                    dispatchCommands(cmds);
                }
            }
        });

        wv.setWebChromeClient(new WebChromeClient() {
            @Override
            public void onReceivedTitle(WebView view, String title) {
                super.onReceivedTitle(view, title);
                if ("tab".equals(role) && title != null) {
                    String cmds = NativeBridge.nativeOnTitleChanged(tabId, title);
                    dispatchCommands(cmds);
                }
            }

            @Override
            public boolean onCreateWindow(WebView view, boolean isDialog, boolean isUserGesture, Message resultMsg) {
                WebView tempView = new WebView(MainActivity.this);
                tempView.setWebViewClient(new WebViewClient() {
                    @Override
                    public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest req) {
                        if (req != null && req.getUrl() != null) {
                            String target = req.getUrl().toString();
                            String cmds = NativeBridge.nativeOnNewWindowRequest(tabId, target);
                            dispatchCommands(cmds);
                        }
                        v.destroy();
                        return true;
                    }
                });
                WebView.WebViewTransport transport = (WebView.WebViewTransport) resultMsg.obj;
                transport.setWebView(tempView);
                resultMsg.sendToTarget();
                return true;
            }

            @Override
            public boolean onShowFileChooser(WebView webView, ValueCallback<Uri[]> filePathCallback, FileChooserParams fileChooserParams) {
                if (pendingFileCallback != null) {
                    pendingFileCallback.onReceiveValue(null);
                }
                pendingFileCallback = filePathCallback;
                try {
                    Intent intent = fileChooserParams.createIntent();
                    startActivityForResult(intent, FILE_CHOOSER_REQ);
                } catch (ActivityNotFoundException e) {
                    pendingFileCallback = null;
                    return false;
                }
                return true;
            }

            @Override
            public void onShowCustomView(View view, CustomViewCallback callback) {
                if (customVideoView != null) {
                    callback.onCustomViewHidden();
                    return;
                }
                customVideoView = view;
                customViewCallback = callback;
                fullscreenVideoContainer.addView(view, new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT
                ));
                fullscreenVideoContainer.setVisibility(View.VISIBLE);
            }

            @Override
            public void onHideCustomView() {
                if (customVideoView == null) return;
                fullscreenVideoContainer.setVisibility(View.GONE);
                fullscreenVideoContainer.removeView(customVideoView);
                customVideoView = null;
                if (customViewCallback != null) {
                    customViewCallback.onCustomViewHidden();
                    customViewCallback = null;
                }
            }

            @Override
            public void onPermissionRequest(PermissionRequest request) {
                // Enable Encrypted Media Extensions (EME / Widevine DRM) for Netflix, Spotify, Disney+
                String[] resources = request.getResources();
                for (String r : resources) {
                    if (PermissionRequest.RESOURCE_PROTECTED_MEDIA_ID.equals(r)) {
                        request.grant(new String[]{PermissionRequest.RESOURCE_PROTECTED_MEDIA_ID});
                        return;
                    }
                }
                request.deny();
            }
        });

        if ("tab".equals(role)) {
            wv.setDownloadListener(new DownloadListener() {
                @Override
                public void onDownloadStart(String url, String userAgent, String contentDisposition, String mimetype, long contentLength) {
                    if (url == null || url.isEmpty()) return;
                    String suggested = URLUtil.guessFileName(url, contentDisposition, mimetype);
                    Toast.makeText(MainActivity.this, "Download gestartet: " + suggested, Toast.LENGTH_SHORT).show();
                    String cmds = NativeBridge.nativeOnDownloadRequested(url, suggested != null ? suggested : "");
                    dispatchCommands(cmds);
                }
            });
        }

        return wv;
    }

    private WebResourceResponse serveInternalResource(String url) {
        byte[] packed = NativeBridge.nativeResolveInternalUrl(url);
        if (packed == null || packed.length == 0) {
            return new WebResourceResponse("text/plain", "UTF-8", new ByteArrayInputStream(new byte[0]));
        }
        int nl1 = -1;
        int nl2 = -1;
        for (int i = 0; i < packed.length; i++) {
            if (packed[i] == (byte) '\n') {
                if (nl1 == -1) nl1 = i;
                else {
                    nl2 = i;
                    break;
                }
            }
        }
        if (nl1 <= 0 || nl2 <= nl1) {
            return new WebResourceResponse("text/plain", "UTF-8", new ByteArrayInputStream(packed));
        }

        int status = 200;
        try {
            status = Integer.parseInt(new String(packed, 0, nl1, StandardCharsets.UTF_8).trim());
        } catch (NumberFormatException ignored) {
        }
        String mime = new String(packed, nl1 + 1, nl2 - nl1 - 1, StandardCharsets.UTF_8).trim();
        int bodyOffset = nl2 + 1;
        int bodyLen = packed.length - bodyOffset;

        Map<String, String> headers = new HashMap<>();
        headers.put("Access-Control-Allow-Origin", "*");
        headers.put("Cache-Control", "no-store");

        String reason = status == 200 ? "OK" : "Not Found";
        return new WebResourceResponse(
                mime,
                mime.startsWith("text/") ? "UTF-8" : null,
                status,
                reason,
                headers,
                new ByteArrayInputStream(packed, bodyOffset, Math.max(0, bodyLen))
        );
    }

    private void dispatchCommands(String jsonStr) {
        if (jsonStr == null || jsonStr.isEmpty() || "[]".equals(jsonStr)) return;
        try {
            JSONArray arr = new JSONArray(jsonStr);
            for (int i = 0; i < arr.length(); i++) {
                JSONObject cmd = arr.getJSONObject(i);
                executeCommand(cmd);
            }
        } catch (Throwable ignored) {
        }
    }

    private void executeCommand(JSONObject cmd) {
        String op = cmd.optString("op", "");
        switch (op) {
            case "create_tab_view": {
                long tabId = cmd.optLong("tab_id");
                String url = cmd.optString("url", "https://duckling.app/newtab");
                boolean incognito = cmd.optBoolean("incognito", false);
                boolean desktop = cmd.optBoolean("desktop_mode", false);
                boolean activate = cmd.optBoolean("activate", true);

                WebView existing = tabViews.remove(tabId);
                if (existing != null) {
                    tabContainer.removeView(existing);
                    existing.destroy();
                }

                WebView wv = createConfiguredWebView("tab", tabId, incognito, desktop);
                tabViews.put(tabId, wv);
                tabContainer.addView(wv, new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT
                ));
                wv.loadUrl(url);

                if (activate || activeTabId == 0) {
                    setActiveTabView(tabId);
                } else {
                    wv.setVisibility(View.GONE);
                }
                break;
            }
            case "activate_tab_view": {
                long tabId = cmd.optLong("tab_id");
                setActiveTabView(tabId);
                break;
            }
            case "close_tab_view": {
                long tabId = cmd.optLong("tab_id");
                boolean clearIncog = cmd.optBoolean("clear_incognito", false);
                WebView wv = tabViews.remove(tabId);
                if (wv != null) {
                    tabContainer.removeView(wv);
                    if (clearIncog) {
                        wv.clearCache(true);
                        wv.clearHistory();
                        wv.clearFormData();
                    }
                    wv.destroy();
                }
                break;
            }
            case "sleep_tab_view": {
                long tabId = cmd.optLong("tab_id");
                WebView wv = tabViews.remove(tabId);
                if (wv != null) {
                    tabContainer.removeView(wv);
                    wv.destroy();
                }
                break;
            }
            case "load_tab_url": {
                long tabId = cmd.optLong("tab_id");
                String url = cmd.optString("url", "");
                WebView wv = tabViews.get(tabId);
                if (wv != null && !url.isEmpty()) {
                    wv.loadUrl(url);
                }
                break;
            }
            case "tab_nav_action": {
                long tabId = cmd.optLong("tab_id");
                String action = cmd.optString("action", "");
                WebView wv = tabViews.get(tabId);
                if (wv != null) {
                    if ("back".equals(action) && wv.canGoBack()) wv.goBack();
                    else if ("forward".equals(action) && wv.canGoForward()) wv.goForward();
                    else if ("reload".equals(action)) wv.reload();
                    else if ("stop".equals(action)) wv.stopLoading();
                }
                break;
            }
            case "set_tab_zoom": {
                long tabId = cmd.optLong("tab_id");
                double zoom = cmd.optDouble("zoom", 1.0);
                WebView wv = tabViews.get(tabId);
                if (wv != null) {
                    int textZoom = Math.max(50, Math.min(250, (int) Math.round(zoom * 100.0)));
                    wv.getSettings().setTextZoom(textZoom);
                }
                break;
            }
            case "set_desktop_mode": {
                long tabId = cmd.optLong("tab_id");
                boolean enabled = cmd.optBoolean("enabled", false);
                WebView wv = tabViews.get(tabId);
                if (wv != null) {
                    wv.getSettings().setUserAgentString(enabled ? DESKTOP_UA : MOBILE_UA);
                    wv.reload();
                }
                break;
            }
            case "eval_view": {
                String view = cmd.optString("view", "");
                long tabId = cmd.optLong("tab_id", 0);
                String script = cmd.optString("script", "");
                if (script.isEmpty()) break;

                WebView target = null;
                if ("chrome".equals(view)) target = chromeWebView;
                else if ("menu".equals(view)) target = menuWebView;
                else if ("aiheader".equals(view)) target = aiHeaderWebView;
                else if ("ai".equals(view)) target = aiWebView;
                else if ("tab".equals(view)) target = tabViews.get(tabId);

                if (target != null) {
                    target.evaluateJavascript(script, null);
                }
                break;
            }
            case "set_right_panel": {
                String mode = cmd.optString("mode", "none");
                String aiUrl = cmd.isNull("ai_url") ? null : cmd.optString("ai_url", null);
                applyRightPanel(mode, aiUrl);
                break;
            }
            case "set_chrome_drawer_height": {
                drawerHeightDp = Math.max(0.0, cmd.optDouble("height", 0.0));
                updateLayoutBounds();
                break;
            }
            case "update_chrome_layout": {
                showBookmarksBar = cmd.optBoolean("show_bookmarks_bar", false);
                compactTabs = cmd.optBoolean("compact_tabs", false);
                cyanFrame = cmd.optBoolean("cyan_frame", true);
                updateLayoutBounds();
                break;
            }
            case "open_external_file": {
                String path = cmd.optString("path", "");
                boolean reveal = cmd.optBoolean("reveal", false);
                if (!path.isEmpty()) {
                    File f = new File(path);
                    if (!f.exists() || !f.isFile()) {
                        Toast.makeText(this, "Datei nicht gefunden: " + f.getName(), Toast.LENGTH_SHORT).show();
                        break;
                    }
                    try {
                        Uri contentUri = DownloadFileProvider.uriForFile(f);
                        String mime = DownloadFileProvider.guessMimeType(f);
                        if (reveal) {
                            Intent shareIntent = new Intent(Intent.ACTION_SEND);
                            shareIntent.setType(mime);
                            shareIntent.putExtra(Intent.EXTRA_STREAM, contentUri);
                            shareIntent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                            startActivity(Intent.createChooser(shareIntent, "Datei teilen / speichern: " + f.getName()));
                        } else {
                            Intent viewIntent = new Intent(Intent.ACTION_VIEW);
                            viewIntent.setDataAndType(contentUri, mime);
                            viewIntent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
                            startActivity(Intent.createChooser(viewIntent, "Öffnen mit"));
                        }
                    } catch (Throwable ex) {
                        try {
                            Intent dlIntent = new Intent(android.app.DownloadManager.ACTION_VIEW_DOWNLOADS);
                            startActivity(dlIntent);
                        } catch (Throwable ignored) {
                            Toast.makeText(this, "Gespeichert unter: " + f.getAbsolutePath(), Toast.LENGTH_LONG).show();
                        }
                    }
                }
                break;
            }
            case "share_url": {
                String title = cmd.optString("title", "ducklingWeb");
                String url = cmd.optString("url", "");
                if (!url.isEmpty()) {
                    Intent sendIntent = new Intent(Intent.ACTION_SEND);
                    sendIntent.setType("text/plain");
                    sendIntent.putExtra(Intent.EXTRA_SUBJECT, title);
                    sendIntent.putExtra(Intent.EXTRA_TEXT, url);
                    startActivity(Intent.createChooser(sendIntent, "Link teilen"));
                }
                break;
            }
            case "harvest_clerk_cookies": {
                boolean isInitialLink = cmd.optBoolean("is_initial_link", false);
                long sourceTabId = cmd.optLong("source_tab_id", 0);
                try {
                    CookieManager cm = CookieManager.getInstance();
                    cm.flush();
                    String ck = cm.getCookie("https://clerk.ducklingos.me/");
                    if (ck == null || ck.isEmpty()) {
                        ck = cm.getCookie("https://accounts.ducklingos.me/");
                    }
                    String nextCmds = NativeBridge.nativeOnClerkCookies(
                            sourceTabId,
                            ck != null ? ck : "",
                            isInitialLink
                    );
                    dispatchCommands(nextCmds);
                } catch (Throwable ignored) {
                }
                break;
            }
        }
    }

    private void setActiveTabView(long tabId) {
        activeTabId = tabId;
        for (Map.Entry<Long, WebView> entry : tabViews.entrySet()) {
            boolean show = entry.getKey() == tabId;
            entry.getValue().setVisibility(show ? View.VISIBLE : View.GONE);
        }
    }

    private void applyRightPanel(String mode, String aiUrl) {
        currentRightPanel = mode;
        rightPanelOverlay.removeAllViews();

        if ("none".equals(mode)) {
            rightPanelOverlay.setVisibility(View.GONE);
            return;
        }

        if ("menu".equals(mode)) {
            if (menuWebView == null) {
                menuWebView = createConfiguredWebView("menu", 0, false, false);
                menuWebView.loadUrl("https://duckling.app/sidemenu");
            }
            FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                    computeSidePanelWidthPx(false),
                    ViewGroup.LayoutParams.MATCH_PARENT
            );
            lp.gravity = Gravity.END;
            rightPanelOverlay.addView(menuWebView, lp);
            rightPanelOverlay.setVisibility(View.VISIBLE);
        } else if ("ai".equals(mode)) {
            if (aiPanelContainer == null) {
                aiPanelContainer = new LinearLayout(this);
                aiPanelContainer.setOrientation(LinearLayout.VERTICAL);
                aiPanelContainer.setClickable(true);

                aiHeaderWebView = createConfiguredWebView("aiheader", 0, false, false);
                aiHeaderWebView.loadUrl("https://duckling.app/aiheader");
                aiPanelContainer.addView(aiHeaderWebView, new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        dpToPx(42)
                ));

                aiWebView = createConfiguredWebView("ai", 0, false, false);
                LinearLayout.LayoutParams bodyLp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        0,
                        1.0f
                );
                aiPanelContainer.addView(aiWebView, bodyLp);
            }
            if (aiUrl != null && !aiUrl.isEmpty() && !aiUrl.equals(currentAiLoadedUrl)) {
                currentAiLoadedUrl = aiUrl;
                aiWebView.loadUrl(aiUrl);
            }
            FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                    computeSidePanelWidthPx(true),
                    ViewGroup.LayoutParams.MATCH_PARENT
            );
            lp.gravity = Gravity.END;
            rightPanelOverlay.addView(aiPanelContainer, lp);
            rightPanelOverlay.setVisibility(View.VISIBLE);
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == FILE_CHOOSER_REQ) {
            if (pendingFileCallback != null) {
                Uri[] results = WebChromeClient.FileChooserParams.parseResult(resultCode, data);
                pendingFileCallback.onReceiveValue(results);
                pendingFileCallback = null;
            }
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (customVideoView != null) {
            if (customViewCallback != null) {
                customViewCallback.onCustomViewHidden();
            }
            fullscreenVideoContainer.setVisibility(View.GONE);
            fullscreenVideoContainer.removeView(customVideoView);
            customVideoView = null;
            return;
        }
        if (!"none".equals(currentRightPanel)) {
            String cmds = NativeBridge.nativeHandleIpc("chrome", 0, "{\"cmd\":\"close_right_panel\"}");
            dispatchCommands(cmds);
            return;
        }
        if (drawerHeightDp > 1.0) {
            chromeWebView.evaluateJavascript("window.__duckling && window.__duckling.closeDrawer();", null);
            return;
        }
        WebView activeView = tabViews.get(activeTabId);
        if (activeView != null && activeView.canGoBack()) {
            activeView.goBack();
            return;
        }
        super.onBackPressed();
    }

    @Override
    protected void onDestroy() {
        mainHandler.removeCallbacks(pollRunnable);
        try {
            NativeBridge.nativeOnAppClosing();
        } catch (Throwable ignored) {
        }
        super.onDestroy();
    }
}
