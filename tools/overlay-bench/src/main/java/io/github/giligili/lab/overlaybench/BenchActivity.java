package io.github.giligili.lab.overlaybench;

import android.app.Activity;
import android.graphics.Color;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.os.Process;
import android.os.SystemClock;
import android.view.FrameMetrics;
import android.view.SurfaceView;
import android.view.View;
import android.view.Window;
import android.widget.FrameLayout;
import android.widget.TextView;
import androidx.media3.common.MediaItem;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.exoplayer.DecoderCounters;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.analytics.AnalyticsListener;
import io.github.giligili.lab.VideoOverlay;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.util.zip.CRC32;
import org.json.JSONArray;
import org.json.JSONObject;

/** Deliberately independent of the Lab app: one bundled synthetic asset and one fixed timeline. */
@UnstableApi
public final class BenchActivity extends Activity {
    private static final int PREPARING = 0, WARMING = 1, ALIGNING = 2, SAMPLING = 3, DONE = 4;
    private static final long START_POSITION_MS = 1000;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final VideoCounts counts = new VideoCounts();
    private final FrameTimes uiTimes = new FrameTimes(), gpuTimes = new FrameTimes();
    private final PowerProbe powerProbe = new PowerProbe();
    private ExoPlayer player;
    private VideoOverlay overlay;
    private View awake;
    private TextView result;
    private int phase = PREPARING, rate, enabled, seconds, warmup, run;
    private boolean resumed, firstFrame, alignedFrame, finished;
    private long startWall, startCpu, startNano, startRendered, startDropped, startRecordings, startTranslations;
    private long frames, lateFrames, deadlines, metricsLost, refreshMin = Long.MAX_VALUE, refreshMax;
    private long lastVsync, periodNs, gaps, largestGap, startTicks;
    private final Window.OnFrameMetricsAvailableListener frameObserver = (window, metrics, dropped) -> {
        if (phase != SAMPLING || finished) return;
        long intended = metrics.getMetric(FrameMetrics.INTENDED_VSYNC_TIMESTAMP);
        long duration = metrics.getMetric(FrameMetrics.TOTAL_DURATION);
        if (intended < startNano || duration < 0) return;
        if (lastVsync > 0 && intended > lastVsync && periodNs > 0) {
            long gap = intended - lastVsync;
            if (gap > periodNs * 3 / 2) gaps++;
            largestGap = Math.max(largestGap, gap);
        }
        lastVsync = intended;
        frames++;
        uiTimes.add(duration);
        gpuTimes.add(metrics.getMetric(FrameMetrics.GPU_DURATION));
        long deadline = metrics.getMetric(FrameMetrics.DEADLINE);
        if (deadline > 0) {
            deadlines++;
            if (duration > deadline) lateFrames++;
        }
        metricsLost += Math.max(0, dropped);
    };
    private final Runnable sample = new Runnable() {
        @Override public void run() {
            if (phase != SAMPLING || finished) return;
            if (!conditions()) { finishRun(2); return; }
            if (!player.isPlaying()) { finishRun(3); return; }
            refresh();
            long elapsed = SystemClock.elapsedRealtime() - startWall;
            if (elapsed >= seconds * 1000L) finishRun(0);
            else {
                emit(0, false);
                main.postDelayed(this, Math.min(1000, seconds * 1000L - elapsed));
            }
        }
    };

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        androidx.media3.common.util.Log.setLogLevel(androidx.media3.common.util.Log.LOG_LEVEL_OFF);
        try {
            System.loadLibrary("lab_overlay");
            powerProbe.start(this);
            rate = option("rate", 1, 1, 2);
            enabled = option("overlay", 1, 0, 1);
            seconds = option("seconds", 30, 20, 120);
            warmup = option("warmup", 10, 5, 20);
            run = option("run", 0, 0, 1_000_000);
            result = new TextView(this);
            result.setTextColor(Color.WHITE);
            result.setTextSize(16);
            result.setBackgroundColor(Color.BLACK);
            result.setPadding(20, 20, 20, 20);
            result.setVisibility(View.GONE);
            overlay = new VideoOverlay(this);
            SurfaceView surface = new SurfaceView(this);
            FrameLayout stage = new FrameLayout(this) {
                @Override protected void onLayout(boolean changed, int l, int t, int r, int b) {
                    int w = getWidth(), h = Math.min(getHeight(), Math.round(w * 9 / 16f));
                    if (h == getHeight()) w = Math.min(w, Math.round(h * 16 / 9f));
                    int x = (getWidth() - w) / 2, y = (getHeight() - h) / 2;
                    surface.layout(x, y, x + w, y + h);
                    overlay.layout(x, y, x + w, y + h);
                    result.layout(0, 0, getWidth(), getHeight());
                }
            };
            stage.setBackgroundColor(Color.BLACK);
            awake = stage;
            stage.setKeepScreenOn(true);
            stage.addView(surface, new FrameLayout.LayoutParams(-1, -1));
            stage.addView(overlay, new FrameLayout.LayoutParams(-1, -1));
            stage.addView(result, new FrameLayout.LayoutParams(-1, -1));
            setContentView(stage);
            if (state != null) { finishRun(2); return; }
            getWindow().addOnFrameMetricsAvailableListener(frameObserver, main);
            player = new ExoPlayer.Builder(this)
                    .setUsePlatformDiagnostics(false).build();
            player.setVolume(0);
            player.setAudioAttributes(androidx.media3.common.AudioAttributes.DEFAULT, false);
            player.setVideoSurfaceView(surface);
            player.setRepeatMode(Player.REPEAT_MODE_ONE);
            player.setPlaybackSpeed(rate);
            player.addAnalyticsListener(counts);
            player.addListener(new Player.Listener() {
                @Override public void onRenderedFirstFrame() {
                    if (phase == PREPARING) firstFrame = true;
                    if (phase == ALIGNING) alignedFrame = true;
                    advance();
                }
                @Override public void onIsPlayingChanged(boolean playing) {
                    if (finished) return;
                    if (!playing && (phase == WARMING || phase == SAMPLING)) { finishRun(3); return; }
                    advance();
                }
                @Override public void onPlayerError(PlaybackException error) { finishRun(4); }
            });
            overlay.attach(player);
            overlay.setSessionId(1);
            overlay.setTimeline(timeline());
            // Off means both comment and subtitle work disabled; on has identical fixed synthetic input.
            overlay.setEnabled(enabled == 1, enabled == 1);
            player.setMediaItem(MediaItem.fromUri("asset:///fixture.mp4"));
            player.prepare();
            main.postDelayed(() -> { if (phase == PREPARING) finishRun(5); }, 15_000);
        } catch (Exception | LinkageError failure) {
            int line = 0;
            for (StackTraceElement frame : failure.getStackTrace()) {
                if (frame.getClassName().equals(BenchActivity.class.getName())) {
                    line = frame.getLineNumber();
                    break;
                }
            }
            int category = failure instanceof SecurityException ? 1 : failure instanceof IllegalArgumentException ? 2
                    : failure instanceof IllegalStateException ? 3 : failure instanceof NullPointerException ? 4 : 0;
            log("run=" + run + " init_category=" + category + " init_line=" + line);
            finishRun(1);
        }
    }

    private int option(String name, int fallback, int minimum, int maximum) {
        Bundle values = getIntent().getExtras();
        if (values == null || !values.containsKey(name)) return fallback;
        Object value = values.get(name);
        if (!(value instanceof Integer number) || number < minimum || number > maximum) throw new IllegalArgumentException();
        return number;
    }

    private static String timeline() throws Exception {
        JSONArray comments = new JSONArray(), subtitles = new JSONArray();
        String[] lines = {"中文弹幕：沿着时钟匀速移动", "合成画面与固定时间轴", "字幕区域保持清楚可读", "相同输入进行离线对照"};
        int[] colors = {0xffffff, 0xffe082, 0x90caf9, 0xa5d6a7};
        // 3/s, no bursts; offsets and text never vary with variant or run.
        for (int i = 0; i < 58; i++) comments.put(new JSONObject().put("timeMs", 500 + i * 333)
                .put("text", lines[i % lines.length]).put("mode", "scroll").put("color", colors[i % colors.length]));
        for (int i = 0; i < 5; i++) subtitles.put(new JSONObject().put("startMs", i * 4000)
                .put("endMs", (i + 1) * 4000).put("text", "固定合成字幕：同画面、同输入、同速率\n本装置不读取网络或用户数据"));
        return new JSONObject().put("id", 1).put("danmaku", comments).put("subtitles", subtitles).toString();
    }

    private boolean conditions() {
        PowerManager power = getSystemService(PowerManager.class);
        return resumed && hasWindowFocus() && power != null && power.isInteractive();
    }

    private void advance() {
        if (finished || player == null || !conditions() || !player.isPlaying()) return;
        if (phase == PREPARING && firstFrame) {
            phase = WARMING;
            log("phase=1 variant=" + BuildConfig.RENDERER + " rate=" + rate + " overlay=" + enabled + " run=" + run + " warmup_s=" + warmup);
            main.postDelayed(this::align, warmup * 1000L);
        } else if (phase == ALIGNING && alignedFrame) {
            powerProbe.begin(this);
            if (Math.abs(player.getCurrentPosition() - START_POSITION_MS) > 500) { finishRun(6); return; }
            phase = SAMPLING;
            startRendered = counts.rendered();
            startDropped = counts.dropped();
            startRecordings = overlayCounter("textRecordings");
            startTranslations = overlayCounter("translations");
            startTicks = overlayCounter("clockUpdates");
            startNano = System.nanoTime();
            startCpu = Process.getElapsedCpuTime();
            startWall = SystemClock.elapsedRealtime();
            refresh();
            log("phase=3 variant=" + BuildConfig.RENDERER + " rate=" + rate + " overlay=" + enabled + " run=" + run
                    + " seconds=" + seconds + " start_position_ms=" + player.getCurrentPosition());
            main.postDelayed(sample, 1000);
        }
    }

    private void align() {
        if (finished || phase != WARMING) return;
        if (!conditions()) { finishRun(2); return; }
        phase = ALIGNING;
        alignedFrame = false;
        player.pause();
        player.seekTo(START_POSITION_MS);
        player.play();
        main.postDelayed(() -> { if (phase == ALIGNING && !finished) finishRun(5); }, 5000);
    }

    private void refresh() {
        if (getDisplay() == null) return;
        long value = Math.round(getDisplay().getRefreshRate() * 1000);
        if (value > 0) periodNs = 1_000_000_000_000L / value;
        refreshMin = Math.min(refreshMin, value);
        refreshMax = Math.max(refreshMax, value);
    }

    private long overlayCounter(String name) {
        if (overlay == null) return -1;
        try {
            Method accessor = VideoOverlay.class.getDeclaredMethod("metrics");
            accessor.setAccessible(true);
            Object metrics = accessor.invoke(overlay);
            Method counter = metrics.getClass().getDeclaredMethod(name);
            counter.setAccessible(true);
            return ((Number) counter.invoke(metrics)).longValue();
        } catch (ReflectiveOperationException | RuntimeException ignored) { return -1; }
    }

    private static long delta(long now, long before) { return now < 0 || before < 0 ? -1 : Math.max(0, now - before); }

    private static Object field(Object object, String name) throws ReflectiveOperationException {
        Field field = object.getClass().getDeclaredField(name);
        field.setAccessible(true);
        return field.get(object);
    }

    // This is a non-minified, isolated benchmark. Inspect both unmodified implementations
    // only after sampling. Include the admitted items, not the items fed to the planner.
    private String schedule() {
        if (enabled == 0) return " admitted=0 cues=0 schedule=0";
        try {
            Object plan = field(overlay, "plan");
            CRC32 checksum = new CRC32();
            int comments = 0, captions = 0;
            for (String group : new String[] {"comments", "cues"}) {
                for (Object entry : (Object[]) field(plan, group)) {
                    String text;
                    if ("comments".equals(group)) {
                        text = field(entry, "text") + "/" + field(entry, "color") + "/" + field(entry, "width")
                                + "/" + field(entry, "baseline") + "/" + field(entry, "left") + "/" + field(entry, "velocity");
                        comments++;
                    } else {
                        text = String.join("\n", (String[]) field(entry, "lines"));
                        captions++;
                    }
                    String row = field(entry, "start") + "/" + field(entry, "end") + "/" + text + "\n";
                    checksum.update(row.getBytes(StandardCharsets.UTF_8));
                }
            }
            return " admitted=" + comments + " cues=" + captions + " schedule=" + checksum.getValue();
        } catch (ReflectiveOperationException | RuntimeException ignored) {
            return " admitted=-1 cues=-1 schedule=-1";
        }
    }

    private String emit(int error, boolean done) {
        long elapsed = startWall == 0 ? 0 : Math.max(1, SystemClock.elapsedRealtime() - startWall);
        long cpu = startWall == 0 ? 0 : Math.max(0, Process.getElapsedCpuTime() - startCpu);
        long rendered = startWall == 0 ? 0 : Math.max(0, counts.rendered() - startRendered);
        long dropped = startWall == 0 ? 0 : Math.max(0, counts.dropped() - startDropped);
        String output = "phase=" + (done ? 4 : phase) + " variant=" + BuildConfig.RENDERER + " rate=" + rate + " overlay=" + enabled
                + " run=" + run + " valid=" + (error == 0 && elapsed > 0 ? 1 : 0) + " error=" + error
                + " width_px=" + (overlay == null ? 0 : overlay.getWidth()) + " height_px=" + (overlay == null ? 0 : overlay.getHeight())
                + " density_milli=" + Math.round(getResources().getDisplayMetrics().density * 1000)
                + " font_scale_milli=" + Math.round(getResources().getConfiguration().fontScale * 1000)
                + " elapsed_ms=" + elapsed + " cpu_ms=" + cpu + " cpu_milli_percent=" + (elapsed == 0 ? 0 : Math.round(cpu * 100000d / elapsed))
                + " rendered_frames=" + rendered + " decoder_dropped=" + dropped
                + " decoder_fps_milli=" + (elapsed == 0 ? 0 : rendered * 1000000 / elapsed)
                + " position_ms=" + (player == null ? 0 : player.getCurrentPosition())
                + " ui_frames=" + frames + " ui_fps_milli=" + (elapsed == 0 ? 0 : frames * 1000000 / elapsed)
                + " ui_mean_us=" + uiTimes.meanUs() + " ui_p95_upper_us=" + uiTimes.upperUs()
                + " gpu_samples=" + gpuTimes.size() + " gpu_mean_us=" + gpuTimes.meanUs()
                + " gpu_p95_upper_us=" + gpuTimes.upperUs() + " ui_deadlines=" + deadlines
                + " ui_deadline_miss=" + lateFrames
                + " ui_gaps=" + gaps + " ui_longest_gap_us=" + largestGap / 1000
                + " overlay_ticks=" + (done ? delta(overlayCounter("clockUpdates"), startTicks) : -1)
                + " ui_metrics_lost=" + metricsLost + " display_hz_milli_min=" + (refreshMin == Long.MAX_VALUE ? -1 : refreshMin)
                + " display_hz_milli_max=" + refreshMax
                + " text_recordings=" + (done ? delta(overlayCounter("textRecordings"), startRecordings) : -1)
                + " translations=" + (done ? delta(overlayCounter("translations"), startTranslations) : -1)
                + (done ? schedule() + " load_dropped=" + overlayCounter("loadDropped") + powerProbe.report(this) : "");
        log(output);
        return output;
    }

    private void finishRun(int error) {
        if (finished) return;
        finished = true;
        String output = emit(error, true);
        phase = DONE;
        main.removeCallbacksAndMessages(null);
        if (awake != null) awake.setKeepScreenOn(false);
        getWindow().removeOnFrameMetricsAvailableListener(frameObserver);
        if (overlay != null) overlay.release();
        if (player != null) { player.release(); player = null; }
        if (result != null) { result.setText(output.replace(' ', '\n')); result.setVisibility(View.VISIBLE); }
        log("phase=4 variant=" + BuildConfig.RENDERER + " run=" + run + " released=1 keep_screen_on=0 error=" + error);
    }

    private static void log(String numbers) { android.util.Log.i("OverlayBench", numbers); }
    @Override protected void onResume() { super.onResume(); resumed = true; if (!finished && player != null) player.play(); advance(); }
    @Override public void onWindowFocusChanged(boolean focus) {
        super.onWindowFocusChanged(focus);
        if (!focus && (phase == WARMING || phase == ALIGNING || phase == SAMPLING)) finishRun(2);
        else if (focus) advance();
    }
    @Override protected void onPause() { resumed = false; if (!finished) finishRun(2); super.onPause(); }
    @Override protected void onDestroy() { if (!finished) finishRun(2); super.onDestroy(); }

    private static final class VideoCounts implements AnalyticsListener {
        private DecoderCounters current;
        private long rendered, dropped;
        @Override public void onVideoEnabled(EventTime time, DecoderCounters counters) {
            if (current == counters) return;
            finish(); current = counters;
        }
        @Override public void onVideoDisabled(EventTime time, DecoderCounters counters) { if (current == counters) finish(); }
        long rendered() { if (current != null) current.ensureUpdated(); return rendered + (current == null ? 0 : current.renderedOutputBufferCount); }
        long dropped() { if (current != null) current.ensureUpdated(); return dropped + (current == null ? 0 : current.droppedBufferCount); }
        void finish() {
            if (current == null) return;
            current.ensureUpdated();
            rendered += current.renderedOutputBufferCount;
            dropped += current.droppedBufferCount;
            current = null;
        }
    }
}
