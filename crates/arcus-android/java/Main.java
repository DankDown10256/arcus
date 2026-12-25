package io.github.dankdown10256.arcus;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.UiModeManager;
import android.app.role.RoleManager;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.provider.Settings;
import android.text.InputType;
import android.util.Log;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebView;
import android.widget.EditText;
import android.widget.FrameLayout;
import java.util.Locale;

/** The only screen. Android wants a class for it: everything it shows is made in Rust. */
public final class Main extends Activity {
    private static final int PICK_FILES = 1;
    private static final int BE_DEFAULT = 2;

    private long askedToBeDefault;
    private ValueCallback<Uri[]> picking;
    private View fullscreen;
    private WebChromeClient.CustomViewCallback leaveFullscreen;

    @Override
    protected void onCreate(Bundle saved) {
        // Tabs come back from Arcus's own files.
        super.onCreate(null);
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().setStatusBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarContrastEnforced(false);
        getWindow().getAttributes().layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;

        FrameLayout root = new FrameLayout(this);
        setContentView(root);
        Native.start(
                this,
                root,
                getFilesDir().getPath(),
                getCacheDir().getPath(),
                Locale.getDefault().toLanguageTag(),
                isDark(getResources().getConfiguration()),
                getResources().getDisplayMetrics().density);
        root.setOnApplyWindowInsetsListener((view, insets) -> {
            Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            view.setPadding(bars.left, 0, bars.right, 0);
            Native.insets(bars.top, bars.bottom, insets.getInsets(WindowInsets.Type.ime()).bottom);
            return WindowInsets.CONSUMED;
        });
        openFrom(getIntent());
    }

    private static boolean isDark(Configuration configuration) {
        return (configuration.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    @Override
    public void onConfigurationChanged(Configuration configuration) {
        super.onConfigurationChanged(configuration);
        Native.dark(isDark(configuration));
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        openFrom(intent);
    }

    /** Another app can only have a website opened, never a file or a script. */
    private void openFrom(Intent intent) {
        Uri address = intent == null ? null : intent.getData();
        boolean again = intent != null && (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
        if (address == null || again || !Intent.ACTION_VIEW.equals(intent.getAction())) {
            return;
        }
        if ("http".equalsIgnoreCase(address.getScheme()) || "https".equalsIgnoreCase(address.getScheme())) {
            Native.open(address.toString());
        }
    }

    @Override
    protected void onPause() {
        super.onPause();
        Native.left();
    }

    @Override
    protected void onResume() {
        super.onResume();
        Native.returned();
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (fullscreen != null) {
            leaveFullscreen.onCustomViewHidden();
            return;
        }
        Native.back();
    }

    // Files for a page

    boolean pickFiles(ValueCallback<Uri[]> callback, Intent intent) {
        if (picking != null) {
            picking.onReceiveValue(null);
        }
        picking = callback;
        try {
            startActivityForResult(intent, PICK_FILES);
            return true;
        } catch (ActivityNotFoundException none) {
            picking = null;
            return false;
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == PICK_FILES && picking != null) {
            picking.onReceiveValue(WebChromeClient.FileChooserParams.parseResult(result, data));
            picking = null;
        }
        // Android stops showing its question once it was refused twice, and answers no by itself.
        boolean byItself = SystemClock.elapsedRealtime() - askedToBeDefault < 500;
        if (request == BE_DEFAULT && result != RESULT_OK && byItself) {
            openDefaultApps();
        }
    }

    // The default browser

    boolean isDefaultBrowser() {
        RoleManager roles = getSystemService(RoleManager.class);
        return roles != null && roles.isRoleHeld(RoleManager.ROLE_BROWSER);
    }

    /** Only the person can choose it: this has Android ask. */
    void makeDefaultBrowser() {
        RoleManager roles = getSystemService(RoleManager.class);
        if (roles != null && roles.isRoleAvailable(RoleManager.ROLE_BROWSER)) {
            askedToBeDefault = SystemClock.elapsedRealtime();
            try {
                startActivityForResult(roles.createRequestRoleIntent(RoleManager.ROLE_BROWSER), BE_DEFAULT);
                return;
            } catch (ActivityNotFoundException none) {
                Log.w("Arcus", "Android can't ask about the default browser", none);
            }
        }
        openDefaultApps();
    }

    private void openDefaultApps() {
        try {
            startActivity(new Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS));
        } catch (ActivityNotFoundException none) {
            Log.w("Arcus", "this phone has no page for the default apps", none);
        }
    }

    // Videos in full screen

    void showFullscreen(View view, WebChromeClient.CustomViewCallback callback) {
        if (fullscreen != null) {
            callback.onCustomViewHidden();
            return;
        }
        fullscreen = view;
        leaveFullscreen = callback;
        view.setBackgroundColor(Color.BLACK);
        ((FrameLayout) getWindow().getDecorView()).addView(view, new FrameLayout.LayoutParams(-1, -1));
        WindowInsetsController bars = getWindow().getInsetsController();
        bars.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
        bars.hide(WindowInsets.Type.systemBars());
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    void endFullscreen() {
        if (fullscreen == null) {
            return;
        }
        ((FrameLayout) getWindow().getDecorView()).removeView(fullscreen);
        fullscreen = null;
        leaveFullscreen = null;
        getWindow().getInsetsController().show(WindowInsets.Type.systemBars());
        getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    // Questions

    void ask(String question, String detail, String yes, String no, long what) {
        new AlertDialog.Builder(this)
                .setTitle(question)
                .setMessage(detail)
                .setPositiveButton(yes, (dialog, button) -> Native.did(what))
                .setNegativeButton(no, null)
                .show();
    }

    void askText(String question, String text, String yes, String no, long what) {
        EditText field = new EditText(this);
        field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
        field.setText(text);
        field.selectAll();
        FrameLayout around = new FrameLayout(this);
        int side = Math.round(20 * getResources().getDisplayMetrics().density);
        around.setPadding(side, side / 2, side, 0);
        around.addView(field);
        AlertDialog dialog = new AlertDialog.Builder(this)
                .setTitle(question)
                .setView(around)
                .setPositiveButton(yes, (shown, button) -> Native.answered(what, field.getText().toString()))
                .setNegativeButton(no, null)
                .create();
        dialog.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE);
        dialog.show();
        field.requestFocus();
    }

    // Private tabs

    /** The name of a new profile, or nothing when this WebView can't have one. */
    String newPrivateProfile() {
        return Secret.isPossible() ? Secret.newProfile() : "";
    }

    void emptyPrivateProfile(String profile) {
        Secret.empty(profile);
    }

    void forgetPrivateProfiles() {
        Secret.forgetAll();
    }

    /** Android shows no picture of a private page among the recent apps, and takes no screenshot of it. */
    void hideFromPictures(boolean hidden) {
        if (hidden) {
            getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        } else {
            getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
        }
    }

    // Settings

    /** Light or dark for the websites, which follow the app. Android keeps it. Before Android 12, they follow the system. */
    void theme(int mode) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            getSystemService(UiModeManager.class).setApplicationNightMode(mode);
        }
    }

    /** The version of the engine, or nothing when Android doesn't say. */
    String engine() {
        try {
            return Identity.version(WebView.getCurrentWebViewPackage());
        } catch (PackageManager.NameNotFoundException unknown) {
            return "";
        }
    }

    // Other apps

    /** Opens a link of another app. The page only gets to pick an app that says it takes links from websites. */
    boolean openOutside(String url) {
        try {
            Intent intent = Intent.parseUri(url, Intent.URI_INTENT_SCHEME);
            intent.addCategory(Intent.CATEGORY_BROWSABLE);
            intent.setComponent(null);
            intent.setSelector(null);
            intent.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(intent);
            return true;
        } catch (java.net.URISyntaxException | ActivityNotFoundException | SecurityException none) {
            return false;
        }
    }

    void share(String url) {
        Intent intent = new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, url);
        startActivity(Intent.createChooser(intent, null));
    }
}
