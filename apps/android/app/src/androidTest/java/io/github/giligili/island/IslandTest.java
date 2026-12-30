package io.github.giligili.island;

import static io.github.giligili.island.Delivery.Route.*;
import static io.github.giligili.island.Delivery.Scene.*;
import io.github.giligili.DownloadService;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import org.json.JSONObject;

public final class IslandTest {
    private IslandTest() {}

    public static void main(String[] args) throws Exception {
        run();
    }

    public static void run() throws Exception {
        downloadState();
        notificationRoutes();
        mediaSharing();
    }

    private static void downloadState() {
        var progress = DownloadService.Snapshot.fromMap(Map.of(
                "phase", "transferring", "remaining", 2L, "title", "video", "percent", 24L));
        check(progress.phase() == DownloadService.Phase.TRANSFERRING && progress.percent() == 24);
        check(DownloadService.Snapshot.fromMap(Map.of("phase", "idle")) == DownloadService.Snapshot.IDLE);
        check(DownloadService.Snapshot.fromMap(Map.of(
                "phase", "transferring", "remaining", 1, "percent", 105)).percent() == -1);
    }

    private static void notificationRoutes() {
        Delivery slot = new Delivery();
        List<Delivery.Route> attempts = new ArrayList<>();
        slot.update(TRANSFER, 10, attempts::add);
        slot.update(TRANSFER, 10, attempts::add);
        check(attempts.equals(List.of(LIVE)));
        attempts.clear();
        slot.update(TRANSFER, 11, route -> {
            attempts.add(route);
            if (route == LIVE) throw new SecurityException();
            return true;
        });
        slot.update(TRANSFER, 11, attempts::add);
        check(attempts.equals(List.of(LIVE, STANDARD)));
        attempts.clear();
        slot.update(TRANSFER, 12, route -> {
            attempts.add(route);
            if (route == LIVE) throw new NoSuchMethodError();
            return true;
        });
        check(attempts.equals(List.of(LIVE, STANDARD)));
        attempts.clear();
        slot.update(TRANSFER, 13, route -> {
            attempts.add(route);
            return route == STANDARD;
        });
        check(attempts.equals(List.of(LIVE, STANDARD)));
        attempts.clear();
        slot.update(STATUS, 13, attempts::add);
        check(attempts.equals(List.of(STANDARD)));
        attempts.clear();
        slot.update(PLAYBACK, 1, attempts::add);
        slot.update(PLAYBACK, 1, attempts::add);
        check(attempts.equals(List.of(MEDIA)));
        attempts.clear();
        slot.clear();
        slot.update(PLAYBACK, 1, route -> {
            attempts.add(route);
            return route == STANDARD;
        });
        check(attempts.equals(List.of(MEDIA, STANDARD)));
        attempts.clear();
        slot.update(TRANSFER, 14, route -> false);
        slot.update(TRANSFER, 14, attempts::add);
        check(attempts.equals(List.of(LIVE)));
    }

    private static void mediaSharing() throws Exception {
        String url = "https://www.bilibili.com/video/BV1B7411m7LV?p=2";
        String data = XiaomiMediaShare.shareData(url, "Video", "Creator");
        check(data != null && url.equals(new JSONObject(data).getJSONObject("param_v2")
                .getJSONObject("param_island").getJSONObject("shareData").getString("shareContent")));
        check(XiaomiMediaShare.shareData("", "Video", "Creator") == null);
        check(XiaomiMediaShare.shareData(url + "&tag=discard", "Video", "Creator") == null);
        check(XiaomiMediaShare.shareData("https://video.bilivideo.com/video/av1", "", "") == null);
    }

    private static void check(boolean passed) {
        if (!passed) throw new AssertionError("island routing");
    }
}
