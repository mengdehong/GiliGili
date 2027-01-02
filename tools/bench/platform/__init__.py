import signal
import sys
import time
from collections import deque
from dataclasses import dataclass, field

from .contracts import (
    ProcessTree as ProcessTree,
)
from .contracts import (
    ProcessTreeSampler as ProcessTreeSampler,
)


@dataclass
class Gpu:
    model: str
    cores: int | None = None


@dataclass
class Display:
    width_px: int
    height_px: int
    logical_width: int
    logical_height: int
    scale: float
    refresh_hz: float | None = None


def optional():
    return field(default=None, metadata={"omit_none": True})


@dataclass
class Environment:
    os: str
    os_version: str | None = None
    os_build: str | None = None
    machine: str | None = None
    chip: str | None = None
    cpu_physical_cores: int | None = None
    cpu_logical_cores: int | None = None
    gpus: list[Gpu] = field(default_factory=list)
    memory_bytes: int | None = None
    primary_display: Display | None = None
    display_server: str | None = optional()
    window_mode: str | None = optional()
    virtualized: bool | None = optional()
    memory_metric: str | None = optional()


@dataclass
class Shutdown:
    requested_gui_quit: bool
    signaled_pids: list[int]
    remaining_pids: list[int]


_interrupted = False


def mark_interrupted(*args):
    global _interrupted
    _interrupted = True


def install_interrupt_handler():
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, mark_interrupted)
    if sys.platform == "win32":
        from . import windows

        windows.install_interrupt_handler()


def interrupted():
    return _interrupted


def check_interrupted():
    if interrupted():
        raise InterruptedError("benchmark interrupted")


def wait_until(deadline):
    while (remaining := deadline - time.monotonic()) > 0:
        check_interrupted()
        time.sleep(min(remaining, 0.05))


def descendants(children, seeds):
    tracked = set()
    queue = deque(seeds)
    while queue:
        parent = queue.popleft()
        if parent not in tracked:
            tracked.add(parent)
            queue.extend(
                c
                for c in children.get(parent.pid, ())
                if c.started_at_unix_micros >= parent.started_at_unix_micros
            )
    return tracked
