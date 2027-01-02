import statistics
import time
from dataclasses import dataclass
from enum import StrEnum
from typing import Annotated

SAMPLE_MS = 200


@dataclass(order=True, frozen=True)
class ProcessIdentity:
    pid: Annotated[int, "i32"]
    started_at_unix_micros: int


@dataclass
class ProcessSample:
    identity: ProcessIdentity
    footprint_bytes: int | None = None
    rss_bytes: int | None = None
    user_cpu_ns: int | None = None
    system_cpu_ns: int | None = None
    thread_count: Annotated[int, "u32"] | None = None


class Phase(StrEnum):
    Startup = "startup"
    Steady = "steady"


@dataclass
class Sample:
    elapsed_ms: float
    unix_micros: int
    phase: Phase
    process_count: int
    thread_count: int | None
    tree_footprint_bytes: int | None
    tree_rss_bytes: int | None
    cpu_percent: float | None
    processes: list[ProcessSample]


@dataclass
class FootprintReading:
    dedup_bytes: int
    auxiliary_phys_footprint_bytes: int | None = None


def megabytes(num_bytes):
    return num_bytes / 1_000_000


def median(values):
    data = list(values)
    return statistics.median(data) if data else None


def unix_micros():
    return max(0, time.time_ns() // 1000)


def millis(duration):
    return duration * 1000.0


def cpu_time(p):
    if p.user_cpu_ns is not None and p.system_cpu_ns is not None:
        total = p.user_cpu_ns + p.system_cpu_ns
        if total < 2**64:
            return total


def cpu_percent(previous, elapsed_ms, current):
    wall = elapsed_ms - previous.elapsed_ms
    if wall <= 0 or not current or not previous.processes:
        return None
    before = {p.identity: cpu_time(p) for p in previous.processes}
    total = 0
    for p in current:
        start = before.get(
            p.identity,
            0 if p.identity.started_at_unix_micros >= previous.unix_micros else None,
        )
        end = cpu_time(p)
        if start is None or end is None or end < start:
            return None
        total += end - start
    return total / (wall * 1_000_000) * 100


def sample(elapsed, unix_micros, phase, processes, previous=None):
    def total(name):
        values = [getattr(p, name) for p in processes]
        return sum(values) if values and None not in values else None

    ms = millis(elapsed)
    return Sample(
        ms,
        unix_micros,
        phase,
        len(processes),
        total("thread_count"),
        total("footprint_bytes"),
        total("rss_bytes"),
        cpu_percent(previous, ms, processes) if previous else None,
        processes,
    )


def memory_mb(samples):
    return median(
        megabytes(s.tree_footprint_bytes)
        for s in samples
        if s.tree_footprint_bytes is not None
    )


def sample_usage(session, root, seconds, check):
    from ..platform import wait_until

    samples = []
    start = time.monotonic()
    end = start + seconds
    next_check = start + 1
    while (now := time.monotonic()) < end:
        tree = session.observe()
        if not tree.members:
            raise RuntimeError("target exited during sampling")
        if root not in tree.roots:
            raise RuntimeError("采样进程已改变")
        samples.append(
            sample(
                time.monotonic() - start,
                unix_micros(),
                Phase.Steady,
                session.sample(tree),
                samples[-1] if samples else None,
            )
        )
        if time.monotonic() >= next_check:
            check(session)
            next_check += 1
        wait_until(min(now + SAMPLE_MS / 1000, end))
    memory = memory_mb(samples)
    if memory is None:
        raise RuntimeError("缺少完整的进程树内存样本")
    cpu = median(s.cpu_percent for s in samples if s.cpu_percent is not None)
    if cpu is None:
        raise RuntimeError("缺少 CPU 样本")
    return cpu, memory, samples


def percentile(values, ratio):
    data = sorted(values)
    if not data:
        return None
    index = (len(data) - 1) * ratio
    lo = int(index)
    return data[lo] + (data[min(lo + 1, len(data) - 1)] - data[lo]) * (index - lo)
