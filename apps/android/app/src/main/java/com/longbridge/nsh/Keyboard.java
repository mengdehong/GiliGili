package com.longbridge.nsh;

import android.view.KeyEvent;

/** Normalize physical chords. App actions, availability and focus live in Rust. */
final class Keyboard {
    private Keyboard() {}

    static String chord(KeyEvent event) {
        int code = event.getKeyCode();
        if (event.hasModifiers(KeyEvent.META_ALT_ON)) {
            return switch(code) {
                case KeyEvent.KEYCODE_DPAD_LEFT -> "alt-left";
                case KeyEvent.KEYCODE_DPAD_RIGHT -> "alt-right";
                default -> null;
            };
        }
        if (event.hasModifiers(KeyEvent.META_CTRL_ON)) {
            return switch (code) {
                case KeyEvent.KEYCODE_B -> "secondary-b";
                case KeyEvent.KEYCODE_F -> "secondary-f";
                case KeyEvent.KEYCODE_O -> "secondary-o";
                case KeyEvent.KEYCODE_R -> "secondary-r";
                case KeyEvent.KEYCODE_COMMA -> "secondary-,";
                case KeyEvent.KEYCODE_LEFT_BRACKET -> "ctrl-[";
                case KeyEvent.KEYCODE_RIGHT_BRACKET -> "ctrl-]";
                case KeyEvent.KEYCODE_1, KeyEvent.KEYCODE_2, KeyEvent.KEYCODE_3,
                     KeyEvent.KEYCODE_4, KeyEvent.KEYCODE_5 -> "secondary-" + (code - KeyEvent.KEYCODE_0);
                default -> null;
            };
        }
        boolean shift = event.hasModifiers(KeyEvent.META_SHIFT_ON);
        if ((shift || event.hasNoModifiers()) && code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z) {
            return (shift ? "shift-" : "") + (char) ('a' + code - KeyEvent.KEYCODE_A);
        }
        if (shift) {
            return switch (code) {
                case KeyEvent.KEYCODE_SLASH -> "shift-/";
                case KeyEvent.KEYCODE_DPAD_RIGHT -> "shift-right";
                default -> null;
            };
        }
        if (!event.hasNoModifiers()) return null;
        if (code >= KeyEvent.KEYCODE_0 && code <= KeyEvent.KEYCODE_9) {
            return Integer.toString(code - KeyEvent.KEYCODE_0);
        }
        if (code >= KeyEvent.KEYCODE_NUMPAD_0 && code <= KeyEvent.KEYCODE_NUMPAD_9) {
            return Integer.toString(code - KeyEvent.KEYCODE_NUMPAD_0);
        }
        return switch (code) {
            case KeyEvent.KEYCODE_SLASH -> "/";
            case KeyEvent.KEYCODE_COMMA -> ",";
            case KeyEvent.KEYCODE_PERIOD -> ".";
            case KeyEvent.KEYCODE_LEFT_BRACKET -> "[";
            case KeyEvent.KEYCODE_RIGHT_BRACKET -> "]";
            case KeyEvent.KEYCODE_F5 -> "secondary-r";
            case KeyEvent.KEYCODE_FORWARD -> "alt-right";
            default -> null;
        };
    }

    static boolean keepInEditor(int keyCode, boolean multiline) {
        if (keyCode == KeyEvent.KEYCODE_TAB || keyCode == KeyEvent.KEYCODE_ESCAPE) return false;
        return keyCode != KeyEvent.KEYCODE_DPAD_DOWN || multiline;
    }
}
