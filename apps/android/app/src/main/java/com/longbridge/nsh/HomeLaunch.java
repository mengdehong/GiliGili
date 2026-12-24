package com.longbridge.nsh;

import android.app.Activity;
import android.os.Process;
import android.os.SystemClock;
import android.util.Log;
import android.view.View;

/** One home grid per newly launched Activity. Covers and video arrive separately. */
final class HomeLaunch {
    private final long boot = SystemClock.elapsedRealtime();
    private final long created = SystemClock.uptimeMillis();
    private long started;
    private boolean requested;
    private boolean committed;
    private boolean stopped;

    void started() {
        started = SystemClock.uptimeMillis();
    }

    void stop() {
        stopped = true;
    }

    boolean pending() {
        return !stopped && !committed;
    }

    boolean requested() {
        return requested;
    }

    void visible(Activity activity, View root, Object value) {
        if (stopped || requested || !root.isAttachedToWindow() || !root.isHardwareAccelerated()) return;
        if (!"load".equals(value) && !"snapshot".equals(value) && !"stale".equals(value)) return;
        requested = true;
        long ready = SystemClock.uptimeMillis();
        root.getViewTreeObserver().registerFrameCommitCallback(() -> {
            if (stopped || activity.isDestroyed() || activity.isFinishing() || !root.isShown()) return;
            committed = true;
            long submitted = SystemClock.uptimeMillis();
            activity.reportFullyDrawn();
            Log.i("GiliGiliLaunch", "home boot=" + boot + " source=" + value
                    + " prior=" + (created - Process.getStartUptimeMillis())
                    + " setup=" + (started - created)
                    + " ready=" + (ready - created)
                    + " submitted=" + (submitted - created));
        });
        // A cached page may otherwise be completely idle after layout.
        root.invalidate();
    }
}
