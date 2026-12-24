package io.github.giligili.lab;

import android.app.Activity;
import android.app.Instrumentation;
import android.net.Uri;
import android.os.SystemClock;
import android.view.View;
import androidx.media3.common.util.UnstableApi;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.function.BooleanSupplier;

@UnstableApi
final class MpvTest {
    private final Instrumentation runner;
    private final Activity host;
    private volatile Map<String, Object> state = Map.of();
    private VideoSurface video;

    MpvTest(Instrumentation runner, Activity host) {
        this.runner = runner;
        this.host = host;
    }

    private void copy(String name, Path target) throws Exception {
        try (var input = runner.getContext().getAssets().open("media/" + name);
             var output = Files.newOutputStream(target)) {
            input.transferTo(output);
        }
    }

    private static String uri(Path file) {
        return Uri.fromFile(file.toFile()).toString();
    }

    void run() throws Exception {
        var root = host.getFilesDir().toPath().resolve("nsh-lab");
        Files.createDirectories(root);
        var directory = Files.createTempDirectory(root, "mpv-");
        var picture = directory.resolve("video.mp4");
        var audio = directory.resolve("audio.m4a");
        var first = directory.resolve("segment1.mp4");
        var second = directory.resolve("segment2.mp4");
        var files = List.of(picture, audio, first, second);
        try {
            for (var file : files) copy(file.getFileName().toString(), file);
            runner.runOnMainSync(() -> {
                video = new VideoSurface(host, (name, data) -> {
                    if ("status".equals(name)) state = data;
                });
                host.setContentView(video.view());
                video.onHostResume();
                video.setProp("source", Map.of("id", 100, "playing", true, "muted", true,
                        "video", List.of(uri(picture)),
                        "audio", List.of(uri(audio))));
            });
            await("split", () -> yes("playing") && yes("firstFrame") && position() > 300
                    && !state.get("audioDecoder").equals(""));
            runner.runOnMainSync(() -> {
                video.command("pause", null);
                video.command("seek", 2000);
                video.command("seek", 5500);
            });
            await("paused seek", () -> !yes("playing") && "ready".equals(state.get("phase"))
                    && Math.abs(position() - 5500) < 200);
            runner.runOnMainSync(() -> { video.command("rate", 1.5); video.command("play", null); });
            await("resume", () -> yes("playing") && position() > 6000);
            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 101, "playing", true,
                    "muted", true, "positionMs", 3400, "segments", List.of(
                            Map.of("uri", uri(first), "durationMs", 4000),
                            Map.of("uri", uri(second), "durationMs", 5000)))));
            await("reuse surface across segments", () -> yes("playing") && yes("firstFrame")
                    && position() > 4400 && Math.abs(((Number) state.get("durationMs")).longValue() - 9000) < 100);
            runner.runOnMainSync(() -> {
                video.command("pause", null);
                video.command("seek", 1000);
            });
            await("backward segment seek", () -> "ready".equals(state.get("phase"))
                    && !yes("playing") && Math.abs(position() - 1000) < 200);
        } finally {
            runner.runOnMainSync(() -> {
                if (video != null) video.destroy();
                host.setContentView(new View(host));
            });
            for (var file : files) Files.deleteIfExists(file);
            Files.deleteIfExists(directory);
        }
    }

    private boolean yes(String key) { return Boolean.TRUE.equals(state.get(key)); }
    private long position() { return ((Number) state.get("positionMs")).longValue(); }
    private void await(String step, BooleanSupplier condition) {
        long end = SystemClock.elapsedRealtime() + 7000;
        while (!condition.getAsBoolean()) {
            if (SystemClock.elapsedRealtime() >= end) throw new AssertionError(step + " " + state.get("phase"));
            SystemClock.sleep(25);
        }
        if (!"mpv".equals(state.get("engine"))) throw new AssertionError(step + " fallback");
    }
}
