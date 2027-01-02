package io.github.giligili;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.graphics.Rect;
import android.graphics.SurfaceTexture;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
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
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.security.PublicKey;
import java.security.cert.X509Certificate;
import java.security.interfaces.ECPublicKey;
import java.security.interfaces.RSAPublicKey;
import java.util.Base64;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.WeakHashMap;
import java.util.concurrent.CompletableFuture;
import javax.net.ssl.TrustManager;
import javax.net.ssl.TrustManagerFactory;
import javax.net.ssl.X509TrustManager;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

@UnstableApi
final class MpvPlayer extends SimpleBasePlayer implements SurfaceHolder.Callback, TextureView.SurfaceTextureListener {
    private static native long open(Surface surface, String request);
    private static native void control(long handle, int command, long value);
    private static native float audioLevel(long handle, boolean enabled);
    private static native String poll(long handle, long[] state);

    private static final int CLOSE = 0, PAUSE = 1, SEEK = 2, RATE = 3, VOLUME = 4, AUDIO_DELAY = 5, RESIZE = 6, AUDIO_ONLY = 7;
    private static final int AUDIO_DELAY_MIN_MS = -2000, AUDIO_DELAY_MAX_MS = 2000;
    private static final Commands COMMANDS = new Commands.Builder().addAll(COMMAND_PLAY_PAUSE,
            COMMAND_PREPARE, COMMAND_RELEASE, COMMAND_SET_VIDEO_SURFACE, COMMAND_SET_VOLUME,
            COMMAND_SET_SPEED_AND_PITCH, COMMAND_GET_CURRENT_MEDIA_ITEM,
            COMMAND_GET_TIMELINE, COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM).build();
    private static final Map<Surface, CompletableFuture<Void>> retiring = new WeakHashMap<>();
    private static volatile Boolean nativeAvailable;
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
            JSONObject metadata;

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
    private int surfaceWidth, surfaceHeight;
    private long surfaceGeneration;
    private boolean background, videoHidden, surfaceLost, playing, first, seekable;
    private long position, duration, buffered;
    private PositionClock clock;

    private static final class PositionClock implements PositionSupplier {
        private final float rate;
        private long anchor, time;

        PositionClock(long position, float rate) {
            this.rate = rate;
            reset(position);
        }

        void reset(long position) {
            anchor = position;
            time = SystemClock.elapsedRealtime();
        }

        @Override public long get() {
            return anchor + (long) ((SystemClock.elapsedRealtime() - time) * rate);
        }
    }
    private int state = STATE_IDLE;
    private float volume;
    private int audioDelayMs;
    private PlaybackParameters speed;
    private VideoSize size = VideoSize.UNKNOWN;
    private String ca;
    private CompletableFuture<Void> stopped = CompletableFuture.completedFuture(null);
    private static final int PHASE = 0, POSITION = 1, DURATION = 2, BUFFER_MS = 3, BUFFER_END = 4,
            REVISION = 5, WIDTH = 6, HEIGHT = 7, DROPPED = 8, FLAGS = 9, VIDEO_BITRATE = 10, AUDIO_BITRATE = 11;
    private static final int FRAME = 1, SEEKABLE = 2;
    private final long[] hot = new long[12];
    private long dropped, videoBitrate = -1, audioBitrate = -1, bufferMs = -1;
    private JSONObject snapshot = new JSONObject();

    static boolean available() {
        Boolean cached = nativeAvailable;
        if (cached != null) return cached;
        synchronized (MpvPlayer.class) {
            if (nativeAvailable != null) return nativeAvailable;
            try {
                System.loadLibrary("gili_mpv");
                nativeAvailable = true;
            } catch (UnsatisfiedLinkError missing) {
                nativeAvailable = false;
            }
            return nativeAvailable;
        }
    }

    static void warmUp(Context app) {
        Boolean loaded = nativeAvailable;
        CompletableFuture<String> cached = certificates;
        if (loaded != null && (!loaded || (cached != null && !cached.isCompletedExceptionally()))) {
            return;
        }
        Context application = app.getApplicationContext();
        CompletableFuture.runAsync(() -> {
            if (!available()) return;
            ensureCertificates(application);
        });
    }

    private static CompletableFuture<String> ensureCertificates(Context app) {
        synchronized (MpvPlayer.class) {
            if (certificates == null || certificates.isCompletedExceptionally()) {
                certificates = CompletableFuture.supplyAsync(() -> installCertificates(app));
            }
            return certificates;
        }
    }

    static int clampAudioDelayMs(int ms) {
        return Math.max(AUDIO_DELAY_MIN_MS, Math.min(AUDIO_DELAY_MAX_MS, ms));
    }

    MpvPlayer(Context app, VideoSurface.Source source, int candidate, long position,
              boolean playing, float rate, float volume, int audioDelayMs) {
        super(Looper.getMainLooper());
        context = app;
        this.source = source;
        this.candidate = candidate;
        this.position = position;
        this.playing = playing;
        this.speed = new PlaybackParameters(rate);
        this.volume = volume;
        this.audioDelayMs = clampAudioDelayMs(audioDelayMs);
        audio = app.getSystemService(AudioManager.class);
        focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(new android.media.AudioAttributes.Builder()
                        .setUsage(android.media.AudioAttributes.USAGE_MEDIA)
                        .setContentType(android.media.AudioAttributes.CONTENT_TYPE_MOVIE).build())
                .setOnAudioFocusChangeListener(this::focusChanged, main).build();
        wake = app.getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "GiliGili:mpv");
        if (!source.local()) {
            ensureCertificates(app).whenCompleteAsync((path, failure) -> {
                if (engine.kind() == EngineState.Kind.RELEASED || engine.kind() == EngineState.Kind.FAILED) return;
                if (failure != null) fail();
                else { ca = path; start(); }
            }, main::post);
        }
    }

    private static final Set<String> SUPPORTED_SIG_OIDS = Set.of(
            "1.2.840.113549.1.1.5",
            "1.2.840.113549.1.1.10",
            "1.2.840.113549.1.1.11",
            "1.2.840.113549.1.1.12",
            "1.2.840.113549.1.1.13",
            "1.2.840.10045.4.1",
            "1.2.840.10045.4.3.2",
            "1.2.840.10045.4.3.3",
            "1.2.840.10045.4.3.4"
    );
    private static final Set<String> SUPPORTED_CRITICAL_OIDS = Set.of(
            "2.5.29.14",
            "2.5.29.15",
            "2.5.29.17",
            "2.5.29.19",
            "2.5.29.35",
            "2.5.29.37",
            "2.16.840.1.113730.1.1"
    );

    private static final Set<BigInteger> SUPPORTED_EC_ORDERS = Set.of(
            new BigInteger("FFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551", 16),
            new BigInteger("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFC7634D81F4372DDF581A0DB248B0A77AECEC196ACCC52973", 16),
            new BigInteger("01FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFA51868783BF2F966B7FCC0148F709A5D03BB5C9B8899C47AEBB6FB71E91386409", 16)
    );

    static boolean mbedTlsCompatible(X509Certificate cert) {
        if (cert == null || !SUPPORTED_SIG_OIDS.contains(cert.getSigAlgOID())) return false;
        PublicKey key = cert.getPublicKey();
        if (key instanceof RSAPublicKey rsa) {
            if (rsa.getModulus().bitLength() < 1024) return false;
        } else if (key instanceof ECPublicKey ec) {
            if (!SUPPORTED_EC_ORDERS.contains(ec.getParams().getOrder())) return false;
        } else {
            return false;
        }
        Set<String> critical = cert.getCriticalExtensionOIDs();
        if (critical != null) {
            for (String oid : critical) {
                if (!SUPPORTED_CRITICAL_OIDS.contains(oid)) return false;
            }
        }
        return true;
    }

    static String installCertificates(Context app) {
        var dir = app.getCacheDir().toPath();
        var target = dir.resolve("mpv-ca.pem");
        var stamp = dir.resolve("mpv-ca.sha256");
        try {
            TrustManagerFactory tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm());
            tmf.init((KeyStore) null);
            X509TrustManager manager = null;
            for (TrustManager tm : tmf.getTrustManagers()) {
                if (tm instanceof X509TrustManager x509) {
                    manager = x509;
                    break;
                }
            }
            if (manager == null) throw new IllegalStateException("No X509TrustManager");
            MessageDigest sha = MessageDigest.getInstance("SHA-256");
            List<byte[]> encoded = new java.util.ArrayList<>();
            for (X509Certificate cert : manager.getAcceptedIssuers()) {
                if (!mbedTlsCompatible(cert)) continue;
                byte[] der = cert.getEncoded();
                sha.update(der);
                encoded.add(der);
            }
            if (encoded.isEmpty()) throw new IllegalStateException("No compatible system CA certificates");
            String digest = Base64.getEncoder().encodeToString(sha.digest());
            if (Files.isRegularFile(target) && Files.size(target) > 0 && Files.isRegularFile(stamp)
                    && digest.equals(new String(Files.readAllBytes(stamp), StandardCharsets.US_ASCII))) {
                return target.toString();
            }
            Base64.Encoder pem = Base64.getMimeEncoder(64, new byte[]{'\n'});
            StringBuilder out = new StringBuilder(163840);
            for (byte[] der : encoded) {
                out.append("-----BEGIN CERTIFICATE-----\n");
                out.append(pem.encodeToString(der));
                out.append("\n-----END CERTIFICATE-----\n");
            }
            Files.createDirectories(dir);
            var temp = Files.createTempFile(dir, ".mpv-ca.", ".pem");
            try {
                Files.write(temp, out.toString().getBytes(StandardCharsets.US_ASCII));
                try {
                    Files.move(temp, target, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
                } catch (AtomicMoveNotSupportedException fallback) {
                    Files.move(temp, target, StandardCopyOption.REPLACE_EXISTING);
                }
            } finally {
                Files.deleteIfExists(temp);
            }
            var tempStamp = Files.createTempFile(dir, ".mpv-ca.", ".sha256");
            try {
                Files.write(tempStamp, digest.getBytes(StandardCharsets.US_ASCII));
                try {
                    Files.move(tempStamp, stamp, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
                } catch (AtomicMoveNotSupportedException fallback) {
                    Files.move(tempStamp, stamp, StandardCopyOption.REPLACE_EXISTING);
                }
            } finally {
                Files.deleteIfExists(tempStamp);
            }
            return target.toString();
        } catch (GeneralSecurityException | IOException failure) {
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

    float readLevel(boolean enabled) {
        return engine instanceof EngineState.Running running ? audioLevel(running.handle, enabled) : -1;
    }

    void backgroundVideo(boolean hidden) {
        if (source.audioOnly() || videoHidden == hidden) return;
        videoHidden = hidden;
        if (!surfaceLost && engine instanceof EngineState.Running running) {
            control(running.handle, AUDIO_ONLY, hidden ? 1 : 0);
        }
    }

    @Override protected State getState() {
        var item = new MediaItemData.Builder(source.id()).setIsSeekable(seekable)
                .setDurationUs(duration > 0 ? duration * 1000 : C.TIME_UNSET).build();
        PlaybackException currentError = engine instanceof EngineState.Failed failed ? failed.error() : null;
        boolean advancing = playing && state == STATE_READY && audioFocus != AudioFocusState.TRANSIENT_LOSS;
        clock = new PositionClock(position, advancing ? speed.speed : 0);
        var result = new State.Builder().setAvailableCommands(COMMANDS)
                .setPlaylist(List.of(item)).setCurrentMediaItemIndex(0)
                .setPlaybackState(state).setPlayerError(currentError)
                .setPlayWhenReady(playing, PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST)
                .setPlaybackSuppressionReason(audioFocus == AudioFocusState.TRANSIENT_LOSS
                        ? PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS
                        : PLAYBACK_SUPPRESSION_REASON_NONE)
                .setVolume(volume).setPlaybackParameters(speed).setContentPositionMs(clock)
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
                    .put("audioDelayMs", audioDelayMs)
                    .put("hardware", source.output().hardwareDecode())
                    .put("superResolution", source.output().superResolution())
                    .put("hdr", source.output().hdr())
                    .put("hdrContent", source.output().hdrContent())
                    .put("shaderDir", new File(context.getCacheDir(), "mpv-shaders").getPath())
                    .put("rate", Math.round(speed.speed * 100)).put("volume", Math.round(volume * 100));
            if (source.output().sourceHeight() > 0) {
                request.put("sourceHeight", source.output().sourceHeight());
            }
            if (source.output().sourceFps() > 0) {
                request.put("sourceFps", source.output().sourceFps());
            }
            if (!source.audioOnly() && surfaceWidth > 0 && surfaceHeight > 0) {
                request.put("surfaceSize", new JSONArray().put(surfaceWidth).put(surfaceHeight));
            }
            long opened = open(targetSurface, request.toString());
            if (opened == 0) main.post(this::fail);
            else {
                engine = new EngineState.Running(opened, paused);
                if (videoHidden) control(opened, AUDIO_ONLY, 1);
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
        hot[PHASE] = 0;
        String data = poll(running.handle, hot);
        if (hot[PHASE] != 0) {
            try {
                String phase = switch ((int) hot[PHASE]) {
                    case 1 -> "playing";
                    case 2 -> "paused";
                    case 3 -> "ended";
                    case 5 -> "buffering";
                    default -> "failed";
                };
                if ("failed".equals(phase)) { fail(); return; }
                if (data != null) running.metadata = new JSONObject(data);
                if (running.metadata == null) { fail(); return; }
                first |= (hot[FLAGS] & FRAME) != 0;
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
                    main.postDelayed(refresh, 16);
                    return;
                }
                if (hot[REVISION] >= running.revision) {
                    int previousState = state;
                    long previousDuration = duration;
                    boolean wasSeekable = seekable;
                    VideoSize previousSize = size;
                    snapshot = running.metadata;
                    position = hot[POSITION];
                    duration = hot[DURATION];
                    bufferMs = hot[BUFFER_MS];
                    buffered = hot[BUFFER_END] >= 0 ? hot[BUFFER_END] : position + Math.max(0, bufferMs);
                    seekable = (hot[FLAGS] & SEEKABLE) != 0;
                    dropped = hot[DROPPED];
                    videoBitrate = hot[VIDEO_BITRATE];
                    audioBitrate = hot[AUDIO_BITRATE];
                    int width = (int) hot[WIDTH], height = (int) hot[HEIGHT];
                    if (width >= 0 && (size.width != width || size.height != height)) {
                        size = new VideoSize(width, height);
                    }
                    state = switch (phase) {
                        case "playing", "paused" -> STATE_READY;
                        case "ended" -> STATE_ENDED;
                        default -> STATE_BUFFERING;
                    };
                    if (state == STATE_ENDED) applyPlayback();
                    if (first || previousState != state || previousDuration != duration
                            || wasSeekable != seekable || previousSize != size
                            || clock == null || Math.abs(clock.get() - position) >= 1000) {
                        invalidateState();
                    } else {
                        clock.reset(position);
                    }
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
    long dropped() { return dropped; }
    double sourceFps() { return snapshot.isNull("sourceFps") ? 0 : snapshot.optDouble("sourceFps", 0); }

    static long packSize(int width, int height) {
        return (((long) Math.max(0, width)) << 32) | (Math.max(0, height) & 0xffffffffL);
    }

    private void notifySurfaceSize(int width, int height) {
        surfaceWidth = Math.max(0, width);
        surfaceHeight = Math.max(0, height);
        if (engine instanceof EngineState.Running running && surfaceWidth > 0 && surfaceHeight > 0) {
            control(running.handle, RESIZE, packSize(surfaceWidth, surfaceHeight));
        }
    }

    void statistics(Map<String, Object> out) {
        if (bufferMs >= 0) out.put("bufferMs", bufferMs);
        if (videoBitrate >= 0) out.put("videoBitrate", videoBitrate);
        if (audioBitrate >= 0) out.put("audioBitrate", audioBitrate);
        for (String field : List.of("videoCodec", "audioCodec", "sourceFps", "primaries", "range",
                "channels", "sampleRate", "bitDepth", "decoderKind", "enhancement")) {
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

    void setAudioDelayMs(int ms) {
        int clamped = clampAudioDelayMs(ms);
        if (audioDelayMs == clamped) return;
        audioDelayMs = clamped;
        if (engine instanceof EngineState.Running running) {
            control(running.handle, AUDIO_DELAY, audioDelayMs);
        }
    }

    private void detach() {
        surfaceLost = false;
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
        Rect frame = target.getSurfaceFrame();
        if (frame != null && frame.width() > 0 && frame.height() > 0) {
            surfaceWidth = frame.width();
            surfaceHeight = frame.height();
        }
        output = new OutputTarget.Holder(target, target.getSurface());
        start();
    }

    @Override public void surfaceDestroyed(SurfaceHolder target) {
        if (output instanceof OutputTarget.Holder current && current.holder() == target) loseSurface();
    }

    private void loseSurface() {
        if (videoHidden && engine instanceof EngineState.Running) {
            surfaceLost = true;
        } else {
            detach();
        }
    }
    @Override public void surfaceChanged(SurfaceHolder target, int format, int w, int h) {
        if (output instanceof OutputTarget.Holder current && current.holder() == target) {
            notifySurfaceSize(w, h);
        }
    }

    @Override public void onSurfaceTextureAvailable(SurfaceTexture target, int width, int height) {
        if (!(output instanceof OutputTarget.Texture current)) return;
        if (current.surface() != null) detach();
        ++surfaceGeneration;
        surfaceWidth = Math.max(0, width);
        surfaceHeight = Math.max(0, height);
        output = new OutputTarget.Texture(current.view(), new Surface(target));
        start();
    }
    @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture target) {
        if (output instanceof OutputTarget.Texture) loseSurface();
        return true;
    }
    @Override public void onSurfaceTextureSizeChanged(SurfaceTexture target, int width, int height) {
        if (output instanceof OutputTarget.Texture) {
            notifySurfaceSize(width, height);
        }
    }
    @Override public void onSurfaceTextureUpdated(SurfaceTexture target) {}

    @Override protected ListenableFuture<?> handleRelease() {
        clearOutput();
        engine = EngineState.Released.INSTANCE;
        applyPlayback();
        return Futures.immediateVoidFuture();
    }
}
