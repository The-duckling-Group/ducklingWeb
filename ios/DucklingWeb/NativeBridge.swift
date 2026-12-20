import Foundation

final class NativeBridge {
    private static func consumeCString(_ ptr: UnsafeMutablePointer<CChar>?) -> String {
        guard let ptr = ptr else { return "[]" }
        let str = String(cString: ptr)
        duckling_ios_free_string(ptr)
        return str
    }

    static func initCore(dataDir: String, downloadDir: String) -> String {
        return dataDir.withCString { dPtr in
            downloadDir.withCString { dlPtr in
                consumeCString(duckling_ios_init(dPtr, dlPtr))
            }
        }
    }

    static func pollCommands() -> String {
        return consumeCString(duckling_ios_poll_commands())
    }

    static func handleIpc(source: String, tabId: Int64, payload: String) -> String {
        return source.withCString { sPtr in
            payload.withCString { pPtr in
                consumeCString(duckling_ios_handle_ipc(sPtr, tabId, pPtr))
            }
        }
    }

    static func resolveInternalUrl(_ url: String) -> (status: Int, mime: String, body: Data) {
        var outLen: Int = 0
        guard let ptr = url.withCString({ uPtr in
            duckling_ios_resolve_internal_url(uPtr, &outLen)
        }), outLen > 0 else {
            return (500, "text/plain", Data("Internal Error".utf8))
        }
        let raw = Data(bytes: ptr, count: outLen)
        duckling_ios_free_bytes(ptr, outLen)

        guard let nl1 = raw.firstIndex(of: 0x0A) else {
            return (200, "text/html", raw)
        }
        let statusStr = String(data: raw[raw.startIndex..<nl1], encoding: .utf8) ?? "200"
        let status = Int(statusStr.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 200
        let after1 = raw.index(after: nl1)
        guard after1 < raw.endIndex, let nl2 = raw[after1...].firstIndex(of: 0x0A) else {
            return (status, "text/html", raw[after1...])
        }
        let mime = String(data: raw[after1..<nl2], encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "text/html"
        let bodyStart = raw.index(after: nl2)
        let body = bodyStart <= raw.endIndex ? Data(raw[bodyStart...]) : Data()
        return (status, mime, body)
    }

    static func checkNavigation(tabId: Int64, url: String, isMainFrame: Bool) -> String {
        return url.withCString { uPtr in
            consumeCString(duckling_ios_check_navigation(tabId, uPtr, isMainFrame ? 1 : 0))
        }
    }

    static func onPageLoad(tabId: Int64, started: Bool, url: String) -> String {
        return url.withCString { uPtr in
            consumeCString(duckling_ios_on_page_load(tabId, started ? 1 : 0, uPtr))
        }
    }

    static func onTitleChanged(tabId: Int64, title: String) -> String {
        return title.withCString { tPtr in
            consumeCString(duckling_ios_on_title_changed(tabId, tPtr))
        }
    }

    static func onNewWindowRequest(tabId: Int64, url: String) -> String {
        return url.withCString { uPtr in
            consumeCString(duckling_ios_on_new_window_request(tabId, uPtr))
        }
    }

    static func onDownloadRequested(url: String, suggestedFilename: String) -> String {
        return url.withCString { uPtr in
            suggestedFilename.withCString { fPtr in
                consumeCString(duckling_ios_on_download_requested(uPtr, fPtr))
            }
        }
    }

    static func onExternalUrl(_ url: String) -> String {
        return url.withCString { uPtr in
            consumeCString(duckling_ios_on_external_url(uPtr))
        }
    }

    static func onClerkCookies(tabId: Int64, cookieHeader: String, isInitialLink: Bool) -> String {
        return cookieHeader.withCString { cPtr in
            consumeCString(duckling_ios_on_clerk_cookies(tabId, cPtr, isInitialLink ? 1 : 0))
        }
    }

    static func onAppClosing() {
        duckling_ios_on_app_closing()
    }
}
