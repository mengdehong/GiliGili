import ctypes as c
import sys
import time
from collections import defaultdict
from contextlib import contextmanager, suppress
from pathlib import Path

from ...core import AppTarget
from ...core.metrics import ProcessIdentity, ProcessSample
from .. import Environment, ProcessTree, Shutdown, descendants, mark_interrupted
from . import parse

D = c.c_uint32
P = c.c_void_p
Size = c.c_size_t
U64 = c.c_uint64


class Entry(c.Structure):
    _fields_ = [
        ("size", D),
        ("usage", D),
        ("pid", D),
        ("heap", Size),
        ("module", D),
        ("threads", D),
        ("parent", D),
        ("priority", c.c_int32),
        ("flags", D),
        ("exe", c.c_wchar * 260),
    ]


class Counters(c.Structure):
    _fields_ = [
        ("size", D),
        ("faults", D),
        ("peak", Size),
        ("working", Size),
        ("quotas", Size * 4),
        ("pagefile", Size * 2),
        ("private", Size),
    ]


class CountersEX2(Counters):
    _fields_ = [("private_ws", Size), ("shared_commit", U64)]


class SystemInfo(c.Structure):
    _fields_ = [
        ("arch", D),
        ("page", D),
        ("minimum", P),
        ("maximum", P),
        ("mask", Size),
        ("processors", D),
        ("kind", D),
        ("granularity", D),
        ("level_revision", D),
    ]


class Memory(c.Structure):
    _fields_ = [("length", D), ("load", D), ("total", U64), ("rest", U64 * 6)]


if sys.platform == "win32":
    import winreg

    kernel = c.WinDLL("kernel32")
    user = c.WinDLL("user32")
    psapi = c.WinDLL("psapi")
    enum_callback = c.WINFUNCTYPE(c.c_int, P, c.c_ssize_t)
    ctrl_callback = c.WINFUNCTYPE(c.c_int, D)
    for func, result, args in [
        (kernel.CreateToolhelp32Snapshot, P, [D, D]),
        (kernel.Process32FirstW, D, [P, P]),
        (kernel.Process32NextW, D, [P, P]),
        (kernel.OpenProcess, P, [D, D, D]),
        (kernel.CloseHandle, D, [P]),
        (kernel.GetProcessTimes, D, [P] * 5),
        (kernel.QueryFullProcessImageNameW, D, [P, D, P, P]),
        (kernel.TerminateProcess, D, [P, D]),
        (kernel.SetConsoleCtrlHandler, D, [ctrl_callback, D]),
        (kernel.GetSystemInfo, None, [P]),
        (kernel.GlobalMemoryStatusEx, D, [P]),
        (psapi.GetProcessMemoryInfo, D, [P, P, D]),
        (user.EnumWindows, D, [enum_callback, c.c_ssize_t]),
        (user.GetWindowRect, D, [P, P]),
        (user.IsWindowVisible, D, [P]),
        (user.GetWindowThreadProcessId, D, [P, P]),
        (user.PostMessageW, D, [P, D, Size, c.c_ssize_t]),
    ]:
        func.restype = result
        func.argtypes = args

    @ctrl_callback
    def handler(event):
        mark_interrupted()
        return 1


def install_interrupt_handler():
    if not kernel.SetConsoleCtrlHandler(handler, 1):
        raise RuntimeError("failed to install Windows console control handler")


@contextmanager
def open_process(pid, access=0x1000):
    handle = kernel.OpenProcess(access, 0, pid) if 0 <= pid < 2**32 else None
    try:
        yield handle
    finally:
        if handle:
            kernel.CloseHandle(handle)


def process_times(handle):
    created, exited, system, cpu = [(D * 2)() for _ in range(4)]
    if handle and kernel.GetProcessTimes(handle, created, exited, system, cpu):
        values = (
            parse.filetime_to_unix_micros(*created),
            parse.filetime_to_cpu_ns(*cpu),
            parse.filetime_to_cpu_ns(*system),
        )
        if None not in values:
            return values


def identity(pid):
    with open_process(pid) as h:
        if times := process_times(h):
            return ProcessIdentity(pid, times[0])


def executable_path(pid):
    with open_process(pid) as h:
        buf = c.create_unicode_buffer(1024)
        length = D(len(buf))
        if (
            h
            and kernel.QueryFullProcessImageNameW(h, 0, buf, c.byref(length))
            and length.value
        ):
            return buf.value


def process_table():
    snapshot = kernel.CreateToolhelp32Snapshot(2, 0)
    if snapshot in (None, P(-1).value):
        raise RuntimeError("CreateToolhelp32Snapshot failed")
    try:
        entry = Entry(c.sizeof(Entry))
        ok = kernel.Process32FirstW(snapshot, c.byref(entry))
        result = []
        while ok:
            if 0 < entry.pid < 2**31 and (p := identity(entry.pid)):
                result.append(
                    (p, entry.parent if entry.parent < 2**31 else 0, entry.threads)
                )
            ok = kernel.Process32NextW(snapshot, c.byref(entry))
        return result
    finally:
        kernel.CloseHandle(snapshot)


class Session:
    def __init__(self, target):
        self.target = target
        self.launcher = self.launched_root = None
        self.tracked = set()
        self.thread_counts = {}

    def observe(self):
        if not self.launched_root and self.launcher and self.launcher.poll() is None:
            self.launched_root = identity(self.launcher.pid)
        roots = set()
        children = defaultdict(list)
        threads = {}
        expected = parse.normalize_windows_path(self.target.executable)
        for p, parent, count in process_table():
            threads[p] = count
            children[parent].append(p)
            if self.launched_root == p or (
                not self.launched_root
                and (path := executable_path(p.pid))
                and parse.normalize_windows_path(path) == expected
            ):
                roots.add(p)
        self.tracked = descendants(children, roots | (self.tracked & threads.keys()))
        self.thread_counts = threads
        return ProcessTree(sorted(roots), sorted(self.tracked))

    def sample(self, tree):
        return [read_usage(p, self.thread_counts.get(p)) for p in tree.members]


def read_usage(p, thread_count=None):
    result = ProcessSample(p, thread_count=thread_count)
    with open_process(p.pid) as h:
        times = process_times(h)
        if times and times[0] == p.started_at_unix_micros:
            result.user_cpu_ns, result.system_cpu_ns = times[1:]
            for cls in (CountersEX2, Counters):
                info = cls(c.sizeof(cls))
                if psapi.GetProcessMemoryInfo(h, c.byref(info), info.size):
                    result.footprint_bytes, result.rss_bytes = (
                        parse.select_memory_bytes(
                            getattr(info, "private_ws", None), info.working
                        )
                    )
                    break
    return result


def visible_windows_for(members):
    found = []
    ids = {m.pid: m for m in members}

    @enum_callback
    def collect(hwnd, param):
        pid = D()
        rect = (c.c_int32 * 4)()
        if user.IsWindowVisible(hwnd):
            user.GetWindowThreadProcessId(hwnd, c.byref(pid))
            if (
                pid.value in ids
                and identity(pid.value) == ids[pid.value]
                and user.GetWindowRect(hwnd, rect)
                and rect[2] - rect[0] >= 320
                and rect[3] - rect[1] >= 200
            ):
                found.append(hwnd)
        return 1

    user.EnumWindows(collect, 0)
    return found


def terminate_process(p):
    with open_process(p.pid, 0x1001) as h:
        if (times := process_times(h)) and times[0] == p.started_at_unix_micros:
            kernel.TerminateProcess(h, 1)


def registry(path, key):
    with suppress(OSError), winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, path) as reg:
        return winreg.QueryValueEx(reg, key)[0]


class Windows:
    def has_main_window(self, members):
        return bool(members and visible_windows_for(members))

    def inspect_target(self, name, path, bundle_id=None):
        try:
            exe = Path(path).resolve(strict=True)
        except OSError as e:
            raise OSError(f"resolve {path}") from e
        if not exe.is_file():
            raise ValueError(f"not an executable file: {exe}")
        return AppTarget.from_executable(name, exe, bundle_id)

    def session(self, target):
        return Session(target)

    def ensure_stopped(self, session):
        start = time.monotonic()
        quiet = None
        requested = False
        signaled = set()
        while True:
            done = not session.launcher or session.launcher.poll() is not None
            tree = session.observe()
            now = time.monotonic()
            if not tree.members and done:
                quiet = quiet or now
                if now - quiet >= 0.1:
                    session.launcher = session.launched_root = None
                    return Shutdown(requested, [p.pid for p in sorted(signaled)], [])
            else:
                quiet = None
            if now - start >= 10:
                raise RuntimeError(
                    f"{session.target.name} did not exit after WM_CLOSE/TerminateProcess; residual PIDs {[p.pid for p in tree.members]}"
                )
            if not requested:
                for hwnd in visible_windows_for(tree.members):
                    user.PostMessageW(hwnd, 0x10, 0, 0)
                    requested = True
            if not requested or now - start >= 4:
                for p in tree.members:
                    if p not in signaled:
                        signaled.add(p)
                        terminate_process(p)
                if not done:
                    with suppress(OSError):
                        session.launcher.kill()
            time.sleep(0.025)

    def snapshot(self):
        cv = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"
        build = registry(cv, "CurrentBuildNumber")
        version = parse.format_os_version(
            registry(cv, "ProductName"), registry(cv, "DisplayVersion"), build
        )
        chip = registry(
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString"
        )
        bios = r"HARDWARE\DESCRIPTION\System\BIOS"
        product = registry(bios, "SystemProductName")
        virtual = parse.detect_virtualized(
            registry(bios, "SystemManufacturer"), product, registry(bios, "BIOSVendor")
        )
        info = SystemInfo()
        kernel.GetSystemInfo(c.byref(info))
        mem = Memory(c.sizeof(Memory))
        total = mem.total if kernel.GlobalMemoryStatusEx(c.byref(mem)) else None
        return Environment(
            "Windows",
            version,
            parse.format_os_build(build, registry(cv, "UBR")),
            product if product and product.strip() else None,
            (chip or "").strip() or None,
            None,
            info.processors or None,
            [],
            total,
            None,
            "win32",
            None,
            virtual,
            "private_working_set_mb",
        )
