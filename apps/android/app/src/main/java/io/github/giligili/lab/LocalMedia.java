package io.github.giligili.lab;

import android.content.Context;
import android.net.Uri;
import androidx.media3.common.C;
import androidx.media3.common.MediaItem;
import androidx.media3.exoplayer.source.MediaSource;
import androidx.media3.exoplayer.source.ProgressiveMediaSource;
import androidx.media3.exoplayer.source.ConcatenatingMediaSource2;
import androidx.media3.exoplayer.source.MergingMediaSource;
import androidx.media3.common.Timeline;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.datasource.DataSource;
import androidx.media3.datasource.DataSourceException;
import androidx.media3.datasource.FileDataSource;
import androidx.media3.datasource.ResolvingDataSource;
import androidx.media3.common.PlaybackException;
import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

@UnstableApi
final class LocalMedia {
    record Segment(Uri uri, long durationMs) {}

    static List<Segment> segments(Context context, Object value) {
        if (value == null) return List.of();
        if (!(value instanceof List<?> items) || items.size() > 256) throw new IllegalArgumentException();
        List<Segment> segments = new ArrayList<>();
        long total = 0;
        for (Object item : items) {
            if (!(item instanceof Map<?, ?> fields) || !(fields.get("uri") instanceof String uri)
                    || !(fields.get("durationMs") instanceof Number duration)) throw new IllegalArgumentException();
            long milliseconds = duration.longValue();
            if (!Double.isFinite(duration.doubleValue()) || duration.doubleValue() != Math.rint(duration.doubleValue())
                    || milliseconds <= 0 || milliseconds > Long.MAX_VALUE / 1000) throw new IllegalArgumentException();
            try { total = Math.addExact(total, milliseconds); }
            catch (ArithmeticException error) { throw new IllegalArgumentException(); }
            if (total > Long.MAX_VALUE / 1000) throw new IllegalArgumentException();
            for (Object key : fields.keySet()) {
                if (!"uri".equals(key) && !"durationMs".equals(key)) throw new IllegalArgumentException();
            }
            segments.add(new Segment(file(context, uri), milliseconds));
        }
        return List.copyOf(segments);
    }

    static Uri file(Context context, String value) {
        if (value.isEmpty() || value.length() > 16384) throw new IllegalArgumentException();
        for (int index = 0; index < value.length(); index++) {
            char ch = value.charAt(index);
            if (ch < 32 || ch == 127) throw new IllegalArgumentException();
        }
        Uri uri = Uri.parse(value);
        if (uri.getScheme() != null && !"file".equalsIgnoreCase(uri.getScheme())) throw new IllegalArgumentException();
        if (uri.getAuthority() != null && !uri.getAuthority().isEmpty()) throw new IllegalArgumentException();
        if (uri.getQuery() != null || uri.getFragment() != null) throw new IllegalArgumentException();
        String path = uri.getScheme() == null ? value : uri.getPath();
        if (path == null || !new File(path).isAbsolute()) throw new IllegalArgumentException();
        java.nio.file.Path file = new File(path).toPath().normalize();
        java.nio.file.Path root = new File(context.getFilesDir(), "nsh-lab").toPath().toAbsolutePath().normalize();
        if (!file.startsWith(root) || file.equals(root)) throw new IllegalArgumentException();
        return Uri.fromFile(file.toFile());
    }

    private static Uri checkedFile(Context context, Uri uri) throws IOException {
        Uri local = file(context, uri.toString());
        File directory = context.getFilesDir().getCanonicalFile();
        File root = new File(directory, "nsh-lab").getCanonicalFile();
        File file = new File(local.getPath()).getCanonicalFile();
        if (!root.equals(new File(directory, "nsh-lab")) || !file.toPath().startsWith(root.toPath())
                || !file.isFile() || !file.canRead()) throw new IllegalArgumentException();
        return Uri.fromFile(file);
    }

    static DataSource.Factory dataSource(Context context) {
        Context app = context.getApplicationContext();
        return new ResolvingDataSource.Factory(new FileDataSource.Factory(), spec -> {
            try { return spec.withUri(checkedFile(app, spec.uri)); }
            catch (IllegalArgumentException error) {
                throw new DataSourceException(PlaybackException.ERROR_CODE_IO_NO_PERMISSION);
            }
        });
    }

    static MediaSource source(Context context, List<Uri> video, List<Uri> audio, List<Segment> segments,
            String videoMime, String audioMime, int candidate) {
        ProgressiveMediaSource.Factory factory = new ProgressiveMediaSource.Factory(dataSource(context));
        if (!segments.isEmpty()) {
            ConcatenatingMediaSource2.Builder sequence = new ConcatenatingMediaSource2.Builder();
            for (Segment segment : segments) {
                sequence.add(factory.createMediaSource(item(segment.uri(), videoMime)), segment.durationMs());
            }
            return sequence.build();
        }
        if (video.isEmpty()) {
            if (audio.size() != 1 || candidate != 0) throw new IllegalArgumentException();
            return factory.createMediaSource(item(audio.get(0), audioMime));
        }
        int audioCount = Math.max(1, audio.size());
        MediaSource main = factory.createMediaSource(item(video.get(candidate / audioCount), videoMime));
        return audio.isEmpty() ? main : new MergingMediaSource(true, main,
                factory.createMediaSource(item(audio.get(candidate % audioCount), audioMime)));
    }

    private static MediaItem item(Uri uri, String mime) {
        MediaItem.Builder item = new MediaItem.Builder().setUri(uri);
        if (!mime.isEmpty()) item.setMimeType(mime);
        return item.build();
    }

    static boolean estimated(Timeline timeline) {
        if (timeline.isEmpty()) return true;
        Timeline.Period period = new Timeline.Period();
        for (int index = 0; index < timeline.getPeriodCount(); index++) {
            timeline.getPeriod(index, period);
            if (period.isPlaceholder || period.durationUs == C.TIME_UNSET) return true;
        }
        return false;
    }
}
