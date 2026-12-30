package io.github.giligili;

import android.app.Activity;
import android.app.Instrumentation;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Looper;
import android.os.SystemClock;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import androidx.media3.common.FlagSet;
import androidx.media3.common.PlaybackParameters;
import androidx.media3.common.Player;
import androidx.media3.common.util.UnstableApi;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.concurrent.Callable;
import java.util.concurrent.FutureTask;
import java.util.function.BooleanSupplier;
import org.json.JSONArray;
import org.json.JSONObject;

/** Runs against an integration-supplied foreground Activity; no media, network, or system settings. */
@UnstableApi
public final class OverlayTest {
    private OverlayTest() {}

    private static void motion() {
        VideoOverlay.Motion clock = new VideoOverlay.Motion();
        long first = 8_000_000_000L;
        double before = clock.project(first, 1000, 1f);
        for (int i = 1; i <= 120; i++) {
            long nanos = 1_000_000_000L * i / 120;
            long media = 1000 + nanos / 10_000_000 * 10;
            double position = clock.project(first + nanos, media, 1f);
            require(position > before && position - before < 10, "quantized clock follows each vsync");
            require(Math.abs(position - media) < 13, "quantized clock remains near player position");
            before = position;
        }
        clock.reset();
        require(clock.project(first, 42_000, 2f) == 42_000, "seek reanchors the clock");
        require(clock.project(first + 30_000_000, 42_000, 2f) == 42_060, "double speed");
        require(clock.project(first + 25_000_000, 42_000, 2f) == 42_060, "late frame between samples must not rewind motion");
        double afterAdvance = clock.project(first + 60_000_000, 42_120, 2f);
        double outOfOrder = clock.project(first + 55_000_000, 42_100, 2f);
        require(outOfOrder >= afterAdvance && outOfOrder != 42_100,
                "earlier vsync timestamp must not reset or rewind the smooth clock");
        double stalled = clock.project(first + 1_000_000_000, 42_120, 2f);
        require(Math.abs(stalled - 42_560) <= Math.ulp(42_560.0), "stalled clock stops");
        require(clock.project(first + 1_500_000_000, 43_000, 1f) == stalled, "resume catches up continuously");
        require(clock.project(first + 1_600_000_000, 46_000, 1f) == 46_000, "large forward jump reanchors");

        VideoOverlay.LiveClock live = new VideoOverlay.LiveClock();
        require(live.sample(first, true) == 0.0, "live clock starts at zero");
        require(Math.abs(live.sample(first + 100_000_000L, true) - 100.0) < 0.01, "live clock advances while playing");
        require(Math.abs(live.sample(first + 95_000_000L, true) - 100.0) < 0.01, "late live frame keeps its position");
        require(Math.abs(live.sample(first + 110_000_000L, true) - 110.0) < 0.01, "late live frame must not count time twice");
        require(Math.abs(live.sample(first + 150_000_000L, false) - 150.0) < 0.01, "live clock stops on pause");
        require(Math.abs(live.sample(first + 500_000_000L, false) - 150.0) < 0.01, "live clock stays frozen while paused");
        require(Math.abs(live.sample(first + 600_000_000L, true) - 150.0) < 0.01, "live clock resumes without jumping");
        require(Math.abs(live.sample(first + 700_000_000L, true) - 250.0) < 0.01, "live clock advances after resume");
    }

    public static void run(Instrumentation runner, Activity host) throws Exception {
        motion();
        Clock clock = new Clock();
        VideoOverlay overlay = main(runner, () -> {
            VideoOverlay view = new VideoOverlay(host);
            host.addContentView(view, new FrameLayout.LayoutParams(300, 800));
            view.attach(clock.player);
            view.setSessionId(7);
            return view;
        });
        try {
            String text = "中文滚动弹幕合成可读文字".repeat(15);
            main(runner, () -> { overlay.setTimeline(timeline(7, text, "scroll", false)); return null; });
            waitFor(runner, () -> overlay.metrics().planReady() && overlay.metrics().activeComments() == 1, "initial paused overlay");
            main(runner, () -> {
                require(!overlay.metrics().frameScheduled() && !overlay.metrics().boundaryScheduled(), "paused must not poll");
                clock.play(true);
                View comment = overlay.getChildAt(0);
                float start = comment.getTranslationX();
                clock.position -= 30;
                clock.notifyEvent(Player.EVENT_PLAYBACK_STATE_CHANGED);
                require(comment.getTranslationX() <= start, "a small player correction must not reverse scrolling");
                clock.seek(970);
                require(comment.getTranslationX() > start, "an explicit short seek must reposition scrolling");
                return null;
            });
            float beforeRefresh = main(runner, () -> {
                clock.seek(1000);
                clock.hold = true;
                clock.position = 950;
                float x = overlay.getChildAt(0).getTranslationX();
                overlay.setTimeline(timeline(7, text, "scroll", false));
                return x;
            });
            waitFor(runner, () -> overlay.metrics().planReady() && overlay.metrics().activeComments() == 1,
                    "replacement while playing");
            main(runner, () -> {
                require(overlay.getChildAt(0).getTranslationX() <= beforeRefresh,
                        "a new timeline for the same session must preserve motion through clock corrections");
                clock.hold = false;
                clock.seek(1000);
                return null;
            });
            waitFor(runner, () -> overlay.metrics().translations() > 5 && overlay.metrics().textRecordings() > 0, "clock-driven translations");
            SystemClock.sleep(100);
            long recorded = main(runner, () -> overlay.metrics().textRecordings());
            long moved = main(runner, () -> overlay.metrics().translations());
            SystemClock.sleep(150);
            main(runner, () -> {
                require(overlay.metrics().translations() > moved, "playing must advance translation");
                require(overlay.metrics().textRecordings() == recorded, "translation must reuse recorded text");
                overlay.setCaptionLayout("bottom", 0.35f, 0.35f, Float.NaN, false);
                require(overlay.metrics().frameScheduled(), "controls overlay must not pause scrolling danmaku");
                for (int i = 0; i < overlay.getChildCount(); i++) {
                    View child = overlay.getChildAt(i);
                    if (child.getVisibility() == View.VISIBLE) {
                        require(child.getAlpha() > 0, "danmaku behind controls stays visible");
                    }
                }
                return null;
            });
            long behindControls = main(runner, () -> overlay.metrics().translations());
            SystemClock.sleep(150);
            main(runner, () -> {
                require(overlay.metrics().translations() > behindControls, "danmaku keeps moving behind controls");
                overlay.setCaptionLayout("bottom", 0, 0, Float.NaN, false);
                require(overlay.metrics().frameScheduled(), "hiding controls preserves smooth animation");
                clock.play(false);
                require(!overlay.metrics().frameScheduled() && !overlay.metrics().boundaryScheduled(), "pause cancels callbacks");
                clock.position -= 30;
                clock.notifyEvent(Player.EVENT_PLAYBACK_STATE_CHANGED);
                return null;
            });
            long frozen = main(runner, () -> overlay.metrics().clockUpdates());
            SystemClock.sleep(100);
            require(main(runner, () -> overlay.metrics().clockUpdates()) == frozen, "paused clock must stay idle");
            main(runner, () -> {
                require(overlay.metrics().textRecordings() == recorded, "clock correction must reuse the active glyph");
                clock.seek(20_000);
                require(overlay.metrics().activeComments() == 0 && overlay.metrics().estimatedLayerBytes() == 0, "seek beyond comment retires layer");
                clock.seek(1000);
                require(overlay.metrics().activeComments() == 1, "backward seek restores comment");
                return null;
            });
            int narrow = main(runner, () -> widestVisible(overlay));
            main(runner, () -> {
                long draws = overlay.metrics().textRecordings();
                overlay.setTimeline(timeline(7, text, "scroll", false));
                require(!overlay.metrics().planReady() && overlay.metrics().activeComments() == 1
                        && overlay.metrics().textRecordings() == draws,
                        "refresh keeps the old glyph until the new plan arrives");
                return null;
            });
            waitFor(runner, () -> overlay.metrics().planReady() && overlay.metrics().activeComments() == 1,
                    "replacement window committed");
            main(runner, () -> {
                ViewGroup.LayoutParams params = overlay.getLayoutParams();
                params.width = 900;
                overlay.setLayoutParams(params);
                return null;
            });
            waitFor(runner, () -> overlay.getWidth() == 900 && overlay.metrics().planReady()
                    && widestVisible(overlay) > narrow * 1.5f, "resize restores original untruncated text");
            main(runner, () -> {
                overlay.layoutPicture(300, 0, 300, 800, 900, 800, PictureTransform.IDENTITY);
                require(overlay.getLeft() == 0 && overlay.getRight() == 900, "danmaku spans both side bars");
                overlay.setTimeline(timeline(7, "字", "scroll", false));
                return null;
            });
            waitFor(runner, () -> overlay.metrics().planReady() && overlay.metrics().activeComments() == 1,
                    "scrolling over a portrait video");
            main(runner, () -> {
                clock.seek(1000);
                require(overlay.getChildAt(0).getTranslationX() > 600, "comment enters over the right bar");
                clock.seek(6000);
                View glyph = overlay.getChildAt(0);
                require(glyph.getTranslationX() + glyph.getWidth() < 300, "comment exits over the left bar");
                overlay.layoutPicture(0, 0, 900, 800, 900, 800, PictureTransform.IDENTITY);
                clock.seek(1000);
                overlay.setSessionId(8);
                require(overlay.metrics().activeComments() == 0, "session mismatch hides old text");
                overlay.setTimeline(timeline(9, text, "scroll", false));
                overlay.setTimeline(timeline(8, text, "scroll", false));
                return null;
            });
            waitFor(runner, () -> overlay.metrics().activeComments() == 1, "latest timeline wins");
            main(runner, () -> {
                ViewGroup.LayoutParams params = overlay.getLayoutParams();
                params.width = 3000;
                overlay.setLayoutParams(params);
                JSONArray entries = new JSONArray();
                for (int i = 0; i < 80; i++) entries.put(new JSONObject().put("timeMs", i * 100).put("text", "."));
                overlay.setTimeline(new JSONObject().put("id", 8).put("danmaku", entries).toString());
                clock.seek(6500);
                return null;
            });
            waitFor(runner, () -> overlay.metrics().rejected() > 0, "dense window exercises admission bound");
            main(runner, () -> {
                require(overlay.metrics().activeComments() <= 32 && overlay.metrics().retainedViews() <= 33
                        && overlay.metrics().estimatedLayerBytes() <= 4 * 1024 * 1024, "dense window stays bounded");
                ViewGroup.LayoutParams params = overlay.getLayoutParams();
                params.width = 900;
                overlay.setLayoutParams(params);
                return null;
            });
            int previousWidth = 0;
            for (int scale : new int[]{30, 60, 180, 230}) {
                main(runner, () -> {
                    clock.seek(1000);
                    JSONObject data = new JSONObject(timeline(8, "字", "scroll", false));
                    data.put("style", new JSONObject().put("scale", scale).put("area", 100));
                    overlay.setTimeline(data.toString());
                    return null;
                });
                waitFor(runner, () -> overlay.metrics().planReady() && overlay.metrics().activeComments() == 1,
                        "scaled comment");
                int width = main(runner, () -> widestVisible(overlay));
                require(width > previousWidth, "font size must follow the slider beyond the preset range");
                previousWidth = width;
            }
            main(runner, () -> {
                overlay.setActive(false);
                require(overlay.metrics().activeComments() == 0 && overlay.metrics().estimatedLayerBytes() == 0
                        && !overlay.metrics().frameScheduled() && !overlay.metrics().boundaryScheduled(), "background releases layers and callbacks");
                overlay.setActive(true);
                clock.seek(1000);
                overlay.setTimeline(timeline(8, "底部固定弹幕", "bottom", true));
                return null;
            });
            waitFor(runner, () -> overlay.metrics().planReady() && countVisible(overlay) == 2
                    && !overlay.isLayoutRequested(), "caption and fixed comment");
            main(runner, () -> {
                View first = null, second = null;
                for (int i = 0; i < overlay.getChildCount(); i++) {
                    View child = overlay.getChildAt(i);
                    if (child.getVisibility() != View.VISIBLE) continue;
                    if (first == null) first = child; else second = child;
                }
                View upper = first.getTranslationY() < second.getTranslationY() ? first : second;
                View lower = upper == first ? second : first;
                require(upper.getTranslationY() + upper.getHeight() <= lower.getTranslationY(), "caption band must not overlap bottom comment");
                long ticks = overlay.metrics().clockUpdates();
                float original = lower.getTranslationY();
                float height = ((ViewGroup) overlay.getParent()).getHeight();
                float bars = height - overlay.getBottom();
                var events = new ArrayList<java.util.Map<String, Object>>();
                overlay.onCaptionBounds(events::add);
                overlay.setCaptionLayout("bottom", 0, 0, 0.5f, true);
                require(Math.abs(lower.getTranslationY() + lower.getHeight() / 2f - overlay.getHeight() / 2f) < 1,
                        "custom position follows the picture, not the letterbox");
                require(events.size() == 1 && events.get(0).get("rect") instanceof java.util.List<?> rect
                        && rect.size() == 4 && Math.abs((float) rect.get(1) * height - overlay.getTop()
                        - lower.getTranslationY()) < 1, "caption hit area follows the paused glyph");
                overlay.setCaptionLayout("bottom", 0, 0, 0.5f, true);
                require(events.size() == 1, "unchanged caption bounds stay idle");
                overlay.setCaptionLayout("bottom", 0, (bars + 140) / height, Float.NaN, false);
                require(events.size() == 2 && !events.get(1).containsKey("rect"), "disabling drag clears caption bounds");
                require(lower.getTranslationY() + lower.getHeight() * lower.getScaleY() <= overlay.getHeight() - 139,
                        "paused caption clears measured controls in the picture, excluding letterbox");
                overlay.setCaptionLayout("raised", 0, 0, Float.NaN, false);
                require(lower.getTranslationY() < original, "raised caption clears embedded text area");
                overlay.setCaptionLayout("top", (overlay.getTop() + 85) / height, 0, Float.NaN, false);
                require(Math.abs(lower.getTranslationY() - 85) < 1, "top caption stays below toolbar");
                overlay.setCaptionLayout("bottom", 0, 0, Float.NaN, false);
                require(Math.abs(original - lower.getTranslationY()) < 1 && upper.getAlpha() == 1,
                        "removing controls restores both layers");
                require(overlay.metrics().clockUpdates() == ticks && overlay.metrics().planReady(),
                        "placement changes need neither a clock tick nor a new timeline");
                overlay.setCaptionLayout("top", 0, 0, Float.NaN, false);
                overlay.layoutPicture(0, 200, 900, 400, 900, 800, PictureTransform.IDENTITY);
                require(overlay.getTop() == 0 && overlay.getBottom() == 800, "danmaku spans top and bottom bars");
                JSONObject style = new JSONObject().put("opacity", 0).put("outline", 0).put("weight", 700)
                        .put("sideMargin", 8).put("bottomMargin", 10);
                JSONObject cue = new JSONObject().put("startMs", 0).put("endMs", 4000).put("text", "字幕");
                overlay.setTimeline(new JSONObject().put("id", 8).put("captionStyle", style)
                        .put("captionScale", 120).put("subtitles", new JSONArray().put(cue)).toString());
                return null;
            });
            waitFor(runner, () -> overlay.metrics().planReady() && countVisible(overlay) == 1
                    && !overlay.isLayoutRequested(), "styled captions without comments");
            main(runner, () -> {
                for (int i = 0; i < overlay.getChildCount(); i++) {
                    View caption = overlay.getChildAt(i);
                    if (caption.getVisibility() != View.VISIBLE) continue;
                    require(Math.abs(caption.getTranslationY() - (200 + 0.15f * 400)) < 1,
                            "caption margin must be relative to the picture");
                    Bitmap pixels = Bitmap.createBitmap(caption.getWidth(), caption.getHeight(), Bitmap.Config.ARGB_8888);
                    caption.draw(new Canvas(pixels));
                    require(pixels.getPixel(2, caption.getHeight() / 2) == 0, "transparent caption background");
                    pixels.recycle();
                }
                JSONArray advanced = new JSONArray();
                for (int i = 0; i < 65; i++) {
                    JSONObject motion = new JSONObject().put("durationMs", 500).put("layerOrder", i)
                            .put("trajectory", new JSONObject().put("kind", "line"));
                    advanced.put(new JSONObject().put("mode", "advanced").put("timeMs", i == 0 ? 1500 : 1000)
                            .put("text", "高级").put("advanced", motion));
                }
                overlay.setTimeline(new JSONObject().put("id", 8).put("danmaku", advanced).toString());
                return null;
            });
            waitFor(runner, () -> overlay.metrics().planReady() && overlay.metrics().activeComments() == 64,
                    "full advanced layer budget");
            main(runner, () -> {
                clock.position = 1500;
                clock.notifyEvent(Player.EVENT_PLAYBACK_STATE_CHANGED);
                require(overlay.metrics().activeComments() == 1, "expired upper layers must free a slot for a lower layer immediately");
                JSONObject motion = new JSONObject().put("durationMs", 4000).put("delayMs", 500).put("travelMs", 700)
                        .put("trajectory", new JSONObject().put("kind", "line").put("fromX", 10).put("toX", 180));
                JSONObject item = new JSONObject().put("mode", "advanced").put("timeMs", 1500)
                        .put("text", "延迟移动").put("advanced", motion);
                overlay.setTimeline(new JSONObject().put("id", 8).put("danmaku", new JSONArray().put(item)).toString());
                return null;
            });
            waitFor(runner, () -> overlay.metrics().planReady() && overlay.metrics().activeComments() == 1,
                    "advanced comment during delay");
            main(runner, () -> {
                clock.play(true);
                require(overlay.metrics().boundaryScheduled() && !overlay.metrics().frameScheduled(), "delay sleeps until movement");
                return null;
            });
            waitFor(runner, () -> overlay.metrics().frameScheduled(), "delayed movement starts at its boundary");
            long beforeTravel = main(runner, () -> overlay.metrics().translations());
            waitFor(runner, () -> overlay.metrics().boundaryScheduled() && overlay.metrics().translations() > beforeTravel,
                    "advanced movement stops scheduling frames when travel finishes");
            main(runner, () -> {
                clock.play(false);
                overlay.setSessionId(11);
                clock.play(true);
                overlay.setTimeline(liveTimeline(11, new long[] {1}, new String[] {"第一条直播弹幕"}));
                return null;
            });
            waitFor(runner, () -> overlay.metrics().activeComments() == 1 && overlay.metrics().frameScheduled(),
                    "live danmaku renders and animates");
            long liveRecordings = main(runner, () -> overlay.metrics().textRecordings());
            main(runner, () -> {
                overlay.setTimeline(liveTimeline(11, new long[] {1, 2}, new String[] {"第一条直播弹幕", "第二条直播弹幕"}));
                return null;
            });
            waitFor(runner, () -> overlay.metrics().activeComments() == 2, "incremental live batch appends without clearing first");
            main(runner, () -> {
                require(overlay.metrics().textRecordings() >= liveRecordings, "incremental live batch preserves active glyphs");
                overlay.setCaptionLayout("bottom", 0.35f, 0.35f, Float.NaN, false);
                require(overlay.metrics().frameScheduled(), "controls overlay must not pause live danmaku");
                for (int i = 0; i < overlay.getChildCount(); i++) {
                    View child = overlay.getChildAt(i);
                    if (child.getVisibility() == View.VISIBLE) {
                        require(child.getAlpha() > 0, "live danmaku behind controls stays visible");
                    }
                }
                overlay.setCaptionLayout("bottom", 0, 0, Float.NaN, false);
                clock.play(false);
                require(!overlay.metrics().frameScheduled() && !overlay.metrics().boundaryScheduled(), "paused live cancels callbacks");
                overlay.attach(null);
                require(!overlay.metrics().frameScheduled() && overlay.metrics().activeComments() == 0, "player detach freezes work");
                overlay.release();
                require(overlay.metrics().retainedViews() == 0 && overlay.metrics().estimatedLayerBytes() == 0, "release drops resources");
                require(clock.listeners.isEmpty(), "release removes player listener");
                return null;
            });
        } finally {
            main(runner, () -> {
                overlay.release();
                if (overlay.getParent() instanceof ViewGroup parent) parent.removeView(overlay);
                return null;
            });
        }
    }

    private static String liveTimeline(long id, long[] seqs, String[] texts) throws Exception {
        JSONArray list = new JSONArray();
        for (int i = 0; i < seqs.length; i++) {
            list.put(new JSONObject().put("seq", seqs[i]).put("text", texts[i]).put("mode", "scroll").put("color", 0xffffff).put("own", false));
        }
        return new JSONObject().put("id", id).put("live", true).put("danmaku", list).toString();
    }

    private static String timeline(long id, String text, String mode, boolean caption) throws Exception {
        JSONObject root = new JSONObject().put("id", id);
        root.put("danmaku", new JSONArray().put(new JSONObject().put("timeMs", 0).put("text", text).put("mode", mode).put("color", 0x202020)));
        JSONArray subtitles = new JSONArray();
        if (caption) subtitles.put(new JSONObject().put("startMs", 0).put("endMs", 4000).put("text", "第一行中文\n第二行字幕\n第三行字幕"));
        return root.put("subtitles", subtitles).toString();
    }

    private static int widestVisible(VideoOverlay view) {
        int width = 0;
        for (int i = 0; i < view.getChildCount(); i++) if (view.getChildAt(i).getVisibility() == View.VISIBLE) width = Math.max(width, view.getChildAt(i).getWidth());
        return width;
    }
    private static int countVisible(VideoOverlay view) {
        int count = 0;
        for (int i = 0; i < view.getChildCount(); i++) if (view.getChildAt(i).getVisibility() == View.VISIBLE) count++;
        return count;
    }
    private static void require(boolean condition, String code) { if (!condition) throw new AssertionError(code); }
    private static <T> T main(Instrumentation runner, Callable<T> action) throws Exception {
        FutureTask<T> task = new FutureTask<>(action);
        runner.runOnMainSync(task);
        return task.get();
    }
    private static void waitFor(Instrumentation runner, BooleanSupplier condition, String code) throws Exception {
        long deadline = SystemClock.uptimeMillis() + 5000;
        while (SystemClock.uptimeMillis() < deadline) {
            if (main(runner, condition::getAsBoolean)) return;
            SystemClock.sleep(20);
        }
        throw new AssertionError(code);
    }

    private static final class Clock {
        final ArrayList<Player.Listener> listeners = new ArrayList<>();
        long position = 1000, anchor = SystemClock.uptimeMillis();
        boolean playing, hold;
        final Player player = (Player) Proxy.newProxyInstance(Player.class.getClassLoader(), new Class<?>[] { Player.class }, (proxy, method, args) -> {
            return switch (method.getName()) {
                case "addListener" -> { listeners.add((Player.Listener) args[0]); yield null; }
                case "removeListener" -> { listeners.remove(args[0]); yield null; }
                case "getCurrentPosition" -> now();
                case "isPlaying" -> playing;
                case "getPlaybackParameters" -> PlaybackParameters.DEFAULT;
                case "getApplicationLooper" -> Looper.getMainLooper();
                case "hashCode" -> System.identityHashCode(proxy);
                case "equals" -> proxy == args[0];
                default -> throw new UnsupportedOperationException("synthetic player method");
            };
        });
        long now() { return position + (playing && !hold ? SystemClock.uptimeMillis() - anchor : 0); }
        void play(boolean value) {
            position = now(); anchor = SystemClock.uptimeMillis(); playing = value;
            notifyEvent(Player.EVENT_IS_PLAYING_CHANGED);
        }
        void seek(long value) {
            position = value; anchor = SystemClock.uptimeMillis();
            notifyEvent(Player.EVENT_POSITION_DISCONTINUITY);
        }
        void notifyEvent(int event) {
            Player.Events events = new Player.Events(new FlagSet.Builder().add(event).build());
            for (Player.Listener listener : new ArrayList<>(listeners)) listener.onEvents(player, events);
        }
    }
}
