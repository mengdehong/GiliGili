package io.github.giligili;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.SparseArray;
import android.view.Choreographer;
import android.view.View;
import android.view.ViewGroup;
import androidx.media3.common.Player;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import org.json.JSONArray;
import org.json.JSONObject;

/** Media-clock overlay. Public entry points, like Player, belong to the main thread. */
public final class VideoOverlay extends ViewGroup {
    private static final int MAX_ACTIVE = 32, MAX_ACTIVE_ADVANCED = 64, MAX_JSON_CHARS = 1_048_576;
    private static final int LIVE_HEADER = 9, LIVE_ACTIVE_STRIDE = 6, MAX_LIVE_BATCH = 64, MAX_LIVE_JSON_CHARS = 65_536;
    private static final long LIVE_STAGGER_WINDOW_MS = 240;
    private static final int ADVANCED_HEADER = 6, ADVANCED_STRIDE = 26, MAX_ADVANCED = 256, MAX_PATH_POINTS = 4096;
    private static final long LAYER_BUDGET = 4 * 1024 * 1024;
    private static final long CLOCK_CORRECTION_MS = 100;
    private static native boolean layoutBatch(double[] values);
    private static native int nextMotion(double elapsedMs, long positionMs, float speed, boolean active, double[] state);
    private final Motion motion = new Motion();
    private final LiveClock liveClock = new LiveClock();

    static final class LiveClock {
        private double positionMs;
        private long anchorNs;
        private boolean running;

        void reset() {
            positionMs = 0;
            anchorNs = 0;
            running = false;
        }

        void pause(long ns) {
            sample(ns, false);
        }

        double sample(long ns, boolean playing) {
            if (running) {
                ns = Math.max(ns, anchorNs);
                positionMs += (ns - anchorNs) / 1_000_000.0;
            }
            if (playing) {
                anchorNs = ns;
                running = true;
            } else {
                running = false;
            }
            return positionMs;
        }
    }

    /** Sample the player at most every 50 ms for moving text. Frame timestamps
     * stay in Java. The shared clock sets the correction and expiry limits. */
    static final class Motion {
        // [anchorMs, velocity, limitMs, progressMs, rate, speedUpAtMs]
        private final double[] state = new double[6];
        private long sampledNs, lastFrameNs;
        private boolean anchored;

        void reset() { anchored = false; }

        double project(long ns, long position, float speed) {
            lastFrameNs = anchored ? Math.max(ns, lastFrameNs) : ns;
            boolean active = anchored;
            double age = active ? (lastFrameNs - sampledNs) / 1_000_000.0 : 0;
            double at = active ? Math.min(state[2], state[0] + age * state[1]) : position;
            if (active && state[4] == speed && (age < 50 || position <= state[3])) return at;
            int status = nextMotion(age, position, speed, active, state);
            if (status < 0) {
                reset();
                return position;
            }
            if (status > 0) {
                anchored = true;
                sampledNs = lastFrameNs;
                return state[0];
            }
            return at;
        }
    }
    private final Handler main = new Handler(Looper.getMainLooper());
    private final AtomicInteger generation = new AtomicInteger();
    private final ThreadPoolExecutor worker = new ThreadPoolExecutor(1, 1, 0, TimeUnit.MILLISECONDS,
            new ArrayBlockingQueue<>(1), task -> {
                Thread thread = new Thread(() -> {
                    android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND);
                    task.run();
                }, "giligili-overlay");
                thread.setDaemon(true);
                return thread;
            }, new ThreadPoolExecutor.DiscardOldestPolicy());
    private final ArrayList<Active> visible = new ArrayList<>();
    private final SparseArray<Glyph> advancedVisible = new SparseArray<>();
    private boolean advancedAnimating;
    private long advancedBoundary;
    private final ArrayDeque<Glyph> pool = new ArrayDeque<>();
    private final Choreographer choreographer;
    private final Choreographer.FrameCallback frame = time -> { clockMode = ClockMode.Stopped.INSTANCE; tick(time); };
    private final Runnable boundary = () -> { clockMode = ClockMode.Stopped.INSTANCE; tick(); };
    private final Player.Listener listener = new Player.Listener() {
        @Override public void onEvents(Player source, Player.Events events) {
            if (source != player) return;
            if (events.contains(Player.EVENT_POSITION_DISCONTINUITY)
                    || events.contains(Player.EVENT_MEDIA_ITEM_TRANSITION)
                    || events.contains(Player.EVENT_TIMELINE_CHANGED)) rebuild = true;
            tick();
        }
    };

    private record Picture(int left, int top, int width, int height) {}
    record Crop(double x, double y, double width, double height, PictureTransform transform) {}

    sealed interface SubjectMaskState permits SubjectMaskState.None,
            SubjectMaskState.Computing, SubjectMaskState.Ready {
        enum Kind { NONE, COMPUTING, READY }
        Kind kind();

        final class None implements SubjectMaskState {
            static final None INSTANCE = new None();
            private None() {}
            @Override public Kind kind() { return Kind.NONE; }
        }
        record Computing(int ticket, long key, Crop crop) implements SubjectMaskState {
            @Override public Kind kind() { return Kind.COMPUTING; }
        }
        record Ready(long key, Crop crop, double[] edges) implements SubjectMaskState {
            @Override public Kind kind() { return Kind.READY; }
        }

        static double[] activeEdges(SubjectMaskState mask) {
            return switch (mask.kind()) {
                case READY -> ((Ready) mask).edges();
                case NONE, COMPUTING -> null;
            };
        }

        static boolean matches(SubjectMaskState mask, long key, Crop crop) {
            return switch (mask.kind()) {
                case NONE -> false;
                case COMPUTING -> {
                    Computing c = (Computing) mask;
                    yield c.key() == key && c.crop().equals(crop);
                }
                case READY -> {
                    Ready r = (Ready) mask;
                    yield r.key() == key && r.crop().equals(crop);
                }
            };
        }
    }

    sealed interface PlanState permits PlanState.None, PlanState.Building, PlanState.Ready {
        enum Kind { NONE, BUILDING, READY }
        Kind kind();
        Plan activePlan();

        final class None implements PlanState {
            static final None INSTANCE = new None();
            private None() {}
            @Override public Kind kind() { return Kind.NONE; }
            @Override public Plan activePlan() { return null; }
        }
        record Building(int ticket, Plan retained) implements PlanState {
            @Override public Kind kind() { return Kind.BUILDING; }
            @Override public Plan activePlan() { return retained; }
        }
        record Ready(Plan plan, SubjectMaskState mask) implements PlanState {
            @Override public Kind kind() { return Kind.READY; }
            @Override public Plan activePlan() { return plan; }
        }

        static PlanState cancel(PlanState state) {
            return switch (state.kind()) {
                case NONE, BUILDING -> None.INSTANCE;
                case READY -> {
                    Ready ready = (Ready) state;
                    yield switch (ready.mask().kind()) {
                        case NONE, READY -> ready;
                        case COMPUTING -> new Ready(ready.plan(), SubjectMaskState.None.INSTANCE);
                    };
                }
            };
        }

        static PlanState invalidateMask(PlanState state) {
            return switch (state.kind()) {
                case NONE, BUILDING -> state;
                case READY -> {
                    Ready ready = (Ready) state;
                    yield ready.mask().kind() == SubjectMaskState.Kind.NONE
                            ? ready : new Ready(ready.plan(), SubjectMaskState.None.INSTANCE);
                }
            };
        }

        static boolean isPlanReady(PlanState state) {
            return switch (state.kind()) {
                case NONE, BUILDING -> false;
                case READY -> switch (((Ready) state).mask().kind()) {
                    case NONE, READY -> true;
                    case COMPUTING -> false;
                };
            };
        }

        static double[] activeSubjects(PlanState state) {
            return switch (state.kind()) {
                case NONE, BUILDING -> null;
                case READY -> SubjectMaskState.activeEdges(((Ready) state).mask());
            };
        }

        static PlanState completeBuild(PlanState current, int ticket, Plan result,
                                       long builtKey, Crop builtCrop, double[] edges,
                                       long currentKey, Crop currentCrop) {
            if (!(current instanceof Building building) || building.ticket() != ticket) return current;
            if (result == null) return None.INSTANCE;
            SubjectMaskState mask;
            if (currentKey == 0) {
                mask = SubjectMaskState.None.INSTANCE;
            } else if (builtKey == currentKey && builtCrop.equals(currentCrop)) {
                mask = new SubjectMaskState.Ready(builtKey, builtCrop, edges);
            } else {
                mask = SubjectMaskState.None.INSTANCE;
            }
            return new Ready(result, mask);
        }

        static PlanState completeMask(PlanState current, int ticket, double[] edges,
                                      long currentKey, Crop currentCrop) {
            if (!(current instanceof Ready ready)
                    || !(ready.mask() instanceof SubjectMaskState.Computing computing)
                    || computing.ticket() != ticket) {
                return current;
            }
            if (currentKey != 0 && computing.key() == currentKey && computing.crop().equals(currentCrop)) {
                return new Ready(ready.plan(), new SubjectMaskState.Ready(currentKey, currentCrop, edges));
            }
            return new Ready(ready.plan(), SubjectMaskState.None.INSTANCE);
        }

        static boolean needsMaskRefresh(PlanState state, long currentKey, Crop currentCrop) {
            return switch (state.kind()) {
                case NONE, BUILDING -> false;
                case READY -> currentKey != 0
                        && !SubjectMaskState.matches(((Ready) state).mask(), currentKey, currentCrop);
            };
        }
    }

    sealed interface ClockMode permits ClockMode.Stopped, ClockMode.AnimatingFrame, ClockMode.WaitingBoundary {
        enum Kind { STOPPED, ANIMATING_FRAME, WAITING_BOUNDARY }
        Kind kind();

        final class Stopped implements ClockMode {
            static final Stopped INSTANCE = new Stopped();
            private Stopped() {}
            @Override public Kind kind() { return Kind.STOPPED; }
        }
        final class AnimatingFrame implements ClockMode {
            static final AnimatingFrame INSTANCE = new AnimatingFrame();
            private AnimatingFrame() {}
            @Override public Kind kind() { return Kind.ANIMATING_FRAME; }
        }
        final class WaitingBoundary implements ClockMode {
            static final WaitingBoundary INSTANCE = new WaitingBoundary();
            private WaitingBoundary() {}
            @Override public Kind kind() { return Kind.WAITING_BOUNDARY; }
        }
    }

    private Player player;
    private PlanState planState = PlanState.None.INSTANCE;
    private ClockMode clockMode = ClockMode.Stopped.INSTANCE;
    private Picture picture;
    private Crop crop = new Crop(0, 0, 1, 1, PictureTransform.IDENTITY);
    private long subjectKey;
    private String json;
    private Glyph subtitle;
    private Cue currentCue;
    private String placement = "bottom";
    private float insetTop, insetBottom;
    private float customPosition = Float.NaN;
    private Consumer<Map<String, Object>> captionBounds;
    private boolean draggable;
    private CaptionHit lastHit;
    private record CaptionHit(long id, float left, float top, float right, float bottom, float start, float travel) {}
    private long sessionId = -1, lastPosition = -1, subtitleBoundary = Long.MAX_VALUE, layerBytes;
    private int cursor;
    private boolean active = true, danmakuEnabled = true, subtitlesEnabled = true;
    private boolean released, ready, rebuild = true;
    private long ticks, transforms, recordings;
    private boolean liveMode;
    private long lastLiveSeq, liveSessionId = -1;
    private LiveConfig liveConfig;
    private final ArrayList<LiveItem> liveQueue = new ArrayList<>();

    private record LiveStyleKey(int scale, int weight, int lineHeight, int outline, int opacity,
                                int area, int scrollMs, int fixedMs, boolean fixedSpeed, boolean massive) {}
    private record LiveConfig(long id, int width, int height, float density, float fontScale,
                              LiveStyleKey style, float usableHeight, float step, float edge,
                              Paint paint, Plan plan) {}
    private record LiveDraft(String text, int color, float width, int mode, boolean own) {}
    private static final class LiveItem {
        final int lane;
        final Comment comment;
        boolean spawned;
        LiveItem(int lane, Comment comment) {
            this.lane = lane;
            this.comment = comment;
        }
    }

    private record Draft(long start, String text, int color, float width) {}
    private record Comment(long start, long end, String text, int color,
                           float width, float baseline, float left, float velocity) {}
    private record AdvancedComment(String[] lines, float[] widths,
                                   int color, float rawFontSize, float fontSize, float lineHeight,
                                   float ascent, float descent, Typeface typeface, boolean outline,
                                   float rotateZ, float horizontalScale) {}
    private record Cue(long start, long end, String[] lines, float[] widths) {}
    private record CaptionStyle(Typeface typeface, float outline, int background,
                                float lineWidth, float margin) {
        static CaptionStyle from(JSONObject root, int width, int height) {
            JSONObject style = root.optJSONObject("captionStyle");
            if (style == null) style = new JSONObject();
            int weight = bounded(style, "weight", 600, 100, 900);
            int alpha = Math.round(255 * bounded(style, "opacity", 35, 0, 100) / 100f);
            float inset = bounded(style, "sideMargin", 5, 2, 20) / 100f;
            float margin = height * bounded(style, "bottomMargin", 0, 0, 15) / 100f;
            return new CaptionStyle(Typeface.create(Typeface.DEFAULT, weight, false),
                    bounded(style, "outline", 1, 0, 4), alpha << 24, width * (1 - 2 * inset), margin);
        }
    }
    record Plan(long id, int width, int height, float density, float textSize,
                        float laneHeight, Typeface typeface, float outline, float opacity, float ascent, float descent,
                        float subtitleSize, float subtitleLane, float subtitleAscent, float subtitleDescent,
                        CaptionStyle caption, long maxDuration,
                        Comment[] comments, Cue[] cues, int rejected,
                        AdvancedComment[] advanced, double[] advancedBatch, Picture picture) {
        Plan(long id, int width, int height, float density, float textSize,
             float laneHeight, Typeface typeface, float outline, float opacity, float ascent, float descent,
             float subtitleSize, float subtitleLane, float subtitleAscent, float subtitleDescent,
             CaptionStyle caption, long maxDuration,
             Comment[] comments, Cue[] cues, int rejected) {
            this(id, width, height, density, textSize, laneHeight, typeface, outline, opacity, ascent, descent,
                    subtitleSize, subtitleLane, subtitleAscent, subtitleDescent, caption, maxDuration,
                    comments, cues, rejected, new AdvancedComment[0], null, new Picture(0, 0, width, height));
        }
    }
    private static final class Active {
        final Comment comment;
        final Glyph glyph;
        final int index;
        Active(Comment comment, Glyph glyph, int index) {
            this.comment = comment;
            this.glyph = glyph;
            this.index = index;
        }
    }

    public VideoOverlay(Context context) {
        super(context);
        choreographer = Choreographer.getInstance();
        setWillNotDraw(true);
        setClipChildren(true);
        setClipToPadding(true);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        setFocusable(false);
        setClickable(false);
        setMotionEventSplittingEnabled(false);
        ready = true;
    }

    public void attach(Player next) {
        if (released) return;
        if (player != null) player.removeListener(listener);
        player = next;
        if (next != null) next.addListener(listener);
        else cancelPlan();
        rebuild = true;
        if (next != null) resumePlanOrTick();
        else tick();
    }

    public void setTimeline(String value) {
        if (released) return;
        json = value != null && value.length() <= MAX_JSON_CHARS ? value : null;
        requestPlan();
    }

    void layoutPicture(int x, int y, int w, int h, int stageWidth, int stageHeight, PictureTransform transform) {
        int left = Math.max(0, x), top = Math.max(0, y);
        int right = Math.min(stageWidth, x + w), bottom = Math.min(stageHeight, y + h);
        if (w <= 0 || h <= 0 || right <= left || bottom <= top) {
            layout(0, 0, 0, 0);
            return;
        }
        boolean sameSize = stageWidth == getWidth() && stageHeight == getHeight();
        Picture visible = new Picture(left, top, right - left, bottom - top);
        boolean pictureChanged = !visible.equals(picture);
        picture = visible;
        Crop next = new Crop((double) (left - x) / w, (double) (top - y) / h,
                (double) (right - left) / w, (double) (bottom - top) / h, transform);
        boolean changed = !next.equals(crop);
        crop = next;
        if (changed) planState = PlanState.invalidateMask(planState);
        layout(0, 0, stageWidth, stageHeight);
        if (!sameSize) return;
        if (pictureChanged && !liveMode) requestPlan();
        else if (changed && subjectKey != 0) requestSubjectMask();
    }

    public void setSubjects(long key) {
        if (released || subjectKey == key) return;
        subjectKey = key;
        if (key == 0) {
            planState = PlanState.invalidateMask(planState);
            tick();
        } else {
            requestSubjectMask();
        }
    }

    public void setSessionId(long id) {
        if (released || sessionId == id) return;
        sessionId = id;
        if (liveMode && liveSessionId != id) {
            liveConfig = null;
            liveQueue.clear();
            liveClock.reset();
            lastLiveSeq = 0;
            liveSessionId = -1;
        }
        rebuild = true;
        tick();
    }

    public void setEnabled(boolean danmaku, boolean subtitles) {
        if (released || (danmakuEnabled == danmaku && subtitlesEnabled == subtitles)) return;
        boolean changedReservation = subtitlesEnabled != subtitles;
        danmakuEnabled = danmaku;
        subtitlesEnabled = subtitles;
        if (changedReservation) requestPlan();
        else { rebuild = true; tick(); }
    }

    public void setActive(boolean value) {
        if (released) return;
        active = value;
        rebuild = true;
        if (!value) {
            cancelPlan();
            tick();
        } else {
            resumePlanOrTick();
        }
    }

    void onCaptionBounds(Consumer<Map<String, Object>> listener) {
        captionBounds = listener;
    }

    public void setCaptionLayout(String position, float top, float bottom, float custom, boolean draggable) {
        if (released) return;
        float nextCustom = custom >= 0 && custom <= 1 ? custom : Float.NaN;
        float nextTop = Float.isFinite(top) ? Math.max(0, Math.min(1, top)) : 0;
        float nextBottom = Float.isFinite(bottom) ? Math.max(0, Math.min(1, bottom)) : 0;
        if (this.draggable == draggable && java.util.Objects.equals(placement, position)
                && Float.compare(customPosition, nextCustom) == 0
                && Float.compare(insetTop, nextTop) == 0
                && Float.compare(insetBottom, nextBottom) == 0) {
            return;
        }
        this.draggable = draggable;
        customPosition = nextCustom;
        placement = position;
        insetTop = nextTop;
        insetBottom = nextBottom;
        placeCaption();
        if (clockMode.kind() != ClockMode.Kind.ANIMATING_FRAME && !visible.isEmpty() && player != null && player.isPlaying()) tick();
    }

    public void release() {
        if (released) return;
        released = true;
        generation.incrementAndGet();
        worker.shutdownNow();
        main.removeCallbacksAndMessages(this);
        stopScheduling();
        if (player != null) player.removeListener(listener);
        player = null;
        clearVisible();
        removeAllViews();
        pool.clear();
        subtitle = null;
        planState = PlanState.None.INSTANCE;
        liveMode = false;
        liveConfig = null;
        liveQueue.clear();
        liveClock.reset();
        lastLiveSeq = 0;
        liveSessionId = -1;
        json = null;
    }

    private void resumePlanOrTick() {
        switch (planState.kind()) {
            case NONE -> requestPlan();
            case BUILDING -> tick();
            case READY -> {
                if (PlanState.needsMaskRefresh(planState, subjectKey, crop)) requestSubjectMask();
                tick();
            }
        }
    }

    private boolean canBuildPlan() {
        return json != null && !json.isEmpty() && getWidth() > 0 && getHeight() > 0
                && active && isAttachedToWindow() && isShown();
    }

    private static boolean looksLive(String input) {
        return input != null && input.length() <= MAX_LIVE_JSON_CHARS && input.contains("\"live\":true");
    }

    private void resetLiveState() {
        liveMode = false;
        liveConfig = null;
        liveQueue.clear();
        liveClock.reset();
        lastLiveSeq = 0;
        liveSessionId = -1;
    }

    private boolean applyLiveTimeline(String input) {
        JSONObject root;
        try {
            root = new JSONObject(input);
        } catch (Exception ignored) {
            return false;
        }
        if (!root.optBoolean("live", false)) return false;
        long id;
        try {
            id = root.getLong("id");
        } catch (Exception ignored) {
            return true;
        }
        generation.incrementAndGet();
        worker.getQueue().clear();
        main.removeCallbacksAndMessages(this);
        liveMode = true;
        if (id != liveSessionId) {
            liveSessionId = id;
            lastLiveSeq = 0;
            liveClock.reset();
            liveConfig = null;
            liveQueue.clear();
            clearVisible();
            stopScheduling();
        }
        if (!canBuildPlan()) {
            liveConfig = null;
            liveQueue.clear();
            clearVisible();
            stopScheduling();
            planState = PlanState.None.INSTANCE;
            return true;
        }
        int width = getWidth(), height = getHeight();
        float density = getResources().getDisplayMetrics().density;
        float fontScale = getResources().getConfiguration().fontScale;
        JSONObject style = root.optJSONObject("style");
        if (style == null) style = new JSONObject();
        LiveStyleKey styleKey = new LiveStyleKey(
                bounded(style, "scale", 100, 50, 200),
                bounded(style, "weight", 600, 100, 900),
                bounded(style, "lineHeight", 16, 10, 30),
                bounded(style, "outline", 15, 0, 50),
                bounded(style, "opacity", 100, 0, 100),
                bounded(style, "area", 50, 10, 100),
                bounded(style, "scrollMs", 7000, 1000, 20000),
                bounded(style, "fixedMs", 4000, 1000, 20000),
                style.optBoolean("fixedSpeed"),
                style.optBoolean("massive")
        );
        boolean sameConfig = liveConfig != null
                && liveConfig.id == id
                && liveConfig.width == width
                && liveConfig.height == height
                && Float.compare(liveConfig.density, density) == 0
                && Float.compare(liveConfig.fontScale, fontScale) == 0
                && liveConfig.style.equals(styleKey);
        if (!sameConfig) {
            liveConfig = buildLiveConfig(id, width, height, density, fontScale, styleKey, root);
            liveQueue.clear();
            clearVisible();
            stopScheduling();
            planState = new PlanState.Ready(liveConfig.plan, SubjectMaskState.None.INSTANCE);
        }
        JSONArray ds = root.optJSONArray("danmaku");
        if (ds != null && ds.length() > 0) {
            ArrayList<LiveDraft> drafts = new ArrayList<>();
            long maxSeq = lastLiveSeq;
            boolean collect = danmakuEnabled && liveConfig.plan.opacity > 0;
            for (int i = 0; i < Math.min(ds.length(), MAX_LIVE_BATCH); i++) {
                JSONObject item = ds.optJSONObject(i);
                if (item == null) continue;
                long seq = item.optLong("seq", 0);
                if (seq <= lastLiveSeq) continue;
                if (seq > maxSeq) maxSeq = seq;
                if (!collect) continue;
                String raw = item.optString("text", "");
                String original = limited(raw, 240).replace('\n', ' ').replace('\r', ' ');
                int count = fitting(liveConfig.paint, original, 0, width * 1.5f);
                if (count == 0) continue;
                String text = original.substring(0, count);
                float measured = liveConfig.paint.measureText(text);
                int mode = switch (item.optString("mode", "scroll")) {
                    case "reverse" -> 1;
                    case "top" -> 2;
                    case "bottom" -> 3;
                    default -> 0;
                };
                drafts.add(new LiveDraft(text, 0xff000000 | item.optInt("color", 0xffffff),
                        measured, mode, item.optBoolean("own")));
            }
            lastLiveSeq = maxSeq;
            if (!drafts.isEmpty()) {
                enqueueLiveDrafts(drafts);
            }
        }
        tick();
        return true;
    }

    private static float baseSize(int height, float density, float fontScale) {
        return Math.max(16 * density * fontScale, Math.min(24 * density * fontScale, height / 22f * fontScale));
    }

    private static LiveConfig buildLiveConfig(long id, int width, int height, float density, float fontScale,
                                              LiveStyleKey style, JSONObject root) {
        float base = baseSize(height, density, fontScale);
        float size = base * style.scale / 100f;
        float lane = size * style.lineHeight / 10f;
        float opacity = style.opacity / 100f;
        float outline = style.outline / 15f;
        Typeface face = Typeface.create(Typeface.DEFAULT, style.weight, false);
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        paint.setTypeface(face);
        paint.setTextSize(size);
        Paint.FontMetrics metrics = paint.getFontMetrics();
        float edge = Math.max(padding(size, density),
                Math.max(2 * density, size * .1f) * outline / 2 + density);
        float step = Math.max(lane, (float) Math.ceil(metrics.descent - metrics.ascent + edge * 2));
        float usableHeight = Math.max(1f, height * style.area / 100f);
        CaptionStyle caption = CaptionStyle.from(root, width, height);
        Plan plan = new Plan(id, width, height, density, size, lane, face, outline, opacity,
                metrics.ascent, metrics.descent, base * 1.1f, base * 1.1f * 1.24f, metrics.ascent, metrics.descent,
                caption, style.scrollMs, new Comment[0], new Cue[0], 0);
        return new LiveConfig(id, width, height, density, fontScale, style, usableHeight, step, edge, paint, plan);
    }

    private void enqueueLiveDrafts(ArrayList<LiveDraft> drafts) {
        if (liveConfig == null) return;
        boolean playing = player != null && player.isPlaying();
        long now = (long) Math.floor(liveClock.sample(System.nanoTime(), playing));
        for (int i = liveQueue.size() - 1; i >= 0; i--) {
            if (liveQueue.get(i).comment.end <= now) liveQueue.remove(i);
        }
        int activeCount = Math.min(liveQueue.size(), MAX_ACTIVE);
        int activeStart = liveQueue.size() - activeCount;
        double[] batch = new double[LIVE_HEADER + activeCount * LIVE_ACTIVE_STRIDE + drafts.size() * 4];
        batch[0] = 2;
        batch[1] = liveConfig.width;
        batch[2] = liveConfig.usableHeight;
        batch[3] = liveConfig.step;
        batch[4] = liveConfig.style.scrollMs;
        batch[5] = liveConfig.style.fixedMs;
        batch[6] = liveConfig.style.fixedSpeed ? 1 : 0;
        batch[7] = liveConfig.style.massive ? 1 : 0;
        batch[8] = activeCount;
        for (int i = 0; i < activeCount; i++) {
            LiveItem item = liveQueue.get(activeStart + i);
            int off = LIVE_HEADER + i * LIVE_ACTIVE_STRIDE;
            batch[off] = item.lane;
            batch[off + 1] = item.comment.start;
            batch[off + 2] = item.comment.end;
            batch[off + 3] = item.comment.width;
            batch[off + 4] = item.comment.left;
            batch[off + 5] = item.comment.velocity;
        }
        int newBase = LIVE_HEADER + activeCount * LIVE_ACTIVE_STRIDE;
        long[] starts = new long[drafts.size()];
        for (int i = 0; i < drafts.size(); i++) {
            LiveDraft draft = drafts.get(i);
            long start = now + (drafts.size() > 1 ? (LIVE_STAGGER_WINDOW_MS * i) / drafts.size() : 0);
            starts[i] = start;
            int off = newBase + i * 4;
            batch[off] = start;
            batch[off + 1] = draft.width;
            batch[off + 2] = draft.mode;
            batch[off + 3] = draft.own ? 1 : 0;
        }
        if (!layoutBatch(batch)) return;
        for (int i = 0; i < drafts.size(); i++) {
            int off = newBase + i * 4;
            if (batch[off + 1] < 0) continue;
            LiveDraft draft = drafts.get(i);
            float y = (float) batch[off + 1];
            int lane = Math.max(0, Math.min(MAX_ACTIVE - 1, Math.round(y / liveConfig.step)));
            long duration = (long) batch[off + 3];
            float baseline = y - liveConfig.plan.ascent + liveConfig.edge;
            Comment placed = new Comment(starts[i], starts[i] + duration, draft.text, draft.color,
                    draft.width, baseline, (float) batch[off], (float) batch[off + 2]);
            liveQueue.add(new LiveItem(lane, placed));
        }
    }

    private void requestPlan() {
        if (!ready || released) return;
        String input = json;
        if (looksLive(input) && applyLiveTimeline(input)) return;
        if (liveMode) {
            resetLiveState();
            clearVisible();
            stopScheduling();
        }
        int ticket = generation.incrementAndGet();
        worker.getQueue().clear();
        main.removeCallbacksAndMessages(this);
        int width = getWidth(), height = getHeight();
        float density = getResources().getDisplayMetrics().density;
        float fontScale = getResources().getConfiguration().fontScale;
        boolean reserveSubtitles = subtitlesEnabled;
        long key = subjectKey;
        Crop viewport = crop;
        Picture visible = picture != null ? picture : new Picture(0, 0, width, height);
        boolean available = canBuildPlan();
        Plan current = planState.activePlan();
        boolean keepRetained = available && current != null
                && current.width == width && current.height == height && current.picture.equals(visible) && current.id == sessionId;
        if (!keepRetained) {
            rebuild = true;
            clearVisible();
            stopScheduling();
        }
        if (!available) {
            planState = PlanState.None.INSTANCE;
            return;
        }
        Plan retained = keepRetained ? current : null;
        planState = new PlanState.Building(ticket, retained);
        worker.execute(() -> {
            if (generation.get() != ticket) return;
            Plan next;
            try { next = parse(input, width, height, visible, density, fontScale, reserveSubtitles, ticket); }
            catch (Exception ignored) { next = null; }
            if (generation.get() != ticket || Thread.currentThread().isInterrupted()) return;
            Plan result = next;
            double[] edges = visibilityEdges(result, key, viewport);
            main.postAtTime(() -> {
                if (released || generation.get() != ticket) return;
                Plan previous = planState.activePlan();
                planState = PlanState.completeBuild(planState, ticket, result, key, viewport, edges, subjectKey, crop);
                if (previous != null && result != null && result.id == sessionId && !rebuild) {
                    clearGlyphs();
                    cursor = 0;
                } else if (planState.activePlan() != previous) {
                    rebuild = true;
                }
                tick();
                if (PlanState.needsMaskRefresh(planState, subjectKey, crop)) requestSubjectMask();
            }, this, SystemClock.uptimeMillis());
        });
    }

    private void requestSubjectMask() {
        if (!ready || released) return;
        if (!(planState instanceof PlanState.Ready readyState)) return;
        if (subjectKey == 0) {
            planState = new PlanState.Ready(readyState.plan(), SubjectMaskState.None.INSTANCE);
            tick();
            return;
        }
        if (!active || !isAttachedToWindow() || !isShown()) return;
        long key = subjectKey;
        Crop viewport = crop;
        if (SubjectMaskState.matches(readyState.mask(), key, viewport)) return;
        int ticket = generation.incrementAndGet();
        worker.getQueue().clear();
        main.removeCallbacksAndMessages(this);
        Plan targetPlan = readyState.plan();
        planState = new PlanState.Ready(targetPlan, new SubjectMaskState.Computing(ticket, key, viewport));
        worker.execute(() -> {
            if (generation.get() != ticket) return;
            double[] edges = visibilityEdges(targetPlan, key, viewport);
            if (generation.get() != ticket || Thread.currentThread().isInterrupted()) return;
            main.postAtTime(() -> {
                if (released || generation.get() != ticket) return;
                planState = PlanState.completeMask(planState, ticket, edges, subjectKey, crop);
                tick();
                if (PlanState.needsMaskRefresh(planState, subjectKey, crop)) requestSubjectMask();
            }, this, SystemClock.uptimeMillis());
        });
    }

    private void cancelPlan() {
        generation.incrementAndGet();
        worker.getQueue().clear();
        main.removeCallbacksAndMessages(this);
        planState = PlanState.cancel(planState);
    }

    private static final int MASK_HEADER = 10;

    // V4 in apps/mobile/overlay/src/subjects.rs. The worker borrows only the
    // measured geometry. It never reads a View, the Player, or a video frame.
    private static double[] visibilityEdges(Plan p, long key, Crop crop) {
        if (key == 0 || p == null || p.comments.length == 0) return null;
        double[] batch = new double[MASK_HEADER + p.comments.length * 32];
        batch[0] = 4;
        batch[1] = key;
        batch[2] = crop.x;
        batch[3] = crop.y;
        batch[4] = crop.width;
        batch[5] = crop.height;
        batch[6] = crop.transform.a();
        batch[7] = crop.transform.b();
        batch[8] = crop.transform.c();
        batch[9] = crop.transform.d();
        Picture picture = p.picture;
        double edge = Math.max(padding(p.textSize, p.density),
                Math.max(2 * p.density, p.textSize * .1f) * p.outline / 2 + p.density);
        for (int i = 0; i < p.comments.length; i++) {
            Comment c = p.comments[i];
            int j = MASK_HEADER + i * 32;
            batch[j] = c.start;
            batch[j + 1] = c.end;
            batch[j + 2] = (c.left - edge - picture.left) / picture.width;
            batch[j + 3] = c.velocity / picture.width;
            batch[j + 4] = (c.width + 2 * edge) / picture.width;
            batch[j + 5] = (c.baseline + p.ascent - edge - picture.top) / picture.height;
            batch[j + 6] = (c.baseline + p.descent + edge - picture.top) / picture.height;
        }
        return layoutBatch(batch) ? batch : null;
    }

    private Plan parse(String input, int width, int height, Picture picture, float density, float fontScale,
                       boolean reserveSubtitles, int ticket) throws Exception {
        JSONObject root = new JSONObject(input);
        long id = root.getLong("id");
        JSONObject style = root.optJSONObject("style");
        if (style == null) style = new JSONObject();
        float base = baseSize(height, density, fontScale);
        float size = base * bounded(style, "scale", 100, 50, 200) / 100f;
        float lane = size * bounded(style, "lineHeight", 16, 10, 30) / 10f;
        float opacity = bounded(style, "opacity", 100, 0, 100) / 100f;
        float outline = bounded(style, "outline", 15, 0, 50) / 15f;
        Typeface face = Typeface.create(Typeface.DEFAULT, bounded(style, "weight", 600, 100, 900), false);
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        JSONArray ds = root.optJSONArray("danmaku"), ss = root.optJSONArray("subtitles");
        ArrayList<Cue> cues = new ArrayList<>();
        float scale = Math.max(80, Math.min(140, root.optInt("captionScale", 100))) / 100f;
        float subtitleSize = baseSize(picture.height, density, fontScale) * 1.1f * scale;
        CaptionStyle caption = CaptionStyle.from(root, picture.width, picture.height);
        paint.setTypeface(caption.typeface);
        paint.setTextSize(subtitleSize);
        Paint.FontMetrics sm = paint.getFontMetrics();
        float subtitleLane = Math.max((float) Math.ceil(subtitleSize * 1.24f),
                (float) Math.ceil(sm.descent - sm.ascent));
        if (ss != null) for (int i = 0; i < Math.min(ss.length(), 400); i++) {
            if (Thread.currentThread().isInterrupted() || generation.get() != ticket) return null;
            JSONObject value = ss.getJSONObject(i);
            long start = Math.max(0, value.getLong("startMs")), end = value.getLong("endMs");
            if (end <= start) continue;
            String text = limited(value.getString("text"), 1000).replace('\r', '\n');
            ArrayList<String> lines = new ArrayList<>();
            ArrayList<Float> widths = new ArrayList<>();
            for (String paragraph : text.split("\n", -1)) {
                for (int offset = 0; offset < paragraph.length() && lines.size() < 3;) {
                    int count = fitting(paint, paragraph, offset, caption.lineWidth);
                    if (count == 0) break;
                    String line = paragraph.substring(offset, offset + count);
                    lines.add(line);
                    widths.add(paint.measureText(line));
                    offset += count;
                }
                if (lines.size() == 3) break;
            }
            float[] measured = new float[widths.size()];
            for (int j = 0; j < measured.length; j++) measured[j] = widths.get(j);
            if (!lines.isEmpty()) cues.add(new Cue(start, end, lines.toArray(new String[0]), measured));
        }
        cues.sort(Comparator.comparingLong(Cue::start));
        int lines = 0;
        if (reserveSubtitles) for (Cue cue : cues) lines = Math.max(lines, cue.lines.length);
        float subStroke = captionStroke(subtitleSize, density, caption.outline);
        float subPadY = captionPadY(density, subStroke);
        float maxCaptionHeight = lines == 0 ? 0 : (float) Math.ceil(subtitleLane * lines + subPadY * 2);
        float captionTop = lines == 0 ? height : picture.top + picture.height - maxCaptionHeight
                - captionBottomGap(picture.height, density) - caption.margin;
        paint.setTypeface(face);
        paint.setTextSize(size);
        Paint.FontMetrics metrics = paint.getFontMetrics();
        float edge = Math.max(padding(size, density),
                Math.max(2 * density, size * .1f) * outline / 2 + density);
        float step = Math.max(lane, (float) Math.ceil(metrics.descent - metrics.ascent + edge * 2));
        float area = height * bounded(style, "area", 50, 10, 100) / 100f;
        ArrayList<JSONObject> ordered = new ArrayList<>();
        ArrayList<JSONObject> advancedRaw = new ArrayList<>();
        if (ds != null && opacity > 0) for (int i = 0; i < Math.min(ds.length(), 1056); i++) {
            JSONObject item = ds.getJSONObject(i);
            if ("advanced".equals(item.optString("mode")) && item.optJSONObject("advanced") != null) {
                if (advancedRaw.size() < MAX_ADVANCED) {
                    item.put("_order", i);
                    advancedRaw.add(item);
                }
            } else if (ordered.size() < 800) {
                ordered.add(item);
            }
        }
        ordered.sort(Comparator.comparingLong(c -> Math.max(0, c.optLong("timeMs"))));
        ArrayList<Draft> measured = new ArrayList<>(ordered.size());
        // V1 batch in apps/mobile/overlay. Retain strings in this worker. Rust
        // returns a trajectory, so frame callbacks never call back over JNI.
        double[] batch = new double[8 + ordered.size() * 4];
        batch[0] = 1;
        batch[1] = width;
        batch[2] = Math.max(1, Math.min(area, captionTop));
        batch[3] = step;
        batch[4] = bounded(style, "scrollMs", 7000, 1000, 20000);
        batch[5] = bounded(style, "fixedMs", 4000, 1000, 20000);
        batch[6] = style.optBoolean("fixedSpeed") ? 1 : 0;
        batch[7] = style.optBoolean("massive") ? 1 : 0;
        for (JSONObject value : ordered) {
            if (Thread.currentThread().isInterrupted() || generation.get() != ticket) return null;
            long start = Math.max(0, value.getLong("timeMs"));
            String original = limited(value.getString("text"), 240).replace('\n', ' ').replace('\r', ' ');
            int count = fitting(paint, original, 0, width * 1.5f);
            if (count == 0) continue;
            String text = original.substring(0, count);
            float length = paint.measureText(text);
            int i = 8 + measured.size() * 4;
            batch[i] = start;
            batch[i + 1] = length;
            batch[i + 2] = switch (value.optString("mode", "scroll")) {
                case "reverse" -> 1;
                case "top" -> 2;
                case "bottom" -> 3;
                default -> 0;
            };
            batch[i + 3] = value.optBoolean("own") ? 1 : 0;
            measured.add(new Draft(start, text, 0xff000000 | value.optInt("color", 0xffffff), length));
        }
        if (measured.size() != ordered.size()) batch = java.util.Arrays.copyOf(batch, 8 + measured.size() * 4);
        if (!measured.isEmpty() && !layoutBatch(batch)) throw new IllegalArgumentException("invalid overlay metrics");
        ArrayList<Comment> comments = new ArrayList<>();
        long maximum = 0;
        for (int index = 0; index < measured.size(); index++) {
            int i = 8 + index * 4;
            if (batch[i + 1] < 0) continue;
            Draft item = measured.get(index);
            long duration = (long) batch[i + 3];
            float baseline = (float) batch[i + 1] - metrics.ascent + edge;
            comments.add(new Comment(item.start, item.start + duration, item.text, item.color, item.width,
                    baseline, (float) batch[i], (float) batch[i + 2]));
            maximum = Math.max(maximum, duration);
        }
        advancedRaw.sort((a, b) -> {
            JSONObject advA = a.optJSONObject("advanced");
            JSONObject advB = b.optJSONObject("advanced");
            int cmp = Long.compare(advA.optLong("layerSegment"), advB.optLong("layerSegment"));
            if (cmp != 0) return cmp;
            cmp = Long.compare(advA.optLong("layerOrder"), advB.optLong("layerOrder"));
            if (cmp != 0) return cmp;
            return Integer.compare(a.optInt("_order"), b.optInt("_order"));
        });
        ArrayList<AdvancedComment> advancedList = new ArrayList<>(advancedRaw.size());
        ArrayList<double[]> advancedRows = new ArrayList<>(advancedRaw.size());
        ArrayList<Double> pathCoords = new ArrayList<>();
        float invDensity = density > 0 ? 1f / density : 1f;
        for (JSONObject value : advancedRaw) {
            if (Thread.currentThread().isInterrupted() || generation.get() != ticket) return null;
            JSONObject adv = value.optJSONObject("advanced");
            if (adv == null) continue;
            long start = Math.max(0, value.optLong("timeMs"));
            long rawDuration = adv.optLong("durationMs", 0);
            if (rawDuration <= 0) continue;
            long duration = Math.min(60_000, rawDuration);
            long delay = Math.max(0, Math.min(60_000, adv.optLong("delayMs", 0)));
            long travel = Math.max(0, Math.min(60_000, adv.optLong("travelMs", 0)));
            float alphaStart = clamp01((float) adv.optDouble("alphaStart", 1.0));
            float alphaEnd = clamp01((float) adv.optDouble("alphaEnd", alphaStart));
            boolean easeIn = adv.optBoolean("easeIn", false);
            boolean outlineFlag = adv.optBoolean("outline", true);
            float rotateZ = finiteOr((float) adv.optDouble("rotateZ", 0.0), 0f);
            float horizontalScale = finiteOr((float) adv.optDouble("horizontalScale", 1.0), 1f);
            int rawFontSize = Math.max(1, Math.min(256, adv.optInt("fontSize", 36)));
            float advFontSize = rawFontSize * density;
            String family = adv.isNull("family") ? null : adv.optString("family", null);
            String rawText = limited(value.optString("text", ""), 240).replace("\r\n", "\n").replace('\r', '\n');
            if (rawText.endsWith("\n")) rawText = rawText.substring(0, rawText.length() - 1);
            if (rawText.isEmpty()) continue;
            String[] split = rawText.split("\n", -1);
            int lineCount = Math.min(split.length, 32);
            String[] advLines = new String[lineCount];
            float[] advWidths = new float[lineCount];
            Typeface advFace = advancedTypeface(family);
            paint.setTypeface(advFace);
            paint.setTextSize(advFontSize);
            Paint.FontMetrics am = paint.getFontMetrics();
            float maxWidth = 0;
            for (int k = 0; k < lineCount; k++) {
                advLines[k] = split[k];
                advWidths[k] = paint.measureText(split[k]);
                maxWidth = Math.max(maxWidth, advWidths[k]);
            }
            float advLineHeight = advFontSize;
            float totalHeight = advLineHeight * lineCount;
            JSONObject traj = adv.optJSONObject("trajectory");
            if (traj == null) continue;
            double[] row = new double[ADVANCED_STRIDE];
            row[0] = start;
            row[1] = duration;
            row[2] = delay;
            row[3] = travel;
            row[4] = alphaStart;
            row[5] = alphaEnd;
            row[6] = easeIn ? 1 : 0;
            row[7] = maxWidth * invDensity;
            row[8] = totalHeight * invDensity;
            row[9] = rotateZ;
            row[10] = horizontalScale;
            if ("path".equals(traj.optString("kind"))) {
                JSONArray pts = traj.optJSONArray("points");
                if (pts == null || pts.length() == 0) continue;
                int offset = pathCoords.size();
                int count = 0;
                for (int k = 0; k < pts.length() && pathCoords.size() / 2 < MAX_PATH_POINTS; k++) {
                    JSONArray pair = pts.optJSONArray(k);
                    if (pair == null || pair.length() < 2) continue;
                    double px = pair.optDouble(0, Double.NaN);
                    double py = pair.optDouble(1, Double.NaN);
                    if (!Double.isFinite(px) || !Double.isFinite(py)) continue;
                    pathCoords.add(px);
                    pathCoords.add(py);
                    count++;
                }
                if (count == 0) continue;
                row[11] = 1;
                row[12] = offset;
                row[13] = count;
            } else {
                double fx = finiteOr(traj.optDouble("fromX", 0), 0);
                double fy = finiteOr(traj.optDouble("fromY", 0), 0);
                double tx = finiteOr(traj.optDouble("toX", fx), fx);
                double ty = finiteOr(traj.optDouble("toY", fy), fy);
                boolean fxRel = traj.optBoolean("fromXRel", false);
                boolean fyRel = traj.optBoolean("fromYRel", false);
                boolean txRel = traj.optBoolean("toXRel", fxRel);
                boolean tyRel = traj.optBoolean("toYRel", fyRel);
                row[11] = 0;
                row[12] = fx;
                row[13] = fxRel ? 1 : 0;
                row[14] = fy;
                row[15] = fyRel ? 1 : 0;
                row[16] = tx;
                row[17] = txRel ? 1 : 0;
                row[18] = ty;
                row[19] = tyRel ? 1 : 0;
            }
            int color = 0xff000000 | value.optInt("color", 0xffffff);
            advancedList.add(new AdvancedComment(advLines, advWidths, color,
                    rawFontSize, advFontSize, advLineHeight, am.ascent, am.descent, advFace, outlineFlag,
                    rotateZ, horizontalScale));
            advancedRows.add(row);
        }
        double[] advancedBatch = null;
        if (!advancedRows.isEmpty()) {
            advancedBatch = new double[ADVANCED_HEADER + advancedRows.size() * ADVANCED_STRIDE + pathCoords.size()];
            advancedBatch[0] = 5;
            advancedBatch[1] = 0;
            advancedBatch[2] = Math.max(1, width * invDensity);
            advancedBatch[3] = Math.max(1, height * invDensity);
            advancedBatch[4] = opacity;
            advancedBatch[5] = advancedRows.size();
            for (int i = 0; i < advancedRows.size(); i++) {
                System.arraycopy(advancedRows.get(i), 0, advancedBatch, ADVANCED_HEADER + i * ADVANCED_STRIDE, ADVANCED_STRIDE);
            }
            int pathStart = ADVANCED_HEADER + advancedRows.size() * ADVANCED_STRIDE;
            for (int i = 0; i < pathCoords.size(); i++) {
                advancedBatch[pathStart + i] = pathCoords.get(i);
            }
        }
        return new Plan(id, width, height, density, size, lane, face, outline, opacity, metrics.ascent, metrics.descent,
                subtitleSize, subtitleLane, sm.ascent, sm.descent, caption, maximum, comments.toArray(new Comment[0]),
                cues.toArray(new Cue[0]), measured.size() - comments.size(),
                advancedList.toArray(new AdvancedComment[0]), advancedBatch, picture);
    }

    private static float clamp01(float value) {
        return Float.isFinite(value) ? Math.max(0f, Math.min(1f, value)) : 1f;
    }

    private static float finiteOr(float value, float fallback) {
        return Float.isFinite(value) ? value : fallback;
    }

    private static double finiteOr(double value, double fallback) {
        return Double.isFinite(value) ? value : fallback;
    }

    private static Typeface advancedTypeface(String family) {
        String trimmed = family == null ? null : family.trim();
        if (trimmed == null || trimmed.isEmpty()) {
            return Typeface.create(Typeface.DEFAULT, Typeface.BOLD);
        }
        return switch (trimmed.toLowerCase(java.util.Locale.ROOT)) {
            case "simsun", "nsimsun", "宋体", "fangsong", "仿宋", "kaiti", "楷体" ->
                    Typeface.create(Typeface.SERIF, Typeface.BOLD);
            case "simhei", "黑体", "microsoft yahei", "microsoft yahei ui", "微软雅黑" ->
                    Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD);
            case "monospace", "courier", "courier new", "consolas" ->
                    Typeface.create(Typeface.MONOSPACE, Typeface.BOLD);
            default -> Typeface.create(trimmed, Typeface.BOLD);
        };
    }

    private static boolean isDarkInk(int argb) {
        int r = (argb >> 16) & 0xff;
        int g = (argb >> 8) & 0xff;
        int b = argb & 0xff;
        return 299 * r + 587 * g + 114 * b < 50_000;
    }

    private static int bounded(JSONObject style, String key, int fallback, int low, int high) {
        return Math.max(low, Math.min(high, style.optInt(key, fallback)));
    }

    private static String limited(String text, int maximum) {
        int end = Math.min(maximum, text.length());
        if (end > 0 && end < text.length() && Character.isHighSurrogate(text.charAt(end - 1))) end--;
        return text.substring(0, end);
    }

    private static float padding(float size, float density) {
        return Math.max(2 * density, size * .1f) + 2 * density;
    }

    private static float captionStroke(float size, float density, float outline) {
        return Math.max(1.2f * density, size * .055f) * outline;
    }

    private static float captionPadX(float density, float stroke) {
        return Math.max(8 * density, stroke / 2 + 4 * density);
    }

    private static float captionPadY(float density, float stroke) {
        return Math.max(3 * density, stroke / 2 + density);
    }

    private static float captionBottomGap(float height, float density) {
        return Math.max(12 * density, height * .04f);
    }

    private static int fitting(Paint paint, String text, int offset, float width) {
        int count = paint.breakText(text, offset, text.length(), true, width, null);
        int end = offset + count;
        if (end > offset && end < text.length() && Character.isHighSurrogate(text.charAt(end - 1))) count--;
        return count;
    }

    private boolean drawable(Plan plan) {
        return !released && player != null && active && isAttachedToWindow() && isShown()
                && getWindowVisibility() == VISIBLE && plan != null && sessionId == plan.id && sessionId >= 0;
    }

    private void stopScheduling() {
        switch (clockMode.kind()) {
            case STOPPED -> {}
            case ANIMATING_FRAME -> choreographer.removeFrameCallback(frame);
            case WAITING_BOUNDARY -> main.removeCallbacks(boundary);
        }
        clockMode = ClockMode.Stopped.INSTANCE;
    }

    private void tick() {
        tick(System.nanoTime());
    }

    private boolean sameComments(Plan plan, long now) {
        if (plan.cues.length != 0) return false;
        if (cursor > 0 && plan.comments[cursor - 1].start > now) return false;
        int active = 0;
        for (int i = lowerBound(plan.comments, Math.max(0, now - plan.maxDuration)); i < cursor; i++) {
            if (plan.comments[i].end <= now) continue;
            if (active >= visible.size() || visible.get(active).index != i) return false;
            active++;
        }
        return active == visible.size();
    }

    private void tickLive(long frameNs, Plan plan) {
        if (!drawable(plan)) {
            liveClock.pause(frameNs);
            clearVisible();
            liveQueue.clear();
            return;
        }
        ticks++;
        boolean playing = player.isPlaying();
        double now = liveClock.sample(frameNs, playing);
        if (!danmakuEnabled) {
            clearVisible();
            liveQueue.clear();
            return;
        }
        for (int i = visible.size() - 1; i >= 0; i--) {
            if (visible.get(i).comment.end <= now) retire(i);
        }
        for (int i = liveQueue.size() - 1; i >= 0; i--) {
            if (liveQueue.get(i).comment.end <= now) liveQueue.remove(i);
        }
        long next = Long.MAX_VALUE;
        for (LiveItem item : liveQueue) {
            Comment c = item.comment;
            if (c.start > now) {
                next = Math.min(next, c.start);
                continue;
            }
            if (item.spawned) continue;
            item.spawned = true;
            if (visible.size() >= MAX_ACTIVE) continue;
            Glyph glyph = pool.pollFirst();
            if (glyph == null) { glyph = new Glyph(getContext()); addView(glyph, new LayoutParams(0, 0)); }
            glyph.bind(plan, c.text, c.width, c.color, c.baseline);
            maskBehindCaption(plan, glyph);
            visible.add(new Active(c, glyph, -1));
        }
        boolean moving = false;
        for (Active item : visible) {
            Comment c = item.comment;
            next = Math.min(next, c.end);
            float x = c.left + (float) Math.max(0.0, now - c.start) * c.velocity;
            float translated = x - item.glyph.padding;
            if (Float.compare(item.glyph.getTranslationX(), translated) != 0) {
                item.glyph.setTranslationX(translated);
                transforms++;
            }
            moving |= c.velocity != 0 && item.glyph.getAlpha() > 0;
        }
        if (!playing) return;
        if (moving) {
            clockMode = ClockMode.AnimatingFrame.INSTANCE;
            choreographer.postFrameCallback(frame);
        } else if (next != Long.MAX_VALUE) {
            long delay = Math.max(1, (long) Math.ceil(next - now));
            clockMode = ClockMode.WaitingBoundary.INSTANCE;
            main.postDelayed(boundary, delay);
        }
    }

    private void tick(long frameNs) {
        if (!ready || released) return;
        stopScheduling();
        Plan plan = planState.activePlan();
        if (liveMode) {
            tickLive(frameNs, plan);
            return;
        }
        if (!drawable(plan)) { clearVisible(); rebuild = true; return; }
        ticks++;
        boolean playing = player.isPlaying();
        long reported = Math.max(0, player.getCurrentPosition());
        long now = reported;
        if (!rebuild && reported < lastPosition) {
            if (playing && lastPosition - reported <= CLOCK_CORRECTION_MS) {
                now = lastPosition;
            } else {
                motion.reset();
                rebuild = !sameComments(plan, now);
            }
        }
        if (lastPosition >= 0 && now - lastPosition > 1000) rebuild = true;
        if (rebuild) {
            clearVisible();
            cursor = lowerBound(plan.comments, Math.max(0, now - plan.maxDuration));
            subtitleBoundary = 0;
            rebuild = false;
        }
        lastPosition = now;
        for (int i = visible.size() - 1; i >= 0; i--) {
            if (visible.get(i).comment.end <= now || !danmakuEnabled) retire(i);
        }
        while (cursor < plan.comments.length && plan.comments[cursor].start <= now) {
            Comment c = plan.comments[cursor++];
            if (!danmakuEnabled || c.end <= now) continue;
            if (visible.size() == MAX_ACTIVE) continue;
            Glyph glyph = pool.pollFirst();
            if (glyph == null) { glyph = new Glyph(getContext()); addView(glyph, new LayoutParams(0, 0)); }
            glyph.bind(plan, c.text, c.width, c.color, c.baseline);
            maskBehindCaption(plan, glyph);
            visible.add(new Active(c, glyph, cursor - 1));
        }
        if (subtitlesEnabled && now >= subtitleBoundary) syncSubtitle(plan, now);
        if (!playing) motion.reset();
        double projected = -1;
        boolean moving = false;
        double[] subjects = PlanState.activeSubjects(planState);
        long next = cursor < plan.comments.length && danmakuEnabled ? plan.comments[cursor].start : Long.MAX_VALUE;
        for (Active item : visible) {
            Comment c = item.comment;
            boolean hidden = false;
            if (subjects != null) {
                int at = MASK_HEADER + 32 * item.index;
                int count = (int) subjects[at];
                for (int j = 1; j <= count; j++) {
                    long change = (long) subjects[at + j];
                    if (change > now) { next = Math.min(next, change); break; }
                    hidden = !hidden;
                }
            }
            if (item.glyph.hiddenBySubject != hidden) {
                item.glyph.hiddenBySubject = hidden;
                maskBehindCaption(plan, item.glyph);
            }
            next = Math.min(next, c.end);
            if (hidden) continue;
            if (projected < 0 && playing && c.velocity != 0) {
                projected = motion.project(frameNs, reported, player.getPlaybackParameters().speed);
            }
            float x = c.left + (float) Math.max(0, (projected < 0 ? now : projected) - c.start) * c.velocity;
            float translated = x - item.glyph.padding;
            if (Float.compare(item.glyph.getTranslationX(), translated) != 0) {
                item.glyph.setTranslationX(translated);
                transforms++;
            }
            moving |= c.velocity != 0 && item.glyph.getAlpha() > 0;
        }
        if (danmakuEnabled && plan.advanced != null && plan.advanced.length > 0 && plan.advancedBatch != null) {
            if (playing && projected < 0 && (advancedAnimating || now >= advancedBoundary)) {
                projected = motion.project(frameNs, reported, player.getPlaybackParameters().speed);
            }
            double evalNow = projected >= 0 ? projected : now;
            if (advancedAnimating || evalNow >= advancedBoundary || evalNow < plan.advancedBatch[1]) {
                updateAdvanced(plan, evalNow);
            }
            next = Math.min(next, advancedBoundary);
            moving |= advancedAnimating;
        } else if (advancedVisible.size() > 0) {
            clearAdvancedVisible();
        }
        if (subtitlesEnabled) next = Math.min(next, subtitleBoundary);
        if (!playing) return;
        if (moving) {
            clockMode = ClockMode.AnimatingFrame.INSTANCE;
            choreographer.postFrameCallback(frame);
        } else {
            motion.reset();
            if (next != Long.MAX_VALUE) {
                float rate = Math.max(.1f, player.getPlaybackParameters().speed);
                long delay = Math.max(1, (long) Math.min(Long.MAX_VALUE / 2.0, Math.ceil((next - now) / (double) rate)));
                clockMode = ClockMode.WaitingBoundary.INSTANCE;
                main.postDelayed(boundary, delay);
            }
        }
    }

    private void updateAdvanced(Plan plan, double now) {
        plan.advancedBatch[1] = now;
        if (!layoutBatch(plan.advancedBatch)) {
            clearAdvancedVisible();
            advancedBoundary = Long.MAX_VALUE;
            return;
        }
        advancedAnimating = false;
        advancedBoundary = Long.MAX_VALUE;
        for (int i = advancedVisible.size() - 1; i >= 0; i--) {
            int off = ADVANCED_HEADER + advancedVisible.keyAt(i) * ADVANCED_STRIDE;
            if (plan.advancedBatch[off + 20] == 0) retireAdvanced(i);
        }
        for (int i = 0; i < plan.advanced.length; i++) {
            int off = ADVANCED_HEADER + i * ADVANCED_STRIDE;
            double change = plan.advancedBatch[off + 25];
            if (change >= 0) advancedBoundary = Math.min(advancedBoundary, (long) Math.ceil(change));
            if (plan.advancedBatch[off + 20] == 0) continue;
            Glyph glyph = advancedVisible.get(i);
            if (glyph == null) {
                if (advancedVisible.size() >= MAX_ACTIVE_ADVANCED) {
                    continue;
                }
                glyph = pool.pollFirst();
                if (glyph == null) {
                    glyph = new Glyph(getContext());
                    addView(glyph, new LayoutParams(0, 0));
                }
                glyph.bindAdvanced(plan, plan.advanced[i], i);
                advancedVisible.put(i, glyph);
            }
            float tx = (float) plan.advancedBatch[off + 21] * plan.density - glyph.padding;
            float ty = (float) plan.advancedBatch[off + 22] * plan.density - glyph.padding;
            float alpha = (float) plan.advancedBatch[off + 23];
            if (Float.compare(glyph.getTranslationX(), tx) != 0) {
                glyph.setTranslationX(tx);
                transforms++;
            }
            if (Float.compare(glyph.getTranslationY(), ty) != 0) {
                glyph.setTranslationY(ty);
                transforms++;
            }
            if (Float.compare(glyph.getAlpha(), alpha) != 0) {
                glyph.setAlpha(alpha);
            }
            advancedAnimating |= plan.advancedBatch[off + 24] != 0;
        }
    }

    private static int lowerBound(Comment[] comments, long start) {
        int low = 0, high = comments.length;
        while (low < high) {
            int mid = (low + high) >>> 1;
            if (comments[mid].start < start) low = mid + 1; else high = mid;
        }
        return low;
    }

    private void syncSubtitle(Plan plan, long now) {
        Cue selected = null;
        subtitleBoundary = Long.MAX_VALUE;
        for (Cue cue : plan.cues) {
            if (cue.start > now) { subtitleBoundary = Math.min(subtitleBoundary, cue.start); break; }
            if (cue.end <= now) continue;
            subtitleBoundary = Math.min(subtitleBoundary, cue.end);
            if (selected == null) selected = cue;
        }
        if (selected == currentCue) return;
        currentCue = selected;
        if (subtitle != null) subtitle.clear();
        if (selected != null) {
            if (subtitle == null) { subtitle = new Glyph(getContext()); addView(subtitle, new LayoutParams(0, 0)); }
            subtitle.bind(plan, selected);
        }
        placeCaption();
    }

    private void placeCaption() {
        Plan plan = planState.activePlan();
        if (plan == null) return;
        if (currentCue != null && subtitle != null) {
            float h = plan.picture.height;
            float origin = plan.picture.top;
            float top = Math.max(0, clearTop() - origin);
            float bottom = Math.max(0, origin + h - clearBottom());
            float scale = Math.max(.6f, Math.min(1f, (h - top - bottom) / subtitle.boxHeight));
            float height = subtitle.boxHeight * scale;
            float travel = Math.max(0, h - height - 2 * plan.caption.margin);
            float target = Float.isFinite(customPosition) ? plan.caption.margin + travel * customPosition : switch (placement) {
                case "top" -> h * .05f + plan.caption.margin;
                case "raised" -> h * .78f - height - plan.caption.margin;
                default -> h - height - captionBottomGap(h, plan.density) - plan.caption.margin;
            };
            float limit = Math.max(0, h - bottom - height);
            subtitle.setPivotX(subtitle.boxWidth / 2f);
            subtitle.setPivotY(0);
            subtitle.setScaleX(scale);
            subtitle.setScaleY(scale);
            subtitle.setTranslationY(origin + Math.min(limit, Math.max(target, top)));
            if (draggable && travel > 1 && getParent() instanceof View stage
                    && stage.getWidth() > 0 && stage.getHeight() > 0) {
                float x = getLeft() + subtitle.getTranslationX() + subtitle.boxWidth * (1 - scale) / 2;
                float y = getTop() + subtitle.getTranslationY();
                float start = (subtitle.getTranslationY() - origin - plan.caption.margin) / travel;
                publishHit(new CaptionHit(plan.id, Math.max(0, x / stage.getWidth()),
                        Math.max(0, y / stage.getHeight()),
                        Math.min(1, (x + subtitle.boxWidth * scale) / stage.getWidth()),
                        Math.min(1, (y + height) / stage.getHeight()),
                        Math.max(0, Math.min(1, start)), travel / stage.getHeight()));
            } else publishHit(null);
        } else publishHit(null);
        for (Active item : visible) maskBehindCaption(plan, item.glyph);
    }

    private void publishHit(CaptionHit hit) {
        if (released || captionBounds == null || java.util.Objects.equals(hit, lastHit)) return;
        CaptionHit previous = lastHit;
        lastHit = hit;
        if (hit == null) {
            captionBounds.accept(Map.of("id", previous.id));
        } else {
            captionBounds.accept(Map.of("id", hit.id, "rect", List.of(hit.left, hit.top, hit.right, hit.bottom),
                    "start", hit.start, "travel", hit.travel));
        }
    }

    private float stageHeight() {
        return getParent() instanceof View stage ? stage.getHeight() : getHeight();
    }

    private float clearTop() { return insetTop * stageHeight() - getTop(); }
    private float clearBottom() { return (1 - insetBottom) * stageHeight() - getTop(); }

    private void maskBehindCaption(Plan plan, Glyph glyph) {
        float y = glyph.getTranslationY();
        boolean covered = glyph.hiddenBySubject
                || (currentCue != null && subtitle != null
                    && y < subtitle.getTranslationY() + subtitle.boxHeight * subtitle.getScaleY()
                    && y + glyph.boxHeight > subtitle.getTranslationY());
        glyph.setAlpha(covered ? 0 : plan.opacity);
    }

    private void retire(int index) {
        Glyph glyph = visible.remove(index).glyph;
        glyph.clear();
        pool.addLast(glyph);
    }

    private void retireAdvanced(int index) {
        Glyph glyph = advancedVisible.valueAt(index);
        advancedVisible.removeAt(index);
        glyph.clear();
        pool.addLast(glyph);
    }

    private void clearAdvancedVisible() {
        advancedAnimating = false;
        advancedBoundary = 0;
        for (int i = advancedVisible.size() - 1; i >= 0; i--) retireAdvanced(i);
    }

    private void clearVisible() {
        motion.reset();
        lastPosition = -1;
        clearGlyphs();
    }

    private void clearGlyphs() {
        for (int i = visible.size() - 1; i >= 0; i--) retire(i);
        clearAdvancedVisible();
        if (subtitle != null) subtitle.clear();
        currentCue = null;
        publishHit(null);
        subtitleBoundary = 0;
    }

    private final class Glyph extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private String[] lines = new String[0];
        private float[] widths = new float[0];
        private float padding, padY, baseline, advance, stroke;
        private int boxWidth, boxHeight, fill, outline;
        private long layerEstimate;
        private boolean caption, hiddenBySubject;

        Glyph(Context context) {
            super(context);
            paint.setStrokeJoin(Paint.Join.ROUND);
            paint.setStrokeCap(Paint.Cap.ROUND);
            setOutlineProvider(null);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
            setFocusable(false);
            setClickable(false);
        }

        void bind(Plan plan, String text, float width, int color, float y) {
            caption = false;
            hiddenBySubject = false;
            lines = new String[] {text};
            widths = new float[] {width};
            configure(plan, plan.textSize, plan.ascent, plan.descent, color);
            setTranslationZ(0f);
            setTranslationY(y - baseline);
            long estimate = (long) boxWidth * boxHeight * 4;
            if (isHardwareAccelerated() && boxWidth <= 2048 && boxHeight <= 512 && layerBytes + estimate <= LAYER_BUDGET) {
                layerEstimate = estimate;
                layerBytes += estimate;
                setLayerType(LAYER_TYPE_HARDWARE, null);
            }
        }

        void bindAdvanced(Plan plan, AdvancedComment item, int layerIndex) {
            caption = false;
            hiddenBySubject = false;
            lines = item.lines;
            widths = item.widths;
            paint.setTypeface(item.typeface);
            paint.setTextSize(item.fontSize);
            boolean halo = isDarkInk(item.color);
            float strokeDp = item.outline
                    ? (halo ? Math.max(1.2f, Math.min(1.6f, item.rawFontSize * 0.05f))
                            : Math.max(1.5f, Math.min(3.0f, item.rawFontSize * 0.08f)))
                    : 0f;
            stroke = strokeDp * plan.density;
            float verticalExtra = Math.max(0f, (item.descent - item.ascent - item.lineHeight) / 2f);
            padding = Math.max(padding(item.fontSize, plan.density), stroke / 2 + plan.density) + verticalExtra;
            padY = padding;
            baseline = padding + (item.lineHeight - item.ascent - item.descent) / 2f;
            advance = item.lineHeight;
            float width = 0;
            for (float value : widths) width = Math.max(width, value);
            boxWidth = Math.max(1, (int) Math.ceil(width + padding * 2));
            boxHeight = Math.max(1, (int) Math.ceil(item.lineHeight * lines.length + padding * 2));
            fill = item.color;
            outline = halo ? 0xc0ffffff : 0xe6000000;
            setPivotX(padding);
            setPivotY(padding);
            setRotation(item.rotateZ);
            setScaleX(item.horizontalScale);
            setScaleY(1f);
            setTranslationZ(1f + layerIndex * 0.001f);
            showBox();
            long estimate = (long) boxWidth * boxHeight * 4;
            if (isHardwareAccelerated() && boxWidth <= 2048 && boxHeight <= 512 && layerBytes + estimate <= LAYER_BUDGET) {
                layerEstimate = estimate;
                layerBytes += estimate;
                setLayerType(LAYER_TYPE_HARDWARE, null);
            }
        }

        void bind(Plan plan, Cue cue) {
            caption = true;
            lines = cue.lines;
            widths = cue.widths;
            configure(plan, plan.subtitleSize, plan.subtitleAscent, plan.subtitleDescent, Color.WHITE);
            setTranslationZ(10f);
            setTranslationX(plan.picture.left + (plan.picture.width - boxWidth) / 2f);
        }

        private void configure(Plan plan, float size, float ascent, float descent, int color) {
            paint.setTypeface(caption ? plan.caption.typeface : plan.typeface);
            paint.setTextSize(size);
            if (caption) {
                stroke = captionStroke(size, plan.density, plan.caption.outline);
                padding = captionPadX(plan.density, stroke);
                padY = captionPadY(plan.density, stroke);
                advance = plan.subtitleLane;
                baseline = padY + (advance - ascent - descent) / 2f;
            } else {
                stroke = Math.max(2 * plan.density, size * .1f) * plan.outline;
                padding = Math.max(padding(size, plan.density), stroke / 2 + plan.density);
                padY = padding;
                advance = plan.laneHeight;
                baseline = padding - ascent;
            }
            float width = 0;
            for (float value : widths) width = Math.max(width, value);
            boxWidth = Math.max(1, (int) Math.ceil(width + padding * 2));
            boxHeight = caption
                    ? Math.max(1, (int) Math.ceil(advance * lines.length + padY * 2))
                    : Math.max(1, (int) Math.ceil(descent - ascent + (lines.length - 1) * advance + padding * 2));
            fill = color;
            outline = Color.luminance(color) < .12f ? Color.WHITE : Color.BLACK;
            showBox();
        }

        private void measureBox() {
            measure(MeasureSpec.makeMeasureSpec(boxWidth, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(boxHeight, MeasureSpec.EXACTLY));
        }

        private void showBox() {
            measureBox();
            layout(0, 0, boxWidth, boxHeight);
            setVisibility(VISIBLE);
            invalidate();
        }

        void clear() {
            if (layerEstimate != 0) { layerBytes -= layerEstimate; layerEstimate = 0; }
            setLayerType(LAYER_TYPE_NONE, null);
            setRotation(0f);
            setScaleX(1f);
            setScaleY(1f);
            setPivotX(0f);
            setPivotY(0f);
            setTranslationZ(0f);
            setAlpha(1f);
            setVisibility(INVISIBLE);
            lines = new String[0];
            widths = new float[0];
        }

        @Override protected void onDraw(Canvas canvas) {
            Plan plan = planState.activePlan();
            if (plan == null) return;
            recordings++;
            if (caption && plan.caption.background != 0) {
                paint.setStyle(Paint.Style.FILL);
                paint.setColor(plan.caption.background);
                float radius = 4 * plan.density;
                canvas.drawRoundRect(0, 0, boxWidth, boxHeight, radius, radius, paint);
            }
            for (int i = 0; i < lines.length; i++) {
                float x = caption ? (boxWidth - widths[i]) / 2f : padding;
                float y = baseline + i * advance;
                if (stroke > 0) {
                    paint.setStyle(Paint.Style.STROKE);
                    paint.setStrokeWidth(stroke);
                    paint.setColor(outline);
                    canvas.drawText(lines[i], x, y, paint);
                }
                paint.setStyle(Paint.Style.FILL);
                paint.setColor(fill);
                canvas.drawText(lines[i], x, y, paint);
            }
        }
    }

    @Override protected void onMeasure(int widthSpec, int heightSpec) {
        setMeasuredDimension(MeasureSpec.getSize(widthSpec), MeasureSpec.getSize(heightSpec));
        for (int i = 0; i < getChildCount(); i++) {
            ((Glyph) getChildAt(i)).measureBox();
        }
    }

    @Override protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        for (int i = 0; i < getChildCount(); i++) {
            Glyph glyph = (Glyph) getChildAt(i);
            glyph.layout(0, 0, glyph.boxWidth, glyph.boxHeight);
        }
        if (changed) placeCaption();
    }

    @Override protected void onSizeChanged(int w, int h, int oldw, int oldh) { requestPlan(); }
    @Override protected void onConfigurationChanged(Configuration config) { super.onConfigurationChanged(config); requestPlan(); }
    private void visibilityChanged() {
        if (!ready || released) return;
        if (!isShown() || getWindowVisibility() != VISIBLE) {
            cancelPlan();
            stopScheduling();
            liveClock.pause(System.nanoTime());
            liveQueue.clear();
            clearVisible();
            rebuild = true;
        } else {
            rebuild = true;
            resumePlanOrTick();
        }
    }
    @Override protected void onVisibilityChanged(View changed, int visibility) { super.onVisibilityChanged(changed, visibility); visibilityChanged(); }
    @Override protected void onWindowVisibilityChanged(int visibility) { super.onWindowVisibilityChanged(visibility); visibilityChanged(); }
    @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); rebuild = true; resumePlanOrTick(); }
    @Override protected void onDetachedFromWindow() { stopScheduling(); cancelPlan(); liveClock.pause(System.nanoTime()); liveQueue.clear(); clearVisible(); rebuild = true; super.onDetachedFromWindow(); }

    record Metrics(int activeComments, int retainedViews, long estimatedLayerBytes, boolean frameScheduled,
                   boolean boundaryScheduled, long clockUpdates, long translations, long textRecordings,
                   int rejected, boolean planReady) {}
    Metrics metrics() {
        Plan current = planState.activePlan();
        return new Metrics(visible.size() + advancedVisible.size(), getChildCount(), layerBytes,
                clockMode.kind() == ClockMode.Kind.ANIMATING_FRAME,
                clockMode.kind() == ClockMode.Kind.WAITING_BOUNDARY,
                ticks, transforms, recordings,
                current == null ? 0 : current.rejected,
                PlanState.isPlanReady(planState));
    }
}
