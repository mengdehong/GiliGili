from dataclasses import dataclass

from .parse import distribution, find, uint


def histogram(text):
    lines = text.partition("Profile data in ms:")[0].splitlines()

    def get(key):
        values = [s[len(key) :].strip() for s in lines if s.startswith(key)]
        return values[0] if len(values) == 1 else ""

    since = uint(find(r"^([0-9]+)ns$", get("Stats since:")))
    bins = get("GPU HISTOGRAM:").split()
    if since is None or len(bins) != 26:
        return None
    counts = []
    for label, entry in zip([*range(1, 26), 4950], bins, strict=True):
        k, _, v = entry.partition("ms=")
        if uint(k) != label or len(v) > 12 or uint(v) is None:
            return None
        counts.append(int(v))
    return since, counts


def resources(text):
    def size(k):
        return uint(
            find(r"(?m)^Total " + k + r" memory usage:\s*([0-9]+) bytes,", text)
        )

    return {
        "gpu_bytes": size("GPU"),
        "cpu_bytes": size("CPU"),
        "attached_views": uint(
            find(r"(?m)^Total attached Views\s*:\s*([0-9]+)\s*$", text), 32
        ),
    }


@dataclass
class FrameBatch:
    durations_ms: list
    classified: int
    missed: int
    disjoint: bool
    parsed: bool
    valid: int


class Frames:
    def __init__(self):
        self.seen = set()
        self.latest = self.histogram = None

    def collect(self, text, hz=None, baseline=False):
        durations = []
        starts = []
        classified = missed = 0
        indexes = {}
        limit = 9_000_000_000_000_000_000
        for line in text.splitlines():
            if "," not in line:
                continue
            row = [s.strip() for s in line.split(",")]
            if {"Flags", "IntendedVsync", "FrameCompleted"} <= set(row):
                indexes = {
                    k: row.index(k)
                    for k in (
                        "Flags",
                        "IntendedVsync",
                        "FrameCompleted",
                        "FrameDeadline",
                        "FrameInterval",
                    )
                    if k in row
                }
                continue
            values = {k: uint(row[i]) for k, i in indexes.items() if i < len(row)}
            start, end = values.get("IntendedVsync"), values.get("FrameCompleted")
            if (
                values.get("Flags") != 0
                or not start
                or not end
                or not start < end < limit
            ):
                continue
            starts.append(start)
            if (start, end) in self.seen:
                continue
            self.seen.add((start, end))
            if baseline:
                continue
            durations.append((end - start) / 1e6)
            deadline = values.get("FrameDeadline") or 0
            budget = (
                deadline - start
                if start < deadline < limit
                else values.get("FrameInterval") or (1e9 / hz if hz else None)
            )
            if budget:
                classified += 1
                missed += end - start > budget
        if len(self.seen) > 4096:
            self.seen = set(sorted(self.seen)[-2048:])
        disjoint = bool(
            starts and self.latest is not None and min(starts) > self.latest
        )
        if starts:
            self.latest = max(starts)
        return FrameBatch(
            durations, classified, missed, disjoint, bool(indexes), len(starts)
        )

    def consume(self, text, hz=None, baseline=False):
        old, self.histogram = self.histogram, histogram(text)
        delta = None
        if old and self.histogram and not baseline and old[0] == self.histogram[0]:
            diff = [b - a for a, b in zip(old[1], self.histogram[1], strict=True)]
            if min(diff) >= 0:
                delta = diff
        b = self.collect(text, hz, baseline)
        return {
            "new_frames": len(b.durations_ms) if b.parsed else None,
            "disjoint_ring_windows": b.disjoint,
            "frame_duration_ms": distribution(b.durations_ms),
            "gpu_delta": delta,
            "hwui": resources(text),
            "missed_deadline_frames": b.missed if b.classified else None,
            "deadline_classified_frames": b.classified,
            "ring_rows_available": b.valid,
        }


def gpu_summary(rows):
    counts = [0] * 26
    intervals = 0
    for row in rows:
        bins = row.get("ui", {}).get("gpu_delta")
        if not row.get("state_changed") and bins is not None:
            intervals += 1
            for i, v in enumerate(bins[:26]):
                counts[i] += v or 0
    if not intervals:
        return None
    total = sum(counts)

    def bound(p):
        seen = 0
        for i, n in enumerate(counts[:25], 1):
            seen += n
            if total and seen * 100 >= total * p:
                return i

    return {
        "intervals": intervals,
        "samples": total,
        "at_least_25ms": counts[25],
        "p50_below_ms": bound(50),
        "p95_below_ms": bound(95),
    }
