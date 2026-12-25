package io.github.dankdown10256.arcus;

import android.os.Message;
import android.widget.FrameLayout;

/** The Rust side, in src/native.rs. All of these are called on the main thread. */
final class Native {
    static {
        System.loadLibrary("arcus_android");
    }

    private Native() {}

    // What a page can tell. src/native.rs has the same numbers.
    static final int STARTED = 0;
    static final int MOVED = 1;
    static final int FINISHED = 2;
    static final int TITLE = 3;
    static final int PROGRESS = 4;
    static final int ICON = 5;
    static final int CLOSED = 6;
    static final int GONE = 7;
    static final int EXTERNAL = 8;
    static final int LINK_HELD = 9;
    static final int DOWNLOAD = 10;
    static final int NOT_SECURE = 11;

    // A finger that drags. src/native.rs has the same numbers.
    static final int DRAG_MOVED = 0;
    static final int DRAG_ENDED = 1;
    static final int DRAG_CANCELED = 2;

    static native void start(Main main, FrameLayout root, String data, String cache, String language, boolean dark, float density);

    static native void insets(int top, int bottom, int keyboard);

    static native void dark(boolean dark);

    static native void left();

    static native void returned();

    static native void back();

    static native void open(String url);

    /** Something with a number of its own was tapped, held or is due. */
    static native void did(long what);

    static native void typed(String text);

    static native void answered(long what, String text);

    static native void dragged(long what, int phase, float x, float y, float speedX, float speedY);

    static native void page(long page, int what, String text, int number);

    static native void scrolled(long page, int from, int to);

    /** A page opened a window. The message waits for a view to show it in. */
    static native void popup(long page, Message message);
}
