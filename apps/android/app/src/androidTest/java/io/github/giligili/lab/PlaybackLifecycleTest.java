package io.github.giligili.lab;

import androidx.media3.common.util.UnstableApi;

@UnstableApi
final class PlaybackLifecycleTest {
    static void run() {
        long start = 10_000;
        long deadline = start + PlaybackLifecycle.ADMISSION_MS;
        // Admission window before entering PiP.
        if (!PlaybackLifecycle.keepLease(false, false, deadline, 0, start + 500)) {
            throw new AssertionError("admission window");
        }
        if (PlaybackLifecycle.keepLease(false, false, deadline, 0, deadline)) {
            throw new AssertionError("admission expired");
        }
        // Active PiP keeps playback alive regardless of admission deadline.
        if (!PlaybackLifecycle.keepLease(true, true, deadline, 0, deadline + 50_000)) {
            throw new AssertionError("active pip");
        }
        // Exiting PiP grace window preserves ExoPlayer across intermediate onPause/Intent dispatch.
        long exitStart = 70_000;
        long exitingUntil = exitStart + PlaybackLifecycle.EXIT_GRACE_MS;
        if (!PlaybackLifecycle.keepLease(false, true, deadline, exitingUntil, exitStart + 400)) {
            throw new AssertionError("exiting pip grace");
        }
        if (PlaybackLifecycle.keepLease(false, true, deadline, exitingUntil, exitingUntil)) {
            throw new AssertionError("exiting pip grace expired");
        }
        // Cleared exiting grace does not retain playback once out of PiP.
        if (PlaybackLifecycle.keepLease(false, true, deadline, 0, exitStart + 100)) {
            throw new AssertionError("cleared pip lease");
        }

        // VideoSurface TextureView transform gating across PiP and expand transitions.
        if (!VideoSurface.shouldTransform(true, false, true, true, false)) {
            throw new AssertionError("resumed foreground vod allows transform");
        }
        if (VideoSurface.shouldTransform(true, false, true, false, true)) {
            throw new AssertionError("in-pip forces surface");
        }
        if (VideoSurface.shouldTransform(true, false, true, false, false)) {
            throw new AssertionError("exiting pip before onResume defers texture swap");
        }
        if (VideoSurface.shouldTransform(true, true, true, true, false)) {
            throw new AssertionError("live disables transform");
        }
        if (VideoSurface.shouldTransform(false, false, true, true, false)) {
            throw new AssertionError("audio-only disables transform");
        }
    }
}
