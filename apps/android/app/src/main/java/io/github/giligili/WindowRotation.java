package io.github.giligili;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.os.Bundle;
import android.view.OrientationEventListener;
import java.util.function.IntConsumer;

/** A temporary request for the fullscreen Activity only. Never change the system rotation lock. */
public final class WindowRotation {
    interface Host {
        boolean rotatableDisplay();
        Configuration configuration();
        boolean inMultiWindow();
        boolean inPip();
        int requestedOrientation();
        void setRequestedOrientation(int orientation);
        default boolean canDetectOrientation() { return false; }
        default void setPortraitWatcherEnabled(boolean enabled) {}
    }

    private static final class ActivityHost implements Host {
        private final Activity activity;
        private final boolean rotatableDisplay;
        private final OrientationEventListener orientationListener;
        private boolean watching;

        ActivityHost(Activity activity, IntConsumer onPhysicalOrientation) {
            this.activity = activity;
            PackageManager pm = activity.getPackageManager();
            this.rotatableDisplay = !HostDevice.isTelevision(activity)
                    && pm.hasSystemFeature(PackageManager.FEATURE_SCREEN_PORTRAIT)
                    && pm.hasSystemFeature(PackageManager.FEATURE_SCREEN_LANDSCAPE);
            this.orientationListener = rotatableDisplay
                    ? new OrientationEventListener(activity) {
                        @Override public void onOrientationChanged(int orientation) {
                            onPhysicalOrientation.accept(orientation);
                        }
                    }
                    : null;
        }

        @Override public boolean rotatableDisplay() { return rotatableDisplay; }
        @Override public Configuration configuration() { return activity.getResources().getConfiguration(); }
        @Override public boolean inMultiWindow() { return activity.isInMultiWindowMode(); }
        @Override public boolean inPip() { return activity.isInPictureInPictureMode(); }
        @Override public int requestedOrientation() { return activity.getRequestedOrientation(); }
        @Override public void setRequestedOrientation(int orientation) { activity.setRequestedOrientation(orientation); }
        @Override public boolean canDetectOrientation() {
            return orientationListener != null && orientationListener.canDetectOrientation();
        }
        @Override public void setPortraitWatcherEnabled(boolean enabled) {
            if (orientationListener == null || watching == enabled) return;
            watching = enabled;
            if (enabled) orientationListener.enable();
            else orientationListener.disable();
        }
    }

    private static final String PREVIOUS = "orientationBeforeFullscreen";
    private static final String LOCKED = "orientationLocked";
    private final Host host;
    private Integer previous;
    private boolean locked;
    private boolean returningToPortrait;
    private boolean active = true;
    private int lastPhysicalDegrees = OrientationEventListener.ORIENTATION_UNKNOWN;

    public WindowRotation(Activity activity, Bundle state) {
        this.host = new ActivityHost(activity, this::onPhysicalOrientationChanged);
        restore(state);
    }

    WindowRotation(Host host, Bundle state) {
        this.host = host;
        restore(state);
    }

    private void restore(Bundle state) {
        if (state != null) {
            if (state.containsKey(PREVIOUS)) previous = state.getInt(PREVIOUS);
            locked = state.getBoolean(LOCKED, false);
        }
    }

    public boolean available() {
        return host.rotatableDisplay() && eligible(host.configuration(), host.inMultiWindow(), host.inPip());
    }

    public boolean isLocked() {
        return locked;
    }

    public boolean isReturningToPortrait() {
        return returningToPortrait;
    }

    public static boolean isReleaseMode(String mode) {
        return "release".equals(mode) || "unlock".equals(mode);
    }

    public static boolean isAllowedOutsideFullscreen(String mode) {
        return isReleaseMode(mode) || "return_portrait".equals(mode);
    }

    static boolean isUprightPortraitDegrees(int degrees) {
        return degrees >= 0 && (degrees <= 30 || degrees >= 330);
    }

    static boolean eligible(Configuration config, boolean multiWindow, boolean pip) {
        return !multiWindow && !pip && config.smallestScreenWidthDp > 0
                && (config.uiMode & Configuration.UI_MODE_TYPE_MASK) != Configuration.UI_MODE_TYPE_TELEVISION
                && (config.orientation == Configuration.ORIENTATION_PORTRAIT
                    || config.orientation == Configuration.ORIENTATION_LANDSCAPE);
    }

    static int targetOrientation(String mode, int currentOrientation) {
        if (mode == null) return ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED;
        return switch (mode) {
            case "toggle" -> currentOrientation == Configuration.ORIENTATION_PORTRAIT
                    ? ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE
                    : ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT;
            case "landscape" -> ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE;
            case "portrait" -> ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT;
            case "lock" -> ActivityInfo.SCREEN_ORIENTATION_LOCKED;
            default -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED;
        };
    }

    public boolean request(String mode) {
        if (isReleaseMode(mode)) {
            release();
            return true;
        }
        if ("return_portrait".equals(mode)) {
            locked = false;
            if (!available()) {
                release();
                return false;
            }
            if (host.configuration().orientation != Configuration.ORIENTATION_LANDSCAPE
                    || !host.canDetectOrientation()) {
                release();
                return true;
            }
            if (previous == null) previous = host.requestedOrientation();
            returningToPortrait = true;
            lastPhysicalDegrees = OrientationEventListener.ORIENTATION_UNKNOWN;
            host.setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT);
            host.setPortraitWatcherEnabled(active);
            return true;
        }
        if (!available()) return false;
        Configuration config = host.configuration();
        int next = targetOrientation(mode, config.orientation);
        if (next == ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) return false;
        clearPortraitReturn();
        if (previous == null) previous = host.requestedOrientation();
        if ("lock".equals(mode)) locked = true;
        host.setRequestedOrientation(next);
        return true;
    }

    public void onFullscreenChanged(boolean fullscreen) {
        if (fullscreen) {
            clearPortraitReturn();
        } else if (!returningToPortrait) {
            release();
        }
    }

    public void setActive(boolean active) {
        this.active = active;
        host.setPortraitWatcherEnabled(active && returningToPortrait);
    }

    public void onConfigurationChanged() {
        maybeReleasePortraitReturn();
    }

    void onPhysicalOrientationChanged(int degrees) {
        lastPhysicalDegrees = degrees;
        maybeReleasePortraitReturn();
    }

    private void maybeReleasePortraitReturn() {
        if (!returningToPortrait) return;
        if (!isUprightPortraitDegrees(lastPhysicalDegrees)) return;
        if (host.configuration().orientation != Configuration.ORIENTATION_PORTRAIT) return;
        release();
    }

    private void clearPortraitReturn() {
        returningToPortrait = false;
        lastPhysicalDegrees = OrientationEventListener.ORIENTATION_UNKNOWN;
        host.setPortraitWatcherEnabled(false);
    }

    public void release() {
        locked = false;
        clearPortraitReturn();
        if (previous == null) return;
        int request = previous;
        previous = null;
        host.setRequestedOrientation(request);
    }

    public void save(Bundle state) {
        if (previous != null) state.putInt(PREVIOUS, previous);
        if (locked) state.putBoolean(LOCKED, true);
    }
}
