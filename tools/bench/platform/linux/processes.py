import ctypes
import os
import time
from collections import defaultdict
from dataclasses import dataclass
from functools import cache
from pathlib import Path

from ...core.metrics import ProcessIdentity, ProcessSample
from .. import ProcessTree, descendants
from . import parse
from .environment import read


@cache
def boot_time():
    return parse.parse_btime(read("/proc/stat") or "")


@cache
def clock_ticks():
    ticks = os.sysconf("SC_CLK_TCK")
    return ticks if ticks > 0 else 100


@dataclass
class Process:
    identity: ProcessIdentity
    parent: int
    group: int
    owner: int


def process_info(pid):
    if pid < 1 or boot_time() is None:
        return None
    path = Path("/proc") / str(pid)
    try:
        owner = path.stat().st_uid
    except OSError:
        return None
    stat = parse.parse_proc_stat(read(path / "stat") or "")
    if not stat or stat.state == "Z":
        return None
    start = parse.starttime_to_unix_micros(boot_time(), stat.starttime, clock_ticks())
    if start is not None:
        return Process(ProcessIdentity(pid, start), stat.ppid, stat.pgrp, owner)


def identity(pid):
    if p := process_info(pid):
        return p.identity


def executable_path(pid):
    try:
        path = Path(f"/proc/{pid}/exe").readlink()
        try:
            return path.resolve(strict=True)
        except OSError:
            return path
    except OSError:
        return None


def process_table():
    return [
        p
        for name in os.listdir("/proc")
        if name.isdigit() and (p := process_info(int(name)))
    ]


@cache
def cpu_clock():
    func = ctypes.CDLL("libc.so.6").clock_getcpuclockid
    func.argtypes = [ctypes.c_int, ctypes.POINTER(ctypes.c_int)]
    func.restype = ctypes.c_int
    return func


def process_cpu_time_ns(pid):
    clock_id = ctypes.c_int()
    try:
        if cpu_clock()(pid, ctypes.byref(clock_id)) == 0:
            return time.clock_gettime_ns(clock_id.value)
    except (OSError, AttributeError):
        return None


def read_usage(process):
    result = ProcessSample(process)
    path = Path(f"/proc/{process.pid}")
    exact = process_cpu_time_ns(process.pid)
    stat = parse.parse_proc_stat(read(path / "stat") or "")
    smaps = read(path / "smaps_rollup")
    status = parse.parse_proc_status(read(path / "status") or "")
    if identity(process.pid) != process:
        return result
    if stat:
        result.user_cpu_ns = parse.ticks_to_ns(stat.utime, clock_ticks())
        result.system_cpu_ns = parse.ticks_to_ns(stat.stime, clock_ticks())
        result.thread_count = stat.num_threads
    if exact is not None:
        result.user_cpu_ns, result.system_cpu_ns = exact, 0
    if status.thread_count is not None:
        result.thread_count = status.thread_count
    result.footprint_bytes, result.rss_bytes = parse.select_linux_memory(smaps, status)
    return result


class Session:
    def __init__(self, target):
        self.target = target
        self.launcher = self.launched_root = self.group = None
        self.tracked = set()

    def observe_entries(self, entries, uid):
        roots = set()
        seeds = []
        children = defaultdict(list)
        root = self.launched_root
        group = self.group
        if root and any(
            p.identity.pid == group and p.identity != root for p in entries
        ):
            group = None
        for p in entries:
            ident = p.identity
            children[p.parent].append(ident)
            if ident in self.tracked or (
                group == p.group
                and p.owner == uid
                and (
                    not root
                    or ident.started_at_unix_micros >= root.started_at_unix_micros
                )
            ):
                seeds.append(ident)
            if root == ident or (
                not root
                and p.owner == uid
                and executable_path(ident.pid) == self.target.executable
            ):
                roots.add(ident)
        self.tracked = descendants(children, [*seeds, *roots])
        return ProcessTree(sorted(roots), sorted(self.tracked))

    def observe(self):
        if not self.launched_root and self.launcher and self.launcher.poll() is None:
            self.launched_root = identity(self.launcher.pid)
            if self.group is None:
                self.group = self.launcher.pid
        return self.observe_entries(process_table(), os.geteuid())

    def sample(self, tree):
        return list(map(read_usage, tree.members))
