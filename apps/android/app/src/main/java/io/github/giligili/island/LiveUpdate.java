package io.github.giligili.island;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.os.Build;

final class LiveUpdate {
    private LiveUpdate() {}

    static Notification progress(NotificationManager manager, String channel, Notification.Builder builder,
                                 int percent) {
        if (Build.VERSION.SDK_INT < 36 || !manager.areNotificationsEnabled()
                || !manager.canPostPromotedNotifications()) return null;
        NotificationChannel settings = manager.getNotificationChannel(channel);
        if (settings == null || settings.getImportance() <= NotificationManager.IMPORTANCE_MIN) return null;
        builder.getExtras().putBoolean("android.requestPromotedOngoing", true);
        Notification result = builder.setOngoing(true)
                .setShortCriticalText(percent + "%")
                .setStyle(new Notification.ProgressStyle()
                        .addProgressSegment(new Notification.ProgressStyle.Segment(100))
                        .setProgress(percent))
                .build();
        return result.hasPromotableCharacteristics() ? result : null;
    }
}
