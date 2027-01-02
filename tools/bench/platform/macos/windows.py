import sys
from contextlib import AbstractContextManager

from .. import Display
from .commands import probe
from .geometry import WindowBounds
from .processes import identity

MIN_WINDOW_WIDTH = 320
MIN_WINDOW_HEIGHT = 200


def window_list():
    return probe("windows")


def windows_at_level(level, accept):
    result = []
    for row in window_list():
        if row["level"] == level and accept(row["pid"]):
            rect = WindowBounds(**row["bounds"])
            if (
                rect.width_pt >= MIN_WINDOW_WIDTH
                and rect.height_pt >= MIN_WINDOW_HEIGHT
            ):
                result.append((row["pid"], row["id"], rect))
    return result


def visible_windows(accept):
    return windows_at_level(0, accept)


def has_window_at_level(members, level):
    ids = {p.pid: p for p in members}
    return bool(ids) and any(
        identity(pid) == ids[pid]
        for pid, _, _ in windows_at_level(level, ids.__contains__)
    )


def screen_capture_access():
    return probe("screen-capture-access")


def primary_display(fallback_hz=None):
    data = probe("primary-display")
    if data:
        data.pop("id", None)
        data["refresh_hz"] = data.get("refresh_hz") or fallback_hz
        return Display(**data)


def cursor():
    return probe("cursor")


def move_cursor(point, action):
    result = probe("move-cursor", point=point)
    if result["status"]:
        print(
            f"警告：{action}鼠标位置失败（{result['status']}），请检查辅助功能权限",
            file=sys.stderr,
        )
        return
    if not result["posted"]:
        print(
            "警告：无法发送鼠标移动事件，请检查辅助功能权限，悬停状态可能未更新",
            file=sys.stderr,
        )
    actual = cursor()
    if not actual or any(abs(a - b) >= 1 for a, b in zip(actual, point)):
        print(f"警告：无法确认鼠标位置已{action}，请检查辅助功能权限", file=sys.stderr)


class RestoreCursor(AbstractContextManager):
    def __init__(self, original):
        self.original = original

    def close(self):
        if self.original is not None:
            move_cursor(self.original, "恢复")
            self.original = None

    def __exit__(self, *args):
        self.close()


def outside(point, windows):
    x, y = point
    return all(
        not (r.x_pt <= x < r.x_pt + r.width_pt and r.y_pt <= y < r.y_pt + r.height_pt)
        for r in windows
    )


def safe_position(width, height, windows):
    if width < 1 or height < 1:
        return None
    return next(
        (
            (x, y)
            for y in (0.0, height - 1.0)
            for x in ((width - 1) / 2, 0.0, width - 1.0)
            if outside((x, y), windows)
        ),
        None,
    )


def check_baseline_display(display):
    if display is None:
        raise ValueError(
            "无法读取主屏缩放倍率，无法与复用的四端 2× Retina 基线比对；请使用 --all 重测四端"
        )
    if abs(display.scale - 2) > 0.1:
        raise ValueError(
            f"当前主屏为 {display.width_px}×{display.height_px} px @{display.scale:.2f}×，与复用的四端 2× Retina 基线不一致；请切回 2× 屏或使用 --all 重测四端"
        )


def sizes(rect):
    return f"{str(rect.width_pt).removesuffix('.0')}×{str(rect.height_pt).removesuffix('.0')}"


def check_baseline_window(windows):
    if len(windows) != 1:
        raise ValueError(
            f"当前可见主窗口为 {len(windows)} 个，与复用的四端单窗 1280×800 pt 基线不一致；请只保留单个 1280×800 pt 主窗口或使用 --all 重测四端"
        )
    r = windows[0]
    if abs(r.width_pt - 1280) > 2 or abs(r.height_pt - 800) > 2:
        raise ValueError(
            f"当前主窗口为 {sizes(r)} pt，与复用的四端 1280×800 pt 基线不一致；请取消最大化并调整为 1280×800 pt，或使用 --all 重测四端"
        )


def verify_baseline_display():
    check_baseline_display(primary_display())


def prepare_home(members, verify_baseline):
    d = primary_display()
    if verify_baseline:
        check_baseline_display(d)
    summary = f"主屏 {d.width_px}×{d.height_px} px @{d.scale:.2f}×" if d else "主屏未知"
    try:
        if isinstance(members, Exception):
            raise members
        windows = [
            r
            for _, _, r in visible_windows(
                lambda pid: any(m.pid == pid for m in members)
            )
        ]
    except Exception as e:
        if verify_baseline:
            raise
        print(f"警告：{e}，无法排除首页悬停预览干扰", file=sys.stderr)
        return summary + " · 可见主窗口数量与尺寸未知", None
    summary += f" · 可见主窗口 {len(windows)} 个"
    if windows:
        summary += f"（{', '.join(map(sizes, windows))} pt）"
    if verify_baseline:
        check_baseline_window(windows)
    try:
        if not windows:
            raise RuntimeError("未找到目标窗口")
        original = cursor()
        if not original:
            raise RuntimeError("无法读取鼠标位置，请检查系统权限")
        if outside(original, windows):
            return summary, None
        target = d and safe_position(d.logical_width, d.logical_height, windows)
        if not target:
            raise RuntimeError("主屏未找到窗口外安全位置")
        move_cursor(target, "移出")
        return summary, RestoreCursor(original)
    except (OSError, RuntimeError) as e:
        print(f"警告：{e}，无法排除首页悬停预览干扰", file=sys.stderr)
        return summary, None
