package io.github.giligili;

import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.os.Bundle;

final class WindowRotationTest {
    private static final class FakeHost implements WindowRotation.Host {
        boolean rotatable = true;
        boolean detectsOrientation = true;
        boolean watchingPortrait;
        final Configuration config = new Configuration();
        boolean multiWindow;
        boolean pip;
        int requested = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED;

        FakeHost(int smallestWidthDp, int orientation) {
            config.uiMode = Configuration.UI_MODE_TYPE_NORMAL;
            config.smallestScreenWidthDp = smallestWidthDp;
            config.orientation = orientation;
        }

        @Override public boolean rotatableDisplay() { return rotatable; }
        @Override public Configuration configuration() { return config; }
        @Override public boolean inMultiWindow() { return multiWindow; }
        @Override public boolean inPip() { return pip; }
        @Override public int requestedOrientation() { return requested; }
        @Override public void setRequestedOrientation(int orientation) { requested = orientation; }
        @Override public boolean canDetectOrientation() { return detectsOrientation; }
        @Override public void setPortraitWatcherEnabled(boolean enabled) { watchingPortrait = enabled; }
    }

    static void run() {
        Configuration config = new Configuration();
        config.smallestScreenWidthDp = 411;
        config.orientation = Configuration.ORIENTATION_PORTRAIT;
        if (!WindowRotation.eligible(config, false, false)) throw new AssertionError("phone portrait");
        config.orientation = Configuration.ORIENTATION_LANDSCAPE;
        if (!WindowRotation.eligible(config, false, false)) throw new AssertionError("phone landscape");
        if (WindowRotation.eligible(config, true, false)) throw new AssertionError("split screen");
        if (WindowRotation.eligible(config, false, true)) throw new AssertionError("picture in picture");
        config.uiMode = Configuration.UI_MODE_TYPE_TELEVISION | Configuration.UI_MODE_NIGHT_YES;
        if (WindowRotation.eligible(config, false, false)) throw new AssertionError("television");
        config.uiMode = Configuration.UI_MODE_TYPE_NORMAL;
        config.smallestScreenWidthDp = 600;
        if (!WindowRotation.eligible(config, false, false)) throw new AssertionError("tablet 600dp landscape");
        config.orientation = Configuration.ORIENTATION_PORTRAIT;
        if (!WindowRotation.eligible(config, false, false)) throw new AssertionError("tablet 600dp portrait");
        config.smallestScreenWidthDp = 840;
        if (!WindowRotation.eligible(config, false, false)) throw new AssertionError("tablet 840dp");
        if (WindowRotation.eligible(config, true, false)) throw new AssertionError("tablet split screen");
        if (WindowRotation.eligible(config, false, true)) throw new AssertionError("tablet pip");
        config.smallestScreenWidthDp = 0;
        if (WindowRotation.eligible(config, false, false)) throw new AssertionError("unknown width");

        if (WindowRotation.targetOrientation("toggle", Configuration.ORIENTATION_PORTRAIT)
                != ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE) throw new AssertionError("toggle portrait");
        if (WindowRotation.targetOrientation("toggle", Configuration.ORIENTATION_LANDSCAPE)
                != ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT) throw new AssertionError("toggle landscape");
        if (WindowRotation.targetOrientation("landscape", Configuration.ORIENTATION_PORTRAIT)
                != ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE) throw new AssertionError("explicit landscape from portrait");
        if (WindowRotation.targetOrientation("landscape", Configuration.ORIENTATION_LANDSCAPE)
                != ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE) throw new AssertionError("explicit landscape from landscape");
        if (WindowRotation.targetOrientation("portrait", Configuration.ORIENTATION_LANDSCAPE)
                != ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT) throw new AssertionError("explicit portrait");
        if (WindowRotation.targetOrientation("lock", Configuration.ORIENTATION_PORTRAIT)
                != ActivityInfo.SCREEN_ORIENTATION_LOCKED) throw new AssertionError("lock portrait");
        if (WindowRotation.targetOrientation("lock", Configuration.ORIENTATION_LANDSCAPE)
                != ActivityInfo.SCREEN_ORIENTATION_LOCKED) throw new AssertionError("lock landscape");
        if (WindowRotation.targetOrientation("unknown", Configuration.ORIENTATION_PORTRAIT)
                != ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) throw new AssertionError("unknown mode");
        if (WindowRotation.targetOrientation(null, Configuration.ORIENTATION_PORTRAIT)
                != ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) throw new AssertionError("null mode");

        if (!WindowRotation.isReleaseMode("release")) throw new AssertionError("release mode");
        if (!WindowRotation.isReleaseMode("unlock")) throw new AssertionError("unlock mode");
        if (WindowRotation.isReleaseMode("lock")) throw new AssertionError("lock is not release");

        FakeHost tablet = new FakeHost(800, Configuration.ORIENTATION_PORTRAIT);
        tablet.requested = ActivityInfo.SCREEN_ORIENTATION_FULL_USER;
        WindowRotation rotation = new WindowRotation(tablet, null);
        if (!rotation.available()) throw new AssertionError("tablet available");
        if (!rotation.request("toggle")) throw new AssertionError("tablet toggle to landscape");
        if (tablet.requested != ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE) throw new AssertionError("landscape requested");
        if (rotation.isLocked()) throw new AssertionError("toggle does not set lock");

        tablet.config.orientation = Configuration.ORIENTATION_LANDSCAPE;
        if (!rotation.request("lock")) throw new AssertionError("lock orientation");
        if (tablet.requested != ActivityInfo.SCREEN_ORIENTATION_LOCKED) throw new AssertionError("locked requested");
        if (!rotation.isLocked()) throw new AssertionError("locked flag");

        if (!rotation.request("toggle")) throw new AssertionError("toggle while locked");
        if (tablet.requested != ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT) throw new AssertionError("toggle switches axis");
        if (!rotation.isLocked()) throw new AssertionError("remains locked after toggle");

        Bundle saved = new Bundle();
        rotation.save(saved);
        WindowRotation restored = new WindowRotation(tablet, saved);
        if (!restored.isLocked()) throw new AssertionError("restored locked flag");
        if (!restored.request("unlock")) throw new AssertionError("unlock restores");
        if (restored.isLocked()) throw new AssertionError("unlock clears flag");
        if (tablet.requested != ActivityInfo.SCREEN_ORIENTATION_FULL_USER) throw new AssertionError("previous orientation restored");

        if (!restored.request("lock")) throw new AssertionError("relock");
        tablet.multiWindow = true;
        if (restored.available()) throw new AssertionError("multiwindow disables rotation");
        if (restored.request("toggle")) throw new AssertionError("multiwindow rejects toggle");
        if (restored.request("lock")) throw new AssertionError("multiwindow rejects lock");
        if (!restored.request("release")) throw new AssertionError("release succeeds in multiwindow");
        if (restored.isLocked()) throw new AssertionError("release clears lock");
        if (tablet.requested != ActivityInfo.SCREEN_ORIENTATION_FULL_USER) throw new AssertionError("release restores previous");

        if (!WindowRotation.isAllowedOutsideFullscreen("return_portrait")) throw new AssertionError("return_portrait allowed outside fullscreen");
        if (!WindowRotation.isUprightPortraitDegrees(0)) throw new AssertionError("0 deg upright");
        if (!WindowRotation.isUprightPortraitDegrees(350)) throw new AssertionError("350 deg upright");
        if (WindowRotation.isUprightPortraitDegrees(90)) throw new AssertionError("90 deg not upright");
        if (WindowRotation.isUprightPortraitDegrees(-1)) throw new AssertionError("unknown not upright");

        FakeHost phone = new FakeHost(390, Configuration.ORIENTATION_LANDSCAPE);
        phone.requested = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED;
        WindowRotation phoneRot = new WindowRotation(phone, null);
        if (!phoneRot.request("return_portrait")) throw new AssertionError("return_portrait from landscape");
        if (!phoneRot.isReturningToPortrait()) throw new AssertionError("returningToPortrait flag");
        if (phone.requested != ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT) throw new AssertionError("user portrait requested");
        if (!phone.watchingPortrait) throw new AssertionError("portrait watcher enabled");

        phoneRot.onFullscreenChanged(false);
        if (!phoneRot.isReturningToPortrait()) throw new AssertionError("fullscreen false preserves portrait hold");
        if (phone.requested != ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT) throw new AssertionError("portrait hold preserved");

        phone.config.orientation = Configuration.ORIENTATION_PORTRAIT;
        phoneRot.onPhysicalOrientationChanged(90);
        if (!phoneRot.isReturningToPortrait()) throw new AssertionError("stays portrait while physically landscape");
        if (phone.requested != ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT) throw new AssertionError("still user portrait");

        phoneRot.setActive(false);
        if (phone.watchingPortrait) throw new AssertionError("watcher pauses in background");
        phoneRot.setActive(true);
        if (!phone.watchingPortrait) throw new AssertionError("watcher resumes in foreground");

        phoneRot.onPhysicalOrientationChanged(10);
        if (phoneRot.isReturningToPortrait()) throw new AssertionError("upright releases portrait hold");
        if (phone.watchingPortrait) throw new AssertionError("watcher disabled after release");
        if (phone.requested != ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) throw new AssertionError("previous restored after upright");

        phone.config.orientation = Configuration.ORIENTATION_LANDSCAPE;
        if (!phoneRot.request("return_portrait")) throw new AssertionError("second return_portrait");
        phoneRot.onPhysicalOrientationChanged(355);
        if (!phoneRot.isReturningToPortrait()) throw new AssertionError("waits for portrait configuration before releasing");
        phone.config.orientation = Configuration.ORIENTATION_PORTRAIT;
        phoneRot.onConfigurationChanged();
        if (phoneRot.isReturningToPortrait()) throw new AssertionError("configuration change releases when already upright");
        if (phone.requested != ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) throw new AssertionError("restored on config change");

        phone.config.orientation = Configuration.ORIENTATION_LANDSCAPE;
        phone.detectsOrientation = false;
        if (!phoneRot.request("return_portrait")) throw new AssertionError("return_portrait without sensor falls back to release");
        if (phoneRot.isReturningToPortrait()) throw new AssertionError("no hold without orientation sensor");
        if (phone.watchingPortrait) throw new AssertionError("no watcher without sensor");
    }
}
