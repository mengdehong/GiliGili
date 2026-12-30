package io.github.giligili;

import android.app.Activity;
import android.app.Instrumentation;
import android.app.Notification;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.media.MediaMetadata;
import android.media.session.MediaController;
import android.media.session.PlaybackState;
import android.net.Uri;
import android.os.SystemClock;
import androidx.media3.common.util.UnstableApi;
import io.github.giligili.island.IslandTest;
import java.nio.file.Files;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.BooleanSupplier;

/** Exercise a real local AAC decoder, service, and notification intents. */
@UnstableApi
final class ListeningTest {
    private final AtomicReference<Map<String, Object>> state = new AtomicReference<>(Map.of());
    private final Instrumentation runner;
    private final Activity activity;
    private VideoSurface video;

    private ListeningTest(Instrumentation runner, Activity activity) {
        this.runner = runner;
        this.activity = activity;
    }

    static void run(Instrumentation runner, Activity activity) throws Exception {
        new ListeningTest(runner, activity).play();
    }

    private void play() throws Exception {
        IslandTest.run();
        var root = activity.getFilesDir().toPath().resolve("giligili");
        Files.createDirectories(root);
        var file = Files.createTempFile(root, "listen-", ".m4a");
        try {
            try (var input = runner.getContext().getAssets().open("media/audio.m4a");
                 var output = Files.newOutputStream(file)) {
                input.transferTo(output);
            }
            String uri = Uri.fromFile(file.toFile()).toString();
            runner.runOnMainSync(() -> {
                video = new VideoSurface(activity, (name, data) -> {
                    if ("status".equals(name)) state.set(data);
                });
                activity.setContentView(video.view());
                video.setProp("source", source(1, uri));
            });
            await(() -> yes("audioReady") && yes("playing"), "local audio");
            if (!"mpv".equals(state.get().get("engine"))) throw new AssertionError("mpv audio fallback");
            runner.runOnMainSync(() -> video.onHostPause());
            await(() -> yes("released") && !yes("playing"), "default background release");
            runner.runOnMainSync(() -> {
                video.onHostResume();
                video.command("play", null);
            });
            await(() -> yes("audioReady") && yes("playing"), "restart");
            command("backgroundAudio", 99);
            if (yes("backgroundAudio")) throw new AssertionError("incorrect session");
            command("backgroundAudio", 1);
            if (!ListeningService.supported(activity)) {
                runner.runOnMainSync(() -> video.onHostPause());
                await(() -> yes("released") && !yes("backgroundAudio"), "TV release");
                return;
            }
            await(() -> yes("backgroundAudio") && notification() != null, "service");
            Notification old = notification();
            if (old == null || !old.extras.containsKey(Notification.EXTRA_MEDIA_SESSION)) {
                throw new AssertionError("missing session token");
            }
            runner.runOnMainSync(() -> video.onHostPause());
            await(() -> yes("playing") && !yes("foreground") && !yes("released"), "retained");
            old.actions[0].actionIntent.send();
            await(() -> !yes("playing") && yes("backgroundAudio")
                    && notification() != null && !notification().actions[0].actionIntent.equals(old.actions[0].actionIntent),
                    "pause from notification");
            var controller = new AtomicReference<MediaController>();
            runner.runOnMainSync(() -> controller.set(new MediaController(activity, video.listeningSession().system.token())));
            var session = controller.get();
            if (!"Settings fixture".equals(session.getMetadata().getString(MediaMetadata.METADATA_KEY_TITLE))) {
                throw new AssertionError("system playback title");
            }
            if (!"Creator".equals(session.getMetadata().getString(MediaMetadata.METADATA_KEY_ARTIST))
                    || !old.contentIntent.equals(session.getSessionActivity())) {
                throw new AssertionError("metadata and return to playback");
            }
            var keys = session.getTransportControls();
            long skip = PlaybackState.ACTION_SKIP_TO_PREVIOUS | PlaybackState.ACTION_SKIP_TO_NEXT;
            if ((session.getPlaybackState().getActions() & skip) != skip) throw new AssertionError("missing seek keys");
            keys.seekTo(1000);
            await(() -> Math.abs(position() - 1000) < 400, "system seek");
            keys.skipToNext();
            await(() -> Math.abs(position() - 6000) < 600, "custom forward step");
            keys.skipToPrevious();
            await(() -> Math.abs(position() - 1000) < 600, "custom rewind step");
            notification().actions[0].actionIntent.send();
            await(() -> yes("playing") && !yes("foreground"), "resume from notification");
            runner.runOnMainSync(() -> {
                video.onHostResume();
                video.setProp("source", source(2, uri));
            });
            await(() -> yes("playing") && yes("audioReady") && !yes("backgroundAudio")
                    && notification() == null, "replacement releases service");
            command("backgroundAudio", 2);
            await(() -> yes("backgroundAudio") && notification() != null, "second service");
            if (!"GiliGili".contentEquals(notification().extras.getCharSequence(Notification.EXTRA_TITLE, ""))) {
                throw new AssertionError("private listening title");
            }
            if ("Creator".contentEquals(notification().extras.getCharSequence(Notification.EXTRA_TEXT, ""))) {
                throw new AssertionError("private listening artist");
            }
            try { old.actions[1].actionIntent.send(); } catch (PendingIntent.CanceledException ignored) {}
            runner.waitForIdleSync();
            if (!yes("playing") || !yes("backgroundAudio")) throw new AssertionError("stale stop");
            runner.runOnMainSync(() -> video.onHostPause());
            notification().actions[1].actionIntent.send();
            await(() -> yes("released") && notification() == null, "stop while hidden");
            runner.runOnMainSync(() -> {
                video.onHostResume();
                video.setProp("source", source(3, uri));
            });
            await(() -> yes("playing") && yes("audioReady"), "final track");
            runner.runOnMainSync(() -> {
                video.command("backgroundAudio", 3);
                video.command("backgroundAudio", 3);
            });
            await(() -> yes("backgroundAudio"), "start for end");
            runner.runOnMainSync(() -> {
                video.onHostPause();
                video.command("seek", 9300);
            });
            await(() -> "ended".equals(state.get().get("phase")) && !yes("backgroundAudio")
                    && yes("released") && notification() == null, "end while hidden");
            runner.runOnMainSync(() -> video.onHostResume());
            await(() -> yes("foreground") && yes("released")
                    && "ended".equals(state.get().get("phase")), "return after completion");
            command("toggle", null);
            await(() -> yes("playing") && !yes("backgroundAudio")
                    && ((Number) state.get().get("positionMs")).longValue() < 3000, "manual replay");
            runner.runOnMainSync(() -> {
                video.command("backgroundAudio", 3);
                video.setProp("source", source(4, uri));
            });
            await(() -> ((Number) state.get().get("id")).longValue() == 4 && yes("playing")
                    && !yes("backgroundAudio") && notification() == null, "discard stale start");
            runner.runOnMainSync(() -> {
                video.command("backgroundAudio", 4);
                video.command("pause", null);
            });
            await(() -> !yes("playing") && !yes("backgroundAudio")
                    && notification() == null, "pause before service dispatch");
        } finally {
            runner.runOnMainSync(() -> { if (video != null) video.destroy(); });
            Files.deleteIfExists(file);
        }
    }

    private Map<String, Object> source(long id, String uri) {
        return Map.of("id", id, "audio", List.of(uri), "playing", true, "muted", true,
                "title", "Settings fixture", "artist", "Creator", "systemMedia", id != 2, "skipSeconds", 5, "seekTrackKeys", true);
    }

    private long position() { return ((Number) state.get().get("positionMs")).longValue(); }

    private boolean yes(String key) { return Boolean.TRUE.equals(state.get().get(key)); }

    private void command(String name, Object arg) {
        runner.runOnMainSync(() -> video.command(name, arg));
    }

    private Notification notification() {
        var manager = activity.getSystemService(NotificationManager.class);
        for (var notification : manager.getActiveNotifications()) {
            if ("listening".equals(notification.getNotification().getChannelId())) return notification.getNotification();
        }
        return null;
    }

    private static void await(BooleanSupplier done, String stage) throws Exception {
        long deadline = SystemClock.elapsedRealtime() + 5000;
        while (!done.getAsBoolean()) {
            if (SystemClock.elapsedRealtime() >= deadline) throw new AssertionError(stage);
            SystemClock.sleep(25);
        }
    }
}
