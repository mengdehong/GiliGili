package io.github.giligili.island;

import android.app.Notification;
import android.content.Context;
import android.provider.Settings;
import org.json.JSONException;
import org.json.JSONObject;
import java.util.regex.Pattern;

final class XiaomiMediaShare {
    private static final Pattern VIDEO = Pattern.compile(
            "https://www[.]bilibili[.]com/video/(?:BV[a-zA-Z0-9]{10}|av[0-9]+)/?(?:[?]p=[0-9]+)?");

    private XiaomiMediaShare() {}

    static void attach(Context context, Notification.Builder builder, NotificationSlot.Playback media) {
        if (media.publicUrl() == null || media.publicUrl().isEmpty()) return;
        try {
            if (Settings.System.getInt(context.getContentResolver(), "notification_focus_protocol", 0) < 3) return;
            String data = shareData(media.publicUrl(), media.title(), media.artist());
            if (data != null) builder.getExtras().putString("miui.focus.param.media", data);
        } catch (RuntimeException | LinkageError unavailable) {}
    }

    static String shareData(String address, String title, String artist) {
        if (address == null || !VIDEO.matcher(address).matches()) return null;
        try {
            JSONObject share = new JSONObject().put("title", title).put("content", artist).put("shareContent", address);
            JSONObject island = new JSONObject().put("shareData", share);
            JSONObject params = new JSONObject().put("param_island", island);
            return new JSONObject().put("param_v2", params).toString();
        } catch (JSONException ignored) {
            return null;
        }
    }
}
