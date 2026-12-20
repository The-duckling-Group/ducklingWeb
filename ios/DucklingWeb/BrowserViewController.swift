import UIKit
import WebKit

private let MOBILE_UA = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1"
private let DESKTOP_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15"

final class DucklingSchemeHandler: NSObject, WKURLSchemeHandler {
    func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url else {
            urlSchemeTask.didFailWithError(NSError(domain: "duckling", code: 400))
            return
        }
        let resolved = NativeBridge.resolveInternalUrl(url.absoluteString)
        let headers: [String: String] = [
            "Content-Type": resolved.mime + (resolved.mime.hasPrefix("text/") ? "; charset=utf-8" : ""),
            "Content-Length": "\(resolved.body.count)",
            "Cache-Control": "no-store"
        ]
        if let resp = HTTPURLResponse(url: url, statusCode: resolved.status, httpVersion: "HTTP/1.1", headerFields: headers) {
            urlSchemeTask.didReceive(resp)
            urlSchemeTask.didReceive(resolved.body)
            urlSchemeTask.didFinish()
        } else {
            urlSchemeTask.didFailWithError(NSError(domain: "duckling", code: 500))
        }
    }

    func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) {}
}

final class WeakScriptHandler: NSObject, WKScriptMessageHandler {
    weak var delegate: WKScriptMessageHandler?
    init(_ delegate: WKScriptMessageHandler) {
        self.delegate = delegate
    }
    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        delegate?.userContentController(userContentController, didReceive: message)
    }
}

final class BrowserViewController: UIViewController, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
    private let schemeHandler = DucklingSchemeHandler()

    private var chromeWebView: WKWebView!
    private var contentContainer: UIView!
    private var scrimView: UIView!
    private var rightPanelContainer: UIView!
    private var sideMenuWebView: WKWebView!
    private var aiHeaderWebView: WKWebView!
    private var aiContentWebView: WKWebView!

    private var tabViews: [Int64: WKWebView] = [:]
    private var tabObservers: [Int64: NSKeyValueObservation] = [:]
    private var webViewSourceMap: [ObjectIdentifier: (String, Int64)] = [:]
    private var activeTabId: Int64 = 0

    private var baseChromeHeight: CGFloat = 104
    private var drawerExtraHeight: CGFloat = 0
    private var rightPanelMode: String = "none"
    private var pollTimer: Timer?
    private var pendingExternalUrl: String?

    override var preferredStatusBarStyle: UIStatusBarStyle {
        return .lightContent
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(red: 10/255, green: 15/255, blue: 24/255, alpha: 1)

        setupLayoutViews()
        setupRustCore()

        pollTimer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            guard let self = self else { return }
            let cmds = NativeBridge.pollCommands()
            if cmds != "[]" && !cmds.isEmpty {
                self.executeCommandsJson(cmds)
            }
        }
    }

    deinit {
        pollTimer?.invalidate()
        tabObservers.values.forEach { $0.invalidate() }
    }

    private func makeConfig(incognito: Bool) -> WKWebViewConfiguration {
        let cfg = WKWebViewConfiguration()
        cfg.websiteDataStore = incognito ? .nonPersistent() : .default()
        cfg.allowsInlineMediaPlayback = true
        cfg.allowsAirPlayForMediaPlayback = true
        cfg.allowsPictureInPictureMediaPlayback = true
        cfg.mediaTypesRequiringUserActionForPlayback = []
        cfg.setURLSchemeHandler(schemeHandler, forURLScheme: "duckling")
        let ucc = WKUserContentController()
        ucc.add(WeakScriptHandler(self), name: "duckling")
        cfg.userContentController = ucc
        return cfg
    }

    private func makeInternalWebView(source: String, tabId: Int64, url: String) -> WKWebView {
        let wv = WKWebView(frame: .zero, configuration: makeConfig(incognito: false))
        wv.isOpaque = false
        wv.backgroundColor = UIColor(red: 12/255, green: 18/255, blue: 30/255, alpha: 1)
        wv.scrollView.backgroundColor = wv.backgroundColor
        wv.scrollView.contentInsetAdjustmentBehavior = .never
        wv.navigationDelegate = self
        wv.uiDelegate = self
        webViewSourceMap[ObjectIdentifier(wv)] = (source, tabId)
        if let u = URL(string: url) {
            wv.load(URLRequest(url: u))
        }
        return wv
    }

    private func setupLayoutViews() {
        contentContainer = UIView()
        contentContainer.backgroundColor = UIColor(red: 12/255, green: 18/255, blue: 30/255, alpha: 1)
        view.addSubview(contentContainer)

        chromeWebView = makeInternalWebView(source: "chrome", tabId: 0, url: "duckling://app/chrome")
        chromeWebView.scrollView.isScrollEnabled = false
        view.addSubview(chromeWebView)

        scrimView = UIView()
        scrimView.backgroundColor = UIColor.black.withAlphaComponent(0.45)
        scrimView.isHidden = true
        let tap = UITapGestureRecognizer(target: self, action: #selector(onScrimTapped))
        scrimView.addGestureRecognizer(tap)
        view.addSubview(scrimView)

        rightPanelContainer = UIView()
        rightPanelContainer.backgroundColor = UIColor(red: 17/255, green: 24/255, blue: 38/255, alpha: 1)
        rightPanelContainer.isHidden = true
        rightPanelContainer.layer.shadowColor = UIColor.black.cgColor
        rightPanelContainer.layer.shadowOpacity = 0.35
        rightPanelContainer.layer.shadowRadius = 14
        view.addSubview(rightPanelContainer)

        sideMenuWebView = makeInternalWebView(source: "sidebar", tabId: 0, url: "duckling://app/sidemenu")
        sideMenuWebView.isHidden = true
        rightPanelContainer.addSubview(sideMenuWebView)

        aiHeaderWebView = makeInternalWebView(source: "sidebar", tabId: 0, url: "duckling://app/aiheader")
        aiHeaderWebView.scrollView.isScrollEnabled = false
        aiHeaderWebView.isHidden = true
        rightPanelContainer.addSubview(aiHeaderWebView)

        aiContentWebView = makeInternalWebView(source: "ai_view", tabId: 0, url: "duckling://app/ai")
        aiContentWebView.isHidden = true
        rightPanelContainer.addSubview(aiContentWebView)
    }

    private func setupRustCore() {
        let fm = FileManager.default
        let appSupport = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("DucklingWeb", isDirectory: true)
        let downloads = fm.urls(for: .documentDirectory, in: .userDomainMask).first!
            .appendingPathComponent("Downloads", isDirectory: true)
        try? fm.createDirectory(at: appSupport, withIntermediateDirectories: true)
        try? fm.createDirectory(at: downloads, withIntermediateDirectories: true)

        let initCmds = NativeBridge.initCore(dataDir: appSupport.path, downloadDir: downloads.path)
        executeCommandsJson(initCmds)

        if let pending = pendingExternalUrl {
            pendingExternalUrl = nil
            handleExternalUrl(pending)
        }
    }

    func handleExternalUrl(_ url: String) {
        if chromeWebView == nil {
            pendingExternalUrl = url
            return
        }
        let cmds = NativeBridge.onExternalUrl(url)
        executeCommandsJson(cmds)
    }

    @objc private func onScrimTapped() {
        let cmds = NativeBridge.handleIpc(source: "sidebar", tabId: 0, payload: "{\"cmd\":\"close_right_panel\"}")
        executeCommandsJson(cmds)
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        layoutAllViews()
    }

    private func layoutAllViews() {
        let bounds = view.bounds
        let safe = view.safeAreaInsets
        let topInset = safe.top
        let bottomInset = safe.bottom

        let chromeH = baseChromeHeight + drawerExtraHeight
        chromeWebView.frame = CGRect(x: 0, y: topInset, width: bounds.width, height: chromeH)

        let contentTop = topInset + baseChromeHeight
        let contentH = max(1, bounds.height - contentTop - bottomInset)
        contentContainer.frame = CGRect(x: 0, y: contentTop, width: bounds.width, height: contentH)
        for (_, wv) in tabViews {
            wv.frame = contentContainer.bounds
        }

        scrimView.frame = CGRect(x: 0, y: topInset, width: bounds.width, height: bounds.height - topInset)
        let panelW = min(bounds.width * 0.88, rightPanelMode == "ai" ? 420 : 340)
        rightPanelContainer.frame = CGRect(
            x: bounds.width - panelW,
            y: topInset,
            width: panelW,
            height: max(1, bounds.height - topInset - bottomInset)
        )
        sideMenuWebView.frame = rightPanelContainer.bounds
        let aiHeaderH: CGFloat = 54
        aiHeaderWebView.frame = CGRect(x: 0, y: 0, width: panelW, height: aiHeaderH)
        aiContentWebView.frame = CGRect(
            x: 0,
            y: aiHeaderH,
            width: panelW,
            height: max(1, rightPanelContainer.bounds.height - aiHeaderH)
        )
    }

    // MARK: - WKScriptMessageHandler
    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let wv = message.webView,
              let meta = webViewSourceMap[ObjectIdentifier(wv)] else { return }
        let payload = "\(message.body)"
        let cmds = NativeBridge.handleIpc(source: meta.0, tabId: meta.1, payload: payload)
        executeCommandsJson(cmds)
    }

    // MARK: - WKNavigationDelegate
    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = navigationAction.request.url?.absoluteString else {
            decisionHandler(.allow)
            return
        }
        guard let meta = webViewSourceMap[ObjectIdentifier(webView)], meta.0 == "tab" else {
            decisionHandler(.allow)
            return
        }
        let isMain = navigationAction.targetFrame?.isMainFrame ?? true
        let checkJson = NativeBridge.checkNavigation(tabId: meta.1, url: url, isMainFrame: isMain)
        if let data = checkJson.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let action = obj["action"] as? String {
            if action == "block" {
                decisionHandler(.cancel)
                return
            }
            if action == "redirect", let target = obj["url"] as? String, let targetUrl = URL(string: target) {
                decisionHandler(.cancel)
                webView.load(URLRequest(url: targetUrl))
                return
            }
        }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        guard let meta = webViewSourceMap[ObjectIdentifier(webView)], meta.0 == "tab" else { return }
        let url = webView.url?.absoluteString ?? ""
        let cmds = NativeBridge.onPageLoad(tabId: meta.1, started: true, url: url)
        executeCommandsJson(cmds)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard let meta = webViewSourceMap[ObjectIdentifier(webView)], meta.0 == "tab" else { return }
        let url = webView.url?.absoluteString ?? ""
        let cmds = NativeBridge.onPageLoad(tabId: meta.1, started: false, url: url)
        executeCommandsJson(cmds)
    }

    // MARK: - WKUIDelegate
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = navigationAction.request.url?.absoluteString,
           let meta = webViewSourceMap[ObjectIdentifier(webView)] {
            let cmds = NativeBridge.onNewWindowRequest(tabId: meta.1, url: url)
            executeCommandsJson(cmds)
        }
        return nil
    }

    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void) {
        let alert = UIAlertController(title: "ducklingWeb", message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default) { _ in completionHandler() })
        present(alert, animated: true)
    }

    func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void) {
        let alert = UIAlertController(title: "ducklingWeb", message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Abbrechen", style: .cancel) { _ in completionHandler(false) })
        alert.addAction(UIAlertAction(title: "OK", style: .default) { _ in completionHandler(true) })
        present(alert, animated: true)
    }

    // MARK: - Rust Command Executor
    private func executeCommandsJson(_ json: String) {
        guard let data = json.data(using: .utf8),
              let arr = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else { return }
        DispatchQueue.main.async {
            for cmd in arr {
                self.executeCommand(cmd)
            }
        }
    }

    private func executeCommand(_ cmd: [String: Any]) {
        guard let op = cmd["op"] as? String else { return }
        switch op {
        case "create_tab_view":
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            let url = cmd["url"] as? String ?? "duckling://app/newtab"
            let incognito = cmd["incognito"] as? Bool ?? false
            let desktopMode = cmd["desktop_mode"] as? Bool ?? false
            let activate = cmd["activate"] as? Bool ?? true
            createTabView(tabId: tabId, url: url, incognito: incognito, desktopMode: desktopMode, activate: activate)

        case "activate_tab_view":
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            activateTabView(tabId: tabId)

        case "close_tab_view":
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            closeTabView(tabId: tabId)

        case "sleep_tab_view":
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            closeTabView(tabId: tabId)

        case "load_tab_url":
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            let url = cmd["url"] as? String ?? "duckling://app/newtab"
            if let wv = tabViews[tabId], let u = URL(string: url) {
                wv.load(URLRequest(url: u))
            }

        case "tab_nav_action":
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            let action = cmd["action"] as? String ?? ""
            guard let wv = tabViews[tabId] else { return }
            switch action {
            case "back": if wv.canGoBack { wv.goBack() }
            case "forward": if wv.canGoForward { wv.goForward() }
            case "reload": wv.reload()
            case "stop": wv.stopLoading()
            default: break
            }

        case "set_tab_zoom":
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            let zoom = (cmd["zoom"] as? NSNumber)?.doubleValue ?? 1.0
            if let wv = tabViews[tabId] {
                wv.evaluateJavaScript("document.documentElement.style.zoom='\(zoom)';", completionHandler: nil)
            }

        case "set_desktop_mode":
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            let enabled = cmd["enabled"] as? Bool ?? false
            if let wv = tabViews[tabId] {
                wv.customUserAgent = enabled ? DESKTOP_UA : MOBILE_UA
                wv.reload()
            }

        case "eval_view":
            let viewName = cmd["view"] as? String ?? ""
            let tabId = (cmd["tab_id"] as? NSNumber)?.int64Value ?? 0
            let script = cmd["script"] as? String ?? ""
            let target: WKWebView?
            switch viewName {
            case "chrome": target = chromeWebView
            case "sidemenu": target = sideMenuWebView
            case "aiheader": target = aiHeaderWebView
            case "ai_view": target = aiContentWebView
            case "tab": target = tabViews[tabId]
            default: target = nil
            }
            target?.evaluateJavaScript(script, completionHandler: nil)

        case "set_right_panel":
            let mode = cmd["mode"] as? String ?? "none"
            let aiUrl = cmd["ai_url"] as? String
            rightPanelMode = mode
            let open = mode != "none"
            scrimView.isHidden = !open
            rightPanelContainer.isHidden = !open
            sideMenuWebView.isHidden = mode != "menu"
            aiHeaderWebView.isHidden = mode != "ai"
            aiContentWebView.isHidden = mode != "ai"
            if mode == "ai", let uStr = aiUrl, let u = URL(string: uStr), aiContentWebView.url?.absoluteString != uStr {
                aiContentWebView.load(URLRequest(url: u))
            }
            layoutAllViews()

        case "set_chrome_drawer_height":
            let h = (cmd["height"] as? NSNumber)?.doubleValue ?? 0
            drawerExtraHeight = CGFloat(max(0, h))
            view.bringSubviewToFront(chromeWebView)
            if rightPanelMode != "none" {
                view.bringSubviewToFront(scrimView)
                view.bringSubviewToFront(rightPanelContainer)
            }
            layoutAllViews()

        case "update_chrome_layout":
            let showBm = cmd["show_bookmarks_bar"] as? Bool ?? false
            let compact = cmd["compact_tabs"] as? Bool ?? false
            let cyan = cmd["cyan_frame"] as? Bool ?? true
            let accent: CGFloat = cyan ? 2 : 0
            let tabH: CGFloat = compact ? 36 : 42
            let navH: CGFloat = 50
            let bmH: CGFloat = showBm ? 32 : 0
            baseChromeHeight = accent + tabH + navH + bmH
            layoutAllViews()

        case "open_external_file":
            if let path = cmd["path"] as? String {
                let fileUrl = URL(fileURLWithPath: path)
                if FileManager.default.fileExists(atPath: path) {
                    let vc = UIActivityViewController(activityItems: [fileUrl], applicationActivities: nil)
                    vc.popoverPresentationController?.sourceView = view
                    present(vc, animated: true)
                }
            }

        case "share_url":
            let urlStr = cmd["url"] as? String ?? ""
            if let u = URL(string: urlStr) {
                let vc = UIActivityViewController(activityItems: [u], applicationActivities: nil)
                vc.popoverPresentationController?.sourceView = view
                present(vc, animated: true)
            }

        case "harvest_clerk_cookies":
            let isInitial = cmd["is_initial_link"] as? Bool ?? false
            let sourceTabId = (cmd["source_tab_id"] as? NSNumber)?.int64Value ?? 0
            WKWebsiteDataStore.default().httpCookieStore.getAllCookies { [weak self] cookies in
                let relevant = cookies.filter {
                    let d = $0.domain.lowercased()
                    return d.contains("ducklingos.me") || d.contains("clerk.accounts.dev")
                }
                let header = relevant.map { "\($0.name)=\($0.value)" }.joined(separator: "; ")
                let nextCmds = NativeBridge.onClerkCookies(tabId: sourceTabId, cookieHeader: header, isInitialLink: isInitial)
                self?.executeCommandsJson(nextCmds)
            }

        default:
            break
        }
    }

    private func createTabView(tabId: Int64, url: String, incognito: Bool, desktopMode: Bool, activate: Bool) {
        if let existing = tabViews[tabId] {
            if let u = URL(string: url) { existing.load(URLRequest(url: u)) }
            if activate { activateTabView(tabId: tabId) }
            return
        }
        let wv = WKWebView(frame: contentContainer.bounds, configuration: makeConfig(incognito: incognito))
        wv.customUserAgent = desktopMode ? DESKTOP_UA : MOBILE_UA
        wv.allowsBackForwardNavigationGestures = true
        wv.isOpaque = false
        wv.backgroundColor = UIColor(red: 12/255, green: 18/255, blue: 30/255, alpha: 1)
        wv.navigationDelegate = self
        wv.uiDelegate = self
        wv.isHidden = !activate

        webViewSourceMap[ObjectIdentifier(wv)] = ("tab", tabId)
        tabViews[tabId] = wv
        contentContainer.addSubview(wv)

        tabObservers[tabId] = wv.observe(\.title, options: [.new]) { [weak self] webView, _ in
            guard let title = webView.title, !title.isEmpty else { return }
            let cmds = NativeBridge.onTitleChanged(tabId: tabId, title: title)
            self?.executeCommandsJson(cmds)
        }

        if let u = URL(string: url) {
            wv.load(URLRequest(url: u))
        }
        if activate {
            activateTabView(tabId: tabId)
        }
    }

    private func activateTabView(tabId: Int64) {
        activeTabId = tabId
        for (id, wv) in tabViews {
            wv.isHidden = (id != tabId)
        }
        if let active = tabViews[tabId] {
            contentContainer.bringSubviewToFront(active)
        }
    }

    private func closeTabView(tabId: Int64) {
        tabObservers[tabId]?.invalidate()
        tabObservers.removeValue(forKey: tabId)
        if let wv = tabViews.removeValue(forKey: tabId) {
            webViewSourceMap.removeValue(forKey: ObjectIdentifier(wv))
            wv.stopLoading()
            wv.removeFromSuperview()
        }
    }
}
