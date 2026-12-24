package io.github.giligili.lab;

import android.app.Activity;
import android.app.Instrumentation;
import android.view.Window;
import android.view.WindowManager;
import java.util.concurrent.atomic.AtomicBoolean;

final class WindowLightTest {
    static void run(Instrumentation runner, Activity host) {
        AtomicBoolean ok = new AtomicBoolean();
        runner.runOnMainSync(() -> {
            Window window = host.getWindow();
            float original = window.getAttributes().screenBrightness;
            WindowLight first = new WindowLight(), second = new WindowLight();
            try {
                first.apply(window, 56);
                if (window.getAttributes().screenBrightness != 0.56f) return;
                first.apply(window, 48);
                second.apply(window, 61);
                first.restore();
                if (window.getAttributes().screenBrightness != 0.61f) return;
                second.restore();
                if (window.getAttributes().screenBrightness != original) return;
                second.apply(window, 43);
                second.apply(window, 0);
                if (window.getAttributes().screenBrightness != original) return;
                first.apply(window, 52);
                set(window, 0.6f);
                first.restore();
                if (window.getAttributes().screenBrightness != 0.6f) return;
                first.apply(window, 61);
                first.restore();
                ok.set(window.getAttributes().screenBrightness == 0.6f);
            } finally {
                first.restore();
                second.restore();
                set(window, original);
            }
        });
        if (!ok.get()) throw new AssertionError("window light");
    }

    private static void set(Window window, float value) {
        WindowManager.LayoutParams attributes = window.getAttributes();
        attributes.screenBrightness = value;
        window.setAttributes(attributes);
    }
}
