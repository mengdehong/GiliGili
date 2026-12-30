package io.github.giligili;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import com.longbridge.nsh.MainActivity;
import io.github.giligili.island.NotificationSlot;
import java.util.Map;

public final class DownloadService extends Service {
    private static final String CHANNEL = "downloads";
    private static final String ACTION_PAUSE = "pause";
    private static final int NOTIFICATION = 3;
    private static final Handler MAIN = new Handler(Looper.getMainLooper());

    private final NotificationSlot slot = new NotificationSlot(this, NOTIFICATION,
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC, CHANNEL);

    public enum Phase { IDLE, WAITING, QUEUED, TRANSFERRING }

    public record Snapshot(Phase phase, int remaining, String title, int percent) {
        public static final Snapshot IDLE = new Snapshot(Phase.IDLE, 0, null, -1);

        public static Snapshot fromMap(Object value) {
            if (!(value instanceof Map<?, ?> map) || !(map.get("phase") instanceof String phase)
                    || !(map.get("remaining") instanceof Number count) || count.intValue() < 1) return IDLE;
            int remaining = count.intValue();
            return switch (phase) {
                case "waiting" -> new Snapshot(Phase.WAITING, remaining, null, -1);
                case "queued" -> new Snapshot(Phase.QUEUED, remaining, null, -1);
                case "transferring" -> new Snapshot(Phase.TRANSFERRING, remaining,
                        map.get("title") instanceof String s && !s.isBlank() ? s : null,
                        map.get("percent") instanceof Number n && n.doubleValue() >= 0
                                && n.doubleValue() <= 100 ? n.intValue() : -1);
                default -> IDLE;
            };
        }

        boolean active() { return phase != Phase.IDLE; }

        Integer livePercent() {
            return phase == Phase.TRANSFERRING && percent >= 0 && percent < 100 ? percent : null;
        }
    }

    private static Snapshot latest = Snapshot.IDLE;
    private static boolean inBackground;
    private static boolean starting;
    private static Runnable pauseCallback;
    private static DownloadService running;
    private int lastStart;

    public static boolean supported(Context context) {
        return !HostDevice.isTelevision(context);
    }

    public static void update(Context context, Snapshot snapshot, Runnable onPauseRequested) {
        Context application = context.getApplicationContext();
        MAIN.post(() -> {
            latest = snapshot == null ? Snapshot.IDLE : snapshot;
            if (onPauseRequested != null) pauseCallback = onPauseRequested;
            reconcile(application);
        });
    }

    public static void onBackground(Context context, Runnable onPauseRequested) {
        Context application = context.getApplicationContext();
        MAIN.post(() -> {
            inBackground = true;
            if (onPauseRequested != null) pauseCallback = onPauseRequested;
            reconcile(application);
        });
    }

    public static void onForeground(Context context) {
        Context application = context.getApplicationContext();
        MAIN.post(() -> {
            inBackground = false;
            reconcile(application);
        });
    }

    private static void reconcile(Context application) {
        if (!inBackground || !latest.active()) {
            if (running != null) running.finishService();
            return;
        }
        if (running != null) {
            running.notifyProgress(latest);
            return;
        }
        if (starting || !supported(application)) return;
        try {
            starting = application.startForegroundService(new Intent(application, DownloadService.class)) != null;
        } catch (RuntimeException denied) {
            starting = false;
        }
        if (!starting) suspendDownloads();
    }

    private static void suspendDownloads() {
        inBackground = false;
        if (pauseCallback != null) pauseCallback.run();
    }

    @Override public IBinder onBind(Intent intent) {
        return null;
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        starting = false;
        lastStart = startId;
        String action = intent == null ? null : intent.getAction();
        if (ACTION_PAUSE.equals(action)) {
            latest = Snapshot.IDLE;
            suspendDownloads();
            finishService();
            return START_NOT_STICKY;
        }
        try {
            ensureChannel();
            showNotification(latest);
            running = this;
            if (!latest.active() || !inBackground) {
                finishService();
            }
        } catch (RuntimeException denied) {
            slot.remove();
            running = null;
            suspendDownloads();
            stopSelfResult(startId);
        }
        return START_NOT_STICKY;
    }

    private void ensureChannel() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (manager != null) {
            manager.createNotificationChannel(
                    new NotificationChannel(CHANNEL, "后台下载", NotificationManager.IMPORTANCE_LOW));
        }
    }

    private void notifyProgress(Snapshot snapshot) {
        try {
            showNotification(snapshot);
        } catch (RuntimeException ignored) {
        }
    }

    private void showNotification(Snapshot snapshot) {
        slot.download(snapshot, snapshot.livePercent(), () -> buildNotification(snapshot));
    }

    private Notification.Builder buildNotification(Snapshot snapshot) {
        PendingIntent open = PendingIntent.getActivity(
                this,
                0,
                new Intent(this, MainActivity.class)
                        .setAction(Intent.ACTION_MAIN)
                        .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent pause = PendingIntent.getService(
                this,
                1,
                new Intent(this, DownloadService.class).setAction(ACTION_PAUSE),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        String heading = snapshot.title() != null ? snapshot.title() : "GiliGili 后台下载";
        String state = switch (snapshot.phase()) {
            case WAITING -> "等待 Wi-Fi 连接";
            case QUEUED -> "等待下载";
            case TRANSFERRING -> snapshot.percent() < 0 ? "正在下载" : "正在下载 · " + snapshot.percent() + "%";
            case IDLE -> "下载已停止";
        };
        String detail = snapshot.active() ? state + " · 剩余 " + snapshot.remaining() + " 项" : state;
        Notification.Builder builder = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.mark)
                .setContentTitle(heading)
                .setContentText(detail)
                .setContentIntent(open)
                .setCategory(Notification.CATEGORY_PROGRESS)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setOnlyAlertOnce(true)
                .setOngoing(snapshot.active())
                .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
                .addAction(new Notification.Action.Builder(
                        android.graphics.drawable.Icon.createWithResource(
                                this, android.R.drawable.ic_media_pause),
                        "全部暂停",
                        pause)
                        .build());
        if (snapshot.phase() == Phase.TRANSFERRING) {
            builder.setProgress(100, Math.max(0, snapshot.percent()), snapshot.percent() < 0);
        }
        return builder;
    }

    private void finishService() {
        if (running == this) {
            running = null;
        }
        slot.remove();
        stopSelfResult(lastStart);
    }

    @Override public void onDestroy() {
        if (running == this) {
            running = null;
        }
        slot.remove();
        super.onDestroy();
    }
}
