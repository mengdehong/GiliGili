package io.github.giligili.lab.overlaybench;

/** Fixed 250 microsecond buckets. A missing sample or P95 >=64 ms has no bound. */
final class FrameTimes {
    private static final int BUCKET_NS = 250_000;
    private final int[] counts = new int[257];
    private int total;
    private long ns;

    void add(long duration) {
        if (duration < 0 || duration == Long.MAX_VALUE) return;
        total++;
        ns += duration;
        counts[(int) Math.min(counts.length - 1, duration / BUCKET_NS)]++;
    }

    int size() { return total; }

    long meanUs() { return total == 0 ? -1 : ns / total / 1_000; }

    int upperUs() {
        if (total == 0) return -1;
        int cumulative = 0;
        for (int i = 0; i < counts.length - 1; ++i) {
            cumulative += counts[i];
            if (100L * cumulative >= 95L * total) return (i + 1) * BUCKET_NS / 1_000;
        }
        return -1;
    }
}
