package io.github.giligili;

import android.app.Activity;
import android.app.Application;
import android.os.Bundle;
import android.os.SystemClock;
import java.lang.ref.WeakReference;
import java.util.Map;
import java.util.WeakHashMap;

final class PlaybackLifecycle implements Application.ActivityLifecycleCallbacks {
    static final long ADMISSION_MS = 2000;
    static final long EXIT_GRACE_MS = 1500;
    private static final Map<Application, PlaybackLifecycle> applications = new WeakHashMap<>();
    private final Map<Activity, Boolean> started = new WeakHashMap<>();
    private final Map<Activity, Boolean> resumed = new WeakHashMap<>();
    private final Map<VideoSurface, Boolean> videos = new WeakHashMap<>();
    private long audioTicket = SystemClock.elapsedRealtimeNanos();
    private final Map<Activity, PipState> pip = new WeakHashMap<>();

    sealed interface PipState permits PipState.Idle, PipState.Entering,
            PipState.Active, PipState.ExitingGrace, PipState.Disposed {
        enum Kind { IDLE, ENTERING, ACTIVE, EXITING_GRACE, DISPOSED }
        Kind kind();
        VideoSurface video();
        long source();

        final class Idle implements PipState {
            static final Idle INSTANCE = new Idle();
            private Idle() {}
            @Override public Kind kind() { return Kind.IDLE; }
            @Override public VideoSurface video() { return null; }
            @Override public long source() { return -1; }
        }
        record Entering(WeakReference<VideoSurface> ref, long source, long deadline) implements PipState {
            @Override public Kind kind() { return Kind.ENTERING; }
            @Override public VideoSurface video() { return ref == null ? null : ref.get(); }
        }
        record Active(WeakReference<VideoSurface> ref, long source) implements PipState {
            @Override public Kind kind() { return Kind.ACTIVE; }
            @Override public VideoSurface video() { return ref == null ? null : ref.get(); }
        }
        record ExitingGrace(WeakReference<VideoSurface> ref, long source, long until) implements PipState {
            @Override public Kind kind() { return Kind.EXITING_GRACE; }
            @Override public VideoSurface video() { return ref == null ? null : ref.get(); }
        }
        final class Disposed implements PipState {
            static final Disposed INSTANCE = new Disposed();
            private Disposed() {}
            @Override public Kind kind() { return Kind.DISPOSED; }
            @Override public VideoSurface video() { return null; }
            @Override public long source() { return -1; }
        }
    }

    sealed interface PipEvent permits PipEvent.Request, PipEvent.Confirm,
            PipEvent.Exit, PipEvent.Resumed, PipEvent.Clear, PipEvent.Dispose {
        enum Kind { REQUEST, CONFIRM, EXIT, RESUMED, CLEAR, DISPOSE }
        Kind kind();

        record Request(WeakReference<VideoSurface> ref, long source) implements PipEvent {
            @Override public Kind kind() { return Kind.REQUEST; }
        }
        final class Confirm implements PipEvent {
            static final Confirm INSTANCE = new Confirm();
            private Confirm() {}
            @Override public Kind kind() { return Kind.CONFIRM; }
        }
        record Exit(boolean keepGrace) implements PipEvent {
            @Override public Kind kind() { return Kind.EXIT; }
        }
        record Resumed(boolean inPip) implements PipEvent {
            @Override public Kind kind() { return Kind.RESUMED; }
        }
        final class Clear implements PipEvent {
            static final Clear INSTANCE = new Clear();
            private Clear() {}
            @Override public Kind kind() { return Kind.CLEAR; }
        }
        final class Dispose implements PipEvent {
            static final Dispose INSTANCE = new Dispose();
            private Dispose() {}
            @Override public Kind kind() { return Kind.DISPOSE; }
        }
    }

    static PipState reduce(PipState current, PipEvent event, long now) {
        return switch (event.kind()) {
            case REQUEST -> switch (current.kind()) {
                case IDLE, EXITING_GRACE -> {
                    PipEvent.Request req = (PipEvent.Request) event;
                    yield new PipState.Entering(req.ref(), req.source(), now + ADMISSION_MS);
                }
                case ENTERING, ACTIVE, DISPOSED -> current;
            };
            case CONFIRM -> switch (current.kind()) {
                case ENTERING -> {
                    PipState.Entering entering = (PipState.Entering) current;
                    yield new PipState.Active(entering.ref(), entering.source());
                }
                case ACTIVE, IDLE, EXITING_GRACE, DISPOSED -> current;
            };
            case EXIT -> {
                boolean keepGrace = ((PipEvent.Exit) event).keepGrace();
                yield switch (current.kind()) {
                    case ENTERING -> {
                        PipState.Entering entering = (PipState.Entering) current;
                        yield keepGrace
                                ? new PipState.ExitingGrace(entering.ref(), entering.source(), now + EXIT_GRACE_MS)
                                : PipState.Idle.INSTANCE;
                    }
                    case ACTIVE -> {
                        PipState.Active active = (PipState.Active) current;
                        yield keepGrace
                                ? new PipState.ExitingGrace(active.ref(), active.source(), now + EXIT_GRACE_MS)
                                : PipState.Idle.INSTANCE;
                    }
                    case EXITING_GRACE -> keepGrace ? current : PipState.Idle.INSTANCE;
                    case IDLE -> PipState.Idle.INSTANCE;
                    case DISPOSED -> PipState.Disposed.INSTANCE;
                };
            }
            case RESUMED -> {
                boolean inPip = ((PipEvent.Resumed) event).inPip();
                yield switch (current.kind()) {
                    case EXITING_GRACE -> inPip ? current : PipState.Idle.INSTANCE;
                    case IDLE, ENTERING, ACTIVE, DISPOSED -> current;
                };
            }
            case CLEAR -> switch (current.kind()) {
                case IDLE, ENTERING, ACTIVE, EXITING_GRACE -> PipState.Idle.INSTANCE;
                case DISPOSED -> PipState.Disposed.INSTANCE;
            };
            case DISPOSE -> PipState.Disposed.INSTANCE;
        };
    }

    static boolean keepLease(PipState state, boolean inPip, long now) {
        return switch (state.kind()) {
            case IDLE, DISPOSED -> false;
            case ENTERING -> inPip || now < ((PipState.Entering) state).deadline();
            case ACTIVE -> inPip;
            case EXITING_GRACE -> inPip || now < ((PipState.ExitingGrace) state).until();
        };
    }

    static synchronized PlaybackLifecycle install(Application application) {
        PlaybackLifecycle lifecycle = applications.get(application);
        if (lifecycle == null) {
            lifecycle = new PlaybackLifecycle();
            applications.put(application, lifecycle);
            application.registerActivityLifecycleCallbacks(lifecycle);
        }
        return lifecycle;
    }

    boolean started(Activity activity) { return activity != null && Boolean.TRUE.equals(started.get(activity)); }
    boolean resumed(Activity activity) { return activity != null && Boolean.TRUE.equals(resumed.get(activity)); }
    void add(VideoSurface video) { videos.put(video, true); }
    void remove(VideoSurface video) { videos.remove(video); }
    long newAudioTicket() { return ++audioTicket; }
    ListeningService.Session audio(long id) {
        if (id == 0) return null;
        for (VideoSurface video : videos.keySet()) {
            ListeningService.Session session = video.listeningSession();
            if (session != null && session.id == id) return session;
        }
        return null;
    }
    VideoSurface candidate(Activity activity) {
        VideoSurface result = null;
        for (VideoSurface video : videos.keySet()) if (video.pipReady(activity)) {
            if (result != null) return null;
            result = video;
        }
        return result;
    }

    PipState pipState(Activity activity) {
        if (activity == null) return PipState.Idle.INSTANCE;
        PipState state = pip.get(activity);
        return state == null ? PipState.Idle.INSTANCE : state;
    }

    private PipState dispatchPip(Activity activity, PipEvent event) {
        if (activity == null) return PipState.Idle.INSTANCE;
        PipState next = reduce(pipState(activity), event, SystemClock.uptimeMillis());
        if (next.kind() == PipState.Kind.IDLE) pip.remove(activity);
        else pip.put(activity, next);
        return next;
    }

    PipState requestPip(Activity activity, VideoSurface video) {
        return dispatchPip(activity, new PipEvent.Request(new WeakReference<>(video), video.pipSource()));
    }
    PipState confirmPip(Activity activity) { return dispatchPip(activity, PipEvent.Confirm.INSTANCE); }
    PipState exitPip(Activity activity, boolean keepGrace) {
        boolean grace = keepGrace && activity != null && !activity.isFinishing() && !activity.isDestroyed();
        return dispatchPip(activity, new PipEvent.Exit(grace));
    }
    PipState onPipResumed(Activity activity) {
        return dispatchPip(activity, new PipEvent.Resumed(activity != null && activity.isInPictureInPictureMode()));
    }
    PipState clearPip(Activity activity) { return dispatchPip(activity, PipEvent.Clear.INSTANCE); }
    PipState disposePip(Activity activity) { return dispatchPip(activity, PipEvent.Dispose.INSTANCE); }

    boolean keepPlaying(Activity activity, VideoSurface video) {
        if (activity == null || activity.isFinishing() || activity.isDestroyed()) return false;
        PipState state = pipState(activity);
        return state.video() == video && state.source() == video.pipSource()
                && keepLease(state, activity.isInPictureInPictureMode(), SystemClock.uptimeMillis());
    }
    static boolean keepVisibleInMultiWindow(boolean started, boolean multiWindow, boolean pip, boolean finishing, boolean destroyed) {
        return started && multiWindow && !pip && !finishing && !destroyed;
    }
    boolean keepMultiWindow(Activity activity) {
        return activity != null && keepVisibleInMultiWindow(
                started(activity),
                activity.isInMultiWindowMode(),
                activity.isInPictureInPictureMode(),
                activity.isFinishing(),
                activity.isDestroyed());
    }

    void releasePaused(Activity activity) {
        if (resumed(activity)) return;
        for (VideoSurface video : videos.keySet()) if (video.pipActivity(activity)) video.onHostPause();
    }
    @Override public void onActivityResumed(Activity activity) {
        started.put(activity, true);
        resumed.put(activity, true);
        onPipResumed(activity);
    }
    @Override public void onActivityPaused(Activity activity) { resumed.put(activity, false); }
    @Override public void onActivityDestroyed(Activity activity) {
        started.remove(activity);
        resumed.remove(activity);
        disposePip(activity);
    }
    @Override public void onActivityCreated(Activity activity, Bundle state) {
        started.put(activity, false);
        resumed.put(activity, false);
    }
    @Override public void onActivityStarted(Activity activity) { started.put(activity, true); }
    @Override public void onActivityStopped(Activity activity) {
        started.put(activity, false);
        resumed.put(activity, false);
        clearPip(activity);
    }
    @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) {}
}
