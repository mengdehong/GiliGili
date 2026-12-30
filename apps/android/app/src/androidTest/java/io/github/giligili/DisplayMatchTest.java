package io.github.giligili;

import android.graphics.SurfaceTexture;
import android.hardware.display.DisplayManager;
import android.view.Surface;
import androidx.media3.common.C;
import androidx.media3.common.util.UnstableApi;

@UnstableApi
final class DisplayMatchTest {
    private static final class FakeHost implements DisplayMatch.Host {
        boolean television = true;
        int preference = DisplayManager.MATCH_CONTENT_FRAMERATE_SEAMLESSS_ONLY;
        boolean surfaceValid = true;
        Surface lastSurface;
        float lastFps;
        int lastCompatibility;
        int lastStrategy = DisplayMatch.STRATEGY_OFF;
        int setFrameRateCalls;
        int clearFrameRateCalls;

        @Override public boolean isTelevision() { return television; }
        @Override public int matchContentFrameRatePreference() { return preference; }
        @Override public boolean isSurfaceValid(Surface surface) { return surfaceValid && surface != null; }
        @Override public void setSurfaceFrameRate(Surface surface, float fps, int compatibility, int strategy) {
            lastSurface = surface;
            lastFps = fps;
            lastCompatibility = compatibility;
            lastStrategy = strategy;
            setFrameRateCalls++;
        }
        @Override public void clearSurfaceFrameRate(Surface surface) {
            lastSurface = surface;
            lastFps = 0f;
            lastStrategy = DisplayMatch.STRATEGY_OFF;
            clearFrameRateCalls++;
        }
    }

    static void run() {
        require(DisplayMatch.eligible(true, true, true, true, false, false), "tv eligible");
        require(!DisplayMatch.eligible(false, true, true, true, false, false), "phone ineligible");
        require(!DisplayMatch.eligible(true, false, true, true, false, false), "detached ineligible");
        require(!DisplayMatch.eligible(true, true, false, true, false, false), "background ineligible");
        require(!DisplayMatch.eligible(true, true, true, false, false, false), "audio-only ineligible");
        require(!DisplayMatch.eligible(true, true, true, true, true, false), "pip ineligible");
        require(!DisplayMatch.eligible(true, true, true, true, false, true), "multiwindow ineligible");

        require(DisplayMatch.exoChangeFrameRateStrategy(true) == C.VIDEO_CHANGE_FRAME_RATE_STRATEGY_OFF,
                "tv delegates surface frame rate to DisplayMatch");
        require(DisplayMatch.exoChangeFrameRateStrategy(false) == C.VIDEO_CHANGE_FRAME_RATE_STRATEGY_ONLY_IF_SEAMLESS,
                "non-tv keeps Media3 default");

        require(Math.abs(DisplayMatch.validFrameRate(23.976) - 23.976f) < 0.001f, "23.976 valid");
        require(DisplayMatch.validFrameRate(24) == 24f, "24 valid");
        require(DisplayMatch.validFrameRate(59.94) > 59.9f, "59.94 valid");
        require(DisplayMatch.validFrameRate(120) == 120f, "120 valid");
        require(DisplayMatch.validFrameRate(0) == 0f, "0 invalid");
        require(DisplayMatch.validFrameRate(-24) == 0f, "negative invalid");
        require(DisplayMatch.validFrameRate(5) == 0f, "below 12 invalid");
        require(DisplayMatch.validFrameRate(300) == 0f, "above 240 invalid");
        require(DisplayMatch.validFrameRate(Double.NaN) == 0f, "NaN invalid");
        require(DisplayMatch.validFrameRate(Double.POSITIVE_INFINITY) == 0f, "Inf invalid");

        require(DisplayMatch.frameRateStrategy(DisplayManager.MATCH_CONTENT_FRAMERATE_NEVER) == DisplayMatch.STRATEGY_OFF,
                "never disables");
        require(DisplayMatch.frameRateStrategy(DisplayManager.MATCH_CONTENT_FRAMERATE_SEAMLESSS_ONLY)
                == Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS, "seamless only");
        require(DisplayMatch.frameRateStrategy(DisplayManager.MATCH_CONTENT_FRAMERATE_UNKNOWN)
                == Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS, "unknown defaults seamless");
        require(DisplayMatch.frameRateStrategy(DisplayManager.MATCH_CONTENT_FRAMERATE_ALWAYS)
                == Surface.CHANGE_FRAME_RATE_ALWAYS, "always strategy");

        SurfaceTexture tex1 = new SurfaceTexture(0);
        SurfaceTexture tex2 = new SurfaceTexture(0);
        Surface surface1 = new Surface(tex1);
        Surface surface2 = new Surface(tex2);
        try {
            FakeHost host = new FakeHost();
            DisplayMatch match = new DisplayMatch();

            host.television = false;
            match.apply(host, surface1, 24.0, true);
            require(host.setFrameRateCalls == 0, "phone no-op");

            host.television = true;
            host.preference = DisplayManager.MATCH_CONTENT_FRAMERATE_ALWAYS;
            match.apply(host, surface1, 23.976, true);
            require(host.setFrameRateCalls == 1 && host.lastSurface == surface1
                    && Math.abs(host.lastFps - 23.976f) < 0.001f
                    && host.lastCompatibility == Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE
                    && host.lastStrategy == Surface.CHANGE_FRAME_RATE_ALWAYS, "tv 23.976 always");

            match.apply(host, surface1, 23.976, true);
            require(host.setFrameRateCalls == 1, "deduplicated repeat");

            match.apply(host, surface1, 60.0, true);
            require(host.setFrameRateCalls == 2 && host.lastFps == 60f, "track switch fps");

            host.preference = DisplayManager.MATCH_CONTENT_FRAMERATE_NEVER;
            match.apply(host, surface1, 24.0, true);
            require(host.clearFrameRateCalls == 1 && host.setFrameRateCalls == 2, "never clears frame rate");

            host.preference = DisplayManager.MATCH_CONTENT_FRAMERATE_SEAMLESSS_ONLY;
            match.apply(host, surface1, 50.0, true);
            require(host.setFrameRateCalls == 3 && host.lastStrategy == Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS,
                    "seamless strategy applied");

            match.apply(host, surface2, 50.0, true);
            require(host.clearFrameRateCalls == 2 && host.setFrameRateCalls == 4 && host.lastSurface == surface2,
                    "surface swap clears previous and applies new");

            DisplayMatch second = new DisplayMatch();
            second.apply(host, surface2, 24.0, true);
            int clearsBefore = host.clearFrameRateCalls;
            match.restore();
            require(host.clearFrameRateCalls == clearsBefore,
                    "old owner restore does not clobber new owner");
            second.restore();
            require(host.clearFrameRateCalls == clearsBefore + 1,
                    "new owner restore clears frame rate");
        } finally {
            surface1.release();
            surface2.release();
            tex1.release();
            tex2.release();
        }
    }

    private static void require(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }
}
