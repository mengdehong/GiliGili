package io.github.giligili;

import android.content.Context;
import android.provider.Settings;
import android.view.Window;
import android.view.WindowManager;
import java.lang.ref.WeakReference;
import java.util.WeakHashMap;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

/** Main-thread ownership of a temporary per-window override. A new player may
 * mount before the previous surface has completed its last detach callback. */
final class WindowLight {
    private static final WeakHashMap<Window, WindowLight> owners = new WeakHashMap<>();
    private static final ThreadPoolExecutor reader = new ThreadPoolExecutor(
            0, 1, 15, TimeUnit.SECONDS, new ArrayBlockingQueue<>(2), task -> {
                Thread thread = new Thread(task, "giligili-window-light");
                thread.setDaemon(true);
                return thread;
            }, new ThreadPoolExecutor.DiscardOldestPolicy());
    private WeakReference<Window> window;
    private float previous;
    private float applied;

    record Snapshot(int raw, int mode, int percent) {
        boolean valid() {
            return raw >= 0 || mode >= 0;
        }

        boolean changedFrom(Snapshot other) {
            return other != null && valid() && (raw != other.raw || mode != other.mode);
        }
    }

    // SCREEN_BRIGHTNESS is only an initial estimate. An automatic panel can
    // differ. There is no write to Settings and no WRITE_SETTINGS permission.
    static void readState(Context application, Consumer<Snapshot> reply) {
        reader.execute(() -> {
            int raw = -1;
            int mode = -1;
            int level = 0;
            try {
                raw = Settings.System.getInt(application.getContentResolver(),
                        Settings.System.SCREEN_BRIGHTNESS, -1);
                if (raw >= 0 && raw <= 255) level = Math.max(5, Math.round(raw * 100f / 255));
            } catch (RuntimeException ignored) {
                // Managed profiles can withhold the system setting.
            }
            try {
                mode = Settings.System.getInt(application.getContentResolver(),
                        Settings.System.SCREEN_BRIGHTNESS_MODE, -1);
            } catch (RuntimeException ignored) {
            }
            Snapshot snapshot = new Snapshot(raw, mode, level);
            application.getMainExecutor().execute(() -> reply.accept(snapshot));
        });
    }

    void apply(Window target, int percent) {
        if (target == null || percent <= 0) {
            restore();
            return;
        }
        if (window != null && window.get() != target) restore();
        WindowManager.LayoutParams attributes = target.getAttributes();
        WindowLight current = owners.get(target);
        if (current != this) {
            previous = current != null && current.applied == attributes.screenBrightness
                    ? current.previous : attributes.screenBrightness;
            owners.put(target, this);
            window = new WeakReference<>(target);
        } else if (attributes.screenBrightness != applied) {
            previous = attributes.screenBrightness;
        }
        applied = Math.min(100, Math.max(5, percent)) / 100f;
        if (attributes.screenBrightness == applied) return;
        attributes.screenBrightness = applied;
        target.setAttributes(attributes);
    }

    void restore() {
        if (window == null) return;
        Window target = window.get();
        window = null;
        if (target == null || owners.get(target) != this) return;
        owners.remove(target);
        WindowManager.LayoutParams attributes = target.getAttributes();
        if (attributes.screenBrightness != applied || previous == applied) return;
        attributes.screenBrightness = previous;
        target.setAttributes(attributes);
    }
}
