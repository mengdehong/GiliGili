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
        if (event.hasModifiers(KeyEvent.META_SHIFT_ON)) {
            return switch (code) {
                case KeyEvent.KEYCODE_SLASH -> "shift-/";
                case KeyEvent.KEYCODE_DPAD_RIGHT -> "shift-right";
                case KeyEvent.KEYCODE_Q -> "shift-q";
                case KeyEvent.KEYCODE_R -> "shift-r";
                case KeyEvent.KEYCODE_I -> "shift-i";
                case KeyEvent.KEYCODE_C -> "shift-c";
                case KeyEvent.KEYCODE_L -> "shift-l";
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
            case KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_D, KeyEvent.KEYCODE_F, KeyEvent.KEYCODE_L,
                 KeyEvent.KEYCODE_M, KeyEvent.KEYCODE_O, KeyEvent.KEYCODE_P,
                 KeyEvent.KEYCODE_U, KeyEvent.KEYCODE_Z ->
                    Character.toString((char) ('a' + code - KeyEvent.KEYCODE_A));
            case KeyEvent.KEYCODE_COMMA -> ",";
            case KeyEvent.KEYCODE_PERIOD -> ".";
            case KeyEvent.KEYCODE_LEFT_BRACKET -> "[";
            case KeyEvent.KEYCODE_RIGHT_BRACKET -> "]";
            case KeyEvent.KEYCODE_F5 -> "secondary-r";
            default -> null;
        };
    }
}
