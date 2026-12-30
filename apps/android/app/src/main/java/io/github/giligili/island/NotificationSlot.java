package io.github.giligili.island;

import android.app.Notification;
import android.app.NotificationManager;
import android.app.Service;
import android.graphics.Bitmap;
import android.media.session.MediaSession;
import java.util.function.Function;
import java.util.function.Supplier;

public final class NotificationSlot {
    public record Playback(String title, String artist, String publicUrl, boolean playing,
                           Bitmap artwork, MediaSession.Token token) {}

    private final Delivery delivery = new Delivery();
    private final Service service;
    private final int id;
    private final int type;
    private final String channel;
    private boolean started;

    public NotificationSlot(Service service, int id, int type, String channel) {
        this.service = service;
        this.id = id;
        this.type = type;
        this.channel = channel;
    }

    public void playback(Playback media, Function<Playback, Notification.Builder> base) {
        delivery.update(Delivery.Scene.PLAYBACK, media, route -> {
            Notification.Builder builder = base.apply(media);
            if (route == Delivery.Route.MEDIA) {
                builder.setStyle(new Notification.MediaStyle()
                        .setMediaSession(media.token()).setShowActionsInCompactView(0, 1));
                XiaomiMediaShare.attach(service, builder, media);
            }
            return post(builder.build());
        });
    }

    public void download(Object key, Integer livePercent, Supplier<Notification.Builder> base) {
        Delivery.Scene scene = livePercent == null ? Delivery.Scene.STATUS : Delivery.Scene.TRANSFER;
        delivery.update(scene, key, route -> {
            Notification.Builder builder = base.get();
            if (route == Delivery.Route.LIVE) {
                Notification live = LiveUpdate.progress(service.getSystemService(NotificationManager.class),
                        channel, builder, livePercent);
                return live != null && post(live);
            }
            return post(builder.build());
        });
    }

    private boolean post(Notification notification) {
        if (started) {
            service.getSystemService(NotificationManager.class).notify(id, notification);
        } else {
            service.startForeground(id, notification, type);
            started = true;
        }
        return true;
    }

    public void remove() {
        delivery.clear();
        if (started) service.stopForeground(Service.STOP_FOREGROUND_REMOVE);
        started = false;
    }
}
