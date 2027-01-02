import os
from contextlib import AbstractContextManager
from pathlib import Path

DEFAULT = "Default"
TEST_PROFILE = Path(__file__).resolve().parents[5] / "outputs/bench/chrome-test-profile"
SINGLETON_FILES = ("SingletonLock", "SingletonSocket", "SingletonCookie")


def valid_name(name):
    return (
        bool(name) and not name.startswith(".") and not any(c in name for c in "/\\\0")
    )


def resolve_root(path):
    current = Path(path).absolute()
    pending = []
    while not current.exists():
        if current.name in ("", "..") or current.is_symlink():
            raise ValueError("invalid Chrome test user-data directory")
        pending.append(current.name)
        current = current.parent
    root = current.resolve(strict=True)
    if not root.is_dir():
        raise ValueError("Chrome test user-data directory is not a directory")
    return root.joinpath(*reversed(pending))


def outside_regular_chrome(root, home):
    google = (Path(home) / "Library/Application Support/Google").resolve()
    if google.is_relative_to(root):
        return False
    if root.is_relative_to(google) and root.relative_to(google).parts[
        0
    ].lower().startswith("chrome"):
        return False
    for product in (
        "Chrome",
        "Chrome Beta",
        "Chrome Dev",
        "Chrome Canary",
        "Chrome for Testing",
    ):
        path = google / product
        if path.exists():
            daily = path.resolve()
            if root.is_relative_to(daily) or daily.is_relative_to(root):
                return False
    return True


def verify_not_running(root):
    for name in SINGLETON_FILES:
        try:
            (root / name).lstat()
        except FileNotFoundError:
            continue
        except OSError as e:
            raise OSError("inspect Chrome test user-data directory") from e
        raise RuntimeError(
            "Chrome test user-data directory is in use; quit the test Chrome before benchmarking"
        )


class Profile(AbstractContextManager):
    @classmethod
    def benchmark_profile(cls):
        if not (TEST_PROFILE / DEFAULT).is_dir():
            raise ValueError(f"找不到已登录的 Chrome 测试 Profile · {TEST_PROFILE}")
        return cls(TEST_PROFILE)

    def __init__(self, path, name=DEFAULT):
        import fcntl

        if not valid_name(name):
            raise ValueError("invalid Chrome test profile directory name")
        self.name = name
        self.path = resolve_root(path)
        if not outside_regular_chrome(self.path, Path.home()):
            raise ValueError(
                "choose a dedicated Chrome test user-data directory, outside installed Chrome profiles"
            )
        if (self.path / "Preferences").is_file():
            raise ValueError("Expected a Chrome test user-data root directory")
        try:
            self.path.mkdir(mode=0o700, parents=True, exist_ok=True)
        except OSError as e:
            raise OSError("create dedicated Chrome test profile") from e
        try:
            self.lease = os.open(self.path, os.O_RDONLY | os.O_DIRECTORY)
        except OSError as e:
            raise OSError("open Chrome test user-data directory") from e
        try:
            try:
                fcntl.flock(self.lease, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as e:
                raise RuntimeError(
                    "Chrome test user-data directory is already in use by another benchmark"
                ) from e
            except OSError as e:
                raise OSError("lock Chrome test user-data directory") from e
            verify_not_running(self.path)
        except BaseException:
            self.close()
            raise

    def close(self):
        import fcntl

        if self.lease is not None:
            try:
                fcntl.flock(self.lease, fcntl.LOCK_UN)
            finally:
                os.close(self.lease)
                self.lease = None

    def __exit__(self, *args):
        self.close()
