package io.github.grapedjuice.ytmrs;

import android.app.Activity;
import android.app.Dialog;
import android.graphics.Bitmap;
import android.view.ViewGroup;
import android.view.Window;
import android.webkit.CookieManager;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;

/**
 * The sign-in window on Android: the service's own sign-in page in a WebView over the app,
 * as login.rs opens it in the system webview on the desktop. Once the flow lands on the
 * service's site with its session cookie, the cookies go back to the app (HttpOnly ones
 * included: CookieManager has them all). Loaded by login.rs from the app's library; the
 * app asks for the outcome with poll().
 */
public final class SignIn {
    /** "cookie " and the Cookie header for `home`, "cancelled", or "failed " and why. */
    private static volatile String outcome;
    private static Dialog dialog;

    private SignIn() {}

    public static void start(final Activity activity, final String start, final String home, final String sessionCookie) {
        outcome = null;
        activity.runOnUiThread(() -> {
            try {
                open(activity, start, home, sessionCookie);
            } catch (Throwable e) {
                outcome = "failed " + e;
            }
        });
    }

    /** The outcome once there is one, and only once. */
    public static String poll() {
        String o = outcome;
        if (o != null) {
            outcome = null;
        }
        return o;
    }

    private static void open(Activity activity, String start, final String home, final String sessionCookie) {
        if (dialog != null) {
            dialog.dismiss();
        }
        // A fresh sign-in each time, as the desktop's fresh profile: no account from before.
        final CookieManager cookies = CookieManager.getInstance();
        cookies.removeAllCookies(null);
        cookies.flush();

        final Dialog d = new Dialog(activity, android.R.style.Theme_DeviceDefault_NoActionBar);
        dialog = d;
        final WebView web = new WebView(activity);
        cookies.setAcceptCookie(true);
        cookies.setAcceptThirdPartyCookies(web, true);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        // Google turns away sign-ins from pages that say they're an embedded WebView ("wv");
        // as the browser it is underneath, it signs in.
        s.setUserAgentString(s.getUserAgentString().replace("; wv", ""));
        web.setWebViewClient(new WebViewClient() {
            @Override
            public void onPageStarted(WebView view, String url, Bitmap favicon) {
                check(url);
            }

            @Override
            public void onPageFinished(WebView view, String url) {
                check(url);
            }

            private void check(String url) {
                if (url == null || !url.startsWith(home) || outcome != null) {
                    return;
                }
                // Landing there signed out happens too; only a signed-in session has this.
                String c = cookies.getCookie(home);
                if (c != null && hasCookie(c, sessionCookie)) {
                    outcome = "cookie " + c;
                    // Not from inside the WebView's own callback.
                    web.post(() -> finish(d, web));
                }
            }
        });
        d.setOnCancelListener(x -> {
            if (outcome == null) {
                outcome = "cancelled";
            }
            finish(d, web);
        });
        d.setContentView(web, new ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        Window w = d.getWindow();
        if (w != null) {
            w.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
        }
        d.show();
        web.loadUrl(start);
    }

    private static boolean hasCookie(String header, String name) {
        for (String part : header.split(";")) {
            if (part.trim().startsWith(name + "=")) {
                return true;
            }
        }
        return false;
    }

    private static void finish(Dialog d, WebView web) {
        if (d.isShowing()) {
            d.dismiss();
        }
        web.stopLoading();
        web.destroy();
        if (dialog == d) {
            dialog = null;
        }
    }
}
