import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    private var browserVC: BrowserViewController?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        let win = UIWindow(frame: UIScreen.main.bounds)
        let vc = BrowserViewController()
        self.browserVC = vc
        win.rootViewController = vc
        win.makeKeyAndVisible()
        self.window = win
        return true
    }

    func application(
        _ app: UIApplication,
        open url: URL,
        options: [UIApplication.OpenURLOptionsKey: Any] = [:]
    ) -> Bool {
        browserVC?.handleExternalUrl(url.absoluteString)
        return true
    }

    func applicationWillTerminate(_ application: UIApplication) {
        NativeBridge.onAppClosing()
    }
}
