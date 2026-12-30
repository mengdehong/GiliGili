package io.github.giligili;

import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.TextureView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import androidx.media3.common.util.UnstableApi;
import java.nio.file.Files;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicReference;

/** A real paused decoder in the app's empty test activity. Read only four
 * pixels of the synthetic movie. No screenshots are stored or transmitted. */
@UnstableApi
final class PictureTest {
    private final Activity host;
    private final Instrumentation runner;
    private final UiAutomation screen;
    private final AtomicReference<Map<String,Object>> state = new AtomicReference<>(Map.of());
    private final Bundle results = new Bundle();
    private VideoSurface video;
    private int x, y, windowColorMode;

    private PictureTest(Instrumentation runner, Activity host) {
        this.host = host;
        this.runner = runner;
        this.screen = runner.getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
    }

    static void run(Instrumentation runner, Activity host) throws Exception {
        new PictureTest(runner, host).play();
    }

    private void play() throws Exception {
        var root = host.getFilesDir().toPath().resolve("giligili");
        Files.createDirectories(root);
        var sample = Files.createTempFile(root, "orientation-", ".mp4");
        try {
            try (var in = runner.getContext().getAssets().open("media/orientation.mp4");
                 var out = Files.newOutputStream(sample)) {
                in.transferTo(out);
            }
            String uri = Uri.fromFile(sample.toFile()).toString();
            runner.runOnMainSync(() -> {
                windowColorMode = host.getWindow().getColorMode();
                video = new VideoSurface(host, (name, data) -> {
                    if ("status".equals(name)) state.set(data);
                });
                host.setContentView(video.view(), new FrameLayout.LayoutParams(480, 480));
                video.setProp("source", Map.of("id", 10, "video", List.of(uri),
                        "hdr", true, "hdrContent", true,
                        "playing", false, "muted", true, "positionMs", 1000));
                video.onHostResume();
            });
            long deadline = SystemClock.uptimeMillis() + 5000;
            while (!Boolean.TRUE.equals(state.get().get("firstFrame"))) {
                if (SystemClock.uptimeMillis() > deadline) throw new AssertionError("no initial picture");
                SystemClock.sleep(20);
            }
            int[] location = new int[2];
            runner.runOnMainSync(() -> video.view().getLocationOnScreen(location));
            x = location[0] + 240;
            y = location[1] + 240;
            check("native", List.of(1,0,0,1), "RGBY");
            check("quarter", List.of(0,1,-1,0), "BRYG");
            check("mirrored_quarter", List.of(0,1,1,0), "RBGY");
            check("half", List.of(-1,0,0,-1), "YBGR");
            check("three_quarters", List.of(0,-1,1,0), "GYRB");
            check("mirror", List.of(-1,0,0,1), "GRYB");
            check("reset", List.of(1,0,0,1), "RGBY");
            runner.runOnMainSync(() -> {
                ViewGroup stage = (ViewGroup) video.view();
                for (int i = 0; i < stage.getChildCount(); i++) {
                    if (stage.getChildAt(i) instanceof TextureView) throw new AssertionError("retained texture");
                }
                video.command("pause", null);
            });
            Map<String,Object> report = state.get();
            if (Boolean.TRUE.equals(report.get("playing")) || !(report.get("positionMs") instanceof Number n)
                    || Math.abs(n.longValue() - 1000) > 50) throw new AssertionError("paused position");
        } finally {
            runner.sendStatus(0, results);
            runner.runOnMainSync(() -> {
                if (video != null) video.destroy();
                host.setContentView(new View(host));
            });
            Files.deleteIfExists(sample);
        }
    }

    static String sampleQuadrants(Bitmap image, int cx, int cy, int dxOff, int dyOff) {
        StringBuilder colors = new StringBuilder();
        for (int dy : new int[] { -dyOff, dyOff }) {
            for (int dx : new int[] { -dxOff, dxOff }) {
                int px = Math.max(0, Math.min(image.getWidth() - 1, cx + dx));
                int py = Math.max(0, Math.min(image.getHeight() - 1, cy + dy));
                int p = image.getPixel(px, py);
                boolean r = Color.red(p) > 150, g = Color.green(p) > 150, b = Color.blue(p) > 150;
                colors.append(r && g ? 'Y' : r ? 'R' : g ? 'G' : b ? 'B' : '_');
            }
        }
        return colors.toString();
    }

    private void check(String step, List<Integer> matrix, String expected) {
        long start = SystemClock.uptimeMillis();
        runner.runOnMainSync(() -> video.setProp("pictureTransform", matrix));
        int empty = 0;
        String last = "";
        while (SystemClock.uptimeMillis() - start < 3000) {
            Bitmap image = screen.takeScreenshot();
            if (image == null) throw new AssertionError("missing synthetic frame");
            try {
                last = sampleQuadrants(image, x, y, 70, 70);
            } finally {
                image.recycle();
            }
            if (last.equals("____")) empty++;
            if (last.equals(expected)) {
                if (host.getWindow().getColorMode() != windowColorMode) {
                    throw new AssertionError("HDR playback changed overlay window color mode at " + step);
                }
                results.putLong("picture_" + step + "_observed_ms", SystemClock.uptimeMillis() - start);
                results.putInt("picture_" + step + "_blank_samples", empty);
                return;
            }
            SystemClock.sleep(6);
        }
        throw new AssertionError("picture " + step + " saw " + last);
    }
}
