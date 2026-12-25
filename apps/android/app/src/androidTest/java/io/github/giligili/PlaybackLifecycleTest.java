package io.github.giligili;

import androidx.media3.common.util.UnstableApi;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

@UnstableApi
final class PlaybackLifecycleTest {
    static void run() throws Exception {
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

        stopTransitions();
        fallbackDrainingTransitions();
        mpvSurfaceDetachAndRetire();
    }

    private static void stopTransitions() {
        if (VideoSurface.stopAction(true, VideoSurface.PlaybackState.Kind.ACTIVE, true)
                != VideoSurface.StopAction.PAUSE_ACTIVE_LISTENING) {
            throw new AssertionError("foreground active listening stop should pause");
        }
        if (VideoSurface.stopAction(true, VideoSurface.PlaybackState.Kind.ACTIVE, false)
                != VideoSurface.StopAction.RELEASE) {
            throw new AssertionError("inactive listening stop should release");
        }
        if (VideoSurface.stopAction(false, VideoSurface.PlaybackState.Kind.ACTIVE, true)
                != VideoSurface.StopAction.RELEASE) {
            throw new AssertionError("background listening stop should release");
        }
        for (VideoSurface.PlaybackState.Kind kind : VideoSurface.PlaybackState.Kind.values()) {
            if (kind == VideoSurface.PlaybackState.Kind.ACTIVE) continue;
            if (VideoSurface.stopAction(true, kind, true) != VideoSurface.StopAction.RELEASE) {
                throw new AssertionError("non-active stop must release for " + kind);
            }
        }
    }

    private static void fallbackDrainingTransitions() {
        if (!VideoSurface.canOpen(VideoSurface.PlaybackState.Kind.IDLE)) {
            throw new AssertionError("idle should allow open");
        }
        for (VideoSurface.PlaybackState.Kind kind : VideoSurface.PlaybackState.Kind.values()) {
            if (kind == VideoSurface.PlaybackState.Kind.IDLE) continue;
            if (VideoSurface.canOpen(kind)) {
                throw new AssertionError("non-idle state must block open: " + kind);
            }
        }
        VideoSurface.PlaybackState draining = new VideoSurface.PlaybackState.FallbackDraining(7, 1000);
        if (!VideoSurface.canFinishFallback(draining, 7, 7)) {
            throw new AssertionError("matching fallback token must finish");
        }
        if (VideoSurface.canFinishFallback(draining, 7, 8)) {
            throw new AssertionError("bumped generation must reject stale fallback");
        }
        if (VideoSurface.canFinishFallback(new VideoSurface.PlaybackState.FallbackDraining(8, 1000), 7, 8)) {
            throw new AssertionError("mismatched draining token must reject stale fallback");
        }
        if (VideoSurface.canFinishFallback(VideoSurface.PlaybackState.Idle.INSTANCE, 7, 7)) {
            throw new AssertionError("cleared draining state must reject fallback");
        }
        if (!VideoSurface.togglePlayRequested(VideoSurface.PlaybackState.Kind.FALLBACK_DRAINING, false, true)) {
            throw new AssertionError("toggle during draining must reflect desiredPlaying");
        }
        if (VideoSurface.togglePlayRequested(VideoSurface.PlaybackState.Kind.FALLBACK_DRAINING, true, false)) {
            throw new AssertionError("toggle during draining with desiredPlaying=false");
        }
        if (!VideoSurface.activeForMemoryPressure(VideoSurface.PlaybackState.Kind.FALLBACK_DRAINING)) {
            throw new AssertionError("memory pressure must cancel fallback draining");
        }
    }

    private static void mpvSurfaceDetachAndRetire() throws Exception {
        CountDownLatch closeStarted = new CountDownLatch(1);
        CountDownLatch allowCloseFinish = new CountDownLatch(1);
        AtomicBoolean closeFinished = new AtomicBoolean();
        AtomicBoolean surfaceReleased = new AtomicBoolean();
        AtomicBoolean releasedEarly = new AtomicBoolean();
        CompletableFuture<Void> closing = MpvPlayer.EngineState.closeAsync(() -> {
            closeStarted.countDown();
            try {
                if (!allowCloseFinish.await(5, TimeUnit.SECONDS)) throw new AssertionError("close latch timeout");
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                throw new AssertionError(e);
            }
            closeFinished.set(true);
        }, () -> {
            if (!closeFinished.get()) releasedEarly.set(true);
            surfaceReleased.set(true);
        });
        if (!closeStarted.await(5, TimeUnit.SECONDS)) throw new AssertionError("close did not start");
        if (surfaceReleased.get() || closing.isDone()) {
            throw new AssertionError("surface released before native close finished");
        }
        allowCloseFinish.countDown();
        closing.get(5, TimeUnit.SECONDS);
        if (!closeFinished.get() || !surfaceReleased.get() || releasedEarly.get()) {
            throw new AssertionError("surface must release strictly after native close");
        }

        AtomicBoolean releasedOnFailure = new AtomicBoolean();
        CompletableFuture<Void> failedClose = MpvPlayer.EngineState.closeAsync(() -> {
            throw new RuntimeException("close error");
        }, () -> releasedOnFailure.set(true));
        try {
            failedClose.get(5, TimeUnit.SECONDS);
            throw new AssertionError("expected close exception");
        } catch (java.util.concurrent.ExecutionException expected) {
        }
        if (!releasedOnFailure.get()) {
            throw new AssertionError("surface must still release when close throws");
        }

        CompletableFuture<Void> earlier = new CompletableFuture<>();
        CompletableFuture<Void> combined = MpvPlayer.EngineState.combineStopped(earlier, CompletableFuture.completedFuture(null));
        if (combined.isDone()) throw new AssertionError("combined stopped must wait for earlier close");
        earlier.complete(null);
        combined.get(5, TimeUnit.SECONDS);

        MpvPlayer.EngineState waiting = new MpvPlayer.EngineState.AwaitingSurfaceRetire(3);
        if (!MpvPlayer.EngineState.shouldResumeAfterRetire(waiting, 3, 3)) {
            throw new AssertionError("matching retire generation must resume");
        }
        if (MpvPlayer.EngineState.shouldResumeAfterRetire(waiting, 3, 4)) {
            throw new AssertionError("newer surface generation must reject stale retire");
        }
        if (MpvPlayer.EngineState.shouldResumeAfterRetire(new MpvPlayer.EngineState.AwaitingSurfaceRetire(4), 3, 4)) {
            throw new AssertionError("mismatched awaiting generation must reject stale retire");
        }
        if (MpvPlayer.EngineState.shouldResumeAfterRetire(MpvPlayer.EngineState.Prepared.INSTANCE, 3, 3)
                || MpvPlayer.EngineState.shouldResumeAfterRetire(MpvPlayer.EngineState.Released.INSTANCE, 3, 3)) {
            throw new AssertionError("non-awaiting engine state must reject stale retire");
        }
    }
}
