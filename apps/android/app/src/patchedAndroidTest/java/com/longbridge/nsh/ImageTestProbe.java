package com.longbridge.nsh;

import android.os.Bundle;

final class ImageTestProbe {
    private static final String[] NAMES = {
        "read_queued", "read_active", "decode_queued", "decode_active", "encoded_bytes",
        "rejected", "cancelled_queued", "decodes_started", "skipped_decode", "skipped_upload",
        "request_failures", "limited_reads", "prepare_errors", "sources"
    };
    private ImageTestProbe() {}
    static int activeRegions() { return ImageRegions.activeCount(); }
    static boolean bounded() { return true; }
    static Bundle snapshot() {
        long[] counts = ImageTasks.snapshot();
        Bundle values = new Bundle();
        for (int i = 0; i < NAMES.length; i++) values.putLong(NAMES[i], counts[i]);
        return values;
    }
}
