package io.github.giligili;

import android.app.Activity;
import android.content.res.Configuration;
import android.os.Bundle;

public final class PipHostActivity extends Activity {
    PlayerPictureInPicture pip;
    volatile boolean pipMode;
    volatile boolean resumed;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        VideoSurface.install(getApplication());
        pip = new PlayerPictureInPicture(this, mode -> pipMode = mode);
    }

    @Override protected void onResume() {
        super.onResume();
        resumed = true;
        if (pip != null) pip.onResumed();
    }

    @Override protected void onPause() {
        resumed = false;
        super.onPause();
    }

    @Override public void onPictureInPictureModeChanged(boolean mode, Configuration configuration) {
        super.onPictureInPictureModeChanged(mode, configuration);
        if (pip != null) pip.changed(mode);
    }

    @Override protected void onStop() {
        if (pip != null) pip.stopped();
        super.onStop();
    }

    @Override protected void onDestroy() {
        if (pip != null) pip.dispose();
        super.onDestroy();
    }
}
