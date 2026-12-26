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
    private static final int MAX_ACTIVE = 32, MAX_JSON_CHARS = 1_048_576;
    private static final long LAYER_BUDGET = 4 * 1024 * 1024;
    private static native boolean layoutBatch(double[] values);
    private static native int nextMotion(double elapsedMs, long positionMs, float speed, boolean active, double[] state);
    private final Motion motion = new Motion();

    /** Sample the player at most every 50 ms for moving text. Frame timestamps
     * stay in Java. The shared clock sets the correction and expiry limits. */
    static final class Motion {
        // [anchorMs, velocity, limitMs, progressMs, rate, speedUpAtMs]
        private final double[] state = new double[6];
        private long sampledNs;
        private boolean anchored;

        void reset() { anchored = false; }

        double project(long ns, long position, float speed) {
            boolean active = anchored && ns >= sampledNs;
            double age = active ? (ns - sampledNs) / 1_000_000.0 : 0;
            double at = active ? Math.min(state[2], state[0] + age * state[1]) : position;
            if (active && state[4] == speed && (age < 50 || position <= state[3])) return at;
            int status = nextMotion(age, position, speed, active, state);
            if (status < 0) {
                reset();
                return position;
            }
            if (status > 0) {
                anchored = true;
                sampledNs = ns;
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
        record WaitingBoundary(long timeMs) implements ClockMode {
            @Override public Kind kind() { return Kind.WAITING_BOUNDARY; }
        }
    }

    private Player player;
    private PlanState planState = PlanState.None.INSTANCE;
    private ClockMode clockMode = ClockMode.Stopped.INSTANCE;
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
    private long ticks, transforms, recordings, loadDropped;

    private record Draft(long start, String text, int color, float width) {}
    private record Comment(long start, long end, String text, int color,
                           float width, float baseline, float left, float velocity) {}
    private record Cue(long start, long end, String[] lines, float[] widths) {}
    private record CaptionStyle(Typeface typeface, float outline, int background,
                                float lineWidth, float margin) {
        static CaptionStyle from(JSONObject root, int width, int height) {
            JSONObject style = root.optJSONObject("captionStyle");
            if (style == null) style = new JSONObject();
            int weight = bounded(style, "weight", 400, 100, 900);
            int alpha = Math.round(255 * bounded(style, "opacity", 78, 0, 100) / 100f);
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
                        Comment[] comments, Cue[] cues, int rejected) {}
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
        boolean sameSize = right - left == getWidth() && bottom - top == getHeight();
        Crop next = new Crop((double) (left - x) / w, (double) (top - y) / h,
                (double) (right - left) / w, (double) (bottom - top) / h, transform);
        boolean changed = !next.equals(crop);
        crop = next;
        if (changed) planState = PlanState.invalidateMask(planState);
        layout(left, top, right, bottom);
        if (sameSize && changed && subjectKey != 0) requestSubjectMask();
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
        this.draggable = draggable;
        customPosition = custom >= 0 && custom <= 1 ? custom : Float.NaN;
        placement = position;
        insetTop = Float.isFinite(top) ? Math.max(0, Math.min(1, top)) : 0;
        insetBottom = Float.isFinite(bottom) ? Math.max(0, Math.min(1, bottom)) : 0;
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

    private void requestPlan() {
        if (!ready || released) return;
        int ticket = generation.incrementAndGet();
        worker.getQueue().clear();
        main.removeCallbacksAndMessages(this);
        String input = json;
        int width = getWidth(), height = getHeight();
        float density = getResources().getDisplayMetrics().density;
        float fontScale = getResources().getConfiguration().fontScale;
        boolean reserveSubtitles = subtitlesEnabled;
        long key = subjectKey;
        Crop viewport = crop;
        boolean available = canBuildPlan();
        Plan current = planState.activePlan();
        boolean keepRetained = available && current != null
                && current.width == width && current.height == height && current.id == sessionId;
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
            try { next = parse(input, width, height, density, fontScale, reserveSubtitles, ticket); }
            catch (Exception ignored) { next = null; }
            if (generation.get() != ticket || Thread.currentThread().isInterrupted()) return;
            Plan result = next;
            double[] edges = visibilityEdges(result, key, viewport);
            main.postAtTime(() -> {
                if (released || generation.get() != ticket) return;
                Plan previous = planState.activePlan();
                planState = PlanState.completeBuild(planState, ticket, result, key, viewport, edges, subjectKey, crop);
                if (planState.activePlan() != previous) rebuild = true;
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
        double edge = Math.max(padding(false, p.textSize, p.density),
                Math.max(2 * p.density, p.textSize * .1f) * p.outline / 2 + p.density);
        for (int i = 0; i < p.comments.length; i++) {
            Comment c = p.comments[i];
            int j = MASK_HEADER + i * 32;
            batch[j] = c.start;
            batch[j + 1] = c.end;
            batch[j + 2] = (c.left - edge) / p.width;
            batch[j + 3] = c.velocity / p.width;
            batch[j + 4] = (c.width + 2 * edge) / p.width;
            batch[j + 5] = (c.baseline + p.ascent - edge) / p.height;
            batch[j + 6] = (c.baseline + p.descent + edge) / p.height;
        }
        return layoutBatch(batch) ? batch : null;
    }

    private Plan parse(String input, int width, int height, float density, float fontScale,
                       boolean reserveSubtitles, int ticket) throws Exception {
        JSONObject root = new JSONObject(input);
        long id = root.getLong("id");
        JSONObject style = root.optJSONObject("style");
        if (style == null) style = new JSONObject();
        float base = Math.max(16 * density * fontScale,
                Math.min(24 * density * fontScale, height / 22f * fontScale));
        float size = base * bounded(style, "scale", 100, 60, 180) / 100f;
        float lane = size * bounded(style, "lineHeight", 16, 10, 30) / 10f;
        float opacity = bounded(style, "opacity", 100, 0, 100) / 100f;
        float outline = bounded(style, "outline", 15, 0, 50) / 15f;
        Typeface face = Typeface.create(Typeface.DEFAULT, bounded(style, "weight", 600, 100, 900), false);
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        JSONArray ds = root.optJSONArray("danmaku"), ss = root.optJSONArray("subtitles");
        ArrayList<Cue> cues = new ArrayList<>();
        float scale = Math.max(80, Math.min(140, root.optInt("captionScale", 100))) / 100f;
        float subtitleSize = base * 1.1f * scale, subtitleLane = base * 1.45f * scale;
        CaptionStyle caption = CaptionStyle.from(root, width, height);
        paint.setTypeface(caption.typeface);
        paint.setTextSize(subtitleSize);
        Paint.FontMetrics sm = paint.getFontMetrics();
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
        float captionTop = lines == 0 ? height : height - subtitleLane * lines - subtitleSize * .23f
                + sm.ascent - padding(true, subtitleSize, density) - caption.margin;
        paint.setTypeface(face);
        paint.setTextSize(size);
        Paint.FontMetrics metrics = paint.getFontMetrics();
        float edge = Math.max(padding(false, size, density),
                Math.max(2 * density, size * .1f) * outline / 2 + density);
        float step = Math.max(lane, (float) Math.ceil(metrics.descent - metrics.ascent + edge * 2));
        float area = height * bounded(style, "area", 50, 10, 100) / 100f;
        ArrayList<JSONObject> ordered = new ArrayList<>();
        if (ds != null && opacity > 0) for (int i = 0; i < Math.min(ds.length(), 800); i++) {
            ordered.add(ds.getJSONObject(i));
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
        return new Plan(id, width, height, density, size, lane, face, outline, opacity, metrics.ascent, metrics.descent,
                subtitleSize, subtitleLane, sm.ascent, sm.descent, caption, maximum, comments.toArray(new Comment[0]),
                cues.toArray(new Cue[0]), measured.size() - comments.size());
    }

    private static int bounded(JSONObject style, String key, int fallback, int low, int high) {
        return Math.max(low, Math.min(high, style.optInt(key, fallback)));
    }

    private static String limited(String text, int maximum) {
        int end = Math.min(maximum, text.length());
        if (end > 0 && end < text.length() && Character.isHighSurrogate(text.charAt(end - 1))) end--;
        return text.substring(0, end);
    }

    private static float padding(boolean caption, float size, float density) {
        float edge = Math.max(2 * density, size * .1f) + 2 * density;
        return caption ? Math.max(8 * density, edge) : edge;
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

    private void tick(long frameNs) {
        if (!ready || released) return;
        stopScheduling();
        Plan plan = planState.activePlan();
        if (!drawable(plan)) { clearVisible(); rebuild = true; return; }
        ticks++;
        long now = Math.max(0, player.getCurrentPosition());
        if (lastPosition > now || (lastPosition >= 0 && now - lastPosition > 1000)) rebuild = true;
        lastPosition = now;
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
            if (visible.size() == MAX_ACTIVE) { loadDropped++; continue; }
            Glyph glyph = pool.pollFirst();
            if (glyph == null) { glyph = new Glyph(getContext()); addView(glyph, new LayoutParams(0, 0)); }
            glyph.bind(plan, c.text, c.width, c.color, c.baseline);
            maskBehindCaption(plan, glyph);
            visible.add(new Active(c, glyph, cursor - 1));
        }
        if (subtitlesEnabled && now >= subtitleBoundary) syncSubtitle(plan, now);
        boolean playing = player.isPlaying();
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
                projected = motion.project(frameNs, now, player.getPlaybackParameters().speed);
            }
            float x = c.left + (float) Math.max(0, (projected < 0 ? now : projected) - c.start) * c.velocity;
            float translated = x - item.glyph.padding;
            if (Float.compare(item.glyph.getTranslationX(), translated) != 0) {
                item.glyph.setTranslationX(translated);
                transforms++;
            }
            moving |= c.velocity != 0 && item.glyph.getAlpha() > 0;
        }
        if (subtitlesEnabled) next = Math.min(next, subtitleBoundary);
        if (!playing) return;
        if (moving) {
            clockMode = ClockMode.AnimatingFrame.INSTANCE;
            choreographer.postFrameCallback(frame);
        } else if (next != Long.MAX_VALUE) {
            float rate = Math.max(.1f, player.getPlaybackParameters().speed);
            long delay = Math.max(1, (long) Math.min(Long.MAX_VALUE / 2.0, Math.ceil((next - now) / (double) rate)));
            clockMode = new ClockMode.WaitingBoundary(next);
            main.postDelayed(boundary, delay);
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
            float h = plan.height;
            float top = Math.max(0, clearTop());
            float bottom = Math.max(0, h - clearBottom());
            float scale = Math.max(.6f, Math.min(1f, (h - top - bottom) / subtitle.boxHeight));
            float height = subtitle.boxHeight * scale;
            float travel = Math.max(0, h - height - 2 * plan.caption.margin);
            float target = Float.isFinite(customPosition) ? plan.caption.margin + travel * customPosition : switch (placement) {
                case "top" -> h * .05f + plan.caption.margin;
                case "raised" -> h * .78f - height - plan.caption.margin;
                default -> h - plan.subtitleLane * currentCue.lines.length - plan.subtitleSize * .23f - subtitle.baseline - plan.caption.margin;
            };
            float limit = Math.max(0, h - bottom - height);
            subtitle.setPivotX(subtitle.boxWidth / 2f);
            subtitle.setPivotY(0);
            subtitle.setScaleX(scale);
            subtitle.setScaleY(scale);
            subtitle.setTranslationY(Math.min(limit, Math.max(target, top)));
            if (draggable && travel > 1 && getParent() instanceof View stage
                    && stage.getWidth() > 0 && stage.getHeight() > 0) {
                float x = getLeft() + subtitle.getTranslationX() + subtitle.boxWidth * (1 - scale) / 2;
                float y = getTop() + subtitle.getTranslationY();
                float start = (subtitle.getTranslationY() - plan.caption.margin) / travel;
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
        boolean covered = glyph.hiddenBySubject || y < clearTop() || y + glyph.boxHeight > clearBottom()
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

    private void clearVisible() {
        motion.reset();
        for (int i = visible.size() - 1; i >= 0; i--) retire(i);
        if (subtitle != null) subtitle.clear();
        currentCue = null;
        publishHit(null);
        subtitleBoundary = 0;
        lastPosition = -1;
    }

    private final class Glyph extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private String[] lines = new String[0];
        private float[] widths = new float[0];
        private float padding, baseline, advance, stroke;
        private int boxWidth, boxHeight, fill, outline;
        private long layerEstimate;
        private boolean caption, hiddenBySubject;

        Glyph(Context context) {
            super(context);
            paint.setStrokeJoin(Paint.Join.ROUND);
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
            setTranslationY(y - baseline);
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
            float width = 0;
            for (float value : widths) width = Math.max(width, value);
            setTranslationX((plan.width - width) / 2 - padding);
        }

        private void configure(Plan plan, float size, float ascent, float descent, int color) {
            paint.setTypeface(caption ? plan.caption.typeface : plan.typeface);
            paint.setTextSize(size);
            stroke = Math.max(2 * plan.density, size * .1f) * (caption ? plan.caption.outline : plan.outline);
            padding = Math.max(padding(caption, size, plan.density), stroke / 2 + plan.density);
            baseline = padding - ascent;
            advance = caption ? plan.subtitleLane : plan.laneHeight;
            float width = 0;
            for (float value : widths) width = Math.max(width, value);
            boxWidth = Math.max(1, (int) Math.ceil(width + padding * 2));
            boxHeight = Math.max(1, (int) Math.ceil(descent - ascent + (lines.length - 1) * advance + padding * 2));
            fill = color;
            outline = Color.luminance(color) < .12f ? Color.WHITE : Color.BLACK;
            setVisibility(VISIBLE);
            requestLayout();
            invalidate();
        }

        void clear() {
            if (layerEstimate != 0) { layerBytes -= layerEstimate; layerEstimate = 0; }
            setLayerType(LAYER_TYPE_NONE, null);
            setVisibility(INVISIBLE);
            lines = new String[0];
            widths = new float[0];
        }

        @Override protected void onDraw(Canvas canvas) {
            Plan plan = planState.activePlan();
            if (plan == null) return;
            recordings++;
            for (int i = 0; i < lines.length; i++) {
                float x = caption ? (boxWidth - widths[i]) / 2 : padding;
                float y = baseline + i * advance;
                if (caption) {
                    paint.setStyle(Paint.Style.FILL);
                    paint.setColor(plan.caption.background);
                    canvas.drawRoundRect(x - padding, y + plan.subtitleAscent - padding / 2,
                            x + widths[i] + padding, y + plan.subtitleDescent + padding / 2,
                            4 * plan.density, 4 * plan.density, paint);
                }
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
            Glyph glyph = (Glyph) getChildAt(i);
            glyph.measure(MeasureSpec.makeMeasureSpec(glyph.boxWidth, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(glyph.boxHeight, MeasureSpec.EXACTLY));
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
    @Override protected void onDetachedFromWindow() { stopScheduling(); cancelPlan(); clearVisible(); rebuild = true; super.onDetachedFromWindow(); }

    record Metrics(int activeComments, int retainedViews, long estimatedLayerBytes, boolean frameScheduled,
                   boolean boundaryScheduled, long clockUpdates, long translations, long textRecordings,
                   long loadDropped, int rejected, boolean planReady) {}
    Metrics metrics() {
        Plan current = planState.activePlan();
        return new Metrics(visible.size(), getChildCount(), layerBytes,
                clockMode.kind() == ClockMode.Kind.ANIMATING_FRAME,
                clockMode.kind() == ClockMode.Kind.WAITING_BOUNDARY,
                ticks, transforms, recordings, loadDropped,
                current == null ? 0 : current.rejected,
                PlanState.isPlanReady(planState));
    }
}
