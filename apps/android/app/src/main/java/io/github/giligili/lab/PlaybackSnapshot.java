package io.github.giligili.lab;

import androidx.media3.common.C;
import androidx.media3.common.ColorInfo;
import androidx.media3.common.Format;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.exoplayer.ExoPlayer;
import java.util.Map;

/** On-demand stream facts. Never send Format, MediaItem, addresses, headers
 * or track metadata to the statistics view. A missing field is unknown. */
@UnstableApi
final class PlaybackSnapshot {
    private PlaybackSnapshot() {}

    static void read(ExoPlayer player, Map<String, Object> out) {
        long buffered = player.getTotalBufferedDuration();
        if (buffered >= 0) out.put("bufferMs", buffered);
        Format video = player.getVideoFormat();
        if (video != null) {
            codec(video, "videoCodec", out);
            if (video.frameRate > 0 && Float.isFinite(video.frameRate)) {
                out.put("sourceFps", (double) video.frameRate);
            }
            if (video.averageBitrate > 0) out.put("videoBitrate", video.averageBitrate);
            if (video.colorInfo != null) color(video.colorInfo, out);
        }
        Format audio = player.getAudioFormat();
        if (audio != null) {
            codec(audio, "audioCodec", out);
            if (audio.averageBitrate > 0) out.put("audioBitrate", audio.averageBitrate);
            if (audio.channelCount > 0) out.put("channels", audio.channelCount);
            if (audio.sampleRate > 0) out.put("sampleRate", audio.sampleRate);
        }
    }

    private static void codec(Format format, String key, Map<String, Object> out) {
        if (format.sampleMimeType == null) return;
        String codec = switch (format.sampleMimeType) {
            case "video/avc" -> "h264";
            case "video/hevc" -> "hevc";
            case "video/av01" -> "av1";
            case "video/x-vnd.on2.vp9" -> "vp9";
            case "video/dolby-vision" -> "Dolby Vision";
            case "audio/mp4a-latm" -> "aac";
            case "audio/ac3" -> "ac3";
            case "audio/eac3", "audio/eac3-joc" -> "eac3";
            case "audio/flac" -> "flac";
            case "audio/opus" -> "opus";
            case "audio/mpeg" -> "MP3";
            case "audio/raw" -> "PCM";
            default -> null;
        };
        if (codec != null) out.put(key, codec);
    }

    private static void color(ColorInfo color, Map<String, Object> out) {
        if (color.lumaBitdepth > 0) out.put("bitDepth", color.lumaBitdepth);
        switch (color.colorSpace) {
            case C.COLOR_SPACE_BT601 -> out.put("primaries", "BT.601");
            case C.COLOR_SPACE_BT709 -> out.put("primaries", "bt.709");
            case C.COLOR_SPACE_BT2020 -> out.put("primaries", "bt.2020");
        }
        switch (color.colorTransfer) {
            case C.COLOR_TRANSFER_ST2084 -> out.put("range", "pq");
            case C.COLOR_TRANSFER_HLG -> out.put("range", "hlg");
            case C.COLOR_TRANSFER_SDR, C.COLOR_TRANSFER_SRGB -> out.put("range", "sdr");
        }
    }
}
