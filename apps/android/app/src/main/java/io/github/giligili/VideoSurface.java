package io.github.giligili;

import android.app.Activity;
import android.app.Application;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.ComponentCallbacks2;
import android.content.res.Configuration;
import android.database.ContentObserver;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Rect;
import android.net.Uri;
import android.os.Bundle;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.MediaStore;
import android.provider.Settings;
import android.view.PixelCopy;
import android.view.SurfaceView;
import android.view.TextureView;
import android.view.View;
import android.widget.FrameLayout;
import java.io.File;
import java.io.FileOutputStream;
import java.io.OutputStream;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.Format;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.VideoSize;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.datasource.HttpDataSource;
import androidx.media3.exoplayer.DefaultLoadControl;
import androidx.media3.exoplayer.DefaultRenderersFactory;
import androidx.media3.exoplayer.DecoderReuseEvaluation;
import androidx.media3.exoplayer.ExoPlaybackException;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.analytics.AnalyticsListener;
import androidx.media3.exoplayer.hls.HlsManifest;
import androidx.media3.exoplayer.mediacodec.MediaCodecInfo;
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector;
import androidx.media3.exoplayer.source.ClippingMediaSource;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.exoplayer.source.MediaSource;
import androidx.media3.exoplayer.source.MergingMediaSource;
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector;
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
    private static final ExecutorService SCREENSHOT_IO = Executors.newSingleThreadExecutor();
    private final Runnable progress = this::tick;
    private final Runnable meterTick = this::sampleLevel;
    private boolean metering;
    private PcmMeter pcmMeter;
    private final Runnable releasePaused = this::onHostPause;
    enum StopAction { PAUSE_ACTIVE_LISTENING, RELEASE }
    enum HostVisibility { FOREGROUND, PIP, BACKGROUND_LISTENING, HIDDEN }

    static final class MediaSession {
        Source source;
        Bitmap artwork;
        final long identity;
        boolean compatibility;
        boolean startupAttempted;
        boolean usingStartup;
        int candidate;
        long positionMs;
        long openedAt;
        long durationMs;
        boolean durationEstimated = true;
        long bufferedMs;
        long firstFrameMs = -1;
        long droppedFrames;
        long renderedFrames;
        long audioBuffers;
        int retryCount;
        long retryStartedAt;
        long lastLiveRejoin;
        final Set<Integer> attemptedCandidates = new HashSet<>();
        String decoder = "";
        String audioDecoder = "";
        String errorCategory = "";
        boolean videoFailure;
        int errorCode;
        int width;
        int height;
        float pixelRatio = 1;
        float rate;
        float heldRate;
        boolean muted;
        boolean firstFrame;
        boolean audioReady;
        boolean meterRequested;
        boolean desiredPlaying;

        MediaSession(Source source, long identity, boolean visible) {
            this.source = source;
            this.identity = identity;
            this.positionMs = source.segments.isEmpty() ? source.position : Math.min(source.position, source.segmentDuration());
            this.durationMs = source.segmentDuration();
            this.rate = source.rate;
            this.muted = source.muted;
            this.desiredPlaying = source.playing && visible;
        }

        void beginAttempt(long now) {
            attemptedCandidates.add(candidate);
            firstFrame = false;
            audioReady = false;
            firstFrameMs = -1;
            decoder = "";
            audioDecoder = "";
            openedAt = now;
        }

        void resetRetries(boolean resetCandidate) {
            if (resetCandidate) candidate = 0;
            retryCount = 0;
            retryStartedAt = 0;
            attemptedCandidates.clear();
        }

        void clearError() {
            errorCategory = "";
            errorCode = 0;
            videoFailure = false;
        }

        void recordError(String category, int code, boolean videoTrack) {
            errorCategory = category;
            errorCode = code;
            videoFailure = videoTrack;
        }
    }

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
            ListeningService.State listeningState() {
                return listening == null ? ListeningService.State.IDLE : listening.state();
            }
            @Override public Kind kind() { return Kind.ACTIVE; }
        }
        record FallbackDraining(long token) implements PlaybackState {
            @Override public Kind kind() { return Kind.FALLBACK_DRAINING; }
        }
        record RetryScheduled(long token, Runnable task) implements PlaybackState {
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
    private HostVisibility hostVisibility;
    private MediaSession media;
    private long generation;
    private long mediaIdentity;
    private long externalSeekRevision;
    private static final long LIVE_ATTEMPT_MS = 4_000;
    private static final long LIVE_TRANSPORT_MS = 9_000;
    private int pictureFit;
    private static native long pictureSize(int fit, int width, int height, int sourceWidth, int sourceHeight);
    private float volume = 1;
    private int audioDelayMs;
    private final WindowLight light = new WindowLight();
    private final DisplayMatch displayMatch = new DisplayMatch();
    private int requestedLight;
    private int systemLight;
    private WindowLight.Snapshot observedLight;
    private ContentObserver lightObserver;
    private boolean lightScheduled;
    private long lightQuery;
    private final Runnable applyLight = this::updateLight;
    private boolean attached;
    private boolean prepareSurface;
    private Runnable pipGeometryListener;

    public static void install(Application application) { PlaybackLifecycle.install(application); }

    public static void warmUp(Application application) { MpvPlayer.warmUp(application); }

    public static void onMultiWindowChanged(Activity activity, boolean multiWindow) {
        if (activity == null || multiWindow || activity.isInPictureInPictureMode()) return;
        PlaybackLifecycle.install(activity.getApplication()).releasePaused(activity);
    }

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
        hostVisibility = resolveHostVisibility();
        stage = new Stage(this.context);
        stage.setBackgroundColor(Color.BLACK);
        output = new VideoOutput(stage);
        output.onDirectSurfaceReady(this::updateDisplayMatch);
        overlay = new VideoOverlay(this.context);
        overlay.onCaptionBounds(bounds -> events.emit("captionBounds", bounds));
        stage.addView(overlay, new FrameLayout.LayoutParams(-1, -1));
        stage.addOnAttachStateChangeListener(new View.OnAttachStateChangeListener() {
            @Override public void onViewAttachedToWindow(View view) {
                attached = true;
                registerLightObserver();
                open();
            }
            @Override public void onViewDetachedFromWindow(View view) {
                attached = false;
                unregisterLightObserver();
                release();
            }
        });
        application.registerActivityLifecycleCallbacks(this);
        application.registerComponentCallbacks(this);
        MpvPlayer.warmUp(application);
    }

    @Override public View view() { return stage; }

    @Override public void setProp(String name, Object value) {
        if (destroyed()) return;
        switch (name) {
            case "volume" -> { setVolume(value); return; }
            case "audioDelayMs" -> { setAudioDelayMs(value); return; }
            case "windowBrightness" -> {
                requestedLight = value instanceof Number n && Double.isFinite(n.doubleValue())
                        ? Math.max(0, Math.min(100, n.intValue())) : 0;
                if (requestedLight == 0) releaseLight();
                else if (!lightScheduled && attached && hostVisibility == HostVisibility.FOREGROUND && !destroyed()) {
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
                    updateDisplayMatch();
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
            case "danmakuBaseSize" -> { overlay.setDanmakuBaseSize(value instanceof Number n ? n.floatValue() : 0); return; }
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
            case "prepareSurface" -> {
                boolean next = Boolean.TRUE.equals(value);
                if (prepareSurface != next) {
                    prepareSurface = next;
                    updateOutput();
                }
                return;
            }
            case "source" -> {}
            default -> { return; }
        }
        if (value == null) {
            release();
            playback = PlaybackState.Idle.INSTANCE;
            media = null;
            updateOutput();
            overlay.setSessionId(-1);
            return;
        }
        try {
            Source next = parse(value);
            if (media != null && media.source.sameMedia(next)) {
                media.source = next;
                updateSystem(false);
                return;
            }
            release();
            playback = PlaybackState.Idle.INSTANCE;
            hostVisibility = resolveHostVisibility();
            media = new MediaSession(next, ++mediaIdentity, inForeground(hostVisibility));
            updateOutput();
            overlay.setSessionId(next.id);
            open();
        } catch (IllegalArgumentException e) {
            release();
            playback = PlaybackState.Idle.INSTANCE;
            media = null;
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
        if (destroyed() || media == null) return;
        Source source = media.source;
        if (source.live && switch (name) {
            case "seek", "forward", "rewind", "rate", "hold" -> true;
            default -> false;
        }) return;
        switch (name) {
            case "mediaArtwork" -> {
                if (!source.systemMedia || !(args instanceof Map<?, ?> data)
                        || !(data.get("id") instanceof Number id) || id.longValue() != source.id
                        || !(data.get("jpeg") instanceof String jpeg)) return;
                MediaSession target = media;
                SCREENSHOT_IO.execute(() -> {
                    Bitmap result = SystemPlayback.decodeArtwork(jpeg);
                    if (result != null) handler.post(() -> {
                        if (media != target || destroyed() || !target.source.systemMedia) return;
                        target.artwork = result;
                        updateSystem(true);
                        ListeningService.Session listening = listeningSession();
                        if (listening != null) listening.metadataChanged();
                    });
                });
                return;
            }
            case "audioMeter", "stopAudioMeter" -> {
                if (source.audioOnly() && args instanceof Number id && id.longValue() == source.id) {
                    media.meterRequested = name.equals("audioMeter");
                    updateMeter();
                }
                return;
            }
            case "backgroundAudio" -> {
                if (args instanceof Number id && id.longValue() == source.id) toggleListening();
                return;
            }
            case "stopBackgroundAudio" -> {
                if (args instanceof Number id && id.longValue() == source.id && !source.live
                        && !source.audioOnly() && listeningState().isOpen()) {
                    stopListening();
                    if (!inForeground(hostVisibility)) onHostPause();
                    else {
                        updateSystem(false);
                        emit();
                    }
                }
                return;
            }
            case "statistics" -> {
                if (args instanceof Number request && inForeground(hostVisibility) && attached) statistics(request.longValue());
                return;
            }
            case "captureFrame" -> {
                captureFrame(args);
                return;
            }
            case "previous", "next" -> {
                if (!canNavigate() || !("next".equals(name) ? source.next : source.previous)) return;
                events.emit("skip", Map.of("id", source.id, "direction", name));
                return;
            }
            case "play" -> media.desiredPlaying = allowsPlayback(hostVisibility, listeningActive());
            case "pause" -> media.desiredPlaying = false;
            case "stop" -> {
                media.desiredPlaying = false;
                switch (stopAction(hostVisibility, playback.kind(), listeningState())) {
                    case PAUSE_ACTIVE_LISTENING -> {
                        PlaybackState.Active active = (PlaybackState.Active) playback;
                        stopListening();
                        active.player.pause();
                        schedule();
                        updateSystem(false);
                    }
                    case RELEASE -> {
                        if (hostVisibility == HostVisibility.BACKGROUND_LISTENING) hostVisibility = HostVisibility.HIDDEN;
                        release();
                    }
                }
                emit();
                return;
            }
            case "toggle" -> {
                Player current = activePlayer();
                media.desiredPlaying = allowsPlayback(hostVisibility, listeningActive())
                        && !togglePlayRequested(playback.kind(), playRequested(current), media.desiredPlaying);
            }
            case "forward", "rewind" -> {
                Player current = activePlayer();
                long position = current == null ? media.positionMs : current.getCurrentPosition();
                command("seek", position + ("forward".equals(name) ? source.stepMs : -source.stepMs));
                return;
            }
            case "seek" -> {
                if (!(args instanceof Number number) || !Double.isFinite(number.doubleValue())) return;
                media.positionMs = Math.max(0, number.longValue());
                switch (playback.kind()) {
                    case AUDIO_ENDED -> {
                        if (inForeground(hostVisibility)) {
                            playback = PlaybackState.Idle.INSTANCE;
                            open();
                        }
                    }
                    case ACTIVE -> {
                        Player current = ((PlaybackState.Active) playback).player;
                        long duration = current.getDuration();
                        if (duration != C.TIME_UNSET) media.positionMs = Math.min(media.positionMs, duration);
                        current.seekTo(media.positionMs);
                    }
                    case IDLE, FALLBACK_DRAINING, RETRY_SCHEDULED, FAILED, DESTROYED -> {}
                }
            }
            case "rate" -> {
                if (!(args instanceof Number number) || !validRate(number.doubleValue())) return;
                media.rate = number.floatValue();
                media.heldRate = 0;
                Player current = activePlayer();
                if (current != null) current.setPlaybackSpeed(media.rate);
            }
            case "hold" -> {
                if (!(args instanceof Number number)) return;
                float next = number.floatValue();
                Player current = activePlayer();
                if (next != 0 && (!validRate(next) || !inForeground(hostVisibility) || current == null || !current.isPlaying())) return;
                if (media.heldRate == next) return;
                media.heldRate = next;
                if (current != null) current.setPlaybackSpeed(next == 0 ? media.rate : next);
                return;
            }
            case "volume" -> { setVolume(args); return; }
            case "audioDelayMs" -> { setAudioDelayMs(args); return; }
            case "mute" -> {
                if (!(args instanceof Boolean next)) return;
                media.muted = next;
                applyAudio();
                return;
            }
            default -> { return; }
        }
        if (source.live && (!media.desiredPlaying || (playback instanceof PlaybackState.Active active
                && active.player.getPlaybackState() == Player.STATE_ENDED))) {
            release(!media.desiredPlaying && lifecycle.keepPlaying(activity(), this));
            media.positionMs = 0;
            media.firstFrame = false;
        }
        if (media.desiredPlaying) {
            boolean shouldOpen = switch (playback.kind()) {
                case IDLE -> {
                    if (source.live) media.resetRetries(false);
                    yield true;
                }
                case AUDIO_ENDED -> {
                    media.positionMs = 0;
                    if (source.live) media.resetRetries(false);
                    playback = PlaybackState.Idle.INSTANCE;
                    yield true;
                }
                case FAILED -> {
                    media.resetRetries(true);
                    playback = PlaybackState.Idle.INSTANCE;
                    yield true;
                }
                case ACTIVE, FALLBACK_DRAINING, RETRY_SCHEDULED, DESTROYED -> false;
            };
            if (shouldOpen) open();
        }
        if (playback instanceof PlaybackState.Active active) {
            applyPlayback(active.player, media.desiredPlaying);
            updateSystem("seek".equals(name));
        }
        emit();
        schedule();
    }

    static boolean inForeground(HostVisibility visibility) {
        return switch (visibility) {
            case FOREGROUND, PIP -> true;
            case BACKGROUND_LISTENING, HIDDEN -> false;
        };
    }

    static boolean allowsPlayback(HostVisibility visibility, boolean listeningActive) {
        return switch (visibility) {
            case FOREGROUND, PIP -> true;
            case BACKGROUND_LISTENING -> listeningActive;
            case HIDDEN -> false;
        };
    }

    static StopAction stopAction(HostVisibility visibility, PlaybackState.Kind kind, ListeningService.State listening) {
        return switch (kind) {
            case ACTIVE -> inForeground(visibility) && listening.isForeground()
                    ? StopAction.PAUSE_ACTIVE_LISTENING : StopAction.RELEASE;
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

    static HostVisibility resolveHostVisibility(boolean resumed, boolean pipLease,
            boolean visibleMultiWindow, boolean listeningActive) {
        if (resumed) return HostVisibility.FOREGROUND;
        if (pipLease) return HostVisibility.PIP;
        if (visibleMultiWindow) return HostVisibility.FOREGROUND;
        return listeningActive ? HostVisibility.BACKGROUND_LISTENING : HostVisibility.HIDDEN;
    }

    private HostVisibility resolveHostVisibility() {
        Activity host = activity();
        return resolveHostVisibility(lifecycle.resumed(host), lifecycle.keepPlaying(host, this),
                lifecycle.keepMultiWindow(host), listeningActive());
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
    private ListeningService.State listeningState() {
        return playback instanceof PlaybackState.Active active ? active.listeningState() : ListeningService.State.IDLE;
    }
    private boolean listeningActive() {
        return listeningState().isForeground();
    }

    private void toggleListening() {
        Activity host = activity();
        if (media == null || host == null || !lifecycle.resumed(host) || hostVisibility != HostVisibility.FOREGROUND
                || !attached || (media.source.live && !media.source.audioOnly()) || !ListeningService.supported(host)) return;
        if (!(playback instanceof PlaybackState.Active active)) {
            listeningFailed();
            return;
        }
        if (active.listeningState().isOpen()) {
            if (!media.source.live) return;
            stopListening();
            updateSystem(false);
            emit();
            return;
        }
        if (systemPlayback == null || !active.player.isPlaying()) {
            listeningFailed();
            return;
        }
        active.listening = new ListeningService.Session(lifecycle.newAudioTicket(), this,
                active.player, systemPlayback, media.source.local);
        if (!active.listening.start(application)) listeningStopped(active.listening, true);
    }

    private void listeningFailed() {
        if (media != null) events.emit("backgroundUnavailable", Map.of("id", media.source.id));
    }

    private void stopListening() {
        if (!(playback instanceof PlaybackState.Active active) || active.listening == null) return;
        ListeningService.Session session = active.listening;
        active.listening = null;
        output.retainSurface(false);
        session.close();
    }

    boolean canStartListening(ListeningService.Session session) {
        return playback instanceof PlaybackState.Active active && active.listening == session
                && attached && hostVisibility == HostVisibility.FOREGROUND && lifecycle.resumed(activity())
                && active.player == session.player && active.player.isPlaying();
    }

    void listeningStarted(ListeningService.Session session) {
        if (!(playback instanceof PlaybackState.Active active) || active.listening != session) {
            session.close();
            return;
        }
        if (session.player instanceof MpvPlayer && !media.source.audioOnly()) output.retainSurface(true);
        updateSystem(false);
        emit();
    }

    void listeningStopped(ListeningService.Session session, boolean failed) {
        if (!(playback instanceof PlaybackState.Active active) || active.listening != session) return;
        active.listening = null;
        output.retainSurface(false);
        if (!inForeground(hostVisibility)) {
            hostVisibility = HostVisibility.HIDDEN;
            if (media != null) media.desiredPlaying = false;
            release();
        } else {
            updateSystem(false);
        }
        emit();
        if (failed) listeningFailed();
    }

    private void backgroundVideo(boolean hidden) {
        Player player = activePlayer();
        if (player == null || media == null || media.source.audioOnly()) return;
        overlay.setActive(!hidden);
        stage.setKeepScreenOn(!hidden && player.isPlaying());
        if (player instanceof MpvPlayer mpv) {
            mpv.backgroundVideo(hidden);
        } else {
            player.setTrackSelectionParameters(player.getTrackSelectionParameters().buildUpon()
                    .setTrackTypeDisabled(C.TRACK_TYPE_VIDEO, hidden).build());
        }
    }

    public void onHostPause() {
        if (destroyed()) return;
        Activity host = activity();
        if (hostVisibility == HostVisibility.PIP) stopListening();
        if (listeningActive() && host != null && !host.isDestroyed() && !host.isFinishing()) {
            if (hostVisibility != HostVisibility.BACKGROUND_LISTENING) {
                hostVisibility = HostVisibility.BACKGROUND_LISTENING;
                releaseLight();
                displayMatch.restore();
                backgroundVideo(true);
                updateSystem(false);
                emit();
                schedule();
            }
            return;
        }
        if (hostVisibility == HostVisibility.HIDDEN && !releasePending() && !listeningState().isOpen()) return;
        hostVisibility = HostVisibility.HIDDEN;
        if (media != null) media.desiredPlaying = false;
        release();
        emit();
    }

    private void pauseForTransition() {
        if (destroyed() || !inForeground(hostVisibility)) return;
        if (media == null || media.source.live || !(playback instanceof PlaybackState.Active active)) {
            onHostPause();
            return;
        }
        hostVisibility = HostVisibility.HIDDEN;
        media.desiredPlaying = false;
        active.releasePending = true;
        handler.removeCallbacks(progress);
        stage.setKeepScreenOn(false);
        displayMatch.restore();
        active.player.pause();
        updateSystem(false);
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
        boolean listening = hostVisibility == HostVisibility.BACKGROUND_LISTENING;
        cancelPendingRelease();
        hostVisibility = HostVisibility.FOREGROUND;
        updateOutput();
        if (listening) backgroundVideo(false);
        switch (playback.kind()) {
            case IDLE -> {
                open();
                updateSystem(false);
            }
            case ACTIVE -> {
                refreshLight();
                updateDisplayMatch();
                updateSystem(false);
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
            if (media != null) media.recordError("initialization", 0, false);
            android.util.Log.i("GiliGiliMedia", "error category=initialization");
            playback = new PlaybackState.Failed("无法初始化播放器，请重新打开视频。");
            emit();
        }
    }

    private float outputVolume(Player target) {
        if (media == null || media.muted || volume <= 0) return 0;
        return target instanceof MpvPlayer
                ? volume : media.source.output().adjust(volume);
    }

    private void setVolume(Object value) {
        if (!(value instanceof Number n) || !Double.isFinite(n.doubleValue())) return;
        float next = Math.max(0, Math.min(1, n.floatValue()));
        if (volume == next) return;
        boolean edge = (volume == 0) != (next == 0);
        volume = next;
        Player current = activePlayer();
        if (current == null || media == null || media.muted) return;
        if (edge) applyAudio();
        else current.setVolume(outputVolume(current));
    }

    static int parseAudioDelayMs(Object value) {
        if (!(value instanceof Number n) || !Double.isFinite(n.doubleValue())) return 0;
        long rounded = Math.round(n.doubleValue());
        return MpvPlayer.clampAudioDelayMs((int) Math.max(-2000, Math.min(2000, rounded)));
    }

    private void setAudioDelayMs(Object value) {
        int next = parseAudioDelayMs(value);
        if (audioDelayMs == next) return;
        audioDelayMs = next;
        Player current = activePlayer();
        if (current instanceof MpvPlayer mpv) mpv.setAudioDelayMs(audioDelayMs);
        else if (current instanceof ExoPlayer && next != 0 && media != null && media.usingStartup
                && !media.compatibility && MpvPlayer.available()) {
            openDirect(current);
        }
    }

    private boolean hasDisplayControl() {
        Activity host = activity();
        return !destroyed() && attached && hostVisibility == HostVisibility.FOREGROUND && host != null && activePlayer() != null
                && lifecycle.resumed(host) && !host.isInPictureInPictureMode() && stage.hasWindowFocus()
                && media != null && !media.source.audioOnly()
                && !HostDevice.isTelevision(context);
    }

    private void updateLight() {
        lightScheduled = false;
        if (requestedLight > 0 && hasDisplayControl()) light.apply(activity().getWindow(), requestedLight);
        else light.restore();
    }

    private void registerLightObserver() {
        if (lightObserver != null || destroyed() || HostDevice.isTelevision(context)) return;
        ContentObserver observer = new ContentObserver(handler) {
            @Override public void onChange(boolean selfChange) {
                querySystemLight();
            }
        };
        try {
            ContentResolver resolver = application.getContentResolver();
            Uri brightnessUri = Settings.System.getUriFor(Settings.System.SCREEN_BRIGHTNESS);
            Uri modeUri = Settings.System.getUriFor(Settings.System.SCREEN_BRIGHTNESS_MODE);
            if (brightnessUri != null) resolver.registerContentObserver(brightnessUri, false, observer);
            if (modeUri != null) resolver.registerContentObserver(modeUri, false, observer);
            if (brightnessUri != null || modeUri != null) lightObserver = observer;
        } catch (RuntimeException ignored) {
        }
    }

    private void unregisterLightObserver() {
        if (lightObserver == null) return;
        ContentObserver observer = lightObserver;
        lightObserver = null;
        try {
            application.getContentResolver().unregisterContentObserver(observer);
        } catch (RuntimeException ignored) {
        }
    }

    private void querySystemLight() {
        if (destroyed() || HostDevice.isTelevision(context)) return;
        long query = ++lightQuery;
        WindowLight.readState(application, snapshot -> {
            if (query != lightQuery || destroyed()) return;
            boolean changed = snapshot.changedFrom(observedLight);
            if (snapshot.valid()) observedLight = snapshot;
            boolean percentChanged = snapshot.percent() > 0 && systemLight != snapshot.percent();
            if (percentChanged) systemLight = snapshot.percent();
            if (changed) {
                boolean hadOverride = requestedLight > 0;
                requestedLight = 0;
                if (lightScheduled) {
                    stage.removeCallbacks(applyLight);
                    lightScheduled = false;
                }
                light.restore();
                if (hadOverride) {
                    events.emit("systemBrightness",
                            systemLight > 0 ? Map.of("level", systemLight) : Map.of());
                }
            }
            if (changed || (percentChanged && hasDisplayControl())) emit();
        });
    }

    private void refreshLight() {
        if (!hasDisplayControl()) { releaseLight(); return; }
        if (lightScheduled) stage.removeCallbacks(applyLight);
        updateLight();
        querySystemLight();
    }

    private void releaseLight() {
        if (lightScheduled) stage.removeCallbacks(applyLight);
        lightScheduled = false;
        light.restore();
    }

    private void updateDisplayMatch() {
        if (destroyed() || media == null || media.source.audioOnly()) {
            displayMatch.restore();
            return;
        }
        Player current = activePlayer();
        if (current == null) {
            displayMatch.restore();
            return;
        }
        double fps = 0;
        if (current instanceof MpvPlayer mpv) {
            fps = mpv.sourceFps();
        } else if (current instanceof ExoPlayer exo) {
            Format format = exo.getVideoFormat();
            if (format != null) fps = format.frameRate;
        }
        displayMatch.apply(activity(), output.directSurface(), fps,
                attached, hostVisibility == HostVisibility.FOREGROUND, true);
    }

    private void applyAudio() {
        Player current = activePlayer();
        if (current == null || media == null) return;
        boolean audible = !media.muted && volume > 0;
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

    private boolean meterActive() {
        return media != null && media.meterRequested && attached && inForeground(hostVisibility)
                && !media.muted && volume > 0 && activePlayer() != null && activePlayer().isPlaying();
    }

    private void updateMeter() {
        if (!meterActive()) {
            stopMeter();
        } else if (!metering) {
            metering = true;
            if (pcmMeter != null) pcmMeter.enabled = true;
            sampleLevel();
        }
    }

    private void stopMeter() {
        if (!metering) return;
        metering = false;
        handler.removeCallbacks(meterTick);
        if (activePlayer() instanceof MpvPlayer mpv) mpv.readLevel(false);
        if (pcmMeter != null) pcmMeter.stop();
    }

    private void sampleLevel() {
        if (!meterActive()) {
            stopMeter();
            return;
        }
        if (activePlayer() instanceof MpvPlayer mpv) {
            float level = mpv.readLevel(true);
            if (level >= 0) events.emit("audioLevel", Map.of("id", media.source.id, "level", level));
        } else if (pcmMeter != null) {
            events.emit("audioLevel", Map.of("id", media.source.id, "rms", pcmMeter.read()));
        }
        if (metering) handler.postDelayed(meterTick, 42);
    }

    private void openPlayer(long liveDeadline) {
        if (!canOpen(playback.kind()) || media == null || !inForeground(hostVisibility) || !attached) return;
        MediaSession session = media;
        Source source = session.source;
        if (source.live && !session.desiredPlaying) { emit(); return; }
        final long token = ++generation;
        final long deadline = source.live && liveDeadline == 0
                ? SystemClock.elapsedRealtime() + LIVE_TRANSPORT_MS : liveDeadline;
        session.beginAttempt(SystemClock.elapsedRealtime());
        boolean startup = !session.startupAttempted && !session.compatibility
                && session.candidate == 0 && session.desiredPlaying && audioDelayMs == 0
                && "auto".equals(source.output.hardwareDecode()) && "off".equals(source.output.superResolution())
                && source.canStartFromCacheOrDash(session.positionMs);
        boolean dashStartup = startup && source.startup != null && source.startup.requiresDash(session.positionMs);
        var routes = startup ? new StartupRoutes(source.startup, source.video, source.audio) : null;
        session.usingStartup = startup;
        session.startupAttempted = true;
        boolean nativePlayback = !startup && !session.compatibility && source.limitMs == 0
                && source.video.stream().allMatch(VideoSurface::supportedUri)
                && source.audio.stream().allMatch(VideoSurface::supportedUri) && MpvPlayer.available();
        int bufferMs = source.output().customBuffer() ? source.output().seconds() * 1000 : 16000;
        int startBufferMs = !startup ? 700 : session.positionMs > 0 ? 400 : dashStartup ? 150 : 350;
        pcmMeter = !nativePlayback && source.audioOnly() ? new PcmMeter() : null;
        Player current = nativePlayback
                ? new MpvPlayer(application, source, session.candidate, session.positionMs, session.desiredPlaying, session.rate, session.muted ? 0 : volume, audioDelayMs)
                : new ExoPlayer.Builder(context, renderersFactory(context, source.output().hardwareDecode(), startup, pcmMeter))
                .setTrackSelector(dashStartup ? StartupVideo.selector(context)
                        : new DefaultTrackSelector(context))
                .setWakeMode(C.WAKE_MODE_NONE)
                .setVideoChangeFrameRateStrategy(DisplayMatch.exoChangeFrameRateStrategy(HostDevice.isTelevision(context)))
                .setAudioAttributes(MEDIA_AUDIO, !session.muted && volume > 0)
                .setHandleAudioBecomingNoisy(source.pauseOnDisconnect)
                .setLoadControl(new DefaultLoadControl.Builder()
                        .setBufferDurationsMs(Math.min(5000, bufferMs), bufferMs, startBufferMs, 1500)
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
            private boolean live() { return playback == active && active.token == generation && media == session; }
            @Override public void onEvents(Player ignored, Player.Events changes) {
                if (!live()) return;
                if (startup) session.candidate = routes.candidate();
                if (current instanceof MpvPlayer mpv) {
                    session.decoder = mpv.decoder();
                    session.audioDecoder = mpv.audioDecoder();
                }
                updateDisplayMatch();
                session.desiredPlaying = playRequested(current);
                if (session.heldRate == 0) session.rate = current.getPlaybackParameters().speed;
                if (changes.contains(Player.EVENT_TIMELINE_CHANGED)) session.durationEstimated = LocalMedia.estimated(current.getCurrentTimeline());
                if (current.getPlaybackState() == Player.STATE_READY) {
                    session.audioReady = session.source.audioOnly();
                    session.clearError();
                }
                if (!session.firstFrame && !session.source.audioOnly()
                        && activeStats != null && activeStats.video.rendered() > 0) {
                    output.firstFrame();
                    session.firstFrame = true;
                    cancelFirstFrame(active);
                    if (session.firstFrameMs < 0) {
                        session.firstFrameMs = SystemClock.elapsedRealtime() - session.openedAt;
                    }
                }
                updateSystem(changes.contains(Player.EVENT_POSITION_DISCONTINUITY));
                stage.setKeepScreenOn(inForeground(hostVisibility) && !session.source.audioOnly() && current.isPlaying());
                if (active.listeningState().isOpen()) {
                    if (current.getPlaybackState() == Player.STATE_ENDED) {
                        stopListening();
                        if (!inForeground(hostVisibility)) {
                            emit();
                            handler.post(() -> {
                                if (live() && !inForeground(hostVisibility) && !listeningActive()) {
                                    hostVisibility = HostVisibility.HIDDEN;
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
                if (startup) android.util.Log.i("GiliGiliMedia", "startup size=" + size.width + "x" + size.height
                        + " position=" + current.getCurrentPosition() + " dropped=" + activeStats.video.dropped());
                session.width = size.width;
                session.height = size.height;
                session.pixelRatio = size.pixelWidthHeightRatio;
                updateDisplayMatch();
                stage.requestLayout();
                if (session.width > 0 && session.height > 0 && pipGeometryListener != null) pipGeometryListener.run();
            }
            @Override public void onRenderedFirstFrame() {
                if (!live()) return;
                if (startup) session.candidate = routes.candidate();
                output.firstFrame();
                session.firstFrame = true;
                cancelFirstFrame(active);
                if (session.firstFrameMs < 0) session.firstFrameMs = SystemClock.elapsedRealtime() - session.openedAt;
                updateDisplayMatch();
                emit();
            }
            @Override public void onPlayerError(PlaybackException error) {
                if (!live()) return;
                if (current instanceof MpvPlayer mpv) {
                    fallback(mpv, session.firstFrame ? 0 : deadline);
                    return;
                }
                if (startup) {
                    if (error.errorCode != PlaybackException.ERROR_CODE_TIMEOUT && (error.errorCode < 2000 || error.errorCode >= 3000)) {
                        android.util.Log.w("GiliGiliMedia", "startup failed code=" + error.errorCode);
                        openDirect(current);
                        return;
                    }
                    session.compatibility = true;
                    session.candidate = routes.candidate();
                    session.attemptedCandidates.add(session.candidate);
                }
                boolean behind = session.source.live && error.errorCode == PlaybackException.ERROR_CODE_BEHIND_LIVE_WINDOW;
                if (behind && current.getPlayWhenReady() && inForeground(hostVisibility) && attached) {
                    long now = SystemClock.elapsedRealtime();
                    boolean rejoin = session.lastLiveRejoin == 0 || now - session.lastLiveRejoin >= 45_000;
                    String window = "";
                    if (current.getCurrentManifest() instanceof HlsManifest manifest) {
                        var list = manifest.mediaPlaylist;
                        window = " segments=" + list.segments.size() + " windowMs=" + list.durationUs / 1000
                                + " targetMs=" + list.targetDurationUs / 1000;
                    }
                    android.util.Log.i("GiliGiliMedia", "live expired candidate=" + session.candidate + window + " rejoin=" + rejoin);
                    if (rejoin) {
                        session.lastLiveRejoin = now;
                        current.seekToDefaultPosition();
                        current.prepare();
                        return;
                    }
                }
                session.recordError(category(error), error.errorCode, failedVideoTrack(session, error));
                int next = retryable(error) || behind ? nextCandidate(session, error) : -1;
                failCandidate(current, next, safeError(error), session.firstFrame ? 0 : deadline);
            }
        });
        if (current instanceof ExoPlayer exo) exo.addAnalyticsListener(new AnalyticsListener() {
            @Override public void onVideoInputFormatChanged(EventTime time, Format format,
                    DecoderReuseEvaluation reuse) {
                if (startup) android.util.Log.i("GiliGiliMedia", "startup input=" + format.width
                        + " reuse=" + (reuse == null ? -1 : reuse.result) + " discard=" + (reuse == null ? 0 : reuse.discardReasons));
            }
            @Override public void onVideoDecoderInitialized(EventTime time, String name, long timestamp, long duration) {
                if (playback != active || active.token != generation || media != session) return;
                session.decoder = decoderName(name);
            }
            @Override public void onAudioDecoderInitialized(EventTime time, String name, long timestamp, long duration) {
                if (playback != active || active.token != generation || media != session) return;
                session.audioDecoder = decoderName(name);
            }
        });
        if (systemPlayback == null) {
            long identity = session.identity;
            systemPlayback = new SystemPlayback(context, handler, (name, args) -> {
                if (media != null && identity == media.identity && allowsPlayback(hostVisibility, listeningActive()) && attached && !destroyed()) {
                    Source currentSource = media.source;
                    if (!(currentSource.systemMedia || listeningActive())) return;
                    Player activeTarget = activePlayer();
                    if (currentSource.seekTrackKeys && ("previous".equals(name) || "next".equals(name))) {
                        if (currentSource.live || activeTarget == null || !activeTarget.isCurrentMediaItemSeekable()) return;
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
            if (source.live && !session.firstFrame && playback == active && active.token == generation) watchFirstFrame(active, deadline);
            updateSystem(false);
            emit();
            return;
        }
        ExoPlayer exo = (ExoPlayer) current;
        current.setPlaybackSpeed(session.rate);
        current.setVolume(outputVolume(current));
        try {
            MediaSource mediaSource;
            if (source.local) {
                mediaSource = LocalMedia.source(context, source.video, source.audio, source.segments,
                        source.videoMime, source.audioMime, session.candidate);
            } else {
                var http = StartupCache.playback(source.userAgent, source.referer, startup, routes);
                DefaultMediaSourceFactory factory = new DefaultMediaSourceFactory(http);
                if (source.live && MimeTypes.APPLICATION_M3U8.equals(source.videoMime)) {
                    factory.setLiveTargetOffsetMs(1800);
                }
                if (source.audioOnly()) {
                    mediaSource = factory.createMediaSource(LocalMedia.item(source.audio.get(session.candidate), source.audioMime));
                } else {
                    int audioCount = Math.max(1, source.audio.size());
                    Uri uri = source.video.get(session.candidate / audioCount);
                    Uri audio = source.audio.isEmpty() ? null : source.audio.get(session.candidate % audioCount);
                    boolean dashAudio = dashStartup && source.startup.aacIndex() != null;
                    MediaSource video = dashStartup ? source.startup.source(http, uri, dashAudio ? audio : null)
                            : factory.createMediaSource(LocalMedia.item(uri, source.videoMime));
                    mediaSource = audio == null || dashAudio ? video : new MergingMediaSource(true, video,
                            factory.createMediaSource(LocalMedia.item(audio, source.audioMime)));
                }
            }
            if (source.limitMs > 0) {
                mediaSource = new ClippingMediaSource.Builder(mediaSource).setEndPositionMs(source.limitMs).build();
            }
            if (source.live) exo.setMediaSource(mediaSource);
            else exo.setMediaSource(mediaSource, session.positionMs);
            current.setPlayWhenReady(session.desiredPlaying);
            session.openedAt = SystemClock.elapsedRealtime();
            current.prepare();
            if (source.live && !session.firstFrame && playback == active && active.token == generation) watchFirstFrame(active, deadline);
            updateSystem(false);
            emit();
        } catch (RuntimeException e) {
            if (startup) {
                openDirect(current);
                return;
            }
            release();
            session.recordError("initialization", 0, false);
            android.util.Log.i("GiliGiliMedia", "error category=initialization");
            playback = new PlaybackState.Failed("无法初始化播放器，请重新打开视频。");
            emit();
        }
    }

    private static DefaultRenderersFactory renderersFactory(Context context, String hardwareDecode, boolean startup, PcmMeter meter) {
        var factory = meter == null ? new DefaultRenderersFactory(context) : meter.renderers(context);
        factory.setMediaCodecSelector(codecSelector(hardwareDecode));
        if (startup && android.os.Build.VERSION.SDK_INT >= 34) {
            factory.experimentalSetEnableMediaCodecBufferDecodeOnlyFlag(true);
        }
        return factory;
    }

    static MediaCodecSelector codecSelector(String hardwareDecode) {
        if (!"software".equals(hardwareDecode)) {
            return MediaCodecSelector.DEFAULT;
        }
        return (mimeType, requiresSecureDecoder, requiresTunnelingDecoder) -> {
            List<MediaCodecInfo> all = MediaCodecSelector.DEFAULT.getDecoderInfos(
                    mimeType, requiresSecureDecoder, requiresTunnelingDecoder);
            if (mimeType == null || !mimeType.startsWith("video/") || all.size() <= 1) {
                return all;
            }
            List<MediaCodecInfo> software = new ArrayList<>();
            List<MediaCodecInfo> others = new ArrayList<>();
            for (MediaCodecInfo info : all) {
                if (info.softwareOnly || !info.hardwareAccelerated) {
                    software.add(info);
                } else {
                    others.add(info);
                }
            }
            if (software.isEmpty()) return all;
            software.addAll(others);
            return software;
        };
    }

    private static boolean supportedUri(Uri uri) {
        return "file".equals(uri.getScheme()) || "https".equalsIgnoreCase(uri.getScheme());
    }

    private void openDirect(Player current) {
        MediaSession session = media;
        boolean play = current.getPlayWhenReady();
        long resume = current.getCurrentPosition();
        if (!session.firstFrame && resume == 0) resume = session.positionMs;
        release();
        session.positionMs = Math.max(0, resume);
        session.desiredPlaying = play;
        if (inForeground(hostVisibility) && attached) open();
    }

    private void fallback(MpvPlayer current, long deadline) {
        if (media == null) return;
        media.compatibility = true;
        boolean play = current.getPlayWhenReady();
        long resume = current.getCurrentPosition();
        android.util.Log.w("GiliGiliMedia", "mpv unavailable, switching to Media3");
        release();
        media.desiredPlaying = play;
        if (!media.source.live) media.positionMs = Math.max(0, resume);
        long token = generation;
        playback = new PlaybackState.FallbackDraining(token);
        current.afterStop(() -> finishFallback(token, deadline));
        emit();
    }

    private void finishFallback(long token, long deadline) {
        if (!canFinishFallback(playback, token, generation)) return;
        playback = PlaybackState.Idle.INSTANCE;
        if (inForeground(hostVisibility) && attached && media != null) open(deadline);
    }

    private void watchFirstFrame(PlaybackState.Active active, long deadline) {
        if (media == null) return;
        MediaSession session = media;
        Runnable watch = () -> {
            if (playback != active || active.token != generation || media != session) return;
            active.pendingFirstFrame = null;
            if (session.firstFrame || !inForeground(hostVisibility) || !attached || !playRequested(active.player)) return;
            if (active.player instanceof MpvPlayer) session.compatibility = true;
            session.recordError("live_timeout", PlaybackException.ERROR_CODE_TIMEOUT, false);
            failCandidate(active.player, nextCandidate(session, null), "直播连接超时，请重试或切换线路。", deadline);
        };
        active.pendingFirstFrame = watch;
        long attemptEnd = session.retryCount == 0 ? deadline - LIVE_TRANSPORT_MS + LIVE_ATTEMPT_MS : deadline;
        long left = Math.max(0, attemptEnd - SystemClock.elapsedRealtime());
        handler.postDelayed(watch, Math.min(left, LIVE_ATTEMPT_MS));
    }

    private void failCandidate(Player current, int next, String message, long deadline) {
        if (media == null) return;
        MediaSession session = media;
        long resume = Math.max(0, current.getCurrentPosition());
        if (current.getPlaybackState() == Player.STATE_IDLE && resume == 0) resume = session.positionMs;
        boolean play = current.getPlayWhenReady();
        long now = SystemClock.elapsedRealtime();
        long delay = 250L << session.retryCount;
        boolean retry = next >= 0 && session.retryCount < 3 && inForeground(hostVisibility) && attached
                && (session.retryStartedAt == 0 || now - session.retryStartedAt < 45_000)
                && (deadline == 0 || now + delay + 1_000 < deadline);
        android.util.Log.i("GiliGiliMedia", "error category=" + session.errorCategory + " code=" + session.errorCode + " retry=" + retry);
        release();
        session.positionMs = resume;
        session.desiredPlaying = play;
        if (retry) {
            session.candidate = next;
            if (session.retryStartedAt == 0) session.retryStartedAt = now;
            session.retryCount++;
            long retryToken = generation;
            Runnable task = () -> finishRetry(retryToken, deadline);
            playback = new PlaybackState.RetryScheduled(retryToken, task);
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
        if (inForeground(hostVisibility) && attached && media != null) open(deadline);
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
        stopMeter();
        pcmMeter = null;
        releaseLight();
        displayMatch.restore();
        if (media != null) media.heldRate = 0;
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
        MediaSession session = media;
        if (oldActive != null && session != null) {
            Player old = oldActive.player;
            audioCompleted = session.source.audioOnly() && old.getPlaybackState() == Player.STATE_ENDED;
            if (audioCompleted) session.desiredPlaying = false;
            session.durationMs = old.getDuration() == C.TIME_UNSET ? session.durationMs : Math.max(0, old.getDuration());
            session.bufferedMs = Math.max(0, old.getBufferedPosition());
            session.durationEstimated = LocalMedia.estimated(old.getCurrentTimeline());
            session.positionMs = Math.max(0, old.getCurrentPosition());
        }
        playback = destroying ? PlaybackState.Destroyed.INSTANCE : switch (playback.kind()) {
            case ACTIVE -> audioCompleted ? PlaybackState.AudioEnded.INSTANCE : PlaybackState.Idle.INSTANCE;
            case FALLBACK_DRAINING, RETRY_SCHEDULED, IDLE -> PlaybackState.Idle.INSTANCE;
            case AUDIO_ENDED -> PlaybackState.AudioEnded.INSTANCE;
            case FAILED -> playback;
            case DESTROYED -> PlaybackState.Destroyed.INSTANCE;
        };
        if (oldListening != null) {
            output.retainSurface(false);
            oldListening.close();
        }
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
            if (session != null && old instanceof MpvPlayer mpv) session.droppedFrames += mpv.dropped();
            old.release();
            if (oldActive.stats != null) {
                oldActive.stats.video.finish();
                oldActive.stats.audio.finish();
                if (session != null) {
                    session.droppedFrames += oldActive.stats.video.dropped();
                    session.renderedFrames += oldActive.stats.video.rendered();
                    session.audioBuffers += oldActive.stats.audio.rendered();
                }
            }
            if (session != null) {
                String counters = old instanceof MpvPlayer ? "mpv"
                        : "exo renderedFrames=" + session.renderedFrames + " audioBuffers=" + session.audioBuffers;
                android.util.Log.i("GiliGiliMedia", "release " + counters + " droppedFrames=" + session.droppedFrames
                        + " firstFrameMs=" + session.firstFrameMs + " retries=" + session.retryCount
                        + " videoDecoder=" + session.decoder + " audioDecoder=" + session.audioDecoder);
            }
        }
    }

    private void tick() {
        Player current = activePlayer();
        if (destroyed() || current == null || !allowsPlayback(hostVisibility, listeningActive())
                || !attached || !current.isPlaying()) return;
        emit();
        schedule();
    }

    private void schedule() {
        handler.removeCallbacks(progress);
        Player current = activePlayer();
        if (media != null && current != null && allowsPlayback(hostVisibility, listeningActive())
                && attached && current.isPlaying() && !media.source.live) {
            handler.postDelayed(progress, inForeground(hostVisibility) ? 500 : 10_000);
        }
    }

    private void statistics(long request) {
        if (media == null) return;
        MediaSession session = media;
        Map<String, Object> data = new HashMap<>();
        data.put("id", session.source.id);
        data.put("request", request);
        data.put("candidate", session.candidate);
        data.put("retries", session.retryCount);
        if (session.firstFrame && session.firstFrameMs >= 0) data.put("firstFrameMs", session.firstFrameMs);
        if (playback instanceof PlaybackState.Active active) {
            Player current = active.player;
            data.put("engine", current instanceof MpvPlayer ? "mpv" : "exo");
            if (current instanceof MpvPlayer mpv) mpv.statistics(data);
            else PlaybackSnapshot.read((ExoPlayer) current, data);
            if (!session.source.audioOnly()) {
                data.put("videoOutput", output.transformed() ? "texture" : "surface");
                if (!data.containsKey("decoderKind")) {
                    String kind = VideoCodecs.kind(session.decoder);
                    if (kind != null) data.put("decoderKind", kind);
                }
            }
            if (session.width > 0 && session.height > 0) {
                data.put("width", session.width);
                data.put("height", session.height);
            }
            if (!session.decoder.isEmpty()) {
                data.put("decoder", session.decoder);
                if (current instanceof ExoPlayer) data.put("renderedFrames", session.renderedFrames + active.stats.video.rendered());
                data.put("droppedFrames", session.droppedFrames + (current instanceof MpvPlayer mpv ? mpv.dropped() : active.stats.video.dropped()));
            }
            if (!session.audioDecoder.isEmpty()) data.put("audioDecoder", session.audioDecoder);
        }
        events.emit("statistics", data);
    }

    private void emit() {
        if (destroyed() || media == null) return;
        updateMeter();
        MediaSession session = media;
        PlaybackState.Active active = activeSession();
        Player current = active == null ? null : active.player;
        DecodeStats activeStats = active == null ? null : active.stats;
        long emittedDuration = current == null ? session.durationMs
                : (current.getDuration() == C.TIME_UNSET ? session.source.segmentDuration() : Math.max(0, current.getDuration()));
        long emittedBuffered = current == null ? session.bufferedMs : Math.max(0, current.getBufferedPosition());
        String phase = switch (playback.kind()) {
            case FAILED -> "error";
            case AUDIO_ENDED -> "ended";
            case ACTIVE -> switch (current.getPlaybackState()) {
                case Player.STATE_READY -> "ready";
                case Player.STATE_ENDED -> "ended";
                case Player.STATE_BUFFERING -> session.firstFrame || session.audioReady ? "buffering" : "loading";
                default -> "loading";
            };
            case IDLE -> session.source.live && !session.desiredPlaying ? "paused" : "loading";
            case FALLBACK_DRAINING, RETRY_SCHEDULED, DESTROYED -> "loading";
        };
        Map<String, Object> data = new HashMap<>();
        data.put("id", session.source.id);
        data.put("phase", phase);
        data.put("requested", session.desiredPlaying);
        data.put("playing", current != null && current.isPlaying());
        data.put("muted", session.muted || volume == 0);
        if (systemLight > 0) data.put("systemLight", systemLight);
        data.put("externalSeekRevision", externalSeekRevision);
        data.put("positionMs", current == null ? session.positionMs : Math.max(0, current.getCurrentPosition()));
        data.put("durationMs", emittedDuration);
        data.put("durationEstimated", session.durationEstimated);
        data.put("segmentCount", session.source.segments.size());
        data.put("bufferedMs", emittedBuffered);
        data.put("speed", current == null ? (double) session.rate : (double) current.getPlaybackParameters().speed);
        data.put("width", session.width);
        data.put("height", session.height);
        if (Float.isFinite(session.pixelRatio) && session.pixelRatio > 0) data.put("pixelRatio", (double) session.pixelRatio);
        data.put("firstFrame", session.firstFrame);
        data.put("audioReady", session.audioReady);
        data.put("backgroundAudio", listeningActive());
        data.put("firstFrameMs", session.firstFrameMs);
        data.put("engine", current instanceof MpvPlayer ? "mpv" : current == null ? "" : "exo");
        data.put("droppedFrames", session.droppedFrames + (current instanceof MpvPlayer mpv ? mpv.dropped() : activeStats == null ? 0 : activeStats.video.dropped()));
        if (!(current instanceof MpvPlayer)) {
            data.put("renderedFrames", session.renderedFrames + (activeStats == null ? 0 : activeStats.video.rendered()));
            data.put("audioBuffers", session.audioBuffers + (activeStats == null ? 0 : activeStats.audio.rendered()));
        }
        data.put("audioDecoder", session.audioDecoder);
        data.put("errorCategory", session.errorCategory);
        data.put("videoFailure", session.videoFailure);
        data.put("errorCode", session.errorCode);
        data.put("retries", session.retryCount);
        data.put("decoder", session.decoder);
        data.put("candidate", session.candidate);
        data.put("foreground", inForeground(hostVisibility));
        data.put("released", current == null);
        if (playback instanceof PlaybackState.Failed failed) data.put("error", failed.message());
        events.emit("status", data);
    }

    @Override public void destroy() {
        if (destroyed()) return;
        ++lightQuery;
        unregisterLightObserver();
        pipGeometryListener = null;
        output.onDirectSurfaceReady(null);
        release(false, true);
        hostVisibility = HostVisibility.HIDDEN;
        media = null;
        overlay.release();
        application.unregisterActivityLifecycleCallbacks(this);
        application.unregisterComponentCallbacks(this);
        lifecycle.remove(this);
    }

    static boolean shouldTransform(boolean video, boolean live, boolean foreground, boolean resumed, boolean inPip) {
        return video && !live && foreground && resumed && !inPip;
    }

    private void updateOutput() {
        boolean video = (media != null && !media.source.audioOnly()) || (media == null && prepareSurface);
        Activity host = activity();
        boolean active = host == null || lifecycle.resumed(host) || lifecycle.keepMultiWindow(host);
        boolean inPip = host != null && host.isInPictureInPictureMode();
        boolean allowTransform = shouldTransform(video, media != null && media.source.live,
                hostVisibility == HostVisibility.FOREGROUND, active, inPip);
        output.configure(video, allowTransform ? orientation : PictureTransform.IDENTITY,
                activePlayer(), media != null && media.firstFrame);
    }

    void setPipGeometryListener(Runnable listener) { pipGeometryListener = listener; }
    boolean pipActivity(Activity owner) { return owner == activity(); }
    long pipSource() { return media == null ? -1 : media.identity; }
    boolean pipReady(Activity owner) {
        Player current = activePlayer();
        return owner == activity() && !destroyed() && inForeground(hostVisibility) && attached && media != null
                && media.firstFrame && current != null && current.isPlaying() && stage.isShown()
                && media.width > 0 && media.height > 0 && output.view().getWidth() > 0 && output.view().getHeight() > 0;
    }
    Rect pipBounds() {
        Rect rect = new Rect();
        return output.view().getGlobalVisibleRect(rect) ? rect : null;
    }
    double pipRatio() { return media != null && media.height > 0 ? (double) media.width * media.pixelRatio / media.height : 16.0 / 9; }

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
        if (media != null && media.heldRate != 0) command("hold", 0);
        if (lifecycle.keepPlaying(activity, this)) {
            hostVisibility = HostVisibility.PIP;
            updateOutput();
            updateDisplayMatch();
            updateSystem(false);
        } else if (lifecycle.keepMultiWindow(activity)) {
            hostVisibility = HostVisibility.FOREGROUND;
            updateOutput();
            updateDisplayMatch();
            updateSystem(false);
        } else if (listeningActive()) onHostPause();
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
        if (media == null || !activeForMemoryPressure(playback.kind())) return;
        media.desiredPlaying = false;
        release();
        playback = new PlaybackState.Failed("内存不足，播放已暂停，请重试。");
        media.recordError("memory_pressure", 0, false);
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
            int w0 = media == null ? 0 : media.width;
            int h0 = media == null ? 0 : media.height;
            float pr = media == null ? 1 : media.pixelRatio;
            int sw = Float.isFinite(pr) && pr > 0 ? Math.round(w0 * pr) : w0;
            if (output.view().getVisibility() == View.GONE) {
                overlay.layout(0, 0, 0, 0);
                return;
            }
            PictureTransform transform = output.orientation();
            long size = transform.exchangesAxes()
                    ? pictureSize(pictureFit, getWidth(), getHeight(), h0, sw)
                    : pictureSize(pictureFit, getWidth(), getHeight(), sw, h0);
            int w = (int) (size >>> 32), h = (int) size;
            int x = (getWidth() - w) / 2, y = (getHeight() - h) / 2;
            output.layout(x, y, w, h);
            overlay.layoutPicture(x, y, w, h, getWidth(), getHeight(), transform);
        }
    }

    record PlaybackOutput(int mib, int seconds, boolean customBuffer, double gainDb,
            String hardwareDecode, String superResolution, boolean hdr, boolean hdrContent,
            int sourceHeight, double sourceFps) {
        static PlaybackOutput parse(Map<?, ?> source, boolean live) {
            Map<?, ?> buffer = source.get("buffer") instanceof Map<?, ?> value ? value : Map.of();
            int mib = bounded(buffer.get("mib"), 8, 128, live ? 32 : 64);
            int seconds = bounded(buffer.get("seconds"), 3, 90, live ? 5 : 16);
            double gain = !live && source.get("volumeGainDb") instanceof Number db ? db.doubleValue() : 0;
            String hardware = switch (text(source.get("hardwareDecode"), "auto")) {
                case "compatible", "auto_copy" -> "compatible";
                case "software", "off" -> "software";
                default -> "auto";
            };
            String superResolution = live ? "off" : switch (text(source.get("superResolution"), "off")) {
                case "anime4k_s", "anime4kS" -> "anime4k_s";
                case "anime4k_m", "anime4kM" -> "anime4k_m";
                case "fsrcnnx" -> "fsrcnnx";
                case "art_cnn_c4f16", "artCnnC4F16", "art_cnn_c4_f16" -> "art_cnn_c4f16";
                case "fsr" -> "fsr";
                default -> "off";
            };
            Object rawHdr = source.get("hdr");
            boolean hdr = rawHdr instanceof Boolean flag
                    ? flag
                    : rawHdr instanceof String mode && ("auto".equalsIgnoreCase(mode)
                            || "on".equalsIgnoreCase(mode) || "expand".equalsIgnoreCase(mode));
            boolean hdrContent = Boolean.TRUE.equals(source.get("hdrContent"));
            int sourceHeight = bounded(source.get("sourceHeight"), 1, 16384, 0);
            double sourceFps = source.get("sourceFps") instanceof Number n
                    && Double.isFinite(n.doubleValue()) && n.doubleValue() > 0 && n.doubleValue() <= 240
                    ? n.doubleValue() : 0;
            return new PlaybackOutput(mib, seconds, !buffer.isEmpty(),
                    Double.isFinite(gain) ? Math.min(12, Math.max(-96, gain)) : 0,
                    hardware, superResolution, hdr, hdrContent, sourceHeight, sourceFps);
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
            String userAgent, String title, String artist, String shareUrl, String videoMime, String audioMime, List<LocalMedia.Segment> segments, boolean local, boolean live,
            long position, boolean playing, float rate, boolean muted, long limitMs,
            boolean previous, boolean next, boolean systemMedia, boolean pauseOnDisconnect,
            boolean seekTrackKeys, long stepMs, PlaybackOutput output, StartupVideo startup) {
        boolean audioOnly() { return video.isEmpty() && segments.isEmpty(); }
        boolean canStartFromCacheOrDash(long position) {
            if (startup != null) return position < startup.target().durationMs() - 6000;
            return position == 0 && !local && !live && limitMs == 0 && !video.isEmpty()
                    && StartupCache.hasCellularStart(video.get(0), referer, userAgent);
        }
        long segmentDuration() {
            long total = 0;
            for (LocalMedia.Segment segment : segments) total += segment.durationMs();
            return total;
        }
        boolean sameMedia(Source other) {
            return id == other.id && java.util.Objects.equals(startup, other.startup)
                    && output.equals(other.output) && live == other.live && limitMs == other.limitMs && muted == other.muted && video.equals(other.video) && audio.equals(other.audio)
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
        String artist = systemMedia ? text(map.get("artist"), "") : "";
        if (artist.length() > 256) artist = artist.substring(0, 256);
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
        if (live && Boolean.TRUE.equals(map.get("audioOnly"))) {
            audio = video;
            audioMime = videoMime;
            video = List.of();
        }
        String shareUrl = systemMedia && !local && !live ? text(map.get("shareUrl"), "") : "";
        StartupVideo startup = null;
        if (!live && !local && !audioOnly && limitMs == 0 && !Boolean.TRUE.equals(map.get("preview"))
                && map.get("startup") instanceof Map<?, ?> intro && intro.get("url") instanceof String url) {
            startup = StartupVideo.parse(intro, urls(List.of(url)).get(0));
        }
        return new Source(id.longValue(), video, audio, referer, agent, title, artist, shareUrl, videoMime, audioMime, segments, local, live,
                position, !Boolean.FALSE.equals(map.get("playing")), (float) speed, Boolean.TRUE.equals(map.get("muted")), limitMs,
                Boolean.TRUE.equals(map.get("hasPrevious")), Boolean.TRUE.equals(map.get("hasNext")),
                systemMedia, !Boolean.FALSE.equals(map.get("pauseOnDisconnect")),
                Boolean.TRUE.equals(map.get("seekTrackKeys")), step * 1000, PlaybackOutput.parse(map, live), startup);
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
        if (hostVisibility != HostVisibility.FOREGROUND || media == null || media.source.live
                || !(media.source.previous || media.source.next)) return false;
        Activity host = activity();
        return lifecycle.resumed(host) && !lifecycle.keepPlaying(host, this);
    }

    String publicShareUrl() { return media == null ? "" : media.source.shareUrl; }

    private void updateSystem(boolean force) {
        if (systemPlayback != null && playback instanceof PlaybackState.Active active && media != null) {
            Source source = media.source;
            Player current = active.player;
            long duration = current.getDuration() == C.TIME_UNSET ? source.segmentDuration() : Math.max(0, current.getDuration());
            boolean systemActive = source.systemMedia || active.listeningState().isOpen();
            systemPlayback.setActive(systemActive);
            if (!systemActive) return;
            boolean seek = source.seekTrackKeys && !source.live && current.isCurrentMediaItemSeekable();
            boolean skip = !source.seekTrackKeys && canNavigate();
            systemPlayback.update(current, source.title, source.artist, source.systemMedia ? media.artwork : null,
                    source.live ? -1 : duration, source.live,
                    seek || (skip && source.previous), seek || (skip && source.next), force);
        }
    }

    private void captureFrame(Object args) {
        MediaSession session = media;
        if (session == null) return;
        long sessionId = session.source.id;
        if (args instanceof Map<?, ?> map && map.get("id") instanceof Number num && num.longValue() != sessionId) {
            return;
        }
        if (session.source.audioOnly() || !session.firstFrame || !inForeground(hostVisibility) || !attached) {
            emitScreenshot(sessionId, false, "当前画面不可截图");
            return;
        }
        String rawTitle = args instanceof Map<?, ?> map ? text(map.get("title"), "") : "";
        View target = output.view();
        if (target instanceof TextureView texture) {
            Bitmap bitmap = texture.getBitmap();
            if (bitmap == null) {
                emitScreenshot(sessionId, false, "无法读取视频画面");
                return;
            }
            saveScreenshotBitmap(sessionId, bitmap, rawTitle);
            return;
        }
        if (target instanceof SurfaceView surface && surface.getHolder() != null
                && surface.getHolder().getSurface() != null && surface.getHolder().getSurface().isValid()) {
            int width = session.width > 0 ? session.width : surface.getWidth();
            int height = session.height > 0 ? session.height : surface.getHeight();
            if (width <= 0 || height <= 0) {
                emitScreenshot(sessionId, false, "当前画面尺寸无效");
                return;
            }
            int maxDim = 3840;
            if (width > maxDim || height > maxDim) {
                float scale = Math.min((float) maxDim / width, (float) maxDim / height);
                width = Math.max(1, Math.round(width * scale));
                height = Math.max(1, Math.round(height * scale));
            }
            Bitmap bitmap;
            try {
                bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
            } catch (OutOfMemoryError e) {
                emitScreenshot(sessionId, false, "内存不足");
                return;
            }
            try {
                PixelCopy.request(surface, bitmap, result -> {
                    if (result == PixelCopy.SUCCESS) {
                        saveScreenshotBitmap(sessionId, bitmap, rawTitle);
                    } else {
                        bitmap.recycle();
                        emitScreenshot(sessionId, false, "画面捕获失败");
                    }
                }, handler);
            } catch (IllegalArgumentException e) {
                bitmap.recycle();
                emitScreenshot(sessionId, false, "画面暂未就绪");
            }
            return;
        }
        emitScreenshot(sessionId, false, "当前播放画面暂不支持截图");
    }

    private void saveScreenshotBitmap(long sessionId, Bitmap bitmap, String rawTitle) {
        String safeTitle = rawTitle.replaceAll("[\\\\/:*?\"<>|\\p{Cntrl}]", "_").trim();
        if (safeTitle.length() > 36) safeTitle = safeTitle.substring(0, 36);
        String stamp = new SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(new Date());
        String filename = (safeTitle.isEmpty() ? "GiliGili_" : safeTitle + "_") + stamp + ".png";
        SCREENSHOT_IO.execute(() -> {
            boolean saved = false;
            String message = "保存截图失败";
            try {
                ContentResolver resolver = application.getContentResolver();
                ContentValues values = new ContentValues();
                values.put(MediaStore.Images.Media.DISPLAY_NAME, filename);
                values.put(MediaStore.Images.Media.MIME_TYPE, "image/png");
                values.put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/GiliGili");
                values.put(MediaStore.Images.Media.IS_PENDING, 1);
                Uri uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values);
                if (uri != null) {
                    try (OutputStream out = resolver.openOutputStream(uri)) {
                        if (out != null && bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)) {
                            ContentValues done = new ContentValues();
                            done.put(MediaStore.Images.Media.IS_PENDING, 0);
                            resolver.update(uri, done, null, null);
                            saved = true;
                            message = "截图已保存到相册 Pictures/GiliGili";
                        } else {
                            resolver.delete(uri, null, null);
                        }
                    } catch (Exception e) {
                        resolver.delete(uri, null, null);
                        throw e;
                    }
                }
                if (!saved) {
                    File dir = new File(application.getExternalFilesDir(Environment.DIRECTORY_PICTURES), "GiliGili");
                    if (dir.exists() || dir.mkdirs()) {
                        File outFile = new File(dir, filename);
                        try (FileOutputStream fos = new FileOutputStream(outFile)) {
                            if (bitmap.compress(Bitmap.CompressFormat.PNG, 100, fos)) {
                                saved = true;
                                message = "截图已保存";
                            }
                        }
                    }
                }
            } catch (Exception e) {
                android.util.Log.w("GiliGiliMedia", "screenshot failed", e);
            } finally {
                bitmap.recycle();
            }
            emitScreenshot(sessionId, saved, message);
        });
    }

    private void emitScreenshot(long sessionId, boolean ok, String message) {
        handler.post(() -> {
            if (!destroyed()) {
                events.emit("screenshot", Map.of("id", sessionId, "ok", ok, "message", message));
            }
        });
    }

    private boolean failedVideoTrack(MediaSession session, PlaybackException error) {
        Source source = session.source;
        if (source.local || source.live || source.audioOnly()) return false;
        if (error instanceof ExoPlaybackException ex && ex.type == ExoPlaybackException.TYPE_RENDERER) {
            return ex.rendererFormat != null && ex.rendererFormat.sampleMimeType != null
                    && ex.rendererFormat.sampleMimeType.startsWith("video/");
        }
        int videoIndex = session.candidate / Math.max(1, source.audio.size());
        Throwable cause = error;
        for (int depth = 0; cause != null && depth < 16; depth++, cause = cause.getCause()) {
            if (cause instanceof HttpDataSource.HttpDataSourceException http) {
                return videoIndex < source.video.size() && source.video.get(videoIndex).equals(http.dataSpec.uri);
            }
        }
        return false;
    }

    private int nextCandidate(MediaSession session, PlaybackException error) {
        Source source = session.source;
        if (!source.segments.isEmpty()) return -1;
        if (source.audioOnly()) {
            for (int next = 0; next < source.audio.size(); next++) {
                if (!session.attemptedCandidates.contains(next)) return next;
            }
            return -1;
        }
        int audioCount = Math.max(1, source.audio.size());
        int videoIndex = session.candidate / audioCount, audioIndex = session.candidate % audioCount;
        boolean audioFailed = false;
        Throwable cause = error;
        for (int depth = 0; cause != null && depth < 16; depth++, cause = cause.getCause()) {
            if (cause instanceof HttpDataSource.HttpDataSourceException http && !source.audio.isEmpty()
                    && source.audio.get(audioIndex).equals(http.dataSpec.uri)) audioFailed = true;
        }
        for (int next = (audioFailed ? audioIndex : videoIndex) + 1;
                next < (audioFailed ? source.audio.size() : source.video.size()); next++) {
            int alternative = audioFailed ? videoIndex * audioCount + next : next * audioCount + audioIndex;
            if (!session.attemptedCandidates.contains(alternative)) return alternative;
        }
        for (int next = 0; next < source.video.size() * audioCount; next++) {
            if (!session.attemptedCandidates.contains(next)) return next;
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
