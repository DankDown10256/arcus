package io.github.dankdown10256.arcus;

import android.util.Log;
import android.webkit.CookieManager;
import android.webkit.WebStorage;
import android.webkit.WebView;
import java.lang.reflect.InvocationHandler;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * The profiles of the private tabs. A WebView can't keep one in memory only, so each private session has a new one,
 * which is emptied when it ends. Chromium only deletes a profile it hasn't used since it started: the next start does.
 *
 * <p>Android has no methods for profiles. This is what its library androidx.webkit does in ProfileStore.
 */
final class Secret {
    private static final String PREFIX = "private-";

    private Secret() {}

    /** False with a WebView from before 2024. */
    static boolean isPossible() {
        try {
            return Arrays.asList((String[]) Identity.call(Identity.loader(), Identity.factory(), "WebViewProviderFactoryBoundaryInterface", "getSupportedFeatures", null, null))
                    .contains("MULTI_PROFILE");
        } catch (Throwable older) {
            Log.w("Arcus", "no private tabs with this WebView", older);
            return false;
        }
    }

    static String newProfile() {
        return PREFIX + System.currentTimeMillis();
    }

    /** Before the view does anything else. When it fails the view must not be used: it would keep everything. */
    static void use(WebView view, String profile) {
        try {
            InvocationHandler provider = (InvocationHandler)
                    Identity.call(Identity.loader(), Identity.factory(), "WebViewProviderFactoryBoundaryInterface", "createWebView", WebView.class, view);
            Identity.call(Identity.loader(), store(), "ProfileStoreBoundaryInterface", "getOrCreateProfile", String.class, profile);
            Identity.call(Identity.loader(), provider, "WebViewProviderBoundaryInterface", "setProfile", String.class, profile);
        } catch (Throwable failed) {
            throw new IllegalStateException("the page can't be private", failed);
        }
    }

    /** Never the cookies of the other tabs: null when these can't be reached. */
    static CookieManager cookies(String profile) {
        try {
            return (CookieManager) Identity.call(Identity.loader(), open(profile), "ProfileBoundaryInterface", "getCookieManager", null, null);
        } catch (Throwable failed) {
            Log.w("Arcus", "no cookies for a private download", failed);
            return null;
        }
    }

    /** Once its pages are gone. */
    static void empty(String profile) {
        try {
            CookieManager cookies = (CookieManager) Identity.call(Identity.loader(), open(profile), "ProfileBoundaryInterface", "getCookieManager", null, null);
            cookies.removeAllCookies(done -> cookies.flush());
            ((WebStorage) Identity.call(Identity.loader(), open(profile), "ProfileBoundaryInterface", "getWebStorage", null, null)).deleteAllData();
        } catch (Throwable failed) {
            Log.w("Arcus", "a private profile couldn't be emptied", failed);
        }
    }

    /** What the sessions before left on the phone. */
    @SuppressWarnings("unchecked")
    static void forgetAll() {
        if (!isPossible()) {
            return;
        }
        List<String> names;
        try {
            names = new ArrayList<>((List<String>) Identity.call(Identity.loader(), store(), "ProfileStoreBoundaryInterface", "getAllProfileNames", null, null));
        } catch (Throwable failed) {
            Log.w("Arcus", "the private profiles can't be listed", failed);
            return;
        }
        for (String name : names) {
            if (!name.startsWith(PREFIX)) {
                continue;
            }
            try {
                Identity.call(Identity.loader(), store(), "ProfileStoreBoundaryInterface", "deleteProfile", String.class, name);
            } catch (Throwable inUse) {
                // Android made the screen again without starting the app again.
                empty(name);
            }
        }
    }

    private static InvocationHandler store() throws Throwable {
        return (InvocationHandler) Identity.call(Identity.loader(), Identity.factory(), "WebViewProviderFactoryBoundaryInterface", "getProfileStore", null, null);
    }

    private static InvocationHandler open(String profile) throws Throwable {
        return (InvocationHandler) Identity.call(Identity.loader(), store(), "ProfileStoreBoundaryInterface", "getOrCreateProfile", String.class, profile);
    }
}
