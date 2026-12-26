package io.github.giligili;

import android.app.Activity;
import android.app.AppOpsManager;
import android.app.PictureInPictureParams;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Rect;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.util.Rational;
import android.view.View;
import android.view.WindowManager;
import java.util.function.Consumer;

/** Explicit, activity-scoped permission to retain one already-playing component across PiP pause. */
public final class PlayerPictureInPicture {
    private final Activity activity;
    private final PlaybackLifecycle lifecycle;
    private final Consumer<Boolean> mode;
    private final Handler main = new Handler(Looper.getMainLooper());
    private VideoSurface boundVideo;
    private boolean uiHidden;
    private final Runnable admissionTimeout = this::checkAdmission;
    private final Runnable exitTimeout = this::checkExit;
    private final View.OnLayoutChangeListener layout = (view, l, t, r, b, ol, ot, or, ob) -> layoutChanged();

    private void cancelTimers() {
        main.removeCallbacks(admissionTimeout);
        main.removeCallbacks(exitTimeout);
    }

    private void checkAdmission() {
        PlaybackLifecycle.PipState state = lifecycle.pipState(activity);
        switch (state.kind()) {
            case ENTERING -> {
                if (activity.isInPictureInPictureMode()) changed(true);
                else failAdmission();
            }
            case IDLE, ACTIVE, EXITING_GRACE, DISPOSED -> {}
        }
    }

    private void checkExit() {
        PlaybackLifecycle.PipState state = lifecycle.pipState(activity);
        if (state.kind() == PlaybackLifecycle.PipState.Kind.DISPOSED || activity.isInPictureInPictureMode()) return;
        switch (state.kind()) {
            case EXITING_GRACE -> {
                lifecycle.clearPip(activity);
                lifecycle.releasePaused(activity);
            }
            case IDLE -> lifecycle.releasePaused(activity);
            case ENTERING, ACTIVE, DISPOSED -> {}
        }
    }

    private void layoutChanged() {
        PlaybackLifecycle.PipState state = lifecycle.pipState(activity);
        boolean active = switch (state.kind()) {
            case ENTERING, ACTIVE -> true;
            case IDLE, EXITING_GRACE, DISPOSED -> false;
        };
        VideoSurface target = state.video();
        if (active && target != null && activity.isInPictureInPictureMode()) updateBounds(target);
    }

    public PlayerPictureInPicture(Activity activity, Consumer<Boolean> mode) {
        this.activity = activity;
        this.mode = mode;
        lifecycle = PlaybackLifecycle.install(activity.getApplication());
    }

    public boolean supported() {
        if (lifecycle.pipState(activity).kind() == PlaybackLifecycle.PipState.Kind.DISPOSED
                || activity.isFinishing() || activity.isDestroyed()) return false;
        PackageManager manager = activity.getPackageManager();
        int type = activity.getResources().getConfiguration().uiMode & Configuration.UI_MODE_TYPE_MASK;
        if (type == Configuration.UI_MODE_TYPE_TELEVISION || manager.hasSystemFeature(PackageManager.FEATURE_LEANBACK)
                || !manager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) return false;
        try {
            AppOpsManager ops = activity.getSystemService(AppOpsManager.class);
            return ops != null && ops.unsafeCheckOpNoThrow(AppOpsManager.OPSTR_PICTURE_IN_PICTURE,
                    Process.myUid(), activity.getPackageName()) == AppOpsManager.MODE_ALLOWED;
        } catch (RuntimeException ignored) { return false; }
    }

    public boolean request() {
        if (!supported() || secure() || !lifecycle.resumed(activity) || !activity.hasWindowFocus()) return false;
        PlaybackLifecycle.PipState current = lifecycle.pipState(activity);
        Boolean immediate = switch (current.kind()) {
            case DISPOSED -> false;
            case ENTERING, ACTIVE -> true;
            case IDLE, EXITING_GRACE -> activity.isInPictureInPictureMode() ? false : null;
        };
        if (immediate != null) return immediate;
        VideoSurface candidate = lifecycle.candidate(activity);
        if (candidate == null) return false;
        Rect bounds = candidate.pipBounds();
        if (bounds == null || bounds.isEmpty()) return false;
        cancelTimers();
        lifecycle.requestPip(activity, candidate);
        bind(candidate);
        boolean accepted;
        try { accepted = activity.enterPictureInPictureMode(params(candidate, bounds)); }
        catch (RuntimeException ignored) { accepted = false; }
        if (!accepted) { failAdmission(); return false; }
        publish(true);
        main.postDelayed(admissionTimeout, PlaybackLifecycle.ADMISSION_MS);
        return true;
    }

    public void changed(boolean inPictureInPicture) {
        PlaybackLifecycle.PipState state = lifecycle.pipState(activity);
        if (state.kind() == PlaybackLifecycle.PipState.Kind.DISPOSED) return;
        cancelTimers();
        if (inPictureInPicture) {
            boolean requested = switch (state.kind()) {
                case ENTERING, ACTIVE -> true;
                case IDLE, EXITING_GRACE, DISPOSED -> false;
            };
            VideoSurface target = state.video();
            if (secure() || !requested || target == null || !lifecycle.keepPlaying(activity, target)) {
                secureActivated();
                return;
            }
            lifecycle.confirmPip(activity);
            publish(true);
        } else {
            boolean keepGrace = !activity.isFinishing() && !activity.isDestroyed();
            PlaybackLifecycle.PipState next = lifecycle.exitPip(activity, keepGrace);
            unbind();
            publish(false);
            if (next.kind() == PlaybackLifecycle.PipState.Kind.EXITING_GRACE) {
                main.postDelayed(exitTimeout, PlaybackLifecycle.EXIT_GRACE_MS);
            }
        }
    }

    public void onResumed() {
        if (lifecycle.pipState(activity).kind() == PlaybackLifecycle.PipState.Kind.DISPOSED) return;
        main.removeCallbacks(exitTimeout);
        lifecycle.onPipResumed(activity);
    }

    public void secureActivated() {
        PlaybackLifecycle.PipState state = lifecycle.pipState(activity);
        if (state.kind() == PlaybackLifecycle.PipState.Kind.DISPOSED) return;
        boolean inSession = switch (state.kind()) {
            case ENTERING, ACTIVE -> true;
            case IDLE, EXITING_GRACE, DISPOSED -> false;
        };
        if (!inSession && !activity.isInPictureInPictureMode()) return;
        VideoSurface target = state.video();
        cancelTimers();
        lifecycle.clearPip(activity);
        if (target != null) target.onHostPause();
        unbind();
        publish(false);
        activity.finish();
    }

    public void stopped() {
        cancelTimers();
        lifecycle.clearPip(activity);
        unbind();
        publish(false);
        lifecycle.releasePaused(activity);
    }

    public void dispose() {
        if (lifecycle.pipState(activity).kind() == PlaybackLifecycle.PipState.Kind.DISPOSED) return;
        cancelTimers();
        lifecycle.disposePip(activity);
        unbind();
        publish(false);
        lifecycle.releasePaused(activity);
    }

    private void failAdmission() {
        cancelTimers();
        lifecycle.clearPip(activity);
        unbind();
        publish(false);
        lifecycle.releasePaused(activity);
    }

    private void bind(VideoSurface video) {
        unbind();
        boundVideo = video;
        video.view().addOnLayoutChangeListener(layout);
        video.setPipGeometryListener(this::layoutChanged);
    }

    private void unbind() {
        if (boundVideo != null) {
            boundVideo.view().removeOnLayoutChangeListener(layout);
            boundVideo.setPipGeometryListener(null);
        }
        boundVideo = null;
    }

    private boolean secure() {
        return (activity.getWindow().getAttributes().flags & WindowManager.LayoutParams.FLAG_SECURE) != 0;
    }

    private void publish(boolean value) {
        if (uiHidden == value) return;
        uiHidden = value;
        mode.accept(value);
    }

    private PictureInPictureParams params(VideoSurface video, Rect bounds) {
        double ratio = video == null ? 16.0 / 9 : video.pipRatio();
        if (!Double.isFinite(ratio) || ratio <= 0) ratio = 16.0 / 9;
        ratio = Math.max(.42, Math.min(2.38, ratio));
        return new PictureInPictureParams.Builder().setAutoEnterEnabled(false)
                .setSeamlessResizeEnabled(true).setAspectRatio(new Rational((int) Math.round(ratio * 10000), 10000))
                .setSourceRectHint(bounds).build();
    }

    private void updateBounds(VideoSurface video) {
        Rect rect = video.pipBounds();
        if (rect == null || rect.isEmpty()) return;
        try { activity.setPictureInPictureParams(params(video, rect)); }
        catch (RuntimeException ignored) {}
    }
}
