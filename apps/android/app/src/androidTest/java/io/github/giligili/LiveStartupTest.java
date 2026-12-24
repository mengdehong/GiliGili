package io.github.giligili;

import android.app.Activity;
import android.app.Application;
import android.app.Instrumentation;
import android.content.Intent;
import android.os.SystemClock;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.util.UnstableApi;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;

@UnstableApi
final class LiveStartupTest {
    // The kernel queues connections on loopback. No server ever reads the
    // request, sends a response or provides a certificate.
    static void run(Instrumentation runner) throws Exception {
        var context = runner.getTargetContext();
        VideoSurface.install((Application) context.getApplicationContext());
        Activity host = runner.startActivitySync(new Intent(context, Activity.class)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        var view = new AtomicReference<VideoSurface>();
        var paused = new CountDownLatch(1);
        var failed = new CountDownLatch(1);
        var finalState = new AtomicReference<Map<String, Object>>();
        var retryAt = new AtomicReference<Long>();
        var stale = new AtomicBoolean();
        try (var socket = new ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"))) {
            String url = "https://127.0.0.1:" + socket.getLocalPort();
            List<String> urls = List.of(url + "/first", url + "/second", url + "/third");
            runner.runOnMainSync(() -> {
                var surface = new VideoSurface(host, (name, data) -> {
                    if (!name.equals("status")) return;
                    long id = ((Number) data.get("id")).longValue();
                    String phase = (String) data.get("phase");
                    if (id == 1) {
                        if ("paused".equals(phase) && Boolean.TRUE.equals(data.get("released"))) paused.countDown();
                        if ("error".equals(phase) || ((Number) data.get("retries")).intValue() > 0) stale.set(true);
                    }
                    if (id != 2) return;
                    if (((Number) data.get("candidate")).intValue() == 1) {
                        retryAt.compareAndSet(null, SystemClock.elapsedRealtime());
                    }
                    if (phase.equals("error")) {
                        finalState.set(data);
                        failed.countDown();
                    }
                });
                view.set(surface);
                host.setContentView(surface.view());
                surface.setProp("source", source(1, urls));
            });
            runner.waitForIdleSync();
            SystemClock.sleep(350);
            runner.runOnMainSync(() -> view.get().command("pause", null));
            if (!paused.await(2, TimeUnit.SECONDS)) throw new AssertionError("live pause");
            runner.runOnMainSync(() -> {
                VideoSurface surface = view.get();
                surface.command("play", null);
                surface.onHostPause();
                surface.onHostResume();
                surface.command("play", null);
            });
            SystemClock.sleep(350);
            long start = SystemClock.elapsedRealtime();
            runner.runOnMainSync(() -> view.get().setProp("source", source(2, urls)));
            boolean ended = failed.await(25, TimeUnit.SECONDS);
            long elapsed = SystemClock.elapsedRealtime() - start;
            long switched = retryAt.get() == null ? -1 : retryAt.get() - start;
            android.util.Log.i("GiliGiliStartupTest", "retryMs=" + switched + " waitMs=" + elapsed + " ended=" + ended);
            if (!ended || switched < 9500 || switched > 13000 || elapsed < 19000 || elapsed > 24000) {
                throw new AssertionError("missing live startup deadline");
            }
            Map<String, Object> result = finalState.get();
            if (stale.get() || !"live_timeout".equals(result.get("errorCategory"))
                    || !Boolean.TRUE.equals(result.get("released"))
                    || ((Number) result.get("retries")).intValue() != 1) {
                throw new AssertionError("unexpected live retry");
            }
        } finally {
            runner.runOnMainSync(() -> {
                if (view.get() != null) view.get().destroy();
                host.finish();
            });
            runner.waitForIdleSync();
        }
    }

    private static Map<String, Object> source(long id, List<String> urls) {
        return Map.of("id", id, "live", true, "video", urls, "videoMimeType", MimeTypes.APPLICATION_M3U8,
                "muted", true, "playing", true);
    }
}
