package io.github.giligili.lab;

import androidx.media3.common.util.UnstableApi;
import androidx.media3.exoplayer.DecoderCounters;
import androidx.media3.exoplayer.analytics.AnalyticsListener;

/** One instance per player, updated and read on the application looper. */
@UnstableApi
final class DecodeStats implements AnalyticsListener {
    final Track video = new Track();
    final Track audio = new Track();

    @Override public void onVideoEnabled(EventTime time, DecoderCounters counters) { video.begin(counters); }
    @Override public void onAudioEnabled(EventTime time, DecoderCounters counters) { audio.begin(counters); }

    static final class Track {
        private DecoderCounters current;
        private long rendered;
        private long dropped;
        long initialized;
        long released;

        // Media3 resets its counters on enable, even when reusing the same codec.
        void begin(DecoderCounters counters) {
            if (current == counters) return;
            finish();
            current = counters;
        }

        long rendered() {
            if (current == null) return rendered;
            current.ensureUpdated();
            return rendered + current.renderedOutputBufferCount;
        }

        long dropped() {
            if (current == null) return dropped;
            current.ensureUpdated();
            return dropped + current.droppedBufferCount;
        }

        void finish() {
            if (current == null) return;
            current.ensureUpdated();
            initialized += current.decoderInitCount;
            released += current.decoderReleaseCount;
            dropped += current.droppedBufferCount;
            rendered += current.renderedOutputBufferCount;
            current = null;
        }
    }
}
