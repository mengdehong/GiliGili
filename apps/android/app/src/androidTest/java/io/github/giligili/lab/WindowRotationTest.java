package io.github.giligili.lab;

import android.content.pm.ActivityInfo;
import android.content.res.Configuration;

final class WindowRotationTest {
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
        if (WindowRotation.eligible(config, false, false)) throw new AssertionError("tablet");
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
        if (WindowRotation.targetOrientation("unknown", Configuration.ORIENTATION_PORTRAIT)
                != ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) throw new AssertionError("unknown mode");
        if (WindowRotation.targetOrientation(null, Configuration.ORIENTATION_PORTRAIT)
                != ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) throw new AssertionError("null mode");
    }
}
