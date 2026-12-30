package io.github.giligili;

import android.app.Activity;
import android.hardware.display.DisplayManager;
import android.os.Build;
import android.view.Surface;
import androidx.media3.common.C;
import androidx.media3.common.util.UnstableApi;
import java.lang.ref.WeakReference;
import java.util.WeakHashMap;

@UnstableApi
final class DisplayMatch {
    static final int STRATEGY_OFF = -1;

    interface Host {
        boolean isTelevision();
        int matchContentFrameRatePreference();
        boolean isSurfaceValid(Surface surface);
        void setSurfaceFrameRate(Surface surface, float fps, int compatibility, int strategy);
        void clearSurfaceFrameRate(Surface surface);
    }

    private static final WeakHashMap<Surface, DisplayMatch> frameRateOwners = new WeakHashMap<>();

    private Host frameRateHost;
    private WeakReference<Surface> frameRateSurface;
    private float appliedFps;
    private int appliedStrategy = STRATEGY_OFF;

    static int exoChangeFrameRateStrategy(boolean television) {
        return television
                ? C.VIDEO_CHANGE_FRAME_RATE_STRATEGY_OFF
                : C.VIDEO_CHANGE_FRAME_RATE_STRATEGY_ONLY_IF_SEAMLESS;
    }

    static boolean eligible(boolean television, boolean attached, boolean foreground,
            boolean video, boolean pip, boolean multiWindow) {
        return television && attached && foreground && video && !pip && !multiWindow;
    }

    static float validFrameRate(double fps) {
        return Double.isFinite(fps) && fps >= 12.0 && fps <= 240.0 ? (float) fps : 0f;
    }

    static int frameRateStrategy(int userPreference) {
        return switch (userPreference) {
            case DisplayManager.MATCH_CONTENT_FRAMERATE_NEVER -> STRATEGY_OFF;
            case DisplayManager.MATCH_CONTENT_FRAMERATE_ALWAYS -> Surface.CHANGE_FRAME_RATE_ALWAYS;
            default -> Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS;
        };
    }

    void apply(Activity activity, Surface surface, double fps,
            boolean attached, boolean foreground, boolean video) {
        if (activity == null || activity.isDestroyed()) {
            restore();
            return;
        }
        Host host = new ActivityHost(activity);
        boolean ok = eligible(host.isTelevision(), attached, foreground, video,
                activity.isInPictureInPictureMode(), activity.isInMultiWindowMode());
        apply(host, surface, fps, ok);
    }

    void apply(Host host, Surface surface, double rawFps, boolean eligible) {
        if (host == null || !eligible || !host.isTelevision()) {
            restore();
            return;
        }
        float fps = validFrameRate(rawFps);
        int strategy = frameRateStrategy(host.matchContentFrameRatePreference());
        if (surface == null || !host.isSurfaceValid(surface) || fps <= 0f || strategy == STRATEGY_OFF) {
            restore();
            return;
        }
        Surface previous = frameRateSurface == null ? null : frameRateSurface.get();
        if (previous != null && previous != surface) {
            restore();
        }
        if (previous == surface && appliedFps == fps && appliedStrategy == strategy
                && frameRateOwners.get(surface) == this) {
            frameRateHost = host;
            return;
        }
        try {
            host.setSurfaceFrameRate(surface, fps, Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, strategy);
            frameRateOwners.put(surface, this);
            frameRateHost = host;
            frameRateSurface = new WeakReference<>(surface);
            appliedFps = fps;
            appliedStrategy = strategy;
        } catch (IllegalArgumentException | IllegalStateException ignored) {
            frameRateHost = null;
            frameRateSurface = null;
            appliedFps = 0f;
            appliedStrategy = STRATEGY_OFF;
        }
    }

    void restore() {
        Surface previous = frameRateSurface == null ? null : frameRateSurface.get();
        Host host = frameRateHost;
        frameRateHost = null;
        frameRateSurface = null;
        appliedFps = 0f;
        appliedStrategy = STRATEGY_OFF;
        if (previous == null || frameRateOwners.get(previous) != this) return;
        frameRateOwners.remove(previous);
        if (host != null && host.isSurfaceValid(previous)) {
            try {
                host.clearSurfaceFrameRate(previous);
            } catch (IllegalArgumentException | IllegalStateException ignored) {
            }
        }
    }

    private static final class ActivityHost implements Host {
        private final Activity activity;
        private final boolean television;

        ActivityHost(Activity activity) {
            this.activity = activity;
            this.television = HostDevice.isTelevision(activity);
        }

        @Override public boolean isTelevision() { return television; }

        @Override public int matchContentFrameRatePreference() {
            DisplayManager manager = activity.getSystemService(DisplayManager.class);
            return manager == null
                    ? DisplayManager.MATCH_CONTENT_FRAMERATE_UNKNOWN
                    : manager.getMatchContentFrameRateUserPreference();
        }

        @Override public boolean isSurfaceValid(Surface surface) {
            return surface != null && surface.isValid();
        }

        @Override public void setSurfaceFrameRate(Surface surface, float fps, int compatibility, int strategy) {
            surface.setFrameRate(fps, compatibility, strategy);
        }

        @Override public void clearSurfaceFrameRate(Surface surface) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                surface.clearFrameRate();
            } else {
                surface.setFrameRate(0f, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                        Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS);
            }
        }
    }
}
