package com.longbridge.nsh;

import android.view.KeyEvent;

public final class KeyboardTest {
    private static KeyEvent down(int code, int meta) {
        return new KeyEvent(0, 0, KeyEvent.ACTION_DOWN, code, 0, meta);
    }

    public static void run() {
        check("secondary-b", Keyboard.chord(down(KeyEvent.KEYCODE_B, KeyEvent.META_CTRL_ON)), "ctrl-b");
        check("secondary-f", Keyboard.chord(down(KeyEvent.KEYCODE_F, KeyEvent.META_CTRL_ON)), "ctrl-f");
        check("secondary-r", Keyboard.chord(down(KeyEvent.KEYCODE_F5, 0)), "f5");
        check("alt-left", Keyboard.chord(down(KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.META_ALT_ON)), "alt-left");
        check("alt-right", Keyboard.chord(down(KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.META_ALT_ON)), "alt-right");
        check("alt-right", Keyboard.chord(down(KeyEvent.KEYCODE_FORWARD, 0)), "forward button");
        check("b", Keyboard.chord(down(KeyEvent.KEYCODE_B, 0)), "player sidebar");
        check("shift-/", Keyboard.chord(down(KeyEvent.KEYCODE_SLASH, KeyEvent.META_SHIFT_ON)), "help");

        if (Keyboard.keepInEditor(KeyEvent.KEYCODE_TAB, false)) throw new AssertionError("single-line tab");
        if (Keyboard.keepInEditor(KeyEvent.KEYCODE_TAB, true)) throw new AssertionError("multiline tab");
        if (Keyboard.keepInEditor(KeyEvent.KEYCODE_ESCAPE, false)) throw new AssertionError("single-line escape");
        if (Keyboard.keepInEditor(KeyEvent.KEYCODE_ESCAPE, true)) throw new AssertionError("multiline escape");
        if (Keyboard.keepInEditor(KeyEvent.KEYCODE_DPAD_DOWN, false)) throw new AssertionError("single-line down");
        if (!Keyboard.keepInEditor(KeyEvent.KEYCODE_DPAD_DOWN, true)) throw new AssertionError("multiline down");
        if (!Keyboard.keepInEditor(KeyEvent.KEYCODE_DPAD_UP, false)) throw new AssertionError("single-line up");
        if (!Keyboard.keepInEditor(KeyEvent.KEYCODE_SPACE, false)) throw new AssertionError("editor space");

        if (!MainActivity.shouldHideSystemBars(true, false, false)) throw new AssertionError("fullscreen hides bars");
        if (MainActivity.shouldHideSystemBars(false, false, false)) throw new AssertionError("non-fullscreen shows bars");
        if (MainActivity.shouldHideSystemBars(true, true, false)) throw new AssertionError("multi-window keeps bars");
        if (MainActivity.shouldHideSystemBars(true, false, true)) throw new AssertionError("pip keeps bars");
    }

    private static void check(String expected, String actual, String label) {
        if (!expected.equals(actual)) throw new AssertionError(label + ": expected " + expected + ", got " + actual);
    }
}
