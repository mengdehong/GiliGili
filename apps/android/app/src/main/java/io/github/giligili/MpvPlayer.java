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
    private boolean focused, interrupted, background, released, prepared, playing, first, seekable;
    private boolean nativePaused;
    private long position, duration, buffered, handle, revision;
    private int state = STATE_IDLE;
    private float volume;
    private PlaybackParameters speed;
    private PlaybackException error;
    private VideoSize size = VideoSize.UNKNOWN;
    private SurfaceHolder holder;
    private TextureView texture;
    private Surface surface;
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
                if (released) return;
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
            if (!released && source.pauseOnDisconnect() && AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(intent.getAction())) pause();
        }
    };

    private void focusChanged(int change) {
        if (!focused || released) return;
        if (change == AudioManager.AUDIOFOCUS_LOSS) {
            interrupted = false;
            pause();
        } else if (change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
            interrupted = true;
            applyPlayback();
            invalidateState();
        } else if (change == AudioManager.AUDIOFOCUS_GAIN) {
            interrupted = false;
            applyPlayback();
            invalidateState();
        }
    }

    private void applyPlayback() {
        boolean active = prepared && playing && !released && error == null && state != STATE_ENDED;
        if (active && volume > 0 && !focused) {
            focused = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
            if (focused) context.registerReceiver(noisy, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
            else { playing = false; active = false; }
        }
        if ((!active || volume == 0) && focused) {
            audio.abandonAudioFocusRequest(focus);
            context.unregisterReceiver(noisy);
            focused = interrupted = false;
        }
        boolean paused = !active || interrupted;
        if (handle != 0 && paused != nativePaused) {
            nativePaused = paused;
            control(handle, PAUSE, paused ? 1 : 0);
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
        var result = new State.Builder().setAvailableCommands(COMMANDS)
                .setPlaylist(List.of(item)).setCurrentMediaItemIndex(0)
                .setPlaybackState(state).setPlayerError(error)
                .setPlayWhenReady(playing, PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST)
                .setPlaybackSuppressionReason(interrupted ? PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS
                        : PLAYBACK_SUPPRESSION_REASON_NONE)
                .setVolume(volume).setPlaybackParameters(speed).setContentPositionMs(position)
                .setContentBufferedPositionMs(() -> Math.max(position, buffered))
                .setTotalBufferedDurationMs(() -> Math.max(0, buffered - position))
                .setVideoSize(size).setNewlyRenderedFirstFrame(first).build();
        first = false;
        return result;
    }

    @Override protected ListenableFuture<?> handlePrepare() {
        prepared = true;
        state = STATE_BUFFERING;
        applyPlayback();
        start();
        return Futures.immediateVoidFuture();
    }

    private String path(Uri uri) { return source.local() ? uri.getPath() : uri.toString(); }

    private void start() {
        if (!prepared || released || handle != 0 || error != null || (!source.local() && ca == null)) return;
        if (!source.audioOnly() && (surface == null || !surface.isValid())) return;
        var pending = retiring.get(surface);
        if (pending != null && !pending.isDone()) {
            pending.thenRunAsync(this::start, main::post);
            return;
        }
        try {
            int count = Math.max(1, source.audio().size());
            JSONArray segments = new JSONArray();
            for (var segment : source.segments()) {
                segments.put(new JSONArray().put(segment.uri().getPath()).put(segment.durationMs()));
            }
            var request = new JSONObject()
                    .put("primary", source.audioOnly() ? path(source.audio().get(candidate))
                            : source.video().isEmpty() ? "" : path(source.video().get(candidate / count)))
                    .put("audio", source.audioOnly() || source.audio().isEmpty() ? null : path(source.audio().get(candidate % count)))
                    .put("segments", segments).put("audioOnly", source.audioOnly())
                    .put("root", source.local() ? new File(context.getFilesDir(), "giligili").getPath() : null)
                    .put("live", source.live()).put("agent", source.userAgent()).put("referer", source.referer())
                    .put("ca", ca).put("position", source.live() ? 0 : position).put("paused", !playing || interrupted)
                    .put("buffer", new JSONObject().put("mib", source.output().mib()).put("seconds", source.output().seconds()))
                    .put("volumeGainDb", source.output().gainDb())
                    .put("rate", Math.round(speed.speed * 100)).put("volume", Math.round(volume * 100));
            revision = 0;
            nativePaused = !playing || interrupted;
            handle = open(surface, request.toString());
            if (handle == 0) main.post(this::fail);
            else main.post(refresh);
        } catch (JSONException | UnsatisfiedLinkError failure) {
            main.post(this::fail);
        }
    }

    private void update() {
        if (released || handle == 0) return;
        String data = poll(handle);
        if (data != null) {
            try {
                JSONObject value = new JSONObject(data);
                String phase = value.getString("phase");
                if ("failed".equals(phase)) { fail(); return; }
                first |= value.optBoolean("frame");
                if (value.optLong("revision") >= revision) {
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
        if (handle != 0 && !released) {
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
        if (released || error != null) return;
        state = STATE_IDLE;
        error = new PlaybackException("mpv", null, PlaybackException.ERROR_CODE_DECODING_FAILED);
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
        if (handle != 0) {
            revision++;
            control(handle, SEEK, position);
            main.removeCallbacks(refresh);
            main.post(refresh);
        }
        applyPlayback();
        return Futures.immediateVoidFuture();
    }

    @Override protected ListenableFuture<?> handleSetPlaybackParameters(PlaybackParameters parameters) {
        position = getCurrentPosition();
        speed = parameters;
        if (handle != 0) control(handle, RATE, Math.round(speed.speed * 100));
        return Futures.immediateVoidFuture();
    }

    @Override protected ListenableFuture<?> handleSetVolume(float value) {
        volume = value;
        if (handle != 0) control(handle, VOLUME, Math.round(value * 100));
        applyPlayback();
        return Futures.immediateVoidFuture();
    }

    private void detach() {
        main.removeCallbacks(refresh);
        if (handle != 0) {
            position = getCurrentPosition();
            long old = handle;
            stopped = CompletableFuture.runAsync(() -> control(old, CLOSE, 0));
            if (surface != null) retiring.put(surface, stopped);
            handle = 0;
        }
        if (texture != null && surface != null) surface.release();
        surface = null;
    }

    void afterStop(Runnable action) {
        stopped.thenRunAsync(action, main::post);
    }

    private void clearOutput() {
        detach();
        if (holder != null) holder.removeCallback(this);
        if (texture != null) texture.setSurfaceTextureListener(null);
        holder = null;
        texture = null;
    }

    @Override protected ListenableFuture<?> handleSetVideoOutput(Object output) {
        clearOutput();
        if (output instanceof SurfaceView view) {
            holder = view.getHolder();
            holder.addCallback(this);
            if (holder.getSurface().isValid()) surfaceCreated(holder);
        } else if (output instanceof TextureView view) {
            texture = view;
            view.setSurfaceTextureListener(this);
            if (view.isAvailable()) onSurfaceTextureAvailable(view.getSurfaceTexture(), view.getWidth(), view.getHeight());
        }
        return Futures.immediateVoidFuture();
    }

    @Override protected ListenableFuture<?> handleClearVideoOutput(Object output) {
        if (!source.audioOnly()) clearOutput();
        return Futures.immediateVoidFuture();
    }

    @Override public void surfaceCreated(SurfaceHolder target) {
        if (target != holder) return;
        surface = target.getSurface();
        start();
    }

    @Override public void surfaceDestroyed(SurfaceHolder target) { if (target == holder) detach(); }
    @Override public void surfaceChanged(SurfaceHolder target, int format, int w, int h) {}

    @Override public void onSurfaceTextureAvailable(SurfaceTexture target, int width, int height) {
        surface = new Surface(target);
        start();
    }
    @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture target) { detach(); return true; }
    @Override public void onSurfaceTextureSizeChanged(SurfaceTexture target, int width, int height) {}
    @Override public void onSurfaceTextureUpdated(SurfaceTexture target) {}

    @Override protected ListenableFuture<?> handleRelease() {
        released = true;
        clearOutput();
        applyPlayback();
        return Futures.immediateVoidFuture();
    }
}
