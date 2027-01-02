import subprocess
import time

from ... import wait_until
from .devtools import HOME_PAGE, Browser, Page, VideoState
from .profile import Profile, verify_not_running

__all__ = [
    "HOME_PAGE",
    "Browser",
    "Launch",
    "Page",
    "Profile",
    "VideoState",
    "verify_login_browser",
]


def verify_login_browser(target):
    requirement = '=anchor apple generic and certificate leaf[subject.OU] = "EQHXZ8M8AV" and identifier "com.google.Chrome"'
    if subprocess.run(
        ["/usr/bin/codesign", "--verify", "-R", requirement, target.path],
        stdin=subprocess.DEVNULL,
        check=False,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    ).returncode:
        raise RuntimeError(
            "Chrome login state requires the Google-signed Chrome application"
        )


class Launch:
    def __init__(self, profile, page=HOME_PAGE):
        self.profile = profile.path
        self.name = profile.name
        self.page = page

    def arguments(self):
        return [
            f"--user-data-dir={self.profile}",
            f"--profile-directory={self.name}",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-crashpad-for-testing",
            "--disable-sync",
            "--disable-extensions",
            "--disable-session-crashed-bubble",
            "--remote-debugging-pipe",
            self.page,
        ]

    def command(self, executable):
        verify_not_running(self.profile)
        return [executable, *self.arguments()], Browser.prepare()

    def verify_login(self, browser):
        page = browser.page(self.page)
        deadline = time.monotonic() + 12
        while True:
            if browser.page_ready(page):
                state = browser.web_logged_in(page)
                if state is True:
                    return
                if state is False:
                    raise RuntimeError(
                        "B 站网页处于未登录状态，请在 Chrome 测试 Profile 重新扫码登录"
                    )
            if time.monotonic() >= deadline:
                raise TimeoutError("B 站网页登录状态校验超时")
            wait_until(time.monotonic() + 0.25)
