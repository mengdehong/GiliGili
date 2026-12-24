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
    private VideoSurface video;
    private boolean requested, uiHidden, disposed;
    private final Runnable admissionTimeout = this::checkAdmission;
    private final Runnable exitTimeout = this::checkExit;
    private final View.OnLayoutChangeListener layout = (view, l, t, r, b, ol, ot, or, ob) -> layoutChanged();

    private void checkAdmission() {
        if (disposed || !requested) return;
        if (activity.isInPictureInPictureMode()) changed(true);
        else failAdmission();
    }
    private void checkExit() {
        if (disposed || activity.isInPictureInPictureMode()) return;
        if (!requested) lifecycle.clearPip(activity);
        lifecycle.releasePaused(activity);
    }
    private void layoutChanged() {
        if (requested && video != null && activity.isInPictureInPictureMode()) updateBounds();
    }

    public PlayerPictureInPicture(Activity activity, Consumer<Boolean> mode) {
        this.activity = activity;
        this.mode = mode;
        lifecycle = PlaybackLifecycle.install(activity.getApplication());
    }

    public boolean supported() {
        if (disposed || activity.isFinishing() || activity.isDestroyed()) return false;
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
        if (requested || activity.isInPictureInPictureMode()) return requested;
        VideoSurface candidate = lifecycle.candidate(activity);
        if (candidate == null) return false;
        Rect bounds = candidate.pipBounds();
        if (bounds == null || bounds.isEmpty()) return false;
        video = candidate;
        requested = true;
        lifecycle.requestPip(activity, candidate);
        candidate.view().addOnLayoutChangeListener(layout);
        boolean accepted;
        try { accepted = activity.enterPictureInPictureMode(params(bounds)); }
        catch (RuntimeException ignored) { accepted = false; }
        if (!accepted) { failAdmission(); return false; }
        // UI visibility includes the accepted transition, so controls can leave before the small window settles.
        publish(true);
        main.postDelayed(admissionTimeout, 2000);
        return true;
    }

    public void changed(boolean inPictureInPicture) {
        if (disposed) return;
        main.removeCallbacks(admissionTimeout);
        main.removeCallbacks(exitTimeout);
        if (inPictureInPicture) {
            if (secure() || !requested || video == null || !lifecycle.keepPlaying(activity, video)) {
                secureActivated();
                return;
            }
            lifecycle.confirmPip(activity);
            publish(true);
        } else {
            if (!activity.isFinishing() && !activity.isDestroyed()) lifecycle.beginExitingPip(activity);
            else lifecycle.clearPip(activity);
            unbind();
            requested = false;
            publish(false);
            // Expansion calls onResume; dismissal calls onStop. Hold a short grace lease so
            // intermediate pause/intent transitions do not destroy the decoder mid-expansion.
            main.postDelayed(exitTimeout, PlaybackLifecycle.EXIT_GRACE_MS);
        }
    }

    public void onResumed() {
        if (disposed) return;
        main.removeCallbacks(exitTimeout);
        if (!requested && !activity.isInPictureInPictureMode()) {
            lifecycle.clearPip(activity);
        }
    }

    public void secureActivated() {
        if (!requested && !activity.isInPictureInPictureMode()) return;
        lifecycle.clearPip(activity);
        if (video != null) video.onHostPause();
        unbind();
        requested = false;
        main.removeCallbacksAndMessages(null);
        publish(false);
        activity.finish();
    }

    public void stopped() {
        main.removeCallbacksAndMessages(null);
        lifecycle.clearPip(activity);
        unbind();
        requested = false;
        publish(false);
        lifecycle.releasePaused(activity);
    }

    public void dispose() {
        if (disposed) return;
        stopped();
        disposed = true;
    }

    private void failAdmission() {
        lifecycle.clearPip(activity);
        unbind();
        requested = false;
        main.removeCallbacks(admissionTimeout);
        publish(false);
        lifecycle.releasePaused(activity);
    }

    private void unbind() {
        if (video != null) video.view().removeOnLayoutChangeListener(layout);
        video = null;
    }

    private boolean secure() {
        return (activity.getWindow().getAttributes().flags & WindowManager.LayoutParams.FLAG_SECURE) != 0;
    }

    private void publish(boolean value) {
        if (uiHidden == value) return;
        uiHidden = value;
        mode.accept(value);
    }

    private PictureInPictureParams params(Rect bounds) {
        double ratio = video == null ? 16.0 / 9 : video.pipRatio();
        if (!Double.isFinite(ratio) || ratio <= 0) ratio = 16.0 / 9;
        // Leave rounding headroom inside the API 31 normal-aspect bounds (about 1/2.39 .. 2.39).
        ratio = Math.max(.42, Math.min(2.38, ratio));
        return new PictureInPictureParams.Builder().setAutoEnterEnabled(false)
                .setSeamlessResizeEnabled(true).setAspectRatio(new Rational((int) Math.round(ratio * 10000), 10000))
                .setSourceRectHint(bounds).build();
    }

    private void updateBounds() {
        Rect rect = video.pipBounds();
        if (rect == null || rect.isEmpty()) return;
        try { activity.setPictureInPictureParams(params(rect)); }
        catch (RuntimeException ignored) { /* Framework transition can reject a stale window. */ }
    }
}
