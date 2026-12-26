package io.github.giligili;

import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Rect;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.TextureView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import androidx.media3.common.util.UnstableApi;
import java.io.IOException;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.BooleanSupplier;

@UnstableApi
final class ScenarioTest {
    private ScenarioTest() {}

    static void rapidSwitchAndSeek(Instrumentation runner, Activity host) throws Exception {
        Path root = host.getFilesDir().toPath().resolve("giligili");
        Files.createDirectories(root);
        Path dir = Files.createTempDirectory(root, "scenario-s1-");
        Path videoFile = dir.resolve("video.mp4");
        Path audioFile = dir.resolve("audio.m4a");
        Path seg1 = dir.resolve("segment1.mp4");
        Path seg2 = dir.resolve("segment2.mp4");
        List<Path> files = List.of(videoFile, audioFile, seg1, seg2);
        AtomicReference<Map<String, Object>> state = new AtomicReference<>(Map.of());
        AtomicBoolean trackingFinal = new AtomicBoolean();
        AtomicBoolean staleAfterFinal = new AtomicBoolean();
        VideoSurface[] holder = new VideoSurface[1];
        try {
            for (Path file : files) copyAsset(runner, file.getFileName().toString(), file);
            String videoUri = Uri.fromFile(videoFile.toFile()).toString();
            String audioUri = Uri.fromFile(audioFile.toFile()).toString();
            List<Map<String, Object>> segments = List.of(
                    Map.of("uri", Uri.fromFile(seg1.toFile()).toString(), "durationMs", 4000),
                    Map.of("uri", Uri.fromFile(seg2.toFile()).toString(), "durationMs", 5000));
            runner.runOnMainSync(() -> {
                VideoSurface video = new VideoSurface(host, (name, data) -> {
                    if (!"status".equals(name)) return;
                    if (trackingFinal.get() && ((Number) data.get("id")).longValue() != 207L) {
                        staleAfterFinal.set(true);
                    }
                    state.set(data);
                });
                holder[0] = video;
                host.setContentView(video.view());
                video.onHostResume();
            });
            VideoSurface video = holder[0];
            int[] delays = new int[] { 0, 25, 40, 15, 60, 20 };
            for (int i = 0; i < delays.length; i++) {
                long id = 201L + i;
                boolean useSegments = (i % 2) == 1;
                runner.runOnMainSync(() -> video.setProp("source", useSegments
                        ? Map.of("id", id, "playing", true, "muted", true, "segments", segments)
                        : Map.of("id", id, "playing", true, "muted", true,
                                "video", List.of(videoUri), "audio", List.of(audioUri))));
                if (delays[i] > 0) SystemClock.sleep(delays[i]);
            }
            runner.runOnMainSync(() -> {
                video.setProp("source", null);
                trackingFinal.set(true);
                video.setProp("source", Map.of("id", 207L, "playing", true, "muted", true,
                        "video", List.of(videoUri), "audio", List.of(audioUri)));
            });
            await(() -> id(state) == 207L && "ready".equals(phase(state)) && yes(state, "playing")
                    && yes(state, "firstFrame") && position(state) > 300 && "mpv".equals(engine(state)),
                    "rapid switch final source", state);
            if (staleAfterFinal.get()) throw new AssertionError("stale status emitted after final source");
            trackingFinal.set(false);

            long[] playingSeeks = new long[] { 1200, 6800, 2100, 7500, 4200, 3000 };
            int[] seekGaps = new int[] { 25, 30, 20, 35, 15, 0 };
            for (int i = 0; i < playingSeeks.length; i++) {
                long target = playingSeeks[i];
                runner.runOnMainSync(() -> video.command("seek", target));
                if (seekGaps[i] > 0) SystemClock.sleep(seekGaps[i]);
            }
            await(() -> "ready".equals(phase(state)) && yes(state, "playing") && yes(state, "firstFrame")
                    && position(state) >= 2600 && position(state) <= 5000,
                    "rapid playing seek settle", state);
            long settled = position(state);
            await(() -> "ready".equals(phase(state)) && yes(state, "playing") && position(state) >= settled + 250,
                    "rapid playing seek advance", state);

            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 208L, "playing", true,
                    "muted", true, "segments", segments)));
            await(() -> id(state) == 208L && "ready".equals(phase(state)) && yes(state, "playing")
                    && yes(state, "firstFrame"), "segment source ready", state);
            long[] segSeeks = new long[] { 7000, 1200, 6200, 2200 };
            for (int i = 0; i < segSeeks.length; i++) {
                long target = segSeeks[i];
                runner.runOnMainSync(() -> video.command("seek", target));
                if (i + 1 < segSeeks.length) SystemClock.sleep(20);
            }
            await(() -> "ready".equals(phase(state)) && yes(state, "playing") && yes(state, "firstFrame")
                    && position(state) >= 1800 && position(state) <= 4200,
                    "rapid cross-segment seek settle", state);
            long segSettled = position(state);
            await(() -> "ready".equals(phase(state)) && yes(state, "playing") && position(state) >= segSettled + 250,
                    "rapid cross-segment seek advance", state);

            runner.runOnMainSync(() -> video.command("pause", null));
            await(() -> !yes(state, "playing") && "ready".equals(phase(state)), "pause before seek burst", state);
            long[] pausedSeeks = new long[] { 7000, 1500, 5200, 2400, 4500 };
            for (int i = 0; i < pausedSeeks.length; i++) {
                long target = pausedSeeks[i];
                runner.runOnMainSync(() -> video.command("seek", target));
                if (i + 1 < pausedSeeks.length) SystemClock.sleep(20);
            }
            await(() -> "ready".equals(phase(state)) && !yes(state, "playing")
                    && Math.abs(position(state) - 4500) <= 350, "rapid paused seek settle", state);
            runner.runOnMainSync(() -> video.command("play", null));
            await(() -> "ready".equals(phase(state)) && yes(state, "playing") && position(state) >= 4750,
                    "resume after rapid paused seek", state);

            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 209L, "playing", true,
                    "muted", true, "limitMs", 8500,
                    "video", List.of(videoUri), "audio", List.of(audioUri))));
            await(() -> id(state) == 209L && "exo".equals(engine(state)) && "ready".equals(phase(state))
                    && yes(state, "playing") && yes(state, "firstFrame"), "exo path ready", state);
            long[] exoSeeks = new long[] { 6500, 1200, 5500, 2500 };
            for (int i = 0; i < exoSeeks.length; i++) {
                long target = exoSeeks[i];
                runner.runOnMainSync(() -> video.command("seek", target));
                if (i + 1 < exoSeeks.length) SystemClock.sleep(20);
            }
            await(() -> "ready".equals(phase(state)) && yes(state, "playing") && yes(state, "firstFrame")
                    && position(state) >= 2100 && position(state) <= 4500, "exo rapid seek settle", state);
            long exoSettled = position(state);
            await(() -> "ready".equals(phase(state)) && yes(state, "playing") && position(state) >= exoSettled + 250,
                    "exo rapid seek advance", state);
        } finally {
            runner.runOnMainSync(() -> {
                if (holder[0] != null) holder[0].destroy();
                host.setContentView(new View(host));
            });
            for (Path file : files) Files.deleteIfExists(file);
            Files.deleteIfExists(dir);
        }
    }

    static void pipAndBackgroundSurface(Instrumentation runner) throws Exception {
        PipHostActivity host = (PipHostActivity) runner.startActivitySync(
                new Intent(runner.getTargetContext(), PipHostActivity.class)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        UiAutomation screen = runner.getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
        Path root = host.getFilesDir().toPath().resolve("giligili");
        Files.createDirectories(root);
        Path dir = Files.createTempDirectory(root, "scenario-s2-");
        Path orientationFile = dir.resolve("orientation.mp4");
        Path audioFile = dir.resolve("audio.m4a");
        AtomicReference<Map<String, Object>> state = new AtomicReference<>(Map.of());
        VideoSurface[] holder = new VideoSurface[1];
        Bundle metrics = new Bundle();
        try {
            copyAsset(runner, "orientation.mp4", orientationFile);
            copyAsset(runner, "audio.m4a", audioFile);
            String videoUri = Uri.fromFile(orientationFile.toFile()).toString();
            String audioUri = Uri.fromFile(audioFile.toFile()).toString();
            runner.runOnMainSync(() -> {
                VideoSurface video = new VideoSurface(host, (name, data) -> {
                    if ("status".equals(name)) state.set(data);
                });
                holder[0] = video;
                host.setContentView(video.view(), new FrameLayout.LayoutParams(480, 480));
                video.setProp("pictureTransform", List.of(0, 1, -1, 0));
                video.setProp("source", Map.of("id", 210L, "video", List.of(videoUri),
                        "playing", true, "muted", true, "positionMs", 0));
                video.onHostResume();
            });
            VideoSurface video = holder[0];
            await(() -> yes(state, "firstFrame") && yes(state, "playing") && "ready".equals(phase(state)),
                    "pip initial playing", state);
            await(() -> mainBool(runner, () -> host.hasWindowFocus() && host.resumed && video.pipReady(host)),
                    "pip ready with focus", state);
            Rect bounds = mainCall(runner, video::pipBounds);
            if (bounds == null || bounds.isEmpty()) throw new AssertionError("empty pip bounds");
            double ratio = mainCall(runner, video::pipRatio);
            if (Math.abs(ratio - (16.0 / 9.0)) > 0.1) throw new AssertionError("unexpected pip ratio " + ratio);
            assertQuadrants(runner, screen, video, "BRYG", "pre_pip_transformed");

            boolean pipSupported = mainBool(runner, () -> host.pip.supported());
            metrics.putBoolean("scenario_pip_supported", pipSupported);
            if (pipSupported) {
                int initialWidth = mainCall(runner, () -> host.getWindow().getDecorView().getWidth());
                runner.runOnMainSync(() -> video.command("seek", 0));
                await(() -> "ready".equals(phase(state)) && yes(state, "playing") && position(state) < 1200,
                        "seek before pip", state);
                boolean requested = mainBool(runner, () -> host.pip.request());
                if (!requested) throw new AssertionError("pip request rejected");
                await(() -> host.isInPictureInPictureMode() && host.pipMode, "entered pip", state);
                await(() -> mainBool(runner, () -> host.getWindow().getDecorView().getWidth() < initialWidth),
                        "pip window resized", state);
                SystemClock.sleep(450);
                if (yes(state, "released") || !yes(state, "foreground")) {
                    throw new AssertionError("playback released in pip: " + state.get());
                }
                if (hasTextureView(runner, video)) {
                    throw new AssertionError("texture view retained inside pip");
                }
                assertQuadrants(runner, screen, video, "RGBY", "inside_pip_direct");
                Intent expand = new Intent(runner.getTargetContext(), PipHostActivity.class)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                                | Intent.FLAG_ACTIVITY_REORDER_TO_FRONT
                                | Intent.FLAG_ACTIVITY_SINGLE_TOP);
                runner.getTargetContext().startActivity(expand);
                long retryAt = SystemClock.elapsedRealtime() + 1200;
                AtomicBoolean retriedExpand = new AtomicBoolean();
                await(() -> {
                    if (host.isInPictureInPictureMode() && SystemClock.elapsedRealtime() >= retryAt
                            && retriedExpand.compareAndSet(false, true)) {
                        runner.getTargetContext().startActivity(expand);
                    }
                    return !host.isInPictureInPictureMode() && !host.pipMode && host.resumed
                            && yes(state, "foreground") && !yes(state, "released");
                }, "exited pip to foreground", state);
                runner.runOnMainSync(() -> {
                    video.command("seek", 500);
                    video.command("play", null);
                });
                await(() -> "ready".equals(phase(state)) && yes(state, "playing") && yes(state, "firstFrame")
                        && "mpv".equals(engine(state)),
                        "playing after pip exit", state);
                assertQuadrants(runner, screen, video, "BRYG", "post_pip_transformed");
                runner.runOnMainSync(() -> video.setProp("pictureTransform", List.of(1, 0, 0, 1)));
                assertQuadrants(runner, screen, video, "RGBY", "post_pip_direct");
                if (!"mpv".equals(engine(state))) {
                    throw new AssertionError("unexpected engine fallback across pip exit: " + state.get());
                }
                metrics.putBoolean("scenario_pip_roundtrip", true);
            } else {
                runner.runOnMainSync(() -> video.setProp("pictureTransform", List.of(1, 0, 0, 1)));
                assertQuadrants(runner, screen, video, "RGBY", "direct_no_pip");
            }

            runner.runOnMainSync(() -> {
                video.command("seek", 500);
                video.command("play", null);
            });
            await(() -> "ready".equals(phase(state)) && yes(state, "playing"), "playing before bg rebind", state);
            runner.runOnMainSync(video::onHostPause);
            await(() -> yes(state, "released") && !yes(state, "playing") && !yes(state, "foreground"),
                    "video background release", state);
            runner.runOnMainSync(video::onHostResume);
            await(() -> yes(state, "foreground") && !yes(state, "released") && yes(state, "firstFrame")
                    && "ready".equals(phase(state)), "video foreground surface rebind", state);
            assertQuadrants(runner, screen, video, "RGBY", "post_background_rebind");
            runner.runOnMainSync(() -> video.command("play", null));
            await(() -> yes(state, "playing"), "resume after surface rebind", state);
            long beforeAdvance = position(state);
            await(() -> yes(state, "playing") && position(state) >= beforeAdvance + 250,
                    "advance after surface rebind", state);
            runner.runOnMainSync(() -> video.command("pause", null));
            await(() -> !yes(state, "playing") && "ready".equals(phase(state)), "pause after surface rebind", state);

            runner.runOnMainSync(() -> {
                video.setProp("volume", 0.05);
                video.setProp("source", Map.of("id", 211L, "audio", List.of(audioUri),
                        "playing", true, "muted", false, "title", "Listening foreground return",
                        "systemMedia", true, "skipSeconds", 5, "seekTrackKeys", true));
            });
            await(() -> id(state) == 211L && yes(state, "audioReady") && yes(state, "playing")
                    && !yes(state, "muted"), "audible audio ready", state);
            if (ListeningService.supported(host)) {
                runner.runOnMainSync(() -> video.command("backgroundAudio", 211L));
                await(() -> yes(state, "backgroundAudio") && yes(state, "playing"), "listening started", state);
                runner.runOnMainSync(video::onHostPause);
                await(() -> !yes(state, "foreground") && !yes(state, "released")
                        && yes(state, "playing") && yes(state, "backgroundAudio"),
                        "background listening active", state);
                long bgPos = position(state);
                SystemClock.sleep(450);

                AudioManager am = host.getSystemService(AudioManager.class);
                AudioFocusRequest transientFocus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
                        .setAudioAttributes(new AudioAttributes.Builder()
                                .setUsage(AudioAttributes.USAGE_ASSISTANCE_NAVIGATION_GUIDANCE)
                                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
                        .setOnAudioFocusChangeListener(change -> {})
                        .build();
                int granted = mainCall(runner, () -> am.requestAudioFocus(transientFocus));
                if (granted == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                    try {
                        await(() -> !yes(state, "playing") && yes(state, "requested") && !yes(state, "released"),
                                "transient audio focus pause", state);
                        if (position(state) < bgPos + 200) {
                            throw new AssertionError("background listening did not advance before focus loss: start="
                                    + bgPos + " now=" + position(state));
                        }
                    } finally {
                        runner.runOnMainSync(() -> am.abandonAudioFocusRequest(transientFocus));
                    }
                    await(() -> yes(state, "playing") && yes(state, "backgroundAudio") && !yes(state, "released"),
                            "transient audio focus resume", state);
                    metrics.putBoolean("scenario_audio_focus_roundtrip", true);
                }

                SystemClock.sleep(300);
                runner.runOnMainSync(video::onHostResume);
                await(() -> yes(state, "foreground") && !yes(state, "released")
                        && yes(state, "playing") && yes(state, "backgroundAudio"),
                        "listening foreground return", state);
                if (position(state) < bgPos + 400) {
                    throw new AssertionError("background listening did not advance across background period: start="
                            + bgPos + " now=" + position(state));
                }
                long fgPos = position(state);
                await(() -> yes(state, "playing") && position(state) >= fgPos + 250,
                        "listening advancing after foreground return", state);
                runner.runOnMainSync(() -> video.command("pause", null));
                await(() -> !yes(state, "playing") && !yes(state, "released") && "ready".equals(phase(state)),
                        "pause after listening foreground return", state);
                runner.runOnMainSync(() -> video.command("play", null));
                await(() -> yes(state, "playing"), "play after listening foreground return", state);
                runner.runOnMainSync(() -> video.command("backgroundAudio", 211L));
                await(() -> !yes(state, "backgroundAudio") && yes(state, "playing"), "disable listening", state);
            }
            runner.sendStatus(0, metrics);
        } finally {
            runner.runOnMainSync(() -> {
                if (holder[0] != null) holder[0].destroy();
                host.finish();
            });
            runner.waitForIdleSync();
            Files.deleteIfExists(orientationFile);
            Files.deleteIfExists(audioFile);
            Files.deleteIfExists(dir);
        }
    }

    static void retryAndFallbackSafety(Instrumentation runner, Activity host) throws Exception {
        Path root = host.getFilesDir().toPath().resolve("giligili");
        Files.createDirectories(root);
        Path dir = Files.createTempDirectory(root, "scenario-s3-");
        Path videoFile = dir.resolve("video.mp4");
        AtomicReference<Map<String, Object>> state = new AtomicReference<>(Map.of());
        VideoSurface[] holder = new VideoSurface[1];
        try (RejectingServer server = new RejectingServer()) {
            copyAsset(runner, "video.mp4", videoFile);
            String localVideoUri = Uri.fromFile(videoFile.toFile()).toString();
            List<String> urls = List.of(server.url("/c1"), server.url("/c2"), server.url("/c3"));
            List<String> urls2 = List.of(server.url("/c1"), server.url("/c2"));
            AtomicBoolean sawMpv = new AtomicBoolean();
            AtomicBoolean sawDraining = new AtomicBoolean();
            AtomicBoolean sawExo = new AtomicBoolean();
            AtomicInteger maxRetries = new AtomicInteger();
            AtomicReference<Runnable> onDraining = new AtomicReference<>();

            runner.runOnMainSync(() -> {
                VideoSurface video = new VideoSurface(host, (name, data) -> {
                    if (!"status".equals(name)) return;
                    state.set(data);
                    String eng = String.valueOf(data.getOrDefault("engine", ""));
                    int retries = ((Number) data.getOrDefault("retries", 0)).intValue();
                    if (retries > maxRetries.get()) maxRetries.set(retries);
                    if ("mpv".equals(eng)) sawMpv.set(true);
                    if ("exo".equals(eng)) sawExo.set(true);
                    if (sawMpv.get() && eng.isEmpty() && Boolean.TRUE.equals(data.get("released"))
                            && "loading".equals(data.get("phase")) && retries == 0) {
                        sawDraining.set(true);
                        Runnable action = onDraining.getAndSet(null);
                        if (action != null) action.run();
                    }
                });
                holder[0] = video;
                host.setContentView(video.view());
                video.onHostResume();
                video.setProp("source", Map.of("id", 301L, "playing", true, "muted", true, "video", urls));
            });
            VideoSurface video = holder[0];
            await(() -> id(state) == 301L && "error".equals(phase(state)) && yes(state, "released"),
                    "mpv fallback and retry exhaustion", state, 15000);
            if (!sawMpv.get() || !sawDraining.get() || !sawExo.get() || maxRetries.get() < 2) {
                throw new AssertionError("expected mpv->drain->exo->retry path: mpv=" + sawMpv.get()
                        + " drain=" + sawDraining.get() + " exo=" + sawExo.get() + " retries=" + maxRetries.get());
            }
            runner.runOnMainSync(() -> video.command("play", null));
            await(() -> id(state) == 301L && "exo".equals(engine(state)) && retries(state) == 0,
                    "retry play from failed state", state, 10000);

            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 302L, "playing", true,
                    "muted", true, "limitMs", 5000, "video", urls2)));
            await(() -> id(state) == 302L && retries(state) == 1 && yes(state, "released")
                    && "loading".equals(phase(state)), "enter retry scheduled window", state, 10000);
            runner.runOnMainSync(() -> {
                video.command("pause", null);
                if (yes(state, "requested")) throw new AssertionError("pause during RetryScheduled");
                video.command("toggle", null);
                if (!yes(state, "requested")) throw new AssertionError("toggle play during RetryScheduled");
                video.command("pause", null);
                if (yes(state, "requested")) throw new AssertionError("second pause during RetryScheduled");
            });
            await(() -> id(state) == 302L && "error".equals(phase(state)) && yes(state, "released"),
                    "retry scheduled finishes cleanly after play/pause", state, 10000);

            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 303L, "playing", true,
                    "muted", true, "limitMs", 5000, "video", urls2)));
            await(() -> id(state) == 303L && retries(state) == 1 && yes(state, "released")
                    && "loading".equals(phase(state)), "enter first retry scheduled window", state, 10000);
            runner.runOnMainSync(() -> video.command("stop", null));
            SystemClock.sleep(600);
            if (id(state) != 303L || retries(state) != 1 || !yes(state, "released") || "error".equals(phase(state))) {
                throw new AssertionError("stop did not cancel RetryScheduled: " + state.get());
            }
            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 304L, "playing", true,
                    "muted", true, "video", List.of(localVideoUri))));
            await(() -> id(state) == 304L && "ready".equals(phase(state)) && yes(state, "playing")
                    && yes(state, "firstFrame"), "local playback after retry stop", state, 10000);

            sawMpv.set(false);
            sawDraining.set(false);
            sawExo.set(false);
            AtomicBoolean pausedInDrain = new AtomicBoolean();
            onDraining.set(() -> {
                video.command("pause", null);
                boolean afterPause = !yes(state, "requested");
                video.command("toggle", null);
                boolean afterToggle = yes(state, "requested");
                video.command("pause", null);
                pausedInDrain.set(afterPause && afterToggle && !yes(state, "requested"));
            });
            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 305L, "playing", true,
                    "muted", true, "video", List.of(server.url("/c1")))));
            await(() -> id(state) == 305L && "error".equals(phase(state)) && yes(state, "released"),
                    "fallback draining completes after pause/toggle", state, 15000);
            if (!sawDraining.get() || !pausedInDrain.get()) {
                throw new AssertionError("pause/toggle during FallbackDraining failed");
            }

            sawMpv.set(false);
            sawDraining.set(false);
            sawExo.set(false);
            onDraining.set(() -> video.command("stop", null));
            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 306L, "playing", true,
                    "muted", true, "video", urls2)));
            await(sawDraining::get, "enter draining before stop", state, 10000);
            SystemClock.sleep(800);
            if (sawExo.get() || !yes(state, "released") || retries(state) != 0 || "error".equals(phase(state))) {
                throw new AssertionError("stop during FallbackDraining leaked reopen: " + state.get());
            }
            runner.runOnMainSync(() -> video.setProp("source", Map.of("id", 307L, "playing", true,
                    "muted", true, "video", List.of(localVideoUri))));
            await(() -> id(state) == 307L && "ready".equals(phase(state)) && yes(state, "playing")
                    && yes(state, "firstFrame"), "local recovery after stop in FallbackDraining", state, 10000);

            AtomicBoolean destroyedInDrain = new AtomicBoolean();
            AtomicBoolean eventAfterDestroy = new AtomicBoolean();
            AtomicBoolean destroySawMpv = new AtomicBoolean();
            VideoSurface[] disposable = new VideoSurface[1];
            runner.runOnMainSync(() -> {
                VideoSurface temp = new VideoSurface(host, (name, data) -> {
                    if (!"status".equals(name)) return;
                    if (destroyedInDrain.get()) {
                        eventAfterDestroy.set(true);
                        return;
                    }
                    String eng = String.valueOf(data.getOrDefault("engine", ""));
                    if ("mpv".equals(eng)) destroySawMpv.set(true);
                    if (destroySawMpv.get() && eng.isEmpty() && Boolean.TRUE.equals(data.get("released"))
                            && "loading".equals(data.get("phase"))) {
                        destroyedInDrain.set(true);
                        disposable[0].destroy();
                    }
                });
                disposable[0] = temp;
                host.setContentView(temp.view());
                temp.onHostResume();
                temp.setProp("source", Map.of("id", 308L, "playing", true, "muted", true, "video", urls2));
            });
            await(destroyedInDrain::get, "destroy during FallbackDraining", state, 10000);
            SystemClock.sleep(600);
            if (eventAfterDestroy.get()) throw new AssertionError("status emitted after destroy in FallbackDraining");
        } finally {
            runner.runOnMainSync(() -> {
                if (holder[0] != null) holder[0].destroy();
                host.setContentView(new View(host));
            });
            Files.deleteIfExists(videoFile);
            Files.deleteIfExists(dir);
        }
    }

    private static final class RejectingServer implements AutoCloseable {
        private final ServerSocket socket;
        private final Thread worker;
        private volatile boolean closed;

        RejectingServer() throws IOException {
            socket = new ServerSocket(0, 32, InetAddress.getByName("127.0.0.1"));
            worker = new Thread(() -> {
                while (!closed) {
                    try (Socket client = socket.accept()) {
                        client.setSoLinger(true, 0);
                    } catch (IOException ignored) {
                        if (closed) return;
                    }
                }
            }, "scenario-reject-server");
            worker.start();
        }

        String url(String path) { return "https://127.0.0.1:" + socket.getLocalPort() + path; }

        @Override public void close() throws IOException {
            closed = true;
            socket.close();
            try { worker.join(2000); } catch (InterruptedException ignored) { Thread.currentThread().interrupt(); }
        }
    }

    private static void copyAsset(Instrumentation runner, String name, Path target) throws Exception {
        try (var input = runner.getContext().getAssets().open("media/" + name);
             var output = Files.newOutputStream(target)) {
            input.transferTo(output);
        }
    }

    private static void assertQuadrants(Instrumentation runner, UiAutomation screen, VideoSurface video,
            String expected, String step) {
        int[] loc = new int[2];
        int[] dims = new int[2];
        runner.runOnMainSync(() -> {
            video.view().getLocationOnScreen(loc);
            dims[0] = video.view().getWidth();
            dims[1] = video.view().getHeight();
        });
        int cx = loc[0] + dims[0] / 2;
        int cy = loc[1] + dims[1] / 2;
        int dxOff = Math.max(20, Math.min(70, dims[0] / 6));
        int dyOff = Math.max(20, Math.min(70, dims[1] / 6));
        long deadline = SystemClock.uptimeMillis() + 3500;
        String last = "";
        while (SystemClock.uptimeMillis() < deadline) {
            Bitmap image = screen.takeScreenshot();
            if (image != null) {
                try {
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
                    last = colors.toString();
                } finally {
                    image.recycle();
                }
                if (expected.equals(last)) return;
            }
            SystemClock.sleep(20);
        }
        throw new AssertionError(step + " expected " + expected + " saw " + last);
    }

    private static boolean hasTextureView(Instrumentation runner, VideoSurface video) {
        return mainBool(runner, () -> {
            ViewGroup stage = (ViewGroup) video.view();
            for (int i = 0; i < stage.getChildCount(); i++) {
                if (stage.getChildAt(i) instanceof TextureView) return true;
            }
            return false;
        });
    }

    private static boolean mainBool(Instrumentation runner, BooleanSupplier check) {
        AtomicBoolean result = new AtomicBoolean();
        runner.runOnMainSync(() -> result.set(check.getAsBoolean()));
        return result.get();
    }

    private static <T> T mainCall(Instrumentation runner, java.util.concurrent.Callable<T> action) throws Exception {
        java.util.concurrent.FutureTask<T> task = new java.util.concurrent.FutureTask<>(action);
        runner.runOnMainSync(task);
        try { return task.get(); }
        catch (java.util.concurrent.ExecutionException failure) {
            if (failure.getCause() instanceof Error error) throw error;
            if (failure.getCause() instanceof Exception error) throw error;
            throw new AssertionError("main task failed");
        }
    }

    private static long id(AtomicReference<Map<String, Object>> state) {
        Object value = state.get().get("id");
        return value instanceof Number n ? n.longValue() : -1;
    }

    private static String phase(AtomicReference<Map<String, Object>> state) {
        return String.valueOf(state.get().getOrDefault("phase", ""));
    }

    private static String engine(AtomicReference<Map<String, Object>> state) {
        return String.valueOf(state.get().getOrDefault("engine", ""));
    }

    private static long position(AtomicReference<Map<String, Object>> state) {
        Object value = state.get().get("positionMs");
        return value instanceof Number n ? n.longValue() : -1;
    }

    private static int retries(AtomicReference<Map<String, Object>> state) {
        Object value = state.get().get("retries");
        return value instanceof Number n ? n.intValue() : -1;
    }

    private static boolean yes(AtomicReference<Map<String, Object>> state, String key) {
        return Boolean.TRUE.equals(state.get().get(key));
    }

    private static void await(BooleanSupplier done, String step, AtomicReference<Map<String, Object>> state) {
        await(done, step, state, 8000);
    }

    private static void await(BooleanSupplier done, String step, AtomicReference<Map<String, Object>> state, long timeoutMs) {
        long end = SystemClock.elapsedRealtime() + timeoutMs;
        while (!done.getAsBoolean()) {
            if (SystemClock.elapsedRealtime() >= end) {
                throw new AssertionError(step + " state=" + state.get());
            }
            SystemClock.sleep(20);
        }
    }
}
