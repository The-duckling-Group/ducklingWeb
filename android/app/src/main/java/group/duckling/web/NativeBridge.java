package group.duckling.web;

public final class NativeBridge {
    static {
        System.loadLibrary("ducklingweb");
    }

    private NativeBridge() {}

    public static native String nativeInit(String dataDir, String downloadDir);
    public static native String nativePollCommands();
    public static native String nativeHandleIpc(String source, long tabId, String payload);
    public static native byte[] nativeResolveInternalUrl(String url);
    public static native String nativeCheckNavigation(long tabId, String url, boolean isMainFrame);
    public static native String nativeOnPageLoad(long tabId, boolean started, String url);
    public static native String nativeOnTitleChanged(long tabId, String title);
    public static native String nativeOnNewWindowRequest(long tabId, String url);
    public static native String nativeOnDownloadRequested(String url, String suggestedFilename);
    public static native String nativeOnExternalIntentUrl(String url);
    public static native String nativeOnClerkCookies(long tabId, String cookieHeader, boolean isInitialLink);
    public static native void nativeOnAppClosing();
}
