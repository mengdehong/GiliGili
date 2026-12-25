package io.github.giligili;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.ComponentCallbacks2;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Rect;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.View;
import android.widget.FrameLayout;
import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.VideoSize;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.datasource.HttpDataSource;
import androidx.media3.exoplayer.DefaultLoadControl;
import androidx.media3.exoplayer.ExoPlaybackException;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.analytics.AnalyticsListener;
import androidx.media3.exoplayer.hls.HlsManifest;
import androidx.media3.exoplayer.source.ClippingMediaSource;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.exoplayer.source.MediaSource;
import androidx.media3.exoplayer.source.MergingMediaSource;
import com.longbridge.nsh.NshComponent;
import com.longbridge.nsh.NshComponentContext;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.HashSet;
import java.util.Set;
import java.net.URI;
import java.net.URISyntaxException;

@UnstableApi
public final class VideoSurface implements NshComponent, Application.ActivityLifecycleCallbacks, ComponentCallbacks2 {
    public static final String NAME = "giligili.video";
    private static final AudioAttributes MEDIA_AUDIO = new AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build();
    interface Events {
        void emit(String name, Map<String, Object> data);
    }
    private final Events events;
    private final Context context;
    private final Application application;
    private final PlaybackLifecycle lifecycle;
    private SystemPlayback systemPlayback;
    private final Stage stage;
    private final VideoOutput output;
    private PictureTransform orientation = PictureTransform.IDENTITY;
    private final VideoOverlay overlay;
    private boolean danmakuEnabled = true;
    private boolean subtitlesEnabled = true;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable progress = this::tick;
    private final Runnable releasePaused = this::onHostPause;
    enum StopAction { PAUSE_ACTIVE_LISTENING, RELEASE }
    sealed interface PlaybackState permits PlaybackState.Idle, PlaybackState.Active,
            PlaybackState.FallbackDraining, PlaybackState.RetryScheduled,
            PlaybackState.AudioEnded, PlaybackState.Failed, PlaybackState.Destroyed {
        enum Kind { IDLE, ACTIVE, FALLBACK_DRAINING, RETRY_SCHEDULED, AUDIO_ENDED, FAILED, DESTROYED }
        Kind kind();
        final class Idle implements PlaybackState {
            static final Idle INSTANCE = new Idle();
            private Idle() {}
            @Override public Kind kind() { return Kind.IDLE; }
        }
        final class Active implements PlaybackState {
            final Player player;
            final long token;
            final DecodeStats stats;
            Runnable pendingFirstFrame;
            ListeningService.Session listening;
            boolean releasePending;
            Active(Player player, long token, DecodeStats stats) {
                this.player = player;
                this.token = token;
                this.stats = stats;
            }
            boolean listeningActive() { return listening != null && listening.active(); }
            @Override public Kind kind() { return Kind.ACTIVE; }
        }
        record FallbackDraining(long token, long deadline) implements PlaybackState {
            @Override public Kind kind() { return Kind.FALLBACK_DRAINING; }
        }
        record RetryScheduled(long token, long deadline, Runnable task) implements PlaybackState {
            @Override public Kind kind() { return Kind.RETRY_SCHEDULED; }
        }
        final class AudioEnded implements PlaybackState {
            static final AudioEnded INSTANCE = new AudioEnded();
            private AudioEnded() {}
            @Override public Kind kind() { return Kind.AUDIO_ENDED; }
        }
        record Failed(String message) implements PlaybackState {
            @Override public Kind kind() { return Kind.FAILED; }
        }
        final class Destroyed implements PlaybackState {
            static final Destroyed INSTANCE = new Destroyed();
            private Destroyed() {}
            @Override public Kind kind() { return Kind.DESTROYED; }
        }
    }
    private PlaybackState playback = PlaybackState.Idle.INSTANCE;
    private boolean compatibility;
    private Source source;
    private long generation;
    private long mediaIdentity;
    private long externalSeekRevision;
    private long positionMs;
    private long openedAt;
    private long durationMs;
    private boolean durationEstimated = true;
    private long bufferedMs;
    private long firstFrameMs = -1;
    private long droppedFrames;
    private long renderedFrames;
    private long audioBuffers;
    private int retryCount;
    private long retryStartedAt;
    private long lastLiveRejoin;
    private final Set<Integer> attemptedCandidates = new HashSet<>();
    private static final long LIVE_ATTEMPT_MS = 10_000;
    private static final long LIVE_TRANSPORT_MS = 20_000;
    private String audioDecoder = "";
    private String errorCategory = "";
    private boolean videoFailure;
    private int errorCode;
    private int candidate;
    private int width;
    private int height;
    private float pixelRatio = 1;
    private int pictureFit;
    private static native long pictureSize(int fit, int width, int height, int sourceWidth, int sourceHeight);
    private float rate = 1;
    private float heldRate;
    private float volume = 1;
    private final WindowLight light = new WindowLight();
    private int requestedLight;
    private int systemLight;
    private boolean lightScheduled;
    private long lightQuery;
    private final Runnable applyLight = this::updateLight;
    private boolean muted;
    private boolean firstFrame, audioReady;
    private boolean desiredPlaying;
    private boolean foreground;
    private boolean attached;
    private String decoder = "";

    public static void install(Application application) { PlaybackLifecycle.install(application); }

    public VideoSurface(NshComponentContext context) {
        this(context.getContext(), context::emit);
    }

    VideoSurface(Context context, Events events) {
        androidx.media3.common.util.Log.setLogLevel(androidx.media3.common.util.Log.LOG_LEVEL_OFF);
        this.events = events;
        this.context = context;
        application = (Application) this.context.getApplicationContext();
        lifecycle = PlaybackLifecycle.install(application);
        lifecycle.add(this);
        foreground = lifecycle.resumed(activity());
        stage = new Stage(this.context);
        stage.setBackgroundColor(Color.BLACK);
        output = new VideoOutput(stage);
        overlay = new VideoOverlay(this.context);
        overlay.onCaptionBounds(bounds -> events.emit("captionBounds", bounds));
        stage.addView(overlay, new FrameLayout.LayoutParams(-1, -1));
        stage.addOnAttachStateChangeListener(new View.OnAttachStateChangeListener() {
            @Override public void onViewAttachedToWindow(View view) {
                attached = true;
                open();
            }
            @Override public void onViewDetachedFromWindow(View view) {
                attached = false;
                release();
            }
        });
        application.registerActivityLifecycleCallbacks(this);
        application.registerComponentCallbacks(this);
    }

    @Override public View view() { return stage; }

    @Override public void setProp(String name, Object value) {
        if (destroyed()) return;
        switch (name) {
            case "volume" -> { setVolume(value); return; }
            case "windowBrightness" -> {
                requestedLight = value instanceof Number n && Double.isFinite(n.doubleValue())
                        ? Math.max(0, Math.min(100, n.intValue())) : 0;
                if (requestedLight == 0) releaseLight();
                else if (!lightScheduled && attached && foreground && !destroyed()) {
                    lightScheduled = true;
                    stage.postOnAnimation(applyLight);
                }
                return;
            }
            case "pictureTransform" -> {
                PictureTransform next = PictureTransform.read(value);
                if (!orientation.equals(next)) {
                    orientation = next;
                    updateOutput();
                }
                return;
            }
            case "pictureFit" -> {
                int fit = value instanceof Number n ? n.intValue() : 0;
                if (fit != pictureFit) {
                    pictureFit = fit;
                    stage.requestLayout();
                }
                return;
            }
            case "overlay" -> { overlay.setTimeline(value instanceof String text ? text : ""); return; }
            case "subjects" -> { overlay.setSubjects(value instanceof Number key ? key.longValue() : 0); return; }
            case "danmaku" -> { danmakuEnabled = !Boolean.FALSE.equals(value); overlay.setEnabled(danmakuEnabled, subtitlesEnabled); return; }
            case "subtitles" -> { subtitlesEnabled = !Boolean.FALSE.equals(value); overlay.setEnabled(danmakuEnabled, subtitlesEnabled); return; }
            case "captionLayout" -> {
                if (value instanceof Map<?, ?> params) {
                    overlay.setCaptionLayout(String.valueOf(params.get("position")),
                            params.get("top") instanceof Number top ? top.floatValue() : 0,
                            params.get("bottom") instanceof Number bottom ? bottom.floatValue() : 0,
                            params.get("custom") instanceof Number fraction ? fraction.floatValue() : Float.NaN,
                            Boolean.TRUE.equals(params.get("draggable")));
                }
                return;
            }
            case "source" -> {}
            default -> { return; }
        }
        if (value == null) {
            release();
            playback = PlaybackState.Idle.INSTANCE;
            source = null;
            updateOutput();
            overlay.setSessionId(-1);
            return;
        }
        try {
            Source next = parse(value);
            if (source != null && source.sameMedia(next)) { source = next; updateSystem(false); return; }
            release();
            playback = PlaybackState.Idle.INSTANCE;
            source = next;
            compatibility = false;
            mediaIdentity++;
            foreground = lifecycle.resumed(activity()) || lifecycle.keepPlaying(activity(), this);
            updateOutput();
            overlay.setSessionId(next.id);
            candidate = 0;
            positionMs = next.segments.isEmpty() ? next.position : Math.min(next.position, next.segmentDuration());
            desiredPlaying = next.playing && foreground;
            rate = next.rate;
            muted = next.muted;
            firstFrame = audioReady = false;
            firstFrameMs = -1;
            droppedFrames = renderedFrames = audioBuffers = 0;
            retryCount = 0;
            retryStartedAt = 0;
            lastLiveRejoin = 0;
            attemptedCandidates.clear();
            errorCode = 0;
            errorCategory = "";
            videoFailure = false;
            audioDecoder = "";
            durationMs = next.segmentDuration();
            durationEstimated = true;
            bufferedMs = 0;
            decoder = "";
            width = height = 0;
            open();
        } catch (IllegalArgumentException e) {
            release();
            playback = PlaybackState.Idle.INSTANCE;
            source = null;
            updateOutput();
            overlay.setSessionId(-1);
            Map<String, Object> status = new HashMap<>();
            Object id = value instanceof Map<?, ?> map ? map.get("id") : null;
            status.put("id", id instanceof Number ? ((Number) id).longValue() : 0L);
            status.put("phase", "error");
            status.put("playing", false);
            status.put("positionMs", 0L);
            status.put("durationMs", 0L);
            status.put("bufferedMs", 0L);
            status.put("speed", 1.0);
            status.put("width", 0);
            status.put("height", 0);
            status.put("firstFrame", false);
            status.put("errorCategory", "invalid_source");
            status.put("errorCode", 0);
            StackTraceElement[] origin = e.getStackTrace();
            String at = origin.length == 0 ? "" : origin[0].getMethodName() + "." + origin[0].getLineNumber();
            android.util.Log.i("GiliGiliMedia", "error category=invalid_source at=" + at);
            status.put("error", "播放地址或参数无效，请重新打开视频。");
            events.emit("status", status);
        }
    }

    @Override public void command(String name, Object args) {
        if (destroyed() || source == null) return;
        if (source.live && switch (name) {
            case "seek", "forward", "rewind", "rate", "hold" -> true;
            default -> false;
        }) return;
        switch (name) {
            case "backgroundAudio" -> {
                if (args instanceof Number id && id.longValue() == source.id) toggleListening();
                return;
            }
            case "statistics" -> {
                if (args instanceof Number request && foreground && attached) statistics(request.longValue());
                return;
            }
            case "previous", "next" -> {
                if (!canNavigate() || !("next".equals(name) ? source.next : source.previous)) return;
                events.emit("skip", Map.of("id", source.id, "direction", name));
                return;
            }
            case "play" -> desiredPlaying = foreground || listeningActive();
            case "pause" -> desiredPlaying = false;
            case "stop" -> {
                desiredPlaying = false;
                switch (stopAction(foreground, playback.kind(), listeningActive())) {
                    case PAUSE_ACTIVE_LISTENING -> {
                        PlaybackState.Active active = (PlaybackState.Active) playback;
                        stopListening();
                        active.player.pause();
                        schedule();
                    }
                    case RELEASE -> release();
                }
                emit();
                return;
            }
            case "toggle" -> {
                Player current = activePlayer();
                desiredPlaying = (foreground || listeningActive())
                        && !togglePlayRequested(playback.kind(), playRequested(current), desiredPlaying);
            }
            case "forward", "rewind" -> {
                Player current = activePlayer();
                long position = current == null ? positionMs : current.getCurrentPosition();
                command("seek", position + ("forward".equals(name) ? source.stepMs : -source.stepMs));
                return;
            }
            case "seek" -> {
                if (!(args instanceof Number number) || !Double.isFinite(number.doubleValue())) return;
                positionMs = Math.max(0, number.longValue());
                switch (playback.kind()) {
                    case AUDIO_ENDED -> {
                        if (foreground) {
                            playback = PlaybackState.Idle.INSTANCE;
                            open();
                        }
                    }
                    case ACTIVE -> {
                        Player current = ((PlaybackState.Active) playback).player;
                        long duration = current.getDuration();
                        if (duration != C.TIME_UNSET) positionMs = Math.min(positionMs, duration);
                        current.seekTo(positionMs);
                    }
                    case IDLE, FALLBACK_DRAINING, RETRY_SCHEDULED, FAILED, DESTROYED -> {}
                }
            }
            case "rate" -> {
                if (!(args instanceof Number number) || !validRate(number.doubleValue())) return;
                rate = number.floatValue();
                heldRate = 0;
                Player current = activePlayer();
                if (current != null) current.setPlaybackSpeed(rate);
            }
            case "hold" -> {
                if (!(args instanceof Number number)) return;
                float next = number.floatValue();
                Player current = activePlayer();
                if (next != 0 && (!validRate(next) || !foreground || current == null || !current.isPlaying())) return;
                if (heldRate == next) return;
                heldRate = next;
                if (current != null) current.setPlaybackSpeed(next == 0 ? rate : next);
                return;
            }
            case "volume" -> { setVolume(args); return; }
            case "mute" -> {
                if (!(args instanceof Boolean next)) return;
                muted = next;
                applyAudio();
                return;
            }
            default -> { return; }
        }
        if (source.live && (!desiredPlaying || (playback instanceof PlaybackState.Active active
                && active.player.getPlaybackState() == Player.STATE_ENDED))) {
            release(!desiredPlaying && lifecycle.keepPlaying(activity(), this));
            positionMs = 0;
            firstFrame = false;
        }
        if (desiredPlaying) {
            boolean shouldOpen = switch (playback.kind()) {
                case IDLE -> {
                    if (source.live) {
                        retryCount = 0;
                        retryStartedAt = 0;
                        attemptedCandidates.clear();
                    }
                    yield true;
                }
                case AUDIO_ENDED -> {
                    positionMs = 0;
                    if (source.live) {
                        retryCount = 0;
                        retryStartedAt = 0;
                        attemptedCandidates.clear();
                    }
                    playback = PlaybackState.Idle.INSTANCE;
                    yield true;
                }
                case FAILED -> {
                    candidate = 0;
                    retryCount = 0;
                    retryStartedAt = 0;
                    attemptedCandidates.clear();
                    playback = PlaybackState.Idle.INSTANCE;
                    yield true;
                }
                case ACTIVE, FALLBACK_DRAINING, RETRY_SCHEDULED, DESTROYED -> false;
            };
            if (shouldOpen) open();
        }
        if (playback instanceof PlaybackState.Active active) {
            applyPlayback(active.player, desiredPlaying);
            if (systemPlayback != null && "seek".equals(name)) updateSystem(true);
        }
        emit();
        schedule();
    }

    static StopAction stopAction(boolean foreground, PlaybackState.Kind kind, boolean listeningActive) {
        return switch (kind) {
            case ACTIVE -> foreground && listeningActive ? StopAction.PAUSE_ACTIVE_LISTENING : StopAction.RELEASE;
            case IDLE, FALLBACK_DRAINING, RETRY_SCHEDULED, AUDIO_ENDED, FAILED, DESTROYED -> StopAction.RELEASE;
        };
    }

    static boolean canOpen(PlaybackState.Kind kind) {
        return switch (kind) {
            case IDLE -> true;
            case ACTIVE, FALLBACK_DRAINING, RETRY_SCHEDULED, AUDIO_ENDED, FAILED, DESTROYED -> false;
        };
    }

    static boolean togglePlayRequested(PlaybackState.Kind kind, boolean activePlayRequested, boolean desiredPlaying) {
        return switch (kind) {
            case ACTIVE -> activePlayRequested;
            case FALLBACK_DRAINING, RETRY_SCHEDULED -> desiredPlaying;
            case IDLE, AUDIO_ENDED, FAILED, DESTROYED -> false;
        };
    }

    static boolean canFinishFallback(PlaybackState state, long callbackToken, long currentGeneration) {
        return state instanceof PlaybackState.FallbackDraining draining
                && draining.token() == callbackToken && callbackToken == currentGeneration;
    }

    static boolean activeForMemoryPressure(PlaybackState.Kind kind) {
        return switch (kind) {
            case ACTIVE, FALLBACK_DRAINING, RETRY_SCHEDULED -> true;
            case IDLE, AUDIO_ENDED, FAILED, DESTROYED -> false;
        };
    }

    private boolean destroyed() { return playback.kind() == PlaybackState.Kind.DESTROYED; }
    private PlaybackState.Active activeSession() { return playback instanceof PlaybackState.Active active ? active : null; }
    private Player activePlayer() { return playback instanceof PlaybackState.Active active ? active.player : null; }
    private boolean releasePending() { return playback instanceof PlaybackState.Active active && active.releasePending; }

    static boolean playRequested(Player player) {
        return player != null && player.getPlaybackState() != Player.STATE_ENDED && player.getPlayWhenReady();
    }

    static void applyPlayback(Player player, boolean play) {
        if (play && player.getPlaybackState() == Player.STATE_ENDED) player.seekTo(0);
        player.setPlayWhenReady(play);
    }

    ListeningService.Session listeningSession() {
        return playback instanceof PlaybackState.Active active ? active.listening : null;
    }
    private boolean listeningActive() {
        return playback instanceof PlaybackState.Active active && active.listeningActive();
    }

    private void toggleListening() {
        Activity host = activity();
        if (host == null || !lifecycle.resumed(host) || !foreground || !attached
                || !source.audioOnly() || !ListeningService.supported(host)) return;
        if (!(playback instanceof PlaybackState.Active active)) {
            listeningFailed();
            return;
        }
        if (active.listening != null) {
            stopListening();
            emit();
            return;
        }
        if (systemPlayback == null || !active.player.isPlaying()) {
            listeningFailed();
            return;
        }
        active.listening = new ListeningService.Session(lifecycle.newAudioTicket(), this,
                active.player, systemPlayback, source.local);
        if (!active.listening.start(application)) listeningStopped(active.listening, true);
    }

    private void listeningFailed() {
        events.emit("backgroundUnavailable", Map.of("id", source.id));
    }

    private void stopListening() {
        if (!(playback instanceof PlaybackState.Active active) || active.listening == null) return;
        ListeningService.Session session = active.listening;
        active.listening = null;
        session.close();
    }

    boolean canStartListening(ListeningService.Session session) {
        return playback instanceof PlaybackState.Active active && active.listening == session
                && attached && foreground && lifecycle.resumed(activity())
                && active.player == session.player && active.player.isPlaying();
    }

    void listeningStarted(ListeningService.Session session) {
        if (!(playback instanceof PlaybackState.Active active) || active.listening != session) {
            session.close();
            return;
        }
        emit();
    }

    void listeningStopped(ListeningService.Session session, boolean failed) {
        if (!(playback instanceof PlaybackState.Active active) || active.listening != session) return;
        active.listening = null;
        if (!foreground) {
            desiredPlaying = false;
            release();
        }
        emit();
        if (failed) listeningFailed();
    }

    public void onHostPause() {
        if (destroyed()) return;
        Activity host = activity();
        if (listeningActive() && host != null && !host.isDestroyed() && !host.isFinishing()) {
            if (foreground) {
                foreground = false;
                releaseLight();
                emit();
                schedule();
            }
            return;
        }
        if (!foreground && !releasePending() && listeningSession() == null) return;
        foreground = false;
        desiredPlaying = false;
        release();
        emit();
    }

    private void pauseForTransition() {
        if (destroyed() || !foreground) return;
        if (source == null || source.live || !(playback instanceof PlaybackState.Active active)) {
            onHostPause();
            return;
        }
        foreground = false;
        desiredPlaying = false;
        active.releasePending = true;
        handler.removeCallbacks(progress);
        stage.setKeepScreenOn(false);
        active.player.pause();
        emit();
        handler.post(releasePaused);
    }

    private void cancelPendingRelease() {
        if (playback instanceof PlaybackState.Active active && active.releasePending) {
            handler.removeCallbacks(releasePaused);
            active.releasePending = false;
        }
    }

    public void onHostResume() {
        if (destroyed()) return;
        boolean retained = releasePending();
        cancelPendingRelease();
        foreground = true;
        updateOutput();
        switch (playback.kind()) {
            case IDLE -> {
                open();
                updateSystem(false);
            }
            case ACTIVE -> {
                refreshLight();
                emit();
                if (!retained) schedule();
            }
            case AUDIO_ENDED -> emit();
            case FALLBACK_DRAINING, RETRY_SCHEDULED, FAILED -> updateSystem(false);
            case DESTROYED -> {}
        }
    }

    private void open() {
        open(0);
    }

    private void open(long liveDeadline) {
        try {
            openPlayer(liveDeadline);
        } catch (RuntimeException e) {
            release();
            errorCategory = "initialization";
            errorCode = 0;
            android.util.Log.i("GiliGiliMedia", "error category=initialization");
            playback = new PlaybackState.Failed("无法初始化播放器，请重新打开视频。");
            emit();
        }
    }

    private float outputVolume(Player target) {
        if (muted || volume <= 0) return 0;
        return target instanceof MpvPlayer || source == null
                ? volume : source.output().adjust(volume);
    }

    private void setVolume(Object value) {
        if (!(value instanceof Number n) || !Double.isFinite(n.doubleValue())) return;
        float next = Math.max(0, Math.min(1, n.floatValue()));
        if (volume == next) return;
        boolean edge = (volume == 0) != (next == 0);
        volume = next;
        Player current = activePlayer();
        if (current == null || muted) return;
        if (edge) applyAudio();
        else current.setVolume(outputVolume(current));
    }

    private boolean hasDisplayControl() {
        Activity host = activity();
        return !destroyed() && attached && foreground && host != null && activePlayer() != null
                && lifecycle.resumed(host) && !host.isInPictureInPictureMode() && stage.hasWindowFocus()
                && source != null && !source.live && !source.audioOnly()
                && (context.getResources().getConfiguration().uiMode & Configuration.UI_MODE_TYPE_MASK)
                != Configuration.UI_MODE_TYPE_TELEVISION;
    }

    private void updateLight() {
        lightScheduled = false;
        if (requestedLight > 0 && hasDisplayControl()) light.apply(activity().getWindow(), requestedLight);
        else light.restore();
    }

    private void refreshLight() {
        if (!hasDisplayControl()) { releaseLight(); return; }
        if (lightScheduled) stage.removeCallbacks(applyLight);
        updateLight();
        long query = ++lightQuery;
        WindowLight.read(application, level -> {
            if (query != lightQuery || !hasDisplayControl() || systemLight == level) return;
            systemLight = level;
            emit();
        });
    }

    private void releaseLight() {
        ++lightQuery;
        if (lightScheduled) stage.removeCallbacks(applyLight);
        lightScheduled = false;
        light.restore();
    }

    private void applyAudio() {
        Player current = activePlayer();
        if (current == null) return;
        boolean audible = !muted && volume > 0;
        if (current instanceof MpvPlayer) {
            current.setVolume(audible ? volume : 0);
            emit();
            return;
        }
        if (!audible) current.setVolume(0);
        current.setAudioAttributes(MEDIA_AUDIO, audible);
        if (audible) current.setVolume(outputVolume(current));
        emit();
    }

    private void openPlayer(long liveDeadline) {
        if (!canOpen(playback.kind()) || source == null || !foreground || !attached) return;
        if (source.live && !desiredPlaying) { emit(); return; }
        final long token = ++generation;
        final long deadline = source.live && liveDeadline == 0
                ? SystemClock.elapsedRealtime() + LIVE_TRANSPORT_MS : liveDeadline;
        attemptedCandidates.add(candidate);
        firstFrame = audioReady = false;
        firstFrameMs = -1;
        decoder = audioDecoder = "";
        openedAt = SystemClock.elapsedRealtime();
        boolean nativePlayback = !compatibility && source.limitMs == 0
                && source.video.stream().allMatch(VideoSurface::supportedUri)
                && source.audio.stream().allMatch(VideoSurface::supportedUri) && MpvPlayer.available();
        int bufferMs = source.output().customBuffer() ? source.output().seconds() * 1000 : 16000;
        Player current = nativePlayback
                ? new MpvPlayer(application, source, candidate, positionMs, desiredPlaying, rate, muted ? 0 : volume)
                : new ExoPlayer.Builder(context)
                .setWakeMode(C.WAKE_MODE_NONE)
                .setAudioAttributes(MEDIA_AUDIO, !muted && volume > 0)
                .setHandleAudioBecomingNoisy(source.pauseOnDisconnect)
                .setLoadControl(new DefaultLoadControl.Builder()
                        .setBufferDurationsMs(Math.min(5000, bufferMs), bufferMs, 700, 1500)
                        .setTargetBufferBytes(source.output().mib() * 1024 * 1024)
                        .setPrioritizeTimeOverSizeThresholds(false).build())
                .build();
        DecodeStats activeStats = nativePlayback ? null : new DecodeStats();
        PlaybackState.Active active = new PlaybackState.Active(current, token, activeStats);
        playback = active;
        refreshLight();
        if (current instanceof ExoPlayer exo) exo.addAnalyticsListener(activeStats);
        overlay.attach(source.audioOnly() ? null : current);
        overlay.setActive(!source.audioOnly());
        current.addListener(new Player.Listener() {
            private boolean live() { return playback == active && active.token == generation; }
            @Override public void onEvents(Player ignored, Player.Events changes) {
                if (!live()) return;
                if (current instanceof MpvPlayer mpv) {
                    decoder = mpv.decoder();
                    audioDecoder = mpv.audioDecoder();
                }
                desiredPlaying = playRequested(current);
                if (heldRate == 0) rate = current.getPlaybackParameters().speed;
                if (changes.contains(Player.EVENT_TIMELINE_CHANGED)) durationEstimated = LocalMedia.estimated(current.getCurrentTimeline());
                if (current.getPlaybackState() == Player.STATE_READY) {
                    audioReady = source.audioOnly();
                    errorCategory = "";
                    errorCode = 0;
                    videoFailure = false;
                }
                updateSystem(changes.contains(Player.EVENT_POSITION_DISCONTINUITY));
                stage.setKeepScreenOn(!source.audioOnly() && current.isPlaying());
                if (active.listening != null) {
                    if (current.getPlaybackState() == Player.STATE_ENDED) {
                        stopListening();
                        if (!foreground) {
                            emit();
                            handler.post(() -> {
                                if (live() && !foreground && !listeningActive()) {
                                    release();
                                    emit();
                                }
                            });
                            return;
                        }
                    } else {
                        active.listening.update();
                        if (!live()) return;
                    }
                }
                emit();
                schedule();
            }
            @Override public void onVideoSizeChanged(VideoSize size) {
                if (!live()) return;
                width = size.width;
                height = size.height;
                pixelRatio = size.pixelWidthHeightRatio;
                stage.requestLayout();
            }
            @Override public void onRenderedFirstFrame() {
                if (!live()) return;
                output.firstFrame();
                firstFrame = true;
                cancelFirstFrame(active);
                if (firstFrameMs < 0) firstFrameMs = SystemClock.elapsedRealtime() - openedAt;
                emit();
            }
            @Override public void onPlayerError(PlaybackException error) {
                if (!live()) return;
                if (current instanceof MpvPlayer mpv) {
                    fallback(mpv, firstFrame ? 0 : deadline);
                    return;
                }
                boolean behind = source.live && error.errorCode == PlaybackException.ERROR_CODE_BEHIND_LIVE_WINDOW;
                if (behind && current.getPlayWhenReady() && foreground && attached) {
                    long now = SystemClock.elapsedRealtime();
                    boolean rejoin = lastLiveRejoin == 0 || now - lastLiveRejoin >= 45_000;
                    String window = "";
                    if (current.getCurrentManifest() instanceof HlsManifest manifest) {
                        var list = manifest.mediaPlaylist;
                        window = " segments=" + list.segments.size() + " windowMs=" + list.durationUs / 1000
                                + " targetMs=" + list.targetDurationUs / 1000;
                    }
                    android.util.Log.i("GiliGiliMedia", "live expired candidate=" + candidate + window + " rejoin=" + rejoin);
                    if (rejoin) {
                        lastLiveRejoin = now;
                        current.seekToDefaultPosition();
                        current.prepare();
                        return;
                    }
                }
                errorCategory = category(error);
                errorCode = error.errorCode;
                videoFailure = failedVideoTrack(error);
                int next = retryable(error) || behind ? nextCandidate(error) : -1;
                failCandidate(current, next, safeError(error), firstFrame ? 0 : deadline);
            }
        });
        if (current instanceof ExoPlayer exo) exo.addAnalyticsListener(new AnalyticsListener() {
            @Override public void onVideoDecoderInitialized(EventTime time, String name, long timestamp, long duration) {
                if (playback != active || active.token != generation) return;
                decoder = decoderName(name);
            }
            @Override public void onAudioDecoderInitialized(EventTime time, String name, long timestamp, long duration) {
                if (playback != active || active.token != generation) return;
                audioDecoder = decoderName(name);
            }
        });
        if (systemPlayback == null) {
            long identity = mediaIdentity;
            systemPlayback = new SystemPlayback(context, handler, (name, args) -> {
                if (identity == mediaIdentity && (foreground || listeningActive()) && attached && !destroyed()) {
                    if (source == null || !(source.systemMedia || listeningActive())) return;
                    Player activeTarget = activePlayer();
                    if (source.seekTrackKeys && ("previous".equals(name) || "next".equals(name))) {
                        if (source.live || activeTarget == null || !activeTarget.isCurrentMediaItemSeekable()) return;
                        name = "next".equals(name) ? "forward" : "rewind";
                    }
                    if ("seek".equals(name) || "forward".equals(name) || "rewind".equals(name)) {
                        externalSeekRevision++;
                    }
                    command(name, args);
                }
            });
        }
        if (!source.audioOnly()) output.connect(current);
        if (current instanceof MpvPlayer) {
            current.prepare();
            if (source.live && !firstFrame && playback == active && active.token == generation) watchFirstFrame(active, deadline);
            emit();
            return;
        }
        ExoPlayer exo = (ExoPlayer) current;
        current.setPlaybackSpeed(rate);
        current.setVolume(outputVolume(current));
        try {
            MediaSource media;
            if (source.local) {
                media = LocalMedia.source(context, source.video, source.audio, source.segments,
                        source.videoMime, source.audioMime, candidate);
            } else {
                DefaultHttpDataSource.Factory http = new DefaultHttpDataSource.Factory()
                        .setUserAgent(source.userAgent).setConnectTimeoutMs(10000).setReadTimeoutMs(15000)
                        .setDefaultRequestProperties(source.referer.isEmpty() ? Map.of() : Map.of("Referer", source.referer));
                DefaultMediaSourceFactory factory = new DefaultMediaSourceFactory(http);
                if (source.live && MimeTypes.APPLICATION_M3U8.equals(source.videoMime)) {
                    factory.setLiveTargetOffsetMs(1800);
                }
                if (source.audioOnly()) {
                    media = factory.createMediaSource(mediaItem(source.audio.get(candidate), source.audioMime));
                } else {
                    int audioCount = Math.max(1, source.audio.size());
                    MediaSource video = factory.createMediaSource(mediaItem(source.video.get(candidate / audioCount), source.videoMime));
                    media = source.audio.isEmpty() ? video : new MergingMediaSource(true, video,
                            factory.createMediaSource(mediaItem(source.audio.get(candidate % audioCount), source.audioMime)));
                }
            }
            if (source.limitMs > 0) {
                media = new ClippingMediaSource.Builder(media).setEndPositionMs(source.limitMs).build();
            }
            if (source.live) exo.setMediaSource(media);
            else exo.setMediaSource(media, positionMs);
            current.setPlayWhenReady(desiredPlaying);
            openedAt = SystemClock.elapsedRealtime();
            current.prepare();
            if (source.live && !firstFrame && playback == active && active.token == generation) watchFirstFrame(active, deadline);
            emit();
        } catch (RuntimeException e) {
            release();
            errorCategory = "initialization";
            errorCode = 0;
            android.util.Log.i("GiliGiliMedia", "error category=initialization");
            playback = new PlaybackState.Failed("无法初始化播放器，请重新打开视频。");
            emit();
        }
    }

    private static boolean supportedUri(Uri uri) {
        return "file".equals(uri.getScheme()) || "https".equalsIgnoreCase(uri.getScheme());
    }

    private void fallback(MpvPlayer current, long deadline) {
        compatibility = true;
        boolean play = current.getPlayWhenReady();
        long resume = current.getCurrentPosition();
        android.util.Log.w("GiliGiliMedia", "mpv unavailable, switching to Media3");
        release();
        desiredPlaying = play;
        if (!source.live) positionMs = Math.max(0, resume);
        long token = generation;
        playback = new PlaybackState.FallbackDraining(token, deadline);
        current.afterStop(() -> finishFallback(token, deadline));
        emit();
    }

    private void finishFallback(long token, long deadline) {
        if (!canFinishFallback(playback, token, generation)) return;
        playback = PlaybackState.Idle.INSTANCE;
        if (foreground && attached && source != null) open(deadline);
    }

    private void watchFirstFrame(PlaybackState.Active active, long deadline) {
        Runnable watch = () -> {
            if (playback != active || active.token != generation) return;
            active.pendingFirstFrame = null;
            if (firstFrame || !foreground || !attached || !playRequested(active.player)) return;
            if (active.player instanceof MpvPlayer) compatibility = true;
            errorCategory = "live_timeout";
            errorCode = PlaybackException.ERROR_CODE_TIMEOUT;
            videoFailure = false;
            failCandidate(active.player, nextCandidate(null), "直播连接超时，请重试或切换线路。", deadline);
        };
        active.pendingFirstFrame = watch;
        long attemptEnd = retryCount == 0 ? deadline - LIVE_TRANSPORT_MS + LIVE_ATTEMPT_MS : deadline;
        long left = Math.max(0, attemptEnd - SystemClock.elapsedRealtime());
        handler.postDelayed(watch, Math.min(left, LIVE_ATTEMPT_MS));
    }

    private void failCandidate(Player current, int next, String message, long deadline) {
        long resume = Math.max(0, current.getCurrentPosition());
        if (current.getPlaybackState() == Player.STATE_IDLE && resume == 0) resume = positionMs;
        boolean play = current.getPlayWhenReady();
        long now = SystemClock.elapsedRealtime();
        long delay = 250L << retryCount;
        boolean retry = next >= 0 && retryCount < 3 && foreground && attached
                && (retryStartedAt == 0 || now - retryStartedAt < 45_000)
                && (deadline == 0 || now + delay + 1_000 < deadline);
        android.util.Log.i("GiliGiliMedia", "error category=" + errorCategory + " code=" + errorCode + " retry=" + retry);
        release();
        positionMs = resume;
        desiredPlaying = play;
        if (retry) {
            candidate = next;
            if (retryStartedAt == 0) retryStartedAt = now;
            retryCount++;
            long retryToken = generation;
            Runnable task = () -> finishRetry(retryToken, deadline);
            playback = new PlaybackState.RetryScheduled(retryToken, deadline, task);
            handler.postDelayed(task, delay);
        } else {
            playback = new PlaybackState.Failed(message);
        }
        emit();
    }

    private void finishRetry(long token, long deadline) {
        if (!(playback instanceof PlaybackState.RetryScheduled scheduled)
                || scheduled.token() != token || token != generation) return;
        playback = PlaybackState.Idle.INSTANCE;
        if (foreground && attached && source != null) open(deadline);
    }

    private void cancelFirstFrame(PlaybackState.Active active) {
        if (active.pendingFirstFrame == null) return;
        handler.removeCallbacks(active.pendingFirstFrame);
        active.pendingFirstFrame = null;
    }

    private void release() {
        release(false, false);
    }

    private void release(boolean pauseLive) {
        release(pauseLive, false);
    }

    private void release(boolean pauseLive, boolean destroying) {
        releaseLight();
        heldRate = 0;
        handler.removeCallbacks(progress);
        handler.removeCallbacks(releasePaused);
        ++generation;
        PlaybackState.Active oldActive = null;
        ListeningService.Session oldListening = null;
        switch (playback.kind()) {
            case ACTIVE -> {
                oldActive = (PlaybackState.Active) playback;
                cancelFirstFrame(oldActive);
                oldActive.releasePending = false;
                oldListening = oldActive.listening;
                oldActive.listening = null;
            }
            case RETRY_SCHEDULED -> handler.removeCallbacks(((PlaybackState.RetryScheduled) playback).task());
            case FALLBACK_DRAINING, IDLE, AUDIO_ENDED, FAILED, DESTROYED -> {}
        }
        boolean audioCompleted = false;
        if (oldActive != null) {
            Player old = oldActive.player;
            audioCompleted = source != null && source.audioOnly() && old.getPlaybackState() == Player.STATE_ENDED;
            if (audioCompleted) desiredPlaying = false;
            durationMs = old.getDuration() == C.TIME_UNSET ? durationMs : Math.max(0, old.getDuration());
            bufferedMs = Math.max(0, old.getBufferedPosition());
            durationEstimated = LocalMedia.estimated(old.getCurrentTimeline());
            positionMs = Math.max(0, old.getCurrentPosition());
        }
        playback = destroying ? PlaybackState.Destroyed.INSTANCE : switch (playback.kind()) {
            case ACTIVE -> audioCompleted ? PlaybackState.AudioEnded.INSTANCE : PlaybackState.Idle.INSTANCE;
            case FALLBACK_DRAINING, RETRY_SCHEDULED, IDLE -> PlaybackState.Idle.INSTANCE;
            case AUDIO_ENDED -> PlaybackState.AudioEnded.INSTANCE;
            case FAILED -> playback;
            case DESTROYED -> PlaybackState.Destroyed.INSTANCE;
        };
        if (oldListening != null) oldListening.close();
        if (systemPlayback != null) {
            if (pauseLive) systemPlayback.pauseLive();
            else { systemPlayback.release(); systemPlayback = null; }
        }
        overlay.setActive(false);
        overlay.attach(null);
        stage.setKeepScreenOn(false);
        if (oldActive != null) {
            Player old = oldActive.player;
            output.disconnect(old);
            if (old instanceof MpvPlayer mpv) droppedFrames += mpv.dropped();
            old.release();
            if (oldActive.stats != null) {
                oldActive.stats.video.finish();
                oldActive.stats.audio.finish();
                droppedFrames += oldActive.stats.video.dropped();
                renderedFrames += oldActive.stats.video.rendered();
                audioBuffers += oldActive.stats.audio.rendered();
            }
            String counters = old instanceof MpvPlayer ? "mpv" : "exo renderedFrames=" + renderedFrames + " audioBuffers=" + audioBuffers;
            android.util.Log.i("GiliGiliMedia", "release " + counters + " droppedFrames=" + droppedFrames
                    + " firstFrameMs=" + firstFrameMs + " retries=" + retryCount
                    + " videoDecoder=" + decoder + " audioDecoder=" + audioDecoder);
        }
    }

    private void tick() {
        Player current = activePlayer();
        if (destroyed() || current == null || !(foreground || listeningActive())
                || !attached || !current.isPlaying()) return;
        emit();
        schedule();
    }

    private void schedule() {
        handler.removeCallbacks(progress);
        Player current = activePlayer();
        if (current != null && (foreground || listeningActive()) && attached && current.isPlaying() && !source.live) {
            handler.postDelayed(progress, foreground ? 500 : 10_000);
        }
    }

    private void statistics(long request) {
        Map<String, Object> data = new HashMap<>();
        data.put("id", source.id);
        data.put("request", request);
        data.put("candidate", candidate);
        data.put("retries", retryCount);
        if (firstFrame && firstFrameMs >= 0) data.put("firstFrameMs", firstFrameMs);
        if (playback instanceof PlaybackState.Active active) {
            Player current = active.player;
            data.put("engine", current instanceof MpvPlayer ? "mpv" : "exo");
            if (current instanceof MpvPlayer mpv) mpv.statistics(data);
            else PlaybackSnapshot.read((ExoPlayer) current, data);
            if (!source.audioOnly()) {
                data.put("videoOutput", output.transformed() ? "texture" : "surface");
                String kind = VideoCodecs.kind(decoder);
                if (kind != null) data.put("decoderKind", kind);
            }
            if (width > 0 && height > 0) {
                data.put("width", width);
                data.put("height", height);
            }
            if (!decoder.isEmpty()) {
                data.put("decoder", decoder);
                if (current instanceof ExoPlayer) data.put("renderedFrames", renderedFrames + active.stats.video.rendered());
                data.put("droppedFrames", droppedFrames + (current instanceof MpvPlayer mpv ? mpv.dropped() : active.stats.video.dropped()));
            }
            if (!audioDecoder.isEmpty()) data.put("audioDecoder", audioDecoder);
        }
        events.emit("statistics", data);
    }

    private void emit() {
        if (destroyed() || source == null) return;
        PlaybackState.Active active = activeSession();
        Player current = active == null ? null : active.player;
        DecodeStats activeStats = active == null ? null : active.stats;
        long emittedDuration = current == null ? durationMs
                : (current.getDuration() == C.TIME_UNSET ? source.segmentDuration() : Math.max(0, current.getDuration()));
        long emittedBuffered = current == null ? bufferedMs : Math.max(0, current.getBufferedPosition());
        String phase = switch (playback.kind()) {
            case FAILED -> "error";
            case AUDIO_ENDED -> "ended";
            case ACTIVE -> switch (current.getPlaybackState()) {
                case Player.STATE_READY -> "ready";
                case Player.STATE_ENDED -> "ended";
                case Player.STATE_BUFFERING -> firstFrame || audioReady ? "buffering" : "loading";
                default -> "loading";
            };
            case IDLE -> source.live && !desiredPlaying ? "paused" : "loading";
            case FALLBACK_DRAINING, RETRY_SCHEDULED, DESTROYED -> "loading";
        };
        Map<String, Object> data = new HashMap<>();
        data.put("id", source.id);
        data.put("phase", phase);
        data.put("requested", desiredPlaying);
        data.put("playing", current != null && current.isPlaying());
        data.put("muted", muted || volume == 0);
        if (systemLight > 0) data.put("systemLight", systemLight);
        data.put("externalSeekRevision", externalSeekRevision);
        data.put("positionMs", current == null ? positionMs : Math.max(0, current.getCurrentPosition()));
        data.put("durationMs", emittedDuration);
        data.put("durationEstimated", durationEstimated);
        data.put("segmentCount", source.segments.size());
        data.put("bufferedMs", emittedBuffered);
        data.put("speed", current == null ? (double) rate : (double) current.getPlaybackParameters().speed);
        data.put("width", width);
        data.put("height", height);
        if (Float.isFinite(pixelRatio) && pixelRatio > 0) data.put("pixelRatio", (double) pixelRatio);
        data.put("firstFrame", firstFrame);
        data.put("audioReady", audioReady);
        data.put("backgroundAudio", listeningActive());
        data.put("firstFrameMs", firstFrameMs);
        data.put("engine", current instanceof MpvPlayer ? "mpv" : current == null ? "" : "exo");
        data.put("droppedFrames", droppedFrames + (current instanceof MpvPlayer mpv ? mpv.dropped() : activeStats == null ? 0 : activeStats.video.dropped()));
        if (!(current instanceof MpvPlayer)) {
            data.put("renderedFrames", renderedFrames + (activeStats == null ? 0 : activeStats.video.rendered()));
            data.put("audioBuffers", audioBuffers + (activeStats == null ? 0 : activeStats.audio.rendered()));
        }
        data.put("audioDecoder", audioDecoder);
        data.put("errorCategory", errorCategory);
        data.put("videoFailure", videoFailure);
        data.put("errorCode", errorCode);
        data.put("retries", retryCount);
        data.put("decoder", decoder);
        data.put("candidate", candidate);
        data.put("foreground", foreground);
        data.put("released", current == null);
        if (playback instanceof PlaybackState.Failed failed) data.put("error", failed.message());
        updateSystem(false);
        events.emit("status", data);
    }

    @Override public void destroy() {
        if (destroyed()) return;
        release(false, true);
        source = null;
        overlay.release();
        application.unregisterActivityLifecycleCallbacks(this);
        application.unregisterComponentCallbacks(this);
        lifecycle.remove(this);
    }

    static boolean shouldTransform(boolean video, boolean live, boolean foreground, boolean resumed, boolean inPip) {
        return video && !live && foreground && resumed && !inPip;
    }

    private void updateOutput() {
        boolean video = source != null && !source.audioOnly();
        Activity host = activity();
        boolean resumed = host == null || lifecycle.resumed(host);
        boolean inPip = host != null && host.isInPictureInPictureMode();
        boolean allowTransform = shouldTransform(video, source != null && source.live, foreground, resumed, inPip);
        output.configure(video, allowTransform ? orientation : PictureTransform.IDENTITY, activePlayer(), firstFrame);
    }

    boolean pipActivity(Activity owner) { return owner == activity(); }
    long pipSource() { return source == null ? -1 : mediaIdentity; }
    boolean pipReady(Activity owner) {
        Player current = activePlayer();
        return owner == activity() && !destroyed() && foreground && attached && source != null
                && firstFrame && current != null && current.isPlaying() && stage.isShown()
                && width > 0 && height > 0 && output.view().getWidth() > 0 && output.view().getHeight() > 0;
    }
    Rect pipBounds() {
        Rect rect = new Rect();
        return output.view().getGlobalVisibleRect(rect) ? rect : null;
    }
    double pipRatio() { return height > 0 ? (double) width * pixelRatio / height : 16.0 / 9; }

    private Activity activity() {
        Context current = context;
        for (int depth = 0; depth < 16; depth++) {
            if (current instanceof Activity activity) return activity;
            if (!(current instanceof ContextWrapper wrapper)) return null;
            Context base = wrapper.getBaseContext();
            if (base == current) return null;
            current = base;
        }
        return null;
    }
    @Override public void onActivityResumed(Activity activity) { if (activity == activity()) onHostResume(); }
    @Override public void onActivityPaused(Activity activity) {
        if (activity != activity()) return;
        releaseLight();
        if (heldRate != 0) command("hold", 0);
        if (listeningActive()) onHostPause();
        else if (lifecycle.keepPlaying(activity, this)) updateSystem(false);
        else pauseForTransition();
    }
    @Override public void onActivityDestroyed(Activity activity) { if (activity == activity() && !activity.isChangingConfigurations()) destroy(); }
    @Override public void onActivityCreated(Activity activity, Bundle state) {}
    @Override public void onActivityStarted(Activity activity) {}
    @Override public void onActivityStopped(Activity activity) { if (activity == activity()) onHostPause(); }
    @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) {}

    @Override public void onConfigurationChanged(Configuration configuration) { stage.requestLayout(); }

    @Override public void onTrimMemory(int level) {
        if (destroyed()) return;
        if (level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL) memoryPressure();
        else if (level >= ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN && !lifecycle.resumed(activity())
                && !lifecycle.keepPlaying(activity(), this)) onHostPause();
    }

    @Override public void onLowMemory() { if (!destroyed()) memoryPressure(); }

    private void memoryPressure() {
        if (source == null || !activeForMemoryPressure(playback.kind())) return;
        desiredPlaying = false;
        release();
        playback = new PlaybackState.Failed("内存不足，播放已暂停，请重试。");
        errorCategory = "memory_pressure";
        errorCode = 0;
        android.util.Log.i("GiliGiliMedia", "error category=memory_pressure");
        emit();
    }

    private final class Stage extends FrameLayout {
        Stage(Context context) { super(context); }
        @Override public void onWindowFocusChanged(boolean focused) {
            super.onWindowFocusChanged(focused);
            if (focused) refreshLight();
            else releaseLight();
        }
        @Override protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
            int sw = Float.isFinite(pixelRatio) && pixelRatio > 0 ? Math.round(width * pixelRatio) : width;
            if (output.view().getVisibility() == View.GONE) {
                overlay.layout(0, 0, 0, 0);
                return;
            }
            PictureTransform transform = output.orientation();
            long size = transform.exchangesAxes()
                    ? pictureSize(pictureFit, getWidth(), getHeight(), height, sw)
                    : pictureSize(pictureFit, getWidth(), getHeight(), sw, height);
            int w = (int) (size >>> 32), h = (int) size;
            int x = (getWidth() - w) / 2, y = (getHeight() - h) / 2;
            output.layout(x, y, w, h);
            overlay.layoutPicture(x, y, w, h, getWidth(), getHeight(), transform);
        }
    }

    record PlaybackOutput(int mib, int seconds, boolean customBuffer, double gainDb) {
        static PlaybackOutput parse(Map<?, ?> source, boolean live) {
            Map<?, ?> buffer = source.get("buffer") instanceof Map<?, ?> value ? value : Map.of();
            int mib = bounded(buffer.get("mib"), 8, 128, 32);
            int seconds = bounded(buffer.get("seconds"), 3, 90, live ? 5 : 16);
            double gain = !live && source.get("volumeGainDb") instanceof Number db ? db.doubleValue() : 0;
            return new PlaybackOutput(mib, seconds, !buffer.isEmpty(), Double.isFinite(gain) ? Math.min(12, Math.max(-96, gain)) : 0);
        }

        private static int bounded(Object raw, int min, int max, int fallback) {
            if (!(raw instanceof Number n)) return fallback;
            double value = n.doubleValue();
            return min <= value && value <= max && Math.rint(value) == value ? (int) value : fallback;
        }

        float adjust(float volume) {
            return (float) Math.min(1, volume * Math.pow(10, gainDb / 20));
        }
    }

    record Source(long id, List<Uri> video, List<Uri> audio, String referer,
            String userAgent, String title, String videoMime, String audioMime, List<LocalMedia.Segment> segments, boolean local, boolean live,
            long position, boolean playing, float rate, boolean muted, long limitMs,
            boolean previous, boolean next, boolean systemMedia, boolean pauseOnDisconnect,
            boolean seekTrackKeys, long stepMs, PlaybackOutput output) {
        boolean audioOnly() { return video.isEmpty() && segments.isEmpty(); }
        long segmentDuration() {
            long total = 0;
            for (LocalMedia.Segment segment : segments) total += segment.durationMs();
            return total;
        }
        boolean sameMedia(Source other) {
            return id == other.id && output.equals(other.output) && live == other.live && limitMs == other.limitMs && muted == other.muted && video.equals(other.video) && audio.equals(other.audio)
                    && referer.equals(other.referer) && userAgent.equals(other.userAgent)
                    && videoMime.equals(other.videoMime) && audioMime.equals(other.audioMime) && segments.equals(other.segments);
        }
    }

    private Source parse(Object value) {
        if (!(value instanceof Map<?, ?> map) || !(map.get("id") instanceof Number id)) throw new IllegalArgumentException();
        if (!Double.isFinite(id.doubleValue()) || id.doubleValue() < 0
                || id.doubleValue() != Math.rint(id.doubleValue())) throw new IllegalArgumentException();
        List<Uri> video = urls(map.get("video"));
        List<Uri> audio = urls(map.get("audio"));
        List<LocalMedia.Segment> segments = LocalMedia.segments(context, map.get("segments"));
        boolean audioOnly = segments.isEmpty() && video.isEmpty();
        if (audioOnly && audio.isEmpty()) throw new IllegalArgumentException();
        if (!segments.isEmpty() && (!video.isEmpty() || !audio.isEmpty())) throw new IllegalArgumentException();
        boolean local = !segments.isEmpty() || "file".equals((audioOnly ? audio : video).get(0).getScheme());
        if (audioOnly && local && audio.size() != 1) throw new IllegalArgumentException();
        for (Uri uri : video) if (local != "file".equals(uri.getScheme())) throw new IllegalArgumentException();
        for (Uri uri : audio) if (local != "file".equals(uri.getScheme())) throw new IllegalArgumentException();
        String referer = text(map.get("referer"), "");
        String agent = text(map.get("userAgent"), "GiliGili");
        if (referer.length() > 4096 || agent.length() > 512 || control(referer) || control(agent)) throw new IllegalArgumentException();
        if (map.get("positionMs") instanceof Number n && !Double.isFinite(n.doubleValue())) throw new IllegalArgumentException();
        long position = map.get("positionMs") instanceof Number n ? Math.max(0, n.longValue()) : 0;
        double speed = map.get("speed") instanceof Number n ? n.doubleValue() : 1;
        if (!validRate(speed)) throw new IllegalArgumentException();
        boolean systemMedia = !Boolean.FALSE.equals(map.get("systemMedia"));
        String title = systemMedia ? text(map.get("title"), "GiliGili") : "GiliGili";
        long step = map.get("skipSeconds") instanceof Number n && n.doubleValue() == n.longValue()
                && n.longValue() > 0 && n.longValue() <= 60 ? n.longValue() : 10;
        if (title.length() > 2048) title = title.substring(0, 2048);
        String videoMime = mime(map.get("videoMimeType") == null ? map.get("mimeType") : map.get("videoMimeType"));
        String audioMime = mime(map.get("audioMimeType"));
        if (local && (!referer.isEmpty() || map.get("userAgent") != null || map.get("headers") != null
                || MimeTypes.APPLICATION_M3U8.equals(videoMime) || MimeTypes.APPLICATION_M3U8.equals(audioMime))) throw new IllegalArgumentException();
        long limitMs = map.get("limitMs") instanceof Number n ? n.longValue() : 0;
        if (limitMs < 0 || limitMs > Long.MAX_VALUE / 1000) throw new IllegalArgumentException();
        boolean live = Boolean.TRUE.equals(map.get("live"));
        if (audioOnly && !local && (!Boolean.TRUE.equals(map.get("audioOnly")) || live || limitMs != 0
                || Boolean.TRUE.equals(map.get("preview"))
                || audio.stream().anyMatch(uri -> !"https".equalsIgnoreCase(uri.getScheme())))) {
            throw new IllegalArgumentException();
        }
        if (live && (local || !audio.isEmpty() || limitMs != 0 || position != 0 || speed != 1
                || !(MimeTypes.APPLICATION_M3U8.equals(videoMime) || "video/x-flv".equals(videoMime))
                || video.stream().anyMatch(uri -> !"https".equalsIgnoreCase(uri.getScheme())))) {
            throw new IllegalArgumentException();
        }
        return new Source(id.longValue(), video, audio, referer, agent, title, videoMime, audioMime, segments, local, live,
                position, !Boolean.FALSE.equals(map.get("playing")), (float) speed, Boolean.TRUE.equals(map.get("muted")), limitMs,
                Boolean.TRUE.equals(map.get("hasPrevious")), Boolean.TRUE.equals(map.get("hasNext")),
                systemMedia, !Boolean.FALSE.equals(map.get("pauseOnDisconnect")),
                Boolean.TRUE.equals(map.get("seekTrackKeys")), step * 1000, PlaybackOutput.parse(map, live));
    }

    private List<Uri> urls(Object value) {
        if (value == null) return List.of();
        if (!(value instanceof List<?> list) || list.size() > 4) throw new IllegalArgumentException();
        List<Uri> result = new ArrayList<>();
        for (Object entry : list) {
            if (!(entry instanceof String text) || text.isBlank() || text.length() > 16384) throw new IllegalArgumentException();
            if (control(text)) throw new IllegalArgumentException();
            Uri uri = Uri.parse(text);
            String scheme = uri.getScheme();
            if (scheme != null && !"file".equalsIgnoreCase(scheme)) {
                try {
                    URI parsed = new URI(text);
                    if (parsed.getHost() == null || parsed.getRawUserInfo() != null) throw new IllegalArgumentException();
                } catch (URISyntaxException e) { throw new IllegalArgumentException(); }
            }
            if (scheme == null || "file".equalsIgnoreCase(scheme)) {
                uri = LocalMedia.file(context, text);
            } else if (!("https".equalsIgnoreCase(scheme) || "http".equalsIgnoreCase(scheme))
                    || uri.getHost() == null || uri.getUserInfo() != null) throw new IllegalArgumentException();
            if (!result.contains(uri)) result.add(uri);
        }
        return List.copyOf(result);
    }

    private boolean canNavigate() {
        if (!foreground || source == null || source.live || !(source.previous || source.next)) return false;
        Activity host = activity();
        return lifecycle.resumed(host) && !lifecycle.keepPlaying(host, this);
    }

    private void updateSystem(boolean force) {
        if (systemPlayback != null && playback instanceof PlaybackState.Active active && source != null) {
            Player current = active.player;
            long duration = current.getDuration() == C.TIME_UNSET ? source.segmentDuration() : Math.max(0, current.getDuration());
            boolean systemActive = source.systemMedia || active.listening != null;
            systemPlayback.setActive(systemActive);
            if (!systemActive) return;
            boolean seek = source.seekTrackKeys && !source.live && current.isCurrentMediaItemSeekable();
            boolean skip = !source.seekTrackKeys && canNavigate();
            systemPlayback.update(current, source.title, source.live ? -1 : duration, source.live,
                    seek || (skip && source.previous), seek || (skip && source.next), false, force);
        }
    }

    private static MediaItem mediaItem(Uri uri, String mime) {
        MediaItem.Builder item = new MediaItem.Builder().setUri(uri);
        if (!mime.isEmpty()) item.setMimeType(mime);
        return item.build();
    }

    // A renderer error may have no track information. Do not treat an
    // unidentified output or audio failure as a reason to lower video quality.
    private boolean failedVideoTrack(PlaybackException error) {
        if (source.local || source.live || source.audioOnly()) return false;
        if (error instanceof ExoPlaybackException ex && ex.type == ExoPlaybackException.TYPE_RENDERER) {
            return ex.rendererFormat != null && ex.rendererFormat.sampleMimeType != null
                    && ex.rendererFormat.sampleMimeType.startsWith("video/");
        }
        int videoIndex = candidate / Math.max(1, source.audio.size());
        Throwable cause = error;
        for (int depth = 0; cause != null && depth < 16; depth++, cause = cause.getCause()) {
            if (cause instanceof HttpDataSource.HttpDataSourceException http) {
                return videoIndex < source.video.size() && source.video.get(videoIndex).equals(http.dataSpec.uri);
            }
        }
        return false;
    }

    private int nextCandidate(PlaybackException error) {
        if (!source.segments.isEmpty()) return -1;
        if (source.audioOnly()) {
            for (int next = 0; next < source.audio.size(); next++) {
                if (!attemptedCandidates.contains(next)) return next;
            }
            return -1;
        }
        int audioCount = Math.max(1, source.audio.size());
        int videoIndex = candidate / audioCount, audioIndex = candidate % audioCount;
        boolean audioFailed = false;
        Throwable cause = error;
        for (int depth = 0; cause != null && depth < 16; depth++, cause = cause.getCause()) {
            if (cause instanceof HttpDataSource.HttpDataSourceException http && !source.audio.isEmpty()
                    && source.audio.get(audioIndex).equals(http.dataSpec.uri)) audioFailed = true;
        }
        for (int next = (audioFailed ? audioIndex : videoIndex) + 1;
                next < (audioFailed ? source.audio.size() : source.video.size()); next++) {
            int alternative = audioFailed ? videoIndex * audioCount + next : next * audioCount + audioIndex;
            if (!attemptedCandidates.contains(alternative)) return alternative;
        }
        for (int next = 0; next < source.video.size() * audioCount; next++) {
            if (!attemptedCandidates.contains(next)) return next;
        }
        return -1;
    }

    private static boolean retryable(PlaybackException error) {
        return switch (error.errorCode) {
            case PlaybackException.ERROR_CODE_IO_UNSPECIFIED,
                 PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
                 PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT,
                 PlaybackException.ERROR_CODE_IO_INVALID_HTTP_CONTENT_TYPE,
                 PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS,
                 PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND,
                 PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED,
                 PlaybackException.ERROR_CODE_PARSING_MANIFEST_MALFORMED -> true;
            default -> false;
        };
    }

    private static String category(PlaybackException error) {
        int code = error.errorCode;
        if (code == PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS) return "http";
        if (code >= 2000 && code < 3000) return "io";
        if (code >= 3000 && code < 4000) return "format";
        if (code >= 4000 && code < 5000) return "decoder";
        if (code >= 5000 && code < 6000) return "audio_output";
        if (code >= 6000 && code < 7000) return "drm";
        return "playback";
    }

    private static String mime(Object value) {
        String mime = text(value, "");
        if (mime.isEmpty()) return "";
        if ("application/vnd.apple.mpegurl".equalsIgnoreCase(mime)
                || "application/x-mpegurl".equalsIgnoreCase(mime)) return MimeTypes.APPLICATION_M3U8;
        if (Set.of("video/mp4", "audio/mp4", "video/webm", "audio/webm", "audio/mpeg", "video/mp2t", "video/x-flv").contains(mime)) return mime;
        throw new IllegalArgumentException();
    }

    private static boolean control(String text) {
        for (int index = 0; index < text.length(); index++) {
            char ch = text.charAt(index);
            if (ch < 32 || ch == 127) return true;
        }
        return false;
    }

    private static String decoderName(String name) {
        return name != null && name.matches("[a-zA-Z0-9_.-]{1,160}") ? name : "unknown";
    }

    private static boolean validRate(double rate) { return Double.isFinite(rate) && rate >= 0.25 && rate <= 4; }
    private static String text(Object value, String fallback) { return value instanceof String text ? text : fallback; }
    private static String safeError(PlaybackException error) {
        return switch (error.errorCode) {
            case PlaybackException.ERROR_CODE_BEHIND_LIVE_WINDOW -> "未能跟上直播进度，请重新连接或切换画质。";
            case PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
                 PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "网络连接失败，请检查网络后重试。";
            case PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> "媒体地址暂不可用，请重新获取播放地址。";
            case PlaybackException.ERROR_CODE_DECODING_FAILED,
                 PlaybackException.ERROR_CODE_DECODER_INIT_FAILED -> "设备无法解码此视频，请切换画质或编码。";
            default -> "播放失败，请重试或切换画质。";
        };
    }
}
