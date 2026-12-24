package io.github.dankdown10256.arcus;

import android.content.Context;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.widget.FrameLayout;

/** A frame that can be dragged. What is in it keeps its taps and its scrolling until the finger goes one of its ways. */
final class Drag extends FrameLayout {
    static final int SIDEWAYS = 1;
    static final int UP = 2;
    static final int DOWN = 4;

    private final long what;
    private final int ways;
    private final int slop;
    /** A list in it that scrolls back to its top before the frame goes down. */
    View list;

    private float startX;
    private float startY;
    private boolean dragging;
    private boolean decided;
    private VelocityTracker speed;

    Drag(Context context, long what, int ways) {
        super(context);
        this.what = what;
        this.ways = ways;
        slop = ViewConfiguration.get(context).getScaledTouchSlop();
    }

    void setList(View list) {
        this.list = list;
    }

    @Override
    public boolean onInterceptTouchEvent(MotionEvent event) {
        return follow(event);
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        follow(event);
        return true;
    }

    private boolean follow(MotionEvent event) {
        // The frame moves under the finger, so its own coordinates say nothing of the speed.
        MotionEvent onScreen = MotionEvent.obtain(event);
        onScreen.offsetLocation(event.getRawX() - event.getX(), event.getRawY() - event.getY());
        float x = event.getRawX() - startX;
        float y = event.getRawY() - startY;
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                startX = event.getRawX();
                startY = event.getRawY();
                dragging = false;
                decided = false;
                if (speed != null) {
                    speed.recycle();
                }
                speed = VelocityTracker.obtain();
                speed.addMovement(onScreen);
                break;
            case MotionEvent.ACTION_MOVE:
                if (speed == null) {
                    break;
                }
                speed.addMovement(onScreen);
                if (!decided && Math.max(Math.abs(x), Math.abs(y)) > slop) {
                    decided = true;
                    dragging = goes(x, y);
                    if (dragging) {
                        getParent().requestDisallowInterceptTouchEvent(true);
                    }
                }
                if (dragging) {
                    Native.dragged(what, Native.DRAG_MOVED, x, y, 0, 0);
                }
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (dragging && speed != null) {
                    boolean ended = event.getActionMasked() == MotionEvent.ACTION_UP;
                    speed.computeCurrentVelocity(1000);
                    Native.dragged(what, ended ? Native.DRAG_ENDED : Native.DRAG_CANCELED, x, y, speed.getXVelocity(), speed.getYVelocity());
                }
                if (speed != null) {
                    speed.recycle();
                    speed = null;
                }
                boolean was = dragging;
                dragging = false;
                onScreen.recycle();
                return was;
            default:
                break;
        }
        onScreen.recycle();
        return dragging;
    }

    private boolean goes(float x, float y) {
        if (Math.abs(x) > Math.abs(y)) {
            return (ways & SIDEWAYS) != 0;
        }
        if (y < 0) {
            return (ways & UP) != 0;
        }
        return (ways & DOWN) != 0 && (list == null || !list.canScrollVertically(-1));
    }
}
