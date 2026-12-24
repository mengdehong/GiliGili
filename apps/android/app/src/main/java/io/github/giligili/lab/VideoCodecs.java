package io.github.giligili.lab;

import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;

/** A snapshot from the existing codec discovery worker. Do not query
 * MediaCodecList while attaching the player or updating statistics. */
public final class VideoCodecs {
    private static volatile Map<String, String> declarations = Map.of();

    private VideoCodecs() {}

    public static List<String> discover() {
        HashSet<String> types = new HashSet<>();
        HashMap<String, String> kinds = new HashMap<>();
        try {
            for (MediaCodecInfo info : new MediaCodecList(MediaCodecList.REGULAR_CODECS).getCodecInfos()) {
                if (info.isEncoder()) continue;
                boolean video = false;
                for (String type : info.getSupportedTypes()) {
                    if (type.startsWith("video/")) {
                        video = true;
                        types.add(type);
                    }
                }
                if (video) {
                    boolean hardware = info.isHardwareAccelerated();
                    boolean software = info.isSoftwareOnly();
                    if (hardware != software) {
                        String kind = hardware ? "hardware" : "software";
                        kinds.put(info.getName(), kind);
                        kinds.put(info.getCanonicalName(), kind);
                    }
                }
            }
        } catch (RuntimeException unavailable) {
            types.add("video/avc");
        }
        declarations = Map.copyOf(kinds);
        ArrayList<String> ordered = new ArrayList<>();
        for (String mime : new String[]{"video/avc", "video/hevc", "video/av01"}) {
            if (types.contains(mime)) ordered.add(mime);
        }
        return ordered;
    }

    static String kind(String actualDecoder) {
        return declarations.get(actualDecoder);
    }
}
