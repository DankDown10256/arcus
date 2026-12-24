package io.github.dankdown10256.arcus;

import android.text.Editable;
import android.text.TextWatcher;
import android.view.KeyEvent;
import android.view.View;
import android.widget.TextView;

/** Every kind of listener Arcus needs. It gives Rust the number it was made with. */
final class Hear implements View.OnClickListener, View.OnLongClickListener, Runnable, TextWatcher, TextView.OnEditorActionListener {
    private final long what;

    Hear(long what) {
        this.what = what;
    }

    @Override
    public void onClick(View view) {
        Native.did(what);
    }

    @Override
    public boolean onLongClick(View view) {
        Native.did(what);
        return true;
    }

    @Override
    public void run() {
        Native.did(what);
    }

    @Override
    public boolean onEditorAction(TextView field, int action, KeyEvent event) {
        // A keyboard with keys says it twice: when Enter goes down, and when it comes up.
        if (event == null || event.getAction() == KeyEvent.ACTION_DOWN) {
            Native.did(what);
        }
        return true;
    }

    @Override
    public void beforeTextChanged(CharSequence text, int start, int count, int after) {}

    @Override
    public void onTextChanged(CharSequence text, int start, int before, int count) {}

    @Override
    public void afterTextChanged(Editable text) {
        Native.typed(text.toString());
    }
}
