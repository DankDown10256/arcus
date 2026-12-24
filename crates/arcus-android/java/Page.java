package io.github.dankdown10256.arcus;

import android.app.DownloadManager;
import android.content.Intent;
import android.graphics.Bitmap;
import android.net.Uri;
import android.net.http.SslError;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.webkit.CookieManager;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.SslErrorHandler;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.Locale;

/** A web page, in the Chromium that Android keeps up to date. It only passes on what happens to it. */
final class Page extends WebView {
    private final Main main;
    private final long number;
    /** Of a private page. Null for the others. */
    private final String profile;

    Page(Main main, long number, String profile) {
        super(main);
        this.main = main;
        this.number = number;
        this.profile = profile;
        if (profile != null) {
            Secret.use(this, profile);
        }

        WebSettings settings = getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setSupportMultipleWindows(true);
        settings.setUseWideViewPort(true);
        settings.setLoadWithOverviewMode(true);
        settings.setBuiltInZoomControls(true);
        settings.setDisplayZoomControls(false);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        Identity.tell(main, settings);
        // As on the computer: signing in with another site needs them.
        CookieManager.getInstance().setAcceptThirdPartyCookies(this, true);

        setWebViewClient(new Client());
        setWebChromeClient(new Chrome());
        setDownloadListener((url, agent, disposition, type, length) -> download(url, agent, disposition, type));
        setOnLongClickListener(view -> holdLink());
    }

    private void tell(int what, String text, int count) {
        Native.page(number, what, text == null ? "" : text, count);
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo field) {
        InputConnection connection = super.onCreateInputConnection(field);
        if (profile != null) {
            // The keyboard isn't to learn what is typed here.
            field.imeOptions |= EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        }
        return connection;
    }

    @Override
    protected void onScrollChanged(int left, int top, int oldLeft, int oldTop) {
        super.onScrollChanged(left, top, oldLeft, oldTop);
        Native.scrolled(number, oldTop, top);
    }

    private boolean holdLink() {
        int type = getHitTestResult().getType();
        if (type != HitTestResult.SRC_ANCHOR_TYPE && type != HitTestResult.SRC_IMAGE_ANCHOR_TYPE) {
            return false;
        }
        Handler handler = new Handler(Looper.getMainLooper(), message -> {
            String url = message.getData().getString("url");
            if (URLUtil.isNetworkUrl(url)) {
                tell(Native.LINK_HELD, url, 0);
            }
            return true;
        });
        requestFocusNodeHref(handler.obtainMessage());
        return true;
    }

    private void download(String url, String agent, String disposition, String type) {
        if (!URLUtil.isNetworkUrl(url)) {
            tell(Native.DOWNLOAD, "", 0);
            return;
        }
        String name = URLUtil.guessFileName(url, disposition, type);
        DownloadManager.Request request = new DownloadManager.Request(Uri.parse(url))
                .setMimeType(type)
                .setTitle(name)
                .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
                .addRequestHeader("User-Agent", agent);
        CookieManager jar = profile == null ? CookieManager.getInstance() : Secret.cookies(profile);
        String cookies = jar == null ? null : jar.getCookie(url);
        if (cookies != null) {
            request.addRequestHeader("Cookie", cookies);
        }
        main.getSystemService(DownloadManager.class).enqueue(request);
        tell(Native.DOWNLOAD, name, 0);
    }

    private final class Client extends WebViewClient {
        @Override
        public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            String url = request.getUrl().toString();
            String scheme = String.valueOf(request.getUrl().getScheme()).toLowerCase(Locale.ROOT);
            switch (scheme) {
                case "http":
                case "https":
                case "about":
                case "data":
                case "blob":
                case "javascript":
                    return false;
                default:
                    // For another app, and only when a person asked for it.
                    if (request.hasGesture()) {
                        tell(Native.EXTERNAL, url, 0);
                    }
                    return true;
            }
        }

        @Override
        public void onPageStarted(WebView view, String url, Bitmap icon) {
            tell(Native.STARTED, url, 0);
        }

        @Override
        public void doUpdateVisitedHistory(WebView view, String url, boolean isReload) {
            tell(Native.MOVED, url, 0);
        }

        @Override
        public void onPageFinished(WebView view, String url) {
            tell(Native.FINISHED, url, 0);
        }

        @Override
        public void onReceivedSslError(WebView view, SslErrorHandler handler, SslError error) {
            handler.cancel();
            tell(Native.NOT_SECURE, Uri.parse(error.getUrl()).getHost(), 0);
        }

        @Override
        public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
            tell(Native.GONE, "", 0);
            return true;
        }
    }

    private final class Chrome extends WebChromeClient {
        @Override
        public void onReceivedTitle(WebView view, String title) {
            tell(Native.TITLE, title, 0);
        }

        @Override
        public void onProgressChanged(WebView view, int progress) {
            tell(Native.PROGRESS, "", progress);
        }

        @Override
        public void onReceivedIcon(WebView view, Bitmap icon) {
            // The pictures are kept in files named after the websites.
            if (profile != null) {
                return;
            }
            String host = view.getUrl() == null ? null : Uri.parse(view.getUrl()).getHost();
            if (host == null || !host.matches("[A-Za-z0-9.-]+")) {
                return;
            }
            host = host.toLowerCase(Locale.ROOT);
            File folder = new File(main.getCacheDir(), "icons");
            folder.mkdirs();
            try (FileOutputStream file = new FileOutputStream(new File(folder, host + ".png"))) {
                icon.compress(Bitmap.CompressFormat.PNG, 100, file);
            } catch (IOException full) {
                return;
            }
            tell(Native.ICON, host, 0);
        }

        @Override
        public boolean onCreateWindow(WebView view, boolean isDialog, boolean byPerson, Message message) {
            if (byPerson) {
                Native.popup(number, message);
            }
            return byPerson;
        }

        @Override
        public void onCloseWindow(WebView view) {
            tell(Native.CLOSED, "", 0);
        }

        @Override
        public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback, FileChooserParams params) {
            Intent intent = params.createIntent();
            if (params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE) {
                intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
            }
            return main.pickFiles(callback, intent);
        }

        @Override
        public void onShowCustomView(View view, CustomViewCallback callback) {
            main.showFullscreen(view, callback);
        }

        @Override
        public void onHideCustomView() {
            main.endFullscreen();
        }
    }
}
