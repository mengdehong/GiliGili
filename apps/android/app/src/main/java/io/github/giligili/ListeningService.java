package io.github.giligili;

import android.app.Application;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.content.res.Configuration;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import androidx.media3.common.C;
import androidx.media3.common.Player;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.exoplayer.ExoPlayer;
import com.longbridge.nsh.MainActivity;

/**
 * One explicitly selected audio track, scoped to its player and task. All
 * transitions run on the application main thread. Intents only carry a
 * process-local ticket. A stale start or notification cannot adopt the
 * next player, request media or start playback in a new process.
 */
@UnstableApi
public final class ListeningService extends Service {
    private static final String CHANNEL = "listening";
    private static final String TICKET = "ticket";
    private static final int NOTIFICATION = 2;
    static final long PAUSE_GRACE_MS = 60_000;
    enum State {
        IDLE,
        STARTING,
        FOREGROUND_PLAYING,
        FOREGROUND_PAUSED_GRACE,
        STOPPED;

        boolean isForeground() {
            return switch (this) {
                case FOREGROUND_PLAYING, FOREGROUND_PAUSED_GRACE -> true;
                case IDLE, STARTING, STOPPED -> false;
            };
        }

        boolean isOpen() {
            return switch (this) {
                case STARTING, FOREGROUND_PLAYING, FOREGROUND_PAUSED_GRACE -> true;
                case IDLE, STOPPED -> false;
            };
        }
    }

    enum Event {
        START_REQUESTED,
        START_FAILED,
        PROMOTED_PLAYING,
        PROMOTED_PAUSED,
        PLAYBACK_PLAYING,
        PLAYBACK_PAUSED,
        STOP
    }

    static State nextState(State current, Event event) {
        return switch (event) {
            case START_REQUESTED -> switch (current) {
                case IDLE -> State.STARTING;
                case STARTING, FOREGROUND_PLAYING, FOREGROUND_PAUSED_GRACE, STOPPED -> current;
            };
            case START_FAILED -> switch (current) {
                case IDLE, STARTING -> State.STOPPED;
                case FOREGROUND_PLAYING, FOREGROUND_PAUSED_GRACE, STOPPED -> current;
            };
            case PROMOTED_PLAYING -> switch (current) {
                case STARTING -> State.FOREGROUND_PLAYING;
                case IDLE, FOREGROUND_PLAYING, FOREGROUND_PAUSED_GRACE, STOPPED -> current;
            };
            case PROMOTED_PAUSED -> switch (current) {
                case STARTING -> State.FOREGROUND_PAUSED_GRACE;
                case IDLE, FOREGROUND_PLAYING, FOREGROUND_PAUSED_GRACE, STOPPED -> current;
            };
            case PLAYBACK_PLAYING -> switch (current) {
                case FOREGROUND_PAUSED_GRACE -> State.FOREGROUND_PLAYING;
                case IDLE, STARTING, FOREGROUND_PLAYING, STOPPED -> current;
            };
            case PLAYBACK_PAUSED -> switch (current) {
                case FOREGROUND_PLAYING -> State.FOREGROUND_PAUSED_GRACE;
                case IDLE, STARTING, FOREGROUND_PAUSED_GRACE, STOPPED -> current;
            };
            case STOP -> State.STOPPED;
        };
    }

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable expire = () -> end(false);
    private Session current;
    private int lastStart;

    public static boolean supported(Context context) {
        int mode = context.getResources().getConfiguration().uiMode & Configuration.UI_MODE_TYPE_MASK;
        return mode != Configuration.UI_MODE_TYPE_TELEVISION
                && !context.getPackageManager().hasSystemFeature(PackageManager.FEATURE_LEANBACK);
    }

    static final class Session {
        final long id;
        final VideoSurface owner;
        final Player player;
        final SystemPlayback system;
        final boolean local;
        private State state = State.IDLE;
        private ListeningService service;

        Session(long id, VideoSurface owner, Player player, SystemPlayback system, boolean local) {
            this.id = id;
            this.owner = owner;
            this.player = player;
            this.system = system;
            this.local = local;
        }

        State state() { return state; }

        void transition(Event event) {
            state = nextState(state, event);
        }

        boolean start(Application application) {
            if (state != State.IDLE) return false;
            try {
                boolean accepted = application.startService(new Intent(application, ListeningService.class)
                        .putExtra(TICKET, id)) != null;
                transition(accepted ? Event.START_REQUESTED : Event.START_FAILED);
                return accepted;
            } catch (RuntimeException denied) {
                transition(Event.START_FAILED);
                return false;
            }
        }

        boolean active() { return state.isForeground(); }

        void update() {
            if (service != null && state.isForeground()) service.refresh();
        }

        void close() {
            if (service != null) service.detach(true);
            else transition(Event.STOP);
        }
    }

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        lastStart = startId;
        long id = intent == null ? 0 : intent.getLongExtra(TICKET, 0);
        Session next = PlaybackLifecycle.install(getApplication()).audio(id);
        String action = intent == null ? null : intent.getAction();
        if (next == null || (action != null && next != current)) {
            if (current == null) stopSelfResult(startId);
            return START_NOT_STICKY;
        }
        if (action != null) {
            switch (action) {
                case "play", "pause", "stop" -> next.owner.command(action, null);
            }
            return START_NOT_STICKY;
        }
        if (current == next) return START_NOT_STICKY;
        if (current != null || next.state() != State.STARTING || !next.owner.canStartListening(next)) {
            if (current == null) stopSelfResult(startId);
            next.transition(Event.START_FAILED);
            next.owner.listeningStopped(next, true);
            return START_NOT_STICKY;
        }
        current = next;
        try {
            NotificationManager manager = getSystemService(NotificationManager.class);
            manager.createNotificationChannel(new NotificationChannel(CHANNEL, "后台播放",
                    NotificationManager.IMPORTANCE_LOW));
            boolean playing = VideoSurface.playRequested(next.player);
            next.transition(playing ? Event.PROMOTED_PLAYING : Event.PROMOTED_PAUSED);
            startForeground(NOTIFICATION, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            next.service = this;
            if (next.player instanceof MpvPlayer mpv) mpv.background(true);
            else ((ExoPlayer) next.player).setWakeMode(next.local ? C.WAKE_MODE_LOCAL : C.WAKE_MODE_NETWORK);
            if (next.state() == State.FOREGROUND_PAUSED_GRACE) handler.postDelayed(expire, PAUSE_GRACE_MS);
            next.owner.listeningStarted(next);
        } catch (RuntimeException denied) {
            end(true);
        }
        return START_NOT_STICKY;
    }

    private PendingIntent control(String action) {
        Intent intent = new Intent(this, ListeningService.class).setAction(action)
                .setIdentifier(Long.toString(current.id)).putExtra(TICKET, current.id);
        return PendingIntent.getService(this, Long.hashCode(current.id), intent,
                PendingIntent.FLAG_IMMUTABLE);
    }

    private Notification notification() {
        boolean playing = current.state() == State.FOREGROUND_PLAYING;
        PendingIntent open = PendingIntent.getActivity(this, 0,
                new Intent(this, MainActivity.class).setAction(Intent.ACTION_MAIN)
                        .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        current.system.setActivity(open);
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.listening)
                .setContentTitle(current.system.title())
                .setContentText("GiliGili · 本集后台播放")
                .setContentIntent(open)
                .setCategory(Notification.CATEGORY_TRANSPORT)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setOnlyAlertOnce(true)
                .setOngoing(playing)
                .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
                .setDeleteIntent(control("stop"))
                .setStyle(new Notification.MediaStyle().setMediaSession(current.system.token())
                        .setShowActionsInCompactView(0, 1))
                .addAction(new Notification.Action.Builder(
                        android.graphics.drawable.Icon.createWithResource(this, playing
                                ? android.R.drawable.ic_media_pause : android.R.drawable.ic_media_play),
                        playing ? "暂停" : "播放", control(playing ? "pause" : "play")).build())
                .addAction(new Notification.Action.Builder(
                        android.graphics.drawable.Icon.createWithResource(this, android.R.drawable.ic_delete),
                        "停止", control("stop")).build())
                .build();
    }

    private void refresh() {
        if (current == null || !current.state().isForeground()) return;
        boolean play = VideoSurface.playRequested(current.player);
        State before = current.state();
        current.transition(play ? Event.PLAYBACK_PLAYING : Event.PLAYBACK_PAUSED);
        State after = current.state();
        if (before == after) return;
        handler.removeCallbacks(expire);
        switch (after) {
            case FOREGROUND_PAUSED_GRACE -> handler.postDelayed(expire, PAUSE_GRACE_MS);
            case FOREGROUND_PLAYING, IDLE, STARTING, STOPPED -> {}
        }
        try {
            getSystemService(NotificationManager.class).notify(NOTIFICATION, notification());
        } catch (RuntimeException denied) {
            end(true);
        }
    }

    private void detach(boolean stop) {
        Session previous = current;
        current = null;
        handler.removeCallbacks(expire);
        previous.service = null;
        previous.transition(Event.STOP);
        if (previous.player instanceof MpvPlayer mpv) mpv.background(false);
        else ((ExoPlayer) previous.player).setWakeMode(C.WAKE_MODE_NONE);
        previous.system.setActivity(null);
        stopForeground(STOP_FOREGROUND_REMOVE);
        if (stop) stopSelfResult(lastStart);
    }

    private void end(boolean failed) {
        Session previous = current;
        if (previous == null) return;
        detach(true);
        previous.owner.listeningStopped(previous, failed);
    }

    @Override public void onDestroy() {
        Session previous = current;
        if (previous != null) {
            detach(false);
            previous.owner.listeningStopped(previous, false);
        }
        super.onDestroy();
    }
}
