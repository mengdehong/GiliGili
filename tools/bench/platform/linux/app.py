import os
import signal
import time
from pathlib import Path

from ...core import AppTarget
from .. import Shutdown
from .environment import snapshot_with_runtime
from .processes import Session, identity
from .weston import detect_native_display


class Linux:
    def snapshot(self):
        return snapshot_with_runtime(detect_native_display())

    def inspect_target(self, name, path, bundle_id=None):
        try:
            exe = Path(path).resolve(strict=True)
        except OSError as e:
            raise OSError(f"resolve {path}") from e
        if not exe.is_file() or not exe.stat().st_mode & 0o111:
            raise ValueError(f"not an executable file: {exe}")
        return AppTarget.from_executable(name, exe, bundle_id)

    def session(self, target):
        return Session(target)

    def ensure_stopped(self, session):
        start = time.monotonic()
        quiet = None
        signaled = set()
        killed = set()
        while True:
            done = not session.launcher or session.launcher.poll() is not None
            tree = session.observe()
            now = time.monotonic()
            if not tree.members and done:
                quiet = quiet or now
                if now - quiet >= 0.1:
                    session.launcher = session.launched_root = session.group = None
                    return Shutdown(False, [p.pid for p in sorted(signaled)], [])
            else:
                quiet = None
            if now - start >= 10:
                raise RuntimeError(
                    f"{session.target.name} did not exit after SIGTERM/SIGKILL; residual PIDs {[p.pid for p in tree.members]}, launcher still running: {str(not done).lower()}"
                )
            force = now - start >= 4
            seen = killed if force else signaled
            for p in tree.members:
                if p not in seen:
                    seen.add(p)
                    send_signal(p, signal.SIGKILL if force else signal.SIGTERM)
            if force and not done:
                session.launcher.kill()
            time.sleep(0.025)


def send_signal(p, sig):
    if identity(p.pid) == p:
        try:
            os.kill(p.pid, sig)
        except ProcessLookupError:
            pass
        except OSError as e:
            raise OSError(f"signal {sig} PID {p.pid}") from e
