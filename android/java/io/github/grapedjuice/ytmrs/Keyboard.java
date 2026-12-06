package io.github.grapedjuice.ytmrs;

import android.app.Activity;
import android.content.Context;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import java.util.concurrent.ConcurrentLinkedQueue;

/**
 * The on-screen keyboard's way into the app. NativeActivity's own view is no text field, so
 * a keyboard types into it through a stand-in that only takes finished text. A keyboard that
 * keeps a word in progress (Vietnamese Telex, or predictions) then puts nothing in the app.
 * This view is a text field to the keyboard, and hands each change to android.rs as it comes,
 * through poll(). The text itself stays in the app's own text fields.
 */
public final class Keyboard {
    /** Each change: "p" and the word in progress, "c" and finished text, "b" Backspace, "e" Enter. */
    private static final ConcurrentLinkedQueue<String> changes = new ConcurrentLinkedQueue<>();
    private static Field field;

    private Keyboard() {}

    /** Wakes the app to take the changes: registered by android.rs. */
    private static native void wake();

    private static void push(String change) {
        changes.add(change);
        wake();
    }

    public static String poll() {
        return changes.poll();
    }

    public static void show(final Activity activity) {
        activity.runOnUiThread(() -> {
            if (field == null) {
                field = new Field(activity);
                activity.addContentView(field, new ViewGroup.LayoutParams(1, 1));
            }
            field.requestFocus();
            InputMethodManager imm = activity.getSystemService(InputMethodManager.class);
            // A fresh start: what the keyboard knows of the text is only what it typed now.
            imm.restartInput(field);
            imm.showSoftInput(field, 0);
        });
    }

    public static void hide(final Activity activity) {
        activity.runOnUiThread(() -> {
            if (field == null) {
                return;
            }
            InputMethodManager imm = activity.getSystemService(InputMethodManager.class);
            imm.hideSoftInputFromWindow(field.getWindowToken(), 0);
            field.clearFocus();
        });
    }

    private static final class Field extends View {
        Field(Context context) {
            super(context);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo info) {
            info.inputType = InputType.TYPE_CLASS_TEXT;
            info.imeOptions = EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
            return new Connection(this);
        }
    }

    /** Keeps the keyboard's own copy of what it typed (it reads it back), and passes each change on. */
    private static final class Connection extends BaseInputConnection {
        /** The word in progress, as the app shows it. */
        private String composing = "";

        Connection(View view) {
            super(view, true);
        }

        @Override
        public boolean setComposingText(CharSequence text, int newCursorPosition) {
            super.setComposingText(text, newCursorPosition);
            composing = text.toString();
            push("p" + composing);
            return true;
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition) {
            super.commitText(text, newCursorPosition);
            composing = "";
            String t = text.toString();
            if (t.equals("\n")) {
                push("e");
            } else {
                push("c" + t);
            }
            return true;
        }

        @Override
        public boolean finishComposingText() {
            super.finishComposingText();
            if (!composing.isEmpty()) {
                push("c" + composing);
                composing = "";
            }
            return true;
        }

        @Override
        public boolean deleteSurroundingText(int beforeLength, int afterLength) {
            super.deleteSurroundingText(beforeLength, afterLength);
            for (int i = 0; i < beforeLength; i++) {
                push("b");
            }
            return true;
        }

        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (event.getAction() != KeyEvent.ACTION_DOWN) {
                return true;
            }
            switch (event.getKeyCode()) {
                case KeyEvent.KEYCODE_DEL:
                    push("b");
                    break;
                case KeyEvent.KEYCODE_ENTER:
                case KeyEvent.KEYCODE_NUMPAD_ENTER:
                    push("e");
                    break;
                default:
                    int c = event.getUnicodeChar();
                    if (c != 0) {
                        push("c" + new String(Character.toChars(c)));
                    }
            }
            return true;
        }

        @Override
        public boolean performEditorAction(int action) {
            push("e");
            return true;
        }
    }
}
