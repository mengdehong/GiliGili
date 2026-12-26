package io.github.giligili;

import androidx.media3.common.util.UnstableApi;
import java.lang.ref.WeakReference;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

@UnstableApi
final class PlaybackLifecycleTest {
    static void run() throws Exception {
        pipTransitions();
        transformGating();
        stopTransitions();
        fallbackDrainingTransitions();
        listeningStateTransitions();
        overlayPlanAndMaskTransitions();
        mpvSurfaceDetachAndRetire();
    }

    private static void pipTransitions() {
        long start = 10_000;
        long deadline = start + PlaybackLifecycle.ADMISSION_MS;
        PlaybackLifecycle.PipState idle = PlaybackLifecycle.PipState.Idle.INSTANCE;
        if (PlaybackLifecycle.keepLease(idle, true, start)) {
            throw new AssertionError("idle lease must not keep playback");
        }
        PlaybackLifecycle.PipState entering = PlaybackLifecycle.reduce(
                idle, new PlaybackLifecycle.PipEvent.Request(new WeakReference<>(null), 42), start);
        if (!(entering instanceof PlaybackLifecycle.PipState.Entering e) || e.deadline() != deadline || e.source() != 42) {
            throw new AssertionError("request must enter admission");
        }
        if (!PlaybackLifecycle.keepLease(entering, false, start + 500)) {
            throw new AssertionError("admission window");
        }
        if (PlaybackLifecycle.keepLease(entering, false, deadline)) {
            throw new AssertionError("admission expired");
        }
        if (PlaybackLifecycle.reduce(entering, new PlaybackLifecycle.PipEvent.Resumed(false), start + 100) != entering) {
            throw new AssertionError("resumed must not clobber entering");
        }

        PlaybackLifecycle.PipState active = PlaybackLifecycle.reduce(
                entering, PlaybackLifecycle.PipEvent.Confirm.INSTANCE, start + 300);
        if (active.kind() != PlaybackLifecycle.PipState.Kind.ACTIVE) {
            throw new AssertionError("confirm must activate pip");
        }
        if (!PlaybackLifecycle.keepLease(active, true, deadline + 50_000)) {
            throw new AssertionError("active pip");
        }
        if (PlaybackLifecycle.keepLease(active, false, deadline + 50_000)) {
            throw new AssertionError("active pip without inPip");
        }

        long exitStart = 70_000;
        long exitingUntil = exitStart + PlaybackLifecycle.EXIT_GRACE_MS;
        PlaybackLifecycle.PipState grace = PlaybackLifecycle.reduce(
                active, new PlaybackLifecycle.PipEvent.Exit(true), exitStart);
        if (!(grace instanceof PlaybackLifecycle.PipState.ExitingGrace g) || g.until() != exitingUntil) {
            throw new AssertionError("exit with grace");
        }
        if (!PlaybackLifecycle.keepLease(grace, false, exitStart + 400)) {
            throw new AssertionError("exiting pip grace");
        }
        if (PlaybackLifecycle.keepLease(grace, false, exitingUntil)) {
            throw new AssertionError("exiting pip grace expired");
        }

        PlaybackLifecycle.PipState resumedOnce = PlaybackLifecycle.reduce(
                grace, new PlaybackLifecycle.PipEvent.Resumed(false), exitStart + 500);
        if (resumedOnce.kind() != PlaybackLifecycle.PipState.Kind.IDLE) {
            throw new AssertionError("resume outside pip clears grace");
        }
        PlaybackLifecycle.PipState resumedTwice = PlaybackLifecycle.reduce(
                resumedOnce, new PlaybackLifecycle.PipEvent.Resumed(false), exitStart + 500);
        if (resumedTwice.kind() != PlaybackLifecycle.PipState.Kind.IDLE) {
            throw new AssertionError("idempotent resume");
        }

        PlaybackLifecycle.PipState immediateExit = PlaybackLifecycle.reduce(
                active, new PlaybackLifecycle.PipEvent.Exit(false), exitStart);
        if (immediateExit.kind() != PlaybackLifecycle.PipState.Kind.IDLE) {
            throw new AssertionError("exit without grace clears immediately");
        }

        PlaybackLifecycle.PipState disposed = PlaybackLifecycle.reduce(
                active, PlaybackLifecycle.PipEvent.Dispose.INSTANCE, exitStart);
        if (disposed.kind() != PlaybackLifecycle.PipState.Kind.DISPOSED
                || PlaybackLifecycle.keepLease(disposed, true, exitStart)) {
            throw new AssertionError("disposed pip must be terminal");
        }
        if (PlaybackLifecycle.reduce(disposed, new PlaybackLifecycle.PipEvent.Request(new WeakReference<>(null), 1), exitStart)
                .kind() != PlaybackLifecycle.PipState.Kind.DISPOSED
                || PlaybackLifecycle.reduce(disposed, PlaybackLifecycle.PipEvent.Clear.INSTANCE, exitStart)
                .kind() != PlaybackLifecycle.PipState.Kind.DISPOSED) {
            throw new AssertionError("disposed pip must ignore subsequent events");
        }
    }

    private static void transformGating() {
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

        if (!PlaybackLifecycle.keepVisibleInMultiWindow(true, true, false, false, false)) {
            throw new AssertionError("visible multi-window retains playback");
        }
        if (PlaybackLifecycle.keepVisibleInMultiWindow(false, true, false, false, false)) {
            throw new AssertionError("stopped multi-window does not retain playback");
        }
        if (PlaybackLifecycle.keepVisibleInMultiWindow(true, false, false, false, false)) {
            throw new AssertionError("single window pauses on pause");
        }
        if (PlaybackLifecycle.keepVisibleInMultiWindow(true, true, true, false, false)) {
            throw new AssertionError("pip uses lease rather than multi-window retention");
        }
        if (PlaybackLifecycle.keepVisibleInMultiWindow(true, true, false, true, false)) {
            throw new AssertionError("finishing multi-window releases");
        }
        if (PlaybackLifecycle.keepVisibleInMultiWindow(true, true, false, false, true)) {
            throw new AssertionError("destroyed multi-window releases");
        }
        if (!VideoSurface.foregroundForHost(false, false, true)) {
            throw new AssertionError("visible multi-window keeps foreground across source transition");
        }
        if (VideoSurface.foregroundForHost(false, false, false)) {
            throw new AssertionError("stopped or backgrounded host stays non-foreground");
        }
        if (!VideoSurface.foregroundForHost(false, true, false)) {
            throw new AssertionError("pip lease keeps foreground across source transition");
        }
        if (VideoSurface.resolveHostVisibility(false, true, true, false) != VideoSurface.HostVisibility.PIP) {
            throw new AssertionError("pip lease takes precedence over multi-window for transform gating");
        }
        if (VideoSurface.resolveHostVisibility(false, false, true, false) != VideoSurface.HostVisibility.FOREGROUND) {
            throw new AssertionError("visible multi-window resolves to foreground visibility");
        }
    }

    private static void stopTransitions() {
        if (!VideoSurface.inForeground(VideoSurface.HostVisibility.FOREGROUND)
                || !VideoSurface.inForeground(VideoSurface.HostVisibility.PIP)
                || VideoSurface.inForeground(VideoSurface.HostVisibility.BACKGROUND_LISTENING)
                || VideoSurface.inForeground(VideoSurface.HostVisibility.HIDDEN)) {
            throw new AssertionError("host visibility foreground mapping");
        }
        if (!VideoSurface.allowsPlayback(VideoSurface.HostVisibility.BACKGROUND_LISTENING, true)
                || VideoSurface.allowsPlayback(VideoSurface.HostVisibility.BACKGROUND_LISTENING, false)
                || VideoSurface.allowsPlayback(VideoSurface.HostVisibility.HIDDEN, true)) {
            throw new AssertionError("host visibility playback permission");
        }
        if (VideoSurface.stopAction(VideoSurface.HostVisibility.FOREGROUND,
                VideoSurface.PlaybackState.Kind.ACTIVE, ListeningService.State.FOREGROUND_PLAYING)
                != VideoSurface.StopAction.PAUSE_ACTIVE_LISTENING) {
            throw new AssertionError("foreground active listening stop should pause");
        }
        if (VideoSurface.stopAction(VideoSurface.HostVisibility.FOREGROUND,
                VideoSurface.PlaybackState.Kind.ACTIVE, ListeningService.State.FOREGROUND_PAUSED_GRACE)
                != VideoSurface.StopAction.PAUSE_ACTIVE_LISTENING) {
            throw new AssertionError("foreground paused-grace listening stop should pause");
        }
        if (VideoSurface.stopAction(VideoSurface.HostVisibility.FOREGROUND,
                VideoSurface.PlaybackState.Kind.ACTIVE, ListeningService.State.STARTING)
                != VideoSurface.StopAction.RELEASE) {
            throw new AssertionError("starting listening stop should release");
        }
        if (VideoSurface.stopAction(VideoSurface.HostVisibility.BACKGROUND_LISTENING,
                VideoSurface.PlaybackState.Kind.ACTIVE, ListeningService.State.FOREGROUND_PLAYING)
                != VideoSurface.StopAction.RELEASE) {
            throw new AssertionError("background listening stop should release");
        }
        for (VideoSurface.PlaybackState.Kind kind : VideoSurface.PlaybackState.Kind.values()) {
            if (kind == VideoSurface.PlaybackState.Kind.ACTIVE) continue;
            if (VideoSurface.stopAction(VideoSurface.HostVisibility.FOREGROUND, kind,
                    ListeningService.State.FOREGROUND_PLAYING) != VideoSurface.StopAction.RELEASE) {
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

    private static void listeningStateTransitions() {
        ListeningService.State s = ListeningService.State.IDLE;
        if (s.isOpen() || s.isForeground()) throw new AssertionError("idle listening");
        s = ListeningService.nextState(s, ListeningService.Event.START_REQUESTED);
        if (s != ListeningService.State.STARTING || !s.isOpen() || s.isForeground()) {
            throw new AssertionError("starting listening");
        }
        s = ListeningService.nextState(s, ListeningService.Event.PROMOTED_PLAYING);
        if (s != ListeningService.State.FOREGROUND_PLAYING || !s.isForeground()) {
            throw new AssertionError("promoted playing");
        }
        s = ListeningService.nextState(s, ListeningService.Event.PLAYBACK_PAUSED);
        if (s != ListeningService.State.FOREGROUND_PAUSED_GRACE || !s.isForeground()) {
            throw new AssertionError("paused grace");
        }
        s = ListeningService.nextState(s, ListeningService.Event.PLAYBACK_PLAYING);
        if (s != ListeningService.State.FOREGROUND_PLAYING) {
            throw new AssertionError("resumed playing");
        }
        s = ListeningService.nextState(s, ListeningService.Event.STOP);
        if (s != ListeningService.State.STOPPED || s.isOpen() || s.isForeground()) {
            throw new AssertionError("stopped listening");
        }
        if (ListeningService.nextState(s, ListeningService.Event.PROMOTED_PLAYING) != ListeningService.State.STOPPED) {
            throw new AssertionError("stopped listening must stay stopped");
        }
        ListeningService.State abortedStart = ListeningService.nextState(
                ListeningService.State.STARTING, ListeningService.Event.STOP);
        if (abortedStart != ListeningService.State.STOPPED
                || ListeningService.nextState(abortedStart, ListeningService.Event.PROMOTED_PAUSED) != ListeningService.State.STOPPED) {
            throw new AssertionError("cancelled start cannot promote");
        }
        if (ListeningService.nextState(ListeningService.State.STARTING, ListeningService.Event.PROMOTED_PAUSED)
                != ListeningService.State.FOREGROUND_PAUSED_GRACE) {
            throw new AssertionError("promoted paused grace");
        }
    }

    private static void overlayPlanAndMaskTransitions() {
        VideoOverlay.Plan plan = new VideoOverlay.Plan(
                1, 1280, 720, 2f, 20f, 30f, null, 1f, 1f, -15f, 5f,
                22f, 32f, -16f, 6f, null, 4000, null, null, 0);
        VideoOverlay.Crop cropA = new VideoOverlay.Crop(0, 0, 1, 1, PictureTransform.IDENTITY);
        VideoOverlay.Crop cropB = new VideoOverlay.Crop(0.1, 0, 0.8, 1, PictureTransform.IDENTITY);
        double[] edges = new double[] { 4, 99 };

        VideoOverlay.PlanState computingMask = new VideoOverlay.PlanState.Ready(
                plan, new VideoOverlay.SubjectMaskState.Computing(5, 99, cropA));
        if (VideoOverlay.PlanState.isPlanReady(computingMask)) {
            throw new AssertionError("computing mask should not report planReady");
        }
        VideoOverlay.PlanState cancelledMask = VideoOverlay.PlanState.cancel(computingMask);
        if (!(cancelledMask instanceof VideoOverlay.PlanState.Ready readyAfterCancel)
                || readyAfterCancel.plan() != plan
                || readyAfterCancel.mask().kind() != VideoOverlay.SubjectMaskState.Kind.NONE
                || !VideoOverlay.PlanState.isPlanReady(cancelledMask)) {
            throw new AssertionError("cancel during mask refresh must preserve valid plan");
        }
        if (!VideoOverlay.PlanState.needsMaskRefresh(cancelledMask, 99, cropA)) {
            throw new AssertionError("preserved plan after mask cancel needs mask refresh");
        }

        VideoOverlay.PlanState building = new VideoOverlay.PlanState.Building(6, plan);
        if (VideoOverlay.PlanState.isPlanReady(building)
                || VideoOverlay.PlanState.cancel(building).kind() != VideoOverlay.PlanState.Kind.NONE) {
            throw new AssertionError("cancel during build must clear building state");
        }

        VideoOverlay.PlanState builtWithCropChange = VideoOverlay.PlanState.completeBuild(
                building, 6, plan, 99, cropA, edges, 99, cropB);
        if (!(builtWithCropChange instanceof VideoOverlay.PlanState.Ready r1)
                || r1.mask().kind() != VideoOverlay.SubjectMaskState.Kind.NONE
                || VideoOverlay.PlanState.activeSubjects(builtWithCropChange) != null
                || !VideoOverlay.PlanState.needsMaskRefresh(builtWithCropChange, 99, cropB)) {
            throw new AssertionError("crop change during build must drop stale edges and trigger refresh");
        }

        VideoOverlay.PlanState builtMatching = VideoOverlay.PlanState.completeBuild(
                building, 6, plan, 99, cropA, edges, 99, cropA);
        if (VideoOverlay.PlanState.activeSubjects(builtMatching) != edges
                || VideoOverlay.PlanState.needsMaskRefresh(builtMatching, 99, cropA)) {
            throw new AssertionError("matching build must install edges");
        }

        VideoOverlay.PlanState maskCropChanged = VideoOverlay.PlanState.completeMask(
                computingMask, 5, edges, 99, cropB);
        if (VideoOverlay.PlanState.activeSubjects(maskCropChanged) != null
                || !VideoOverlay.PlanState.needsMaskRefresh(maskCropChanged, 99, cropB)) {
            throw new AssertionError("crop change during mask compute must drop stale edges");
        }
        if (VideoOverlay.PlanState.completeMask(computingMask, 4, edges, 99, cropA) != computingMask) {
            throw new AssertionError("stale mask ticket must be ignored");
        }
        VideoOverlay.PlanState maskMatched = VideoOverlay.PlanState.completeMask(
                computingMask, 5, edges, 99, cropA);
        if (VideoOverlay.PlanState.activeSubjects(maskMatched) != edges
                || !VideoOverlay.PlanState.isPlanReady(maskMatched)) {
            throw new AssertionError("matching mask completion must become ready");
        }
        if (VideoOverlay.PlanState.invalidateMask(building) != building) {
            throw new AssertionError("invalidateMask must not drop in-flight build");
        }
        VideoOverlay.PlanState invalidated = VideoOverlay.PlanState.invalidateMask(maskMatched);
        if (VideoOverlay.PlanState.activeSubjects(invalidated) != null || invalidated.activePlan() != plan) {
            throw new AssertionError("invalidateMask must keep plan and clear mask");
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

        MpvPlayer.EngineState.Running opening = new MpvPlayer.EngineState.Running(9, false);
        if (opening.queueOrDispatchSeek(500) || opening.queueOrDispatchSeek(1200)
                || opening.revision != 0 || !Long.valueOf(1200L).equals(opening.pendingSeekMs)) {
            throw new AssertionError("pre-load seeks must coalesce without dispatching");
        }
        if (opening.markLoadedAndTakeSeek("buffering") != null || opening.loaded) {
            throw new AssertionError("buffering phase must not flush pre-load seek");
        }
        Long dispatched = opening.markLoadedAndTakeSeek("playing");
        if (!Long.valueOf(1200L).equals(dispatched) || !opening.loaded
                || opening.pendingSeekMs != null || opening.revision != 1) {
            throw new AssertionError("first ready phase must flush latest pre-load seek");
        }
        if (!opening.queueOrDispatchSeek(2400) || opening.revision != 2) {
            throw new AssertionError("post-load seek must dispatch immediately");
        }
    }
}
