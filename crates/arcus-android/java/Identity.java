package io.github.dankdown10256.arcus;

import android.content.Context;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.util.Log;
import android.webkit.WebSettings;
import android.webkit.WebView;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.util.HashMap;
import java.util.Map;

/**
 * Who Arcus says it is. Websites take a WebView for a page inside some app, and some refuse to sign anyone in there.
 * Arcus is a browser: it gives its own name, and Chromium's for the engine.
 */
final class Identity {
    private static final String INTERFACES = "org.chromium.support_lib_boundary.";

    private Identity() {}

    static void tell(Context context, WebSettings settings) {
        settings.setUserAgentString(settings.getUserAgentString().replace("; wv", "").replaceFirst("Version/[0-9.]+ ", ""));
        try {
            tellHints(context, settings);
        } catch (Throwable older) {
            // A WebView from before 2023 can't be told. Pages work, but it is still called a WebView.
            Log.w("Arcus", "the client hints can't be changed", older);
        }
    }

    /**
     * The Sec-CH-UA headers and navigator.userAgentData. Android has no method for them: this is what its library
     * androidx.webkit does in WebSettingsCompat.setUserAgentMetadata.
     */
    @SuppressWarnings("unchecked")
    private static void tellHints(Context context, WebSettings settings) throws Throwable {
        ClassLoader loader = loader();
        InvocationHandler converter =
                (InvocationHandler) call(loader, factory(), "WebViewProviderFactoryBoundaryInterface", "getWebkitToCompatConverter", null, null);
        InvocationHandler all = (InvocationHandler)
                call(loader, converter, "WebkitToCompatConverterBoundaryInterface", "convertSettings", WebSettings.class, settings);

        String chromium = version(WebView.getCurrentWebViewPackage());
        String arcus = version(context.getPackageManager().getPackageInfo(context.getPackageName(), 0));
        // The rest, such as the phone's model, stays as Chromium has it.
        Map<String, Object> hints =
                new HashMap<>((Map<String, Object>) call(loader, all, "WebSettingsBoundaryInterface", "getUserAgentMetadataMap", null, null));
        hints.put("BRAND_VERSION_LIST", new String[][] {
            {"Chromium", major(chromium), chromium},
            {"Arcus", major(arcus), arcus},
        });
        call(loader, all, "WebSettingsBoundaryInterface", "setUserAgentMetadataFromMap", Map.class, hints);
    }

    // The way into the WebView's own part of androidx.webkit

    static ClassLoader loader() {
        return WebView.getWebViewClassLoader();
    }

    static InvocationHandler factory() throws Throwable {
        Method start = Class.forName("org.chromium.support_lib_glue.SupportLibReflectionUtil", false, loader())
                .getDeclaredMethod("createWebViewProviderFactory");
        return (InvocationHandler) start.invoke(null);
    }

    static Object call(ClassLoader loader, InvocationHandler on, String type, String name, Class<?> takes, Object given) throws Throwable {
        Class<?> owner = Class.forName(INTERFACES + type, false, loader);
        Method method = takes == null ? owner.getDeclaredMethod(name) : owner.getDeclaredMethod(name, takes);
        return on.invoke(null, method, takes == null ? new Object[0] : new Object[] {given});
    }

    static String version(PackageInfo app) throws PackageManager.NameNotFoundException {
        if (app == null || app.versionName == null) {
            throw new PackageManager.NameNotFoundException();
        }
        return app.versionName.split(" ")[0];
    }

    private static String major(String version) {
        return version.split("\\.")[0];
    }
}
