package com.longbridge.nsh;

import android.os.Bundle;

final class ImageTestProbe {
    private ImageTestProbe() {}
    static int activeRegions() { return 0; }
    static boolean bounded() { return false; }
    static Bundle snapshot() { return new Bundle(); }
}
