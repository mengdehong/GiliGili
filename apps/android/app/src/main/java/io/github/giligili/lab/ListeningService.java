package io.github.giligili.lab;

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
import com.longbridge.nsh.LabActivity;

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
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable expire = () -> end(false);
    private Session current;
    private int lastStart;
    private boolean requested;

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
        private ListeningService service;

        Session(long id, VideoSurface owner, Player player, SystemPlayback system, boolean local) {
            this.id = id;
            this.owner = owner;
            this.player = player;
            this.system = system;
            this.local = local;
        }

        boolean start(Application application) {
            try {
                // Issued only by a resumed Activity. A normal start can
                // be cancelled before dispatch. startForegroundService
                // would require promotion even after the track is gone.
                return application.startService(new Intent(application, ListeningService.class)
                        .putExtra(TICKET, id)) != null;
            } catch (RuntimeException denied) {
                return false;
            }
        }

        boolean active() { return service != null; }

        void update() {
            if (service != null) service.refresh();
        }

        void close() {
            if (service != null) service.detach(true);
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
        if (current != null || !next.owner.canStartListening(next)) {
            if (current == null) stopSelfResult(startId);
            next.owner.listeningStopped(next, true);
            return START_NOT_STICKY;
        }
        current = next;
        try {
            NotificationManager manager = getSystemService(NotificationManager.class);
            manager.createNotificationChannel(new NotificationChannel(CHANNEL, "后台播放",
                    NotificationManager.IMPORTANCE_LOW));
            requested = VideoSurface.playRequested(next.player);
            startForeground(NOTIFICATION, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            next.service = this;
            if (next.player instanceof MpvPlayer mpv) mpv.background(true);
            else ((ExoPlayer) next.player).setWakeMode(next.local ? C.WAKE_MODE_LOCAL : C.WAKE_MODE_NETWORK);
            if (!requested) handler.postDelayed(expire, PAUSE_GRACE_MS);
            next.owner.listeningStarted(next);
        } catch (RuntimeException denied) {
            end(true);
        }
        return START_NOT_STICKY;
    }

    // On Android 13+ the system can also derive these controls from the
    // platform MediaSession. Keep both paths tied to the same identity.
    private PendingIntent control(String action) {
        Intent intent = new Intent(this, ListeningService.class).setAction(action)
                .setIdentifier(Long.toString(current.id)).putExtra(TICKET, current.id);
        return PendingIntent.getService(this, Long.hashCode(current.id), intent,
                PendingIntent.FLAG_IMMUTABLE);
    }

    private Notification notification() {
        PendingIntent open = PendingIntent.getActivity(this, 0,
                new Intent(this, LabActivity.class).setAction(Intent.ACTION_MAIN)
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
                .setOngoing(requested)
                .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
                .setDeleteIntent(control("stop"))
                .setStyle(new Notification.MediaStyle().setMediaSession(current.system.token())
                        .setShowActionsInCompactView(0, 1))
                .addAction(new Notification.Action.Builder(
                        android.graphics.drawable.Icon.createWithResource(this, requested
                                ? android.R.drawable.ic_media_pause : android.R.drawable.ic_media_play),
                        requested ? "暂停" : "播放", control(requested ? "pause" : "play")).build())
                .addAction(new Notification.Action.Builder(
                        android.graphics.drawable.Icon.createWithResource(this, android.R.drawable.ic_delete),
                        "停止", control("stop")).build())
                .build();
    }

    private void refresh() {
        boolean play = VideoSurface.playRequested(current.player);
        if (requested == play) return;
        requested = play;
        handler.removeCallbacks(expire);
        if (!play) handler.postDelayed(expire, PAUSE_GRACE_MS);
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
