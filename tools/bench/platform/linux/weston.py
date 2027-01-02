import itertools
import os
import subprocess
import tempfile
import time
from contextlib import AbstractContextManager
from pathlib import Path

from .. import Display

_counter = itertools.count()


class WestonSession(AbstractContextManager):
    @classmethod
    def start(cls, width, height):
        return cls(width, height, "--use-pixman")

    @classmethod
    def start_gl(cls, width, height):
        return cls(width, height, "--use-gl")

    def __init__(self, width, height, flag):
        self.width, self.height = width, height
        try:
            self.tmp = tempfile.TemporaryDirectory()
        except OSError as e:
            raise OSError("创建 weston 运行目录失败") from e
        self.runtime_dir = Path(self.tmp.name)
        self.socket = f"giligili-perf-{os.getpid()}-{next(_counter)}"
        self.stderr_path = self.runtime_dir / "weston.err"
        self.child = None
        env = dict(os.environ, XDG_RUNTIME_DIR=str(self.runtime_dir))
        for key in ("WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY"):
            env.pop(key, None)
        try:
            with (
                (self.runtime_dir / "weston.out").open("wb") as out,
                self.stderr_path.open("wb") as err,
            ):
                try:
                    self.child = subprocess.Popen(
                        [
                            "weston",
                            "--backend=headless-backend.so",
                            flag,
                            "--fake-seat",
                            "--no-config",
                            f"--socket={self.socket}",
                            f"--width={width}",
                            f"--height={height}",
                            "--idle-time=0",
                        ],
                        env=env,
                        stdin=subprocess.DEVNULL,
                        stdout=out,
                        stderr=err,
                    )
                except OSError as e:
                    raise RuntimeError(
                        "启动 weston 失败，请先安装 weston 或改用 --display native"
                    ) from e
            deadline = time.monotonic() + 5
            while not self.socket_path().exists():
                self.check_status("weston 提前退出")
                if time.monotonic() >= deadline:
                    raise TimeoutError(
                        f"等待 weston Wayland socket 超时：{self.errors()}"
                    )
                time.sleep(0.02)
        except BaseException:
            self.close()
            raise

    def socket_path(self):
        return self.runtime_dir / self.socket

    def display(self):
        return Display(self.width, self.height, self.width, self.height, 1.0)

    def errors(self):
        return self.stderr_path.read_text(errors="replace").strip()

    def check_status(self, message):
        if (status := self.child.poll()) is not None:
            raise RuntimeError(f"{message}（exit status: {status}）：{self.errors()}")

    def ensure_alive(self):
        self.check_status("weston 合成器在采样期间退出")
        if not self.socket_path().exists():
            raise RuntimeError("weston Wayland socket 已消失")

    def close(self):
        if self.child and self.child.poll() is None:
            self.child.terminate()
            try:
                self.child.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.child.kill()
                self.child.wait()
        self.tmp.cleanup()

    def __exit__(self, *args):
        self.close()


def detect_native_display():
    name = os.getenv("WAYLAND_DISPLAY")
    base = os.getenv("XDG_RUNTIME_DIR")
    if (
        name
        and (base or Path(name).is_absolute())
        and (Path(base or "") / name).exists()
    ):
        return "wayland"
    if os.getenv("DISPLAY"):
        return "x11"
