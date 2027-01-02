import ctypes as c
import os
from collections import defaultdict
from contextlib import AbstractContextManager, suppress
from dataclasses import dataclass
from functools import cache
from pathlib import Path

from ...core import TargetKind, TargetName
from ...core.metrics import ProcessIdentity, ProcessSample
from .. import ProcessTree, descendants

U = c.c_uint32
T = c.c_uint64


class BSDInfo(c.Structure):
    _fields_ = [
        ("flags", U),
        ("status", U),
        ("xstatus", U),
        ("pid", U),
        ("parent", U),
        ("uid", U),
        ("ids", U * 5),
        ("reserved", U),
        ("comm", c.c_char * 16),
        ("name", c.c_char * 32),
        ("nfiles", U),
        ("group", U),
        ("extra", U * 3),
        ("nice", c.c_int32),
        ("seconds", T),
        ("micros", T),
    ]


class TaskInfo(c.Structure):
    _fields_ = [
        ("virtual", T),
        ("resident", T),
        ("times", T * 4),
        ("counts", c.c_int32 * 9),
        ("threads", c.c_int32),
        ("running", c.c_int32),
        ("priority", c.c_int32),
    ]


class UsageInfo(c.Structure):
    _fields_ = [
        ("uuid", c.c_char * 16),
        ("user", T),
        ("system", T),
        ("wakeups", T * 3),
        ("wired", T),
        ("resident", T),
        ("footprint", T),
        ("times", T * 2),
    ]


@cache
def lib():
    system = c.CDLL("/usr/lib/libSystem.B.dylib")
    system.proc_pidinfo.argtypes = [c.c_int, c.c_int, T, c.c_void_p, c.c_int]
    system.proc_pidpath.argtypes = [c.c_int, c.c_void_p, U]
    system.proc_pid_rusage.argtypes = [c.c_int, c.c_int, c.c_void_p]
    system.proc_listallpids.argtypes = [c.c_void_p, c.c_int]
    system.mach_timebase_info.argtypes = [c.c_void_p]
    return system


@dataclass(frozen=True)
class MachTimebase:
    numer: int
    denom: int

    @classmethod
    def new(cls, numer, denom):
        if 0 < numer < 2**32 and 0 < denom < 2**32:
            return cls(numer, denom)

    @classmethod
    @cache
    def system(cls):
        info = (U * 2)()
        if lib().mach_timebase_info(info) == 0:
            return cls.new(*info)

    def nanoseconds(self, ticks):
        ns = ticks * self.numer // self.denom
        if 0 <= ns < 2**64:
            return ns


@dataclass
class Process:
    identity: ProcessIdentity
    parent: int
    group: int
    owner: int


def process_info(pid):
    info = BSDInfo()
    if (
        pid < 1
        or lib().proc_pidinfo(pid, 3, 0, c.byref(info), c.sizeof(info))
        != c.sizeof(info)
        or info.status == 5
    ):
        return None
    if max(info.parent, info.group) < 2**31:
        return Process(
            ProcessIdentity(pid, info.seconds * 1000000 + info.micros),
            info.parent,
            info.group,
            info.uid,
        )


def identity(pid):
    if p := process_info(pid):
        return p.identity


def executable_path(pid):
    buf = c.create_string_buffer(4096)
    if lib().proc_pidpath(pid, buf, len(buf)) > 0:
        return Path(os.fsdecode(buf.value))


def process_table():
    estimate = lib().proc_listallpids(None, 0)
    if estimate <= 0:
        raise RuntimeError("libproc could not size the process table")
    size = estimate + 128
    while True:
        pids = (c.c_int * size)()
        count = lib().proc_listallpids(pids, c.sizeof(pids))
        if count <= 0:
            raise RuntimeError("libproc could not enumerate the process table")
        if count < size:
            return [p for pid in pids[:count] if (p := process_info(pid))]
        size *= 2


def read_usage(process):
    result = ProcessSample(process)
    usage, task = UsageInfo(), TaskInfo()
    ok = lib().proc_pid_rusage(process.pid, 0, c.byref(usage)) == 0
    valid = lib().proc_pidinfo(
        process.pid, 4, 0, c.byref(task), c.sizeof(task)
    ) == c.sizeof(task)
    if identity(process.pid) != process:
        return result
    if ok:
        result.footprint_bytes = usage.footprint
        result.rss_bytes = usage.resident
        if clock := MachTimebase.system():
            result.user_cpu_ns = clock.nanoseconds(usage.user)
            result.system_cpu_ns = clock.nanoseconds(usage.system)
    if valid:
        result.rss_bytes = task.resident
        if task.threads >= 0:
            result.thread_count = task.threads
    return result


class Session(AbstractContextManager):
    def __init__(self, target, chrome_launch=None):
        self.target = target
        self.chrome_launch = chrome_launch
        self.launcher = self.launched_root = self.group = self.devtools = None
        self.tracked = set()

    def close(self):
        if self.target.name == TargetName.Chrome and self.launcher:
            from .app import Macos

            with suppress(OSError, RuntimeError):
                Macos().ensure_stopped(self)

    def __exit__(self, *args):
        self.close()

    def observe_entries(self, entries, uid):
        roots = set()
        seeds = []
        children = defaultdict(list)
        isolated = self.target.name == TargetName.Chrome
        root = self.launched_root
        group = self.group
        if isolated and (
            not root
            or any(p.identity.pid == group and p.identity != root for p in entries)
        ):
            group = None
        for p in entries:
            ident = p.identity
            children[p.parent].append(ident)
            if ident in self.tracked or (
                group == p.group
                and (
                    not isolated
                    or p.owner == uid
                    and root
                    and ident.started_at_unix_micros >= root.started_at_unix_micros
                )
            ):
                seeds.append(ident)
            if root == ident:
                roots.add(ident)
            if isolated or p.owner != uid:
                continue
            path = executable_path(ident.pid)
            if path == self.target.executable:
                roots.add(ident)
            elif (
                path
                and self.target.kind == TargetKind.Bundle
                and path.is_relative_to(self.target.path)
            ):
                seeds.append(ident)
        self.tracked = descendants(children, [*seeds, *roots])
        return ProcessTree(sorted(roots), sorted(self.tracked))

    def observe(self):
        if (
            self.target.name == TargetName.Chrome
            and not self.launched_root
            and self.launcher
            and self.launcher.poll() is None
        ):
            self.launched_root = identity(self.launcher.pid)
        return self.observe_entries(process_table(), os.geteuid())

    def sample(self, tree):
        return list(map(read_usage, tree.members))
