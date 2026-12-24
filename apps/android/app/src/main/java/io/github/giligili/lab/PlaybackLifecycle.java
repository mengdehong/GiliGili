package io.github.giligili.lab;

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
    private final Map<Activity, Boolean> resumed = new WeakHashMap<>();
    private final Map<VideoSurface, Boolean> videos = new WeakHashMap<>();
    private long audioTicket = SystemClock.elapsedRealtimeNanos();
    private final Map<Activity, Lease> pip = new WeakHashMap<>();
    private static final class Lease {
        final WeakReference<VideoSurface> video;
        final long source, deadline;
        boolean entered;
        long exitingUntil;
        Lease(VideoSurface video, long now) {
            this.video = new WeakReference<>(video);
            source = video.pipSource();
            deadline = now + ADMISSION_MS;
        }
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
    void requestPip(Activity activity, VideoSurface video) { pip.put(activity, new Lease(video, SystemClock.uptimeMillis())); }
    void confirmPip(Activity activity) {
        Lease lease = pip.get(activity);
        if (lease != null) {
            lease.entered = true;
            lease.exitingUntil = 0;
        }
    }
    void beginExitingPip(Activity activity) {
        if (activity == null) return;
        Lease lease = pip.get(activity);
        if (lease == null) return;
        if (activity.isFinishing() || activity.isDestroyed()) {
            pip.remove(activity);
            return;
        }
        lease.exitingUntil = SystemClock.uptimeMillis() + EXIT_GRACE_MS;
    }
    void clearPip(Activity activity) { pip.remove(activity); }
    boolean keepPlaying(Activity activity, VideoSurface video) {
        Lease lease = activity == null ? null : pip.get(activity);
        return lease != null && lease.video.get() == video && lease.source == video.pipSource()
                && !activity.isFinishing() && !activity.isDestroyed()
                && keepLease(activity.isInPictureInPictureMode(), lease.entered, lease.deadline,
                        lease.exitingUntil, SystemClock.uptimeMillis());
    }
    static boolean keepLease(boolean inPip, boolean entered, long deadline, long exitingUntil, long now) {
        if (inPip) return true;
        if (exitingUntil > 0) return now < exitingUntil;
        return !entered && now < deadline;
    }
    void releasePaused(Activity activity) {
        if (resumed(activity)) return;
        for (VideoSurface video : videos.keySet()) if (video.pipActivity(activity)) video.onHostPause();
    }
    @Override public void onActivityResumed(Activity activity) {
        resumed.put(activity, true);
        Lease lease = pip.get(activity);
        if (lease != null && lease.exitingUntil > 0 && !activity.isInPictureInPictureMode()) {
            pip.remove(activity);
        }
    }
    @Override public void onActivityPaused(Activity activity) { resumed.put(activity, false); }
    @Override public void onActivityDestroyed(Activity activity) { resumed.remove(activity); pip.remove(activity); }
    @Override public void onActivityCreated(Activity activity, Bundle state) { resumed.put(activity, false); }
    @Override public void onActivityStarted(Activity activity) {}
    @Override public void onActivityStopped(Activity activity) { resumed.put(activity, false); pip.remove(activity); }
    @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) {}
}
