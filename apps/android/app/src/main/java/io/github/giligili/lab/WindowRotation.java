package io.github.giligili.lab;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.os.Bundle;

/** A temporary request for the fullscreen Activity only. Never change the system rotation lock. */
public final class WindowRotation {
    private static final String PREVIOUS = "orientationBeforeFullscreen";
    private final Activity activity;
    private final boolean phoneDisplay;
    private Integer previous;

    public WindowRotation(Activity activity, Bundle state) {
        this.activity = activity;
        PackageManager pm = activity.getPackageManager();
        phoneDisplay = !pm.hasSystemFeature(PackageManager.FEATURE_LEANBACK)
                && pm.hasSystemFeature(PackageManager.FEATURE_SCREEN_PORTRAIT)
                && pm.hasSystemFeature(PackageManager.FEATURE_SCREEN_LANDSCAPE);
        if (state != null && state.containsKey(PREVIOUS)) previous = state.getInt(PREVIOUS);
    }

    public boolean available() {
        Configuration config = activity.getResources().getConfiguration();
        return phoneDisplay && eligible(config, activity.isInMultiWindowMode(), activity.isInPictureInPictureMode());
    }

    static boolean eligible(Configuration config, boolean multiWindow, boolean pip) {
        return !multiWindow && !pip && config.smallestScreenWidthDp > 0 && config.smallestScreenWidthDp < 600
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
            default -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED;
        };
    }

    public boolean turn() {
        return request("toggle");
    }

    public boolean request(String mode) {
        if ("release".equals(mode)) {
            release();
            return true;
        }
        if (!available()) return false;
        Configuration config = activity.getResources().getConfiguration();
        int next = targetOrientation(mode, config.orientation);
        if (next == ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) return false;
        if (previous == null) previous = activity.getRequestedOrientation();
        activity.setRequestedOrientation(next);
        return true;
    }

    public void release() {
        if (previous == null) return;
        int request = previous;
        previous = null;
        activity.setRequestedOrientation(request);
    }

    public void save(Bundle state) {
        if (previous != null) state.putInt(PREVIOUS, previous);
    }
}
