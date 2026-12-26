package io.github.giligili;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.graphics.SurfaceTexture;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.TextureView;
import androidx.media3.common.C;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.PlaybackParameters;
import androidx.media3.common.SimpleBasePlayer;
import androidx.media3.common.VideoSize;
import androidx.media3.common.util.UnstableApi;
import com.google.common.util.concurrent.Futures;
import com.google.common.util.concurrent.ListenableFuture;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.List;
import java.util.Map;
import java.util.WeakHashMap;
import java.util.concurrent.CompletableFuture;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

@UnstableApi
final class MpvPlayer extends SimpleBasePlayer implements SurfaceHolder.Callback, TextureView.SurfaceTextureListener {
    private static native long open(Surface surface, String request);
    private static native void control(long handle, int command, long value);
    private static native String poll(long handle);

    private static final int CLOSE = 0, PAUSE = 1, SEEK = 2, RATE = 3, VOLUME = 4;
    private static final Commands COMMANDS = new Commands.Builder().addAll(COMMAND_PLAY_PAUSE,
            COMMAND_PREPARE, COMMAND_RELEASE, COMMAND_SET_VIDEO_SURFACE, COMMAND_SET_VOLUME,
            COMMAND_SET_SPEED_AND_PITCH, COMMAND_GET_CURRENT_MEDIA_ITEM,
            COMMAND_GET_TIMELINE, COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM).build();
    private static final Map<Surface, CompletableFuture<Void>> retiring = new WeakHashMap<>();
    private static CompletableFuture<String> certificates;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Runnable refresh = this::update;
    private final Context context;
    private final VideoSurface.Source source;
    private final int candidate;
    private final AudioManager audio;
    private final AudioFocusRequest focus;
    private final PowerManager.WakeLock wake;
    enum AudioFocusState { UNFOCUSED, FOCUSED, TRANSIENT_LOSS }

    sealed interface EngineState permits EngineState.Idle, EngineState.Prepared,
            EngineState.AwaitingSurfaceRetire, EngineState.Running,
            EngineState.Failed, EngineState.Released {
        enum Kind { IDLE, PREPARED, AWAITING_SURFACE_RETIRE, RUNNING, FAILED, RELEASED }
        Kind kind();
        final class Idle implements EngineState {
            static final Idle INSTANCE = new Idle();
            private Idle() {}
            @Override public Kind kind() { return Kind.IDLE; }
        }
        final class Prepared implements EngineState {
            static final Prepared INSTANCE = new Prepared();
            private Prepared() {}
            @Override public Kind kind() { return Kind.PREPARED; }
        }
        record AwaitingSurfaceRetire(long generation) implements EngineState {
            @Override public Kind kind() { return Kind.AWAITING_SURFACE_RETIRE; }
        }
        final class Running implements EngineState {
            final long handle;
            boolean nativePaused;
            boolean loaded;
            Long pendingSeekMs;
            long revision;
            Running(long handle, boolean nativePaused) {
                this.handle = handle;
                this.nativePaused = nativePaused;
            }
            @Override public Kind kind() { return Kind.RUNNING; }
            boolean queueOrDispatchSeek(long ms) {
                if (loaded) {
                    revision++;
                    return true;
                }
                pendingSeekMs = ms;
                return false;
            }
            Long markLoadedAndTakeSeek(String phase) {
                if (loaded || !("playing".equals(phase) || "paused".equals(phase) || "ended".equals(phase))) {
                    return null;
                }
                loaded = true;
                Long target = pendingSeekMs;
                pendingSeekMs = null;
                if (target != null) revision++;
                return target;
            }
        }
        record Failed(PlaybackException error) implements EngineState {
            @Override public Kind kind() { return Kind.FAILED; }
        }
        final class Released implements EngineState {
            static final Released INSTANCE = new Released();
            private Released() {}
            @Override public Kind kind() { return Kind.RELEASED; }
        }
        static CompletableFuture<Void> closeAsync(Runnable closeAction, Runnable releaseOwnedSurface) {
            return CompletableFuture.runAsync(() -> {
                try {
                    closeAction.run();
                } finally {
                    if (releaseOwnedSurface != null) releaseOwnedSurface.run();
                }
            });
        }
        static CompletableFuture<Void> combineStopped(CompletableFuture<Void> previous, CompletableFuture<Void> next) {
            return previous.isDone() ? next : CompletableFuture.allOf(previous, next);
        }
        static boolean shouldResumeAfterRetire(EngineState engine, long callbackGeneration, long currentGeneration) {
            return engine instanceof AwaitingSurfaceRetire waiting
                    && waiting.generation() == callbackGeneration
                    && callbackGeneration == currentGeneration;
        }
    }

    sealed interface OutputTarget permits OutputTarget.None, OutputTarget.Holder, OutputTarget.Texture {
        enum Kind { NONE, HOLDER, TEXTURE }
        Kind kind();
        Surface surface();
        boolean ownsSurface();
        OutputTarget withoutSurface();
        final class None implements OutputTarget {
            static final None INSTANCE = new None();
            private None() {}
            @Override public Kind kind() { return Kind.NONE; }
            @Override public Surface surface() { return null; }
            @Override public boolean ownsSurface() { return false; }
            @Override public OutputTarget withoutSurface() { return this; }
        }
        record Holder(SurfaceHolder holder, Surface surface) implements OutputTarget {
            @Override public Kind kind() { return Kind.HOLDER; }
            @Override public boolean ownsSurface() { return false; }
            @Override public OutputTarget withoutSurface() { return surface == null ? this : new Holder(holder, null); }
        }
        record Texture(TextureView view, Surface surface) implements OutputTarget {
            @Override public Kind kind() { return Kind.TEXTURE; }
            @Override public boolean ownsSurface() { return true; }
            @Override public OutputTarget withoutSurface() { return surface == null ? this : new Texture(view, null); }
        }
    }

    private AudioFocusState audioFocus = AudioFocusState.UNFOCUSED;
    private EngineState engine = EngineState.Idle.INSTANCE;
    private OutputTarget output = OutputTarget.None.INSTANCE;
    private long surfaceGeneration;
    private boolean background, playing, first, seekable;
    private long position, duration, buffered;
    private int state = STATE_IDLE;
    private float volume;
    private PlaybackParameters speed;
    private VideoSize size = VideoSize.UNKNOWN;
    private String ca;
    private CompletableFuture<Void> stopped = CompletableFuture.completedFuture(null);
    private JSONObject snapshot = new JSONObject();

    static boolean available() {
        try {
            System.loadLibrary("gili_mpv");
            return true;
        } catch (UnsatisfiedLinkError missing) {
            return false;
        }
    }

    MpvPlayer(Context app, VideoSurface.Source source, int candidate, long position,
              boolean playing, float rate, float volume) {
        super(Looper.getMainLooper());
        context = app;
        this.source = source;
        this.candidate = candidate;
        this.position = position;
        this.playing = playing;
        this.speed = new PlaybackParameters(rate);
        this.volume = volume;
        audio = app.getSystemService(AudioManager.class);
        focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(new android.media.AudioAttributes.Builder()
                        .setUsage(android.media.AudioAttributes.USAGE_MEDIA)
                        .setContentType(android.media.AudioAttributes.CONTENT_TYPE_MOVIE).build())
                .setOnAudioFocusChangeListener(this::focusChanged, main).build();
        wake = app.getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "GiliGili:mpv");
        if (!source.local()) {
            if (certificates == null || certificates.isCompletedExceptionally()) {
                certificates = CompletableFuture.supplyAsync(() -> installCertificates(app));
            }
            certificates.whenCompleteAsync((path, failure) -> {
                if (engine.kind() == EngineState.Kind.RELEASED || engine.kind() == EngineState.Kind.FAILED) return;
                if (failure != null) fail();
                else { ca = path; start(); }
            }, main::post);
        }
    }

    private static String installCertificates(Context app) {
        var target = app.getCacheDir().toPath().resolve("mpv-ca.pem");
        try (var input = app.getAssets().open("cacert.pem")) {
            Files.copy(input, target, StandardCopyOption.REPLACE_EXISTING);
            return target.toString();
        } catch (IOException failure) {
            throw new IllegalStateException(failure);
        }
    }

    private final BroadcastReceiver noisy = new BroadcastReceiver() {
        @Override public void onReceive(Context context, Intent intent) {
            if (engine.kind() != EngineState.Kind.RELEASED && source.pauseOnDisconnect()
                    && AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(intent.getAction())) pause();
        }
    };

    private void focusChanged(int change) {
        if (audioFocus == AudioFocusState.UNFOCUSED || engine.kind() == EngineState.Kind.RELEASED) return;
        if (change == AudioManager.AUDIOFOCUS_LOSS) {
            audioFocus = AudioFocusState.FOCUSED;
            pause();
        } else if (change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
            audioFocus = AudioFocusState.TRANSIENT_LOSS;
            applyPlayback();
            invalidateState();
        } else if (change == AudioManager.AUDIOFOCUS_GAIN) {
            audioFocus = AudioFocusState.FOCUSED;
            applyPlayback();
            invalidateState();
        }
    }

    private void applyPlayback() {
        boolean engineActive = switch (engine.kind()) {
            case PREPARED, AWAITING_SURFACE_RETIRE, RUNNING -> true;
            case IDLE, FAILED, RELEASED -> false;
        };
        boolean active = engineActive && playing && state != STATE_ENDED;
        if (active && volume > 0 && audioFocus == AudioFocusState.UNFOCUSED) {
            if (audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                audioFocus = AudioFocusState.FOCUSED;
                context.registerReceiver(noisy, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
            } else {
                playing = false;
                active = false;
            }
        }
        if ((!active || volume == 0) && audioFocus != AudioFocusState.UNFOCUSED) {
            audio.abandonAudioFocusRequest(focus);
            context.unregisterReceiver(noisy);
            audioFocus = AudioFocusState.UNFOCUSED;
        }
        boolean interrupted = audioFocus == AudioFocusState.TRANSIENT_LOSS;
        boolean paused = !active || interrupted;
        if (engine instanceof EngineState.Running running && paused != running.nativePaused) {
            running.nativePaused = paused;
            control(running.handle, PAUSE, paused ? 1 : 0);
        }
        boolean hold = active && background && !interrupted;
        if (hold && !wake.isHeld()) wake.acquire();
        if (!hold && wake.isHeld()) wake.release();
    }

    void background(boolean active) {
        background = active;
        applyPlayback();
    }

    @Override protected State getState() {
        var item = new MediaItemData.Builder(source.id()).setIsSeekable(seekable)
                .setDurationUs(duration > 0 ? duration * 1000 : C.TIME_UNSET).build();
        PlaybackException currentError = engine instanceof EngineState.Failed failed ? failed.error() : null;
        var result = new State.Builder().setAvailableCommands(COMMANDS)
                .setPlaylist(List.of(item)).setCurrentMediaItemIndex(0)
                .setPlaybackState(state).setPlayerError(currentError)
                .setPlayWhenReady(playing, PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST)
                .setPlaybackSuppressionReason(audioFocus == AudioFocusState.TRANSIENT_LOSS
                        ? PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS
                        : PLAYBACK_SUPPRESSION_REASON_NONE)
                .setVolume(volume).setPlaybackParameters(speed).setContentPositionMs(position)
                .setContentBufferedPositionMs(() -> Math.max(position, buffered))
                .setTotalBufferedDurationMs(() -> Math.max(0, buffered - position))
                .setVideoSize(size).setNewlyRenderedFirstFrame(first).build();
        first = false;
        return result;
    }

    @Override protected ListenableFuture<?> handlePrepare() {
        if (engine.kind() != EngineState.Kind.IDLE) return Futures.immediateVoidFuture();
        engine = EngineState.Prepared.INSTANCE;
        state = STATE_BUFFERING;
        applyPlayback();
        start();
        return Futures.immediateVoidFuture();
    }

    private String path(Uri uri) { return source.local() ? uri.getPath() : uri.toString(); }

    private void start() {
        if (engine.kind() != EngineState.Kind.PREPARED) return;
        if (!source.local() && ca == null) return;
        Surface targetSurface = output.surface();
        if (!source.audioOnly() && (targetSurface == null || !targetSurface.isValid())) return;
        var pending = targetSurface == null ? null : retiring.get(targetSurface);
        if (pending != null && !pending.isDone()) {
            long token = surfaceGeneration;
            engine = new EngineState.AwaitingSurfaceRetire(token);
            pending.thenRunAsync(() -> onSurfaceRetired(token), main::post);
            return;
        }
        try {
            int count = Math.max(1, source.audio().size());
            JSONArray segments = new JSONArray();
            for (var segment : source.segments()) {
                segments.put(new JSONArray().put(segment.uri().getPath()).put(segment.durationMs()));
            }
            boolean paused = !playing || audioFocus == AudioFocusState.TRANSIENT_LOSS;
            var request = new JSONObject()
                    .put("primary", source.audioOnly() ? path(source.audio().get(candidate))
                            : source.video().isEmpty() ? "" : path(source.video().get(candidate / count)))
                    .put("audio", source.audioOnly() || source.audio().isEmpty() ? null : path(source.audio().get(candidate % count)))
                    .put("segments", segments).put("audioOnly", source.audioOnly())
                    .put("root", source.local() ? new File(context.getFilesDir(), "giligili").getPath() : null)
                    .put("live", source.live()).put("agent", source.userAgent()).put("referer", source.referer())
                    .put("ca", ca).put("position", source.live() ? 0 : position).put("paused", paused)
                    .put("buffer", new JSONObject().put("mib", source.output().mib()).put("seconds", source.output().seconds()))
                    .put("volumeGainDb", source.output().gainDb())
                    .put("rate", Math.round(speed.speed * 100)).put("volume", Math.round(volume * 100));
            long opened = open(targetSurface, request.toString());
            if (opened == 0) main.post(this::fail);
            else {
                engine = new EngineState.Running(opened, paused);
                main.post(refresh);
            }
        } catch (JSONException | UnsatisfiedLinkError failure) {
            main.post(this::fail);
        }
    }

    private void onSurfaceRetired(long token) {
        if (!EngineState.shouldResumeAfterRetire(engine, token, surfaceGeneration)) return;
        engine = EngineState.Prepared.INSTANCE;
        start();
    }

    private void update() {
        if (!(engine instanceof EngineState.Running running)) return;
        String data = poll(running.handle);
        if (data != null) {
            try {
                JSONObject value = new JSONObject(data);
                String phase = value.getString("phase");
                if ("failed".equals(phase)) { fail(); return; }
                first |= value.optBoolean("frame");
                Long deferredSeek = running.markLoadedAndTakeSeek(phase);
                if (deferredSeek != null) {
                    position = deferredSeek;
                    state = STATE_BUFFERING;
                    control(running.handle, SEEK, deferredSeek);
                    invalidateState();
                    main.postDelayed(refresh, 16);
                    return;
                }
                if (running.pendingSeekMs != null) {
                    if (engine instanceof EngineState.Running) main.postDelayed(refresh, 16);
                    return;
                }
                if (value.optLong("revision") >= running.revision) {
                    snapshot = value;
                    position = Math.max(0, value.optLong("position"));
                    duration = Math.max(0, value.optLong("duration"));
                    buffered = value.optLong("bufferEnd", position + value.optLong("bufferMs"));
                    seekable = value.optBoolean("seekable");
                    JSONArray dimensions = value.optJSONArray("size");
                    if (dimensions != null) size = new VideoSize(dimensions.getInt(0), dimensions.getInt(1));
                    state = switch (phase) {
                        case "playing", "paused" -> STATE_READY;
                        case "ended" -> STATE_ENDED;
                        default -> STATE_BUFFERING;
                    };
                    if (state == STATE_ENDED) applyPlayback();
                    invalidateState();
                }
            } catch (JSONException invalid) {
                fail();
                return;
            }
        }
        if (engine instanceof EngineState.Running) {
            long delay = state == STATE_BUFFERING ? 16 : playing && state != STATE_ENDED ? 50 : 250;
            main.postDelayed(refresh, delay);
        }
    }

    String decoder() { return snapshot.isNull("decoder") ? "" : snapshot.optString("decoder"); }
    String audioDecoder() { return snapshot.isNull("audioCodec") ? "" : snapshot.optString("audioCodec"); }
    long dropped() { return snapshot.optLong("droppedFrames"); }

    void statistics(Map<String, Object> out) {
        for (String field : List.of("videoCodec", "audioCodec", "sourceFps", "primaries", "range",
                "channels", "sampleRate", "videoBitrate", "audioBitrate", "bitDepth", "bufferMs")) {
            if (!snapshot.isNull(field)) out.put(field, snapshot.opt(field));
        }
    }

    private void fail() {
        if (engine.kind() == EngineState.Kind.RELEASED || engine.kind() == EngineState.Kind.FAILED) return;
        detach();
        state = STATE_IDLE;
        engine = new EngineState.Failed(new PlaybackException("mpv", null, PlaybackException.ERROR_CODE_DECODING_FAILED));
        applyPlayback();
        invalidateState();
    }

    @Override protected ListenableFuture<?> handleSetPlayWhenReady(boolean value) {
        position = getCurrentPosition();
        playing = value;
        applyPlayback();
        return Futures.immediateVoidFuture();
    }

    @Override protected ListenableFuture<?> handleSeek(int index, long ms, int command) {
        position = Math.max(0, ms);
        state = STATE_BUFFERING;
        if (engine instanceof EngineState.Running running) {
            if (running.queueOrDispatchSeek(position)) {
                control(running.handle, SEEK, position);
            }
            main.removeCallbacks(refresh);
            main.post(refresh);
        }
        applyPlayback();
        return Futures.immediateVoidFuture();
    }

    @Override protected ListenableFuture<?> handleSetPlaybackParameters(PlaybackParameters parameters) {
        position = getCurrentPosition();
        speed = parameters;
        if (engine instanceof EngineState.Running running) {
            control(running.handle, RATE, Math.round(speed.speed * 100));
        }
        return Futures.immediateVoidFuture();
    }

    @Override protected ListenableFuture<?> handleSetVolume(float value) {
        volume = value;
        if (engine instanceof EngineState.Running running) {
            control(running.handle, VOLUME, Math.round(value * 100));
        }
        applyPlayback();
        return Futures.immediateVoidFuture();
    }

    private void detach() {
        main.removeCallbacks(refresh);
        ++surfaceGeneration;
        Surface detachedSurface = output.surface();
        Surface ownedSurface = output.ownsSurface() ? detachedSurface : null;
        output = output.withoutSurface();
        switch (engine.kind()) {
            case RUNNING -> {
                EngineState.Running running = (EngineState.Running) engine;
                position = running.pendingSeekMs != null ? running.pendingSeekMs : getCurrentPosition();
                long old = running.handle;
                engine = EngineState.Prepared.INSTANCE;
                CompletableFuture<Void> closing = EngineState.closeAsync(
                        () -> control(old, CLOSE, 0),
                        ownedSurface == null ? null : ownedSurface::release);
                stopped = EngineState.combineStopped(stopped, closing);
                if (detachedSurface != null) retiring.put(detachedSurface, closing);
            }
            case AWAITING_SURFACE_RETIRE -> {
                engine = EngineState.Prepared.INSTANCE;
                if (ownedSurface != null) ownedSurface.release();
            }
            case IDLE, PREPARED, FAILED, RELEASED -> {
                if (ownedSurface != null) ownedSurface.release();
            }
        }
    }

    void afterStop(Runnable action) {
        stopped.thenRunAsync(action, main::post);
    }

    private void clearOutput() {
        detach();
        switch (output.kind()) {
            case NONE -> {}
            case HOLDER -> ((OutputTarget.Holder) output).holder().removeCallback(this);
            case TEXTURE -> ((OutputTarget.Texture) output).view().setSurfaceTextureListener(null);
        }
        output = OutputTarget.None.INSTANCE;
    }

    @Override protected ListenableFuture<?> handleSetVideoOutput(Object target) {
        clearOutput();
        if (engine.kind() == EngineState.Kind.RELEASED) return Futures.immediateVoidFuture();
        if (target instanceof SurfaceView view) {
            SurfaceHolder holder = view.getHolder();
            output = new OutputTarget.Holder(holder, null);
            holder.addCallback(this);
            if (holder.getSurface().isValid()) surfaceCreated(holder);
        } else if (target instanceof TextureView view) {
            output = new OutputTarget.Texture(view, null);
            view.setSurfaceTextureListener(this);
            if (view.isAvailable()) onSurfaceTextureAvailable(view.getSurfaceTexture(), view.getWidth(), view.getHeight());
        }
        return Futures.immediateVoidFuture();
    }

    @Override protected ListenableFuture<?> handleClearVideoOutput(Object target) {
        if (!source.audioOnly()) clearOutput();
        return Futures.immediateVoidFuture();
    }

    @Override public void surfaceCreated(SurfaceHolder target) {
        if (!(output instanceof OutputTarget.Holder current) || current.holder() != target) return;
        if (current.surface() != null) detach();
        ++surfaceGeneration;
        output = new OutputTarget.Holder(target, target.getSurface());
        start();
    }

    @Override public void surfaceDestroyed(SurfaceHolder target) {
        if (output instanceof OutputTarget.Holder current && current.holder() == target) detach();
    }
    @Override public void surfaceChanged(SurfaceHolder target, int format, int w, int h) {}

    @Override public void onSurfaceTextureAvailable(SurfaceTexture target, int width, int height) {
        if (!(output instanceof OutputTarget.Texture current)) return;
        if (current.surface() != null) detach();
        ++surfaceGeneration;
        output = new OutputTarget.Texture(current.view(), new Surface(target));
        start();
    }
    @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture target) {
        if (output instanceof OutputTarget.Texture) detach();
        return true;
    }
    @Override public void onSurfaceTextureSizeChanged(SurfaceTexture target, int width, int height) {}
    @Override public void onSurfaceTextureUpdated(SurfaceTexture target) {}

    @Override protected ListenableFuture<?> handleRelease() {
        clearOutput();
        engine = EngineState.Released.INSTANCE;
        applyPlayback();
        return Futures.immediateVoidFuture();
    }
}
