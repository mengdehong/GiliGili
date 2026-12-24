package io.github.giligili.lab;

import android.app.Instrumentation;
import android.content.Context;
import android.graphics.ImageFormat;
import android.media.Image;
import android.media.ImageReader;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.system.Os;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.datasource.DataSource;
import androidx.media3.datasource.DataSpec;
import androidx.media3.exoplayer.DecoderCounters;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.source.MediaSource;
import java.io.File;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Callable;
import java.util.concurrent.FutureTask;
import java.util.function.BooleanSupplier;

@UnstableApi
final class MediaTest {
    public static void run(Instrumentation runner) throws Exception {
        androidx.media3.common.util.Log.setLogLevel(androidx.media3.common.util.Log.LOG_LEVEL_OFF);
        Context context = runner.getTargetContext();
        File root = new File(context.getFilesDir(), "nsh-lab");
        Files.createDirectories(root.toPath());
        File fixtures = Files.createTempDirectory(root.toPath(), "media-test-").toFile();
        try {
            for (String name : List.of("segment1.mp4", "segment2.mp4", "video.mp4", "audio.m4a")) {
                try (InputStream input = runner.getContext().getAssets().open("media/" + name);
                     OutputStream output = Files.newOutputStream(new File(fixtures, name).toPath())) {
                    input.transferTo(output);
                }
            }
            paths(context, fixtures);
            segments(runner, context, fixtures);
            splitTracks(runner, context, fixtures);
            audioOnly(runner, context, fixtures);
        } finally {
            try (var paths = Files.walk(fixtures.toPath())) {
                for (var path : paths.sorted(java.util.Comparator.reverseOrder()).collect(java.util.stream.Collectors.toList())) Files.deleteIfExists(path);
            }
        }
    }

    private static void paths(Context context, File fixtures) throws Exception {
        File outside = File.createTempFile("media-test-outside-", ".mp4", context.getCacheDir());
        try {
            boolean rejected = false;
            try { LocalMedia.file(context, outside.getAbsolutePath()); }
            catch (IllegalArgumentException expected) { rejected = true; }
            check(rejected, "outside private media directory must be rejected");
            rejected = false;
            try { LocalMedia.segments(context, List.of(Map.of("uri", "https://example.invalid/video.mp4", "durationMs", 1000))); }
            catch (IllegalArgumentException expected) { rejected = true; }
            check(rejected, "continuous local segments must reject network URLs");
            File link = new File(fixtures, "escape.mp4");
            Os.symlink(outside.getAbsolutePath(), link.getAbsolutePath());
            DataSource source = LocalMedia.dataSource(context).createDataSource();
            rejected = false;
            try { source.open(new DataSpec(Uri.fromFile(link))); }
            catch (IOException expected) { rejected = true; }
            finally { source.close(); }
            check(rejected, "file open must reject symbolic links outside private media directory");
        } finally { Files.deleteIfExists(outside.toPath()); }
    }

    private static void segments(Instrumentation runner, Context context, File fixtures) throws Exception {
        List<LocalMedia.Segment> segments = LocalMedia.segments(context, List.of(
                Map.of("uri", Uri.fromFile(new File(fixtures, "segment1.mp4")).toString(), "durationMs", 4000),
                Map.of("uri", Uri.fromFile(new File(fixtures, "segment2.mp4")).toString(), "durationMs", 5000)));
        try (Playback playback = new Playback(runner, context)) {
            playback.open(() -> LocalMedia.source(context, List.of(), List.of(), segments, "", "", 0));
            playback.waitFor(() -> playback.player.getPlaybackState() == Player.STATE_READY && playback.images > 0, "segments first frame");
            check(playback.main(() -> playback.player.getCurrentTimeline().getWindowCount()) == 1, "segments must form one continuous window");
            check(Math.abs(playback.main(() -> playback.player.getDuration()) - 9000) <= 100, "continuous duration must equal both segment durations");
            playback.waitFor(() -> playback.player.getCurrentPosition() > 4500 && playback.player.getCurrentPeriodIndex() == 1 && playback.images > 10, "natural segment transition");
            int beforeSeek = playback.main(() -> playback.firstFrames);
            playback.main(() -> { playback.player.pause(); playback.player.seekTo(1500); return null; });
            playback.waitFor(() -> playback.player.getPlaybackState() == Player.STATE_READY
                    && Math.abs(playback.player.getCurrentPosition() - 1500) <= 150
                    && playback.player.getCurrentPeriodIndex() == 0 && playback.firstFrames > beforeSeek, "backward cross-segment seek");
            playback.main(() -> { playback.player.seekTo(7000); playback.player.play(); return null; });
            playback.waitFor(() -> playback.player.getCurrentPosition() >= 7300 && playback.player.isPlaying(), "forward cross-segment seek");
            playback.waitFor(() -> playback.player.getPlaybackState() == Player.STATE_ENDED, "continuous playback completion");
            check(!playback.main(() -> LocalMedia.estimated(playback.player.getCurrentTimeline())), "played segments must have resolved durations");
            playback.main(() -> {
                check(!VideoSurface.playRequested(playback.player), "natural end clears play request");
                VideoSurface.applyPlayback(playback.player, !VideoSurface.playRequested(playback.player));
                return null;
            });
            playback.waitFor(() -> playback.player.isPlaying() && playback.player.getCurrentPeriodIndex() == 0
                    && playback.player.getCurrentPosition() < 4000, "one toggle replays an ended queue item");
            playback.assertRelease();
        }
    }

    private static void splitTracks(Instrumentation runner, Context context, File fixtures) throws Exception {
        List<Uri> video = List.of(LocalMedia.file(context, new File(fixtures, "video.mp4").getAbsolutePath()));
        List<Uri> audio = List.of(LocalMedia.file(context, new File(fixtures, "audio.m4a").getAbsolutePath()));
        try (Playback playback = new Playback(runner, context)) {
            playback.open(() -> LocalMedia.source(context, video, audio, List.of(), "", "", 0));
            playback.waitFor(() -> playback.player.isPlaying() && playback.images > 5
                    && buffers(playback.player.getAudioDecoderCounters()) > 5, "separate video and audio decode");
            verifySnapshot(playback, true);
            playback.main(() -> { playback.player.seekTo(6500); return null; });
            playback.waitFor(() -> playback.player.getCurrentPosition() >= 6800 && playback.player.isPlaying(), "split tracks seek");
            playback.assertRelease();
        }
    }

    private static void audioOnly(Instrumentation runner, Context context, File fixtures) throws Exception {
        Uri audio = LocalMedia.file(context, new File(fixtures, "audio.m4a").getAbsolutePath());
        try (Playback playback = new Playback(runner, context)) {
            playback.open(() -> LocalMedia.source(context, List.of(), List.of(audio), List.of(), "", "", 0), false);
            playback.waitFor(() -> playback.player.isPlaying() && buffers(playback.player.getAudioDecoderCounters()) > 5, "standalone audio decode");
            verifySnapshot(playback, false);
            playback.main(() -> { playback.player.pause(); playback.player.seekTo(3000); return null; });
            playback.waitFor(() -> !playback.player.isPlaying() && playback.player.getPlaybackState() == Player.STATE_READY
                    && Math.abs(playback.player.getCurrentPosition() - 3000) <= 150, "paused audio seek");
            playback.main(() -> { playback.player.play(); return null; });
            playback.waitFor(() -> playback.player.isPlaying() && playback.player.getCurrentPosition() >= 3400, "resume audio");
            playback.assertRelease(false);
        }
    }

    private static void verifySnapshot(Playback playback, boolean video) throws Exception {
        Map<String, Object> info = playback.main(() -> {
            Map<String, Object> out = new java.util.HashMap<>();
            PlaybackSnapshot.read(playback.player, out);
            return out;
        });
        check("aac".equals(info.get("audioCodec")), "AAC track info");
        check(Integer.valueOf(48000).equals(info.get("sampleRate")), "sample rate");
        check(Integer.valueOf(2).equals(info.get("channels")), "stereo");
        check(info.containsKey("bufferMs"), "buffer information");
        if (video) {
            check("h264".equals(info.get("videoCodec")), "AVC track info");
            if (info.get("sourceFps") instanceof Number fps) check(Math.abs(fps.doubleValue() - 30) < 0.01, "source rate");
        } else {
            check(!info.containsKey("videoCodec") && !info.containsKey("sourceFps"), "no phantom video");
        }
    }

    private static long buffers(DecoderCounters counters) {
        if (counters == null) return 0;
        counters.ensureUpdated();
        return counters.renderedOutputBufferCount;
    }

    private static void check(boolean valid, String message) { if (!valid) throw new AssertionError(message); }

    private static final class Playback implements AutoCloseable {
        final Instrumentation runner;
        final Context context;
        ExoPlayer player;
        final DecodeStats stats = new DecodeStats();
        ImageReader reader;
        int images;
        int firstFrames;
        int error;
        boolean released;

        Playback(Instrumentation runner, Context context) { this.runner = runner; this.context = context; }

        <T> T main(Callable<T> action) throws Exception {
            FutureTask<T> task = new FutureTask<>(action);
            runner.runOnMainSync(task);
            try { return task.get(); }
            catch (java.util.concurrent.ExecutionException failure) {
                if (failure.getCause() instanceof Error error) throw error;
                if (failure.getCause() instanceof Exception error) throw error;
                throw new AssertionError("UI task failed");
            }
        }

        void open(Callable<MediaSource> source) throws Exception { open(source, true); }

        void open(Callable<MediaSource> source, boolean video) throws Exception {
            main(() -> {
                if (video) {
                    reader = ImageReader.newInstance(640, 360, ImageFormat.YUV_420_888, 3);
                    reader.setOnImageAvailableListener(input -> {
                        if (released) return;
                        try (Image image = input.acquireLatestImage()) { if (image != null) images++; }
                    }, new Handler(Looper.getMainLooper()));
                }
                player = new ExoPlayer.Builder(context).build();
                player.addAnalyticsListener(stats);
                player.addListener(new Player.Listener() {
                    @Override public void onRenderedFirstFrame() { firstFrames++; }
                    @Override public void onPlayerError(PlaybackException failure) { error = failure.errorCode; }
                });
                if (video) player.setVideoSurface(reader.getSurface());
                player.setVolume(0);
                player.setMediaSource(source.call());
                player.prepare();
                player.play();
                return null;
            });
        }

        void waitFor(BooleanSupplier condition, String label) throws Exception {
            long deadline = SystemClock.elapsedRealtime() + 20000;
            while (SystemClock.elapsedRealtime() < deadline) {
                if (main(() -> { check(error == 0, label + " Media3 error code " + error); return condition.getAsBoolean(); })) return;
                Thread.sleep(40);
            }
            throw new AssertionError("Timed out waiting for " + label);
        }

        void assertRelease() throws Exception { assertRelease(true); }

        void assertRelease(boolean video) throws Exception {
            main(() -> {
                closeOnMain();
                for (DecodeStats.Track counters : List.of(stats.video, stats.audio)) {
                    counters.finish();
                    if (!video && counters == stats.video) {
                        check(counters.initialized == 0 && counters.rendered() == 0 && firstFrames == 0, "audio opened a video decoder");
                        continue;
                    }
                    String track = counters == stats.video ? "video" : "audio";
                    check(counters.rendered() > 0, track + " must render data");
                    check(counters.initialized > 0, track + " must initialize");
                    check(counters.released == counters.initialized,
                            track + " release " + counters.released + " / init " + counters.initialized);
                }
                return null;
            });
        }

        private void closeOnMain() {
            if (released) return;
            released = true;
            if (player != null) { player.release(); player = null; }
            if (reader != null) { reader.setOnImageAvailableListener(null, null); reader.close(); reader = null; }
        }

        @Override public void close() throws Exception { main(() -> { closeOnMain(); return null; }); }
    }
}
