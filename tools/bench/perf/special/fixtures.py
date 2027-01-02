import tempfile
from pathlib import Path

from ...core import read_command, sha256_file
from ...report import ensure
from ...report.perf import Special
from . import mixed


def backend(scene):
    return scene in (
        Special.SrGeneral,
        Special.SrAnime,
        Special.SrGeneralFast,
        Special.SrAnimeFast,
    )


def prepare(root, scenes):
    directory = (root / "fixtures/special-v1").resolve()
    directory.mkdir(parents=True, exist_ok=True)
    if Special.MixedDanmaku in scenes:
        segment = directory / "segment.pb"
        if not segment.is_file() or not (directory / "1080p60.xml").is_file():
            with tempfile.TemporaryDirectory(dir=directory) as tmp:
                mixed.generate(Path(tmp))
                for name in ("1080p60.xml", "segment.pb"):
                    (Path(tmp) / name).replace(directory / name)
        ensure(
            sha256_file(segment)
            == "1fd3b368f7338f16f6ab2fdd4552fe924516fccaaa92384fe0fbdfd3fe171462",
            f"混合弹幕数据不匹配，请移除 {segment} 后重新生成",
        )
        video(directory, True)
    if any(map(backend, scenes)):
        video(directory, False)
    return directory


def video(directory, mixed):
    path = directory / ("1080p60.mp4" if mixed else "720p30.mp4")
    if path.is_file():
        return
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        ffmpeg = ["ffmpeg", "-nostdin", "-loglevel", "error"]
        source, seconds, gop, loops = (
            ("testsrc2=size=1920x1080:rate=60", "5", "120", "39")
            if mixed
            else ("testsrc2=size=1280x720:rate=30", "2", "60", "7")
        )
        extra = ["-crf", "21", "-pix_fmt", "yuv420p"] if mixed else []
        read_command(
            [
                *ffmpeg,
                "-f",
                "lavfi",
                "-i",
                source,
                "-t",
                seconds,
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-threads",
                "4",
                "-g",
                gop,
                *extra,
                "-colorspace",
                "bt709",
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "clip.mp4",
            ],
            cwd=tmp,
        )
        read_command(
            [
                *ffmpeg,
                "-stream_loop",
                loops,
                "-i",
                "clip.mp4",
                "-c:v",
                "copy",
                "-movflags",
                "faststart",
                "out.mp4",
            ],
            cwd=tmp,
        )
        (Path(tmp) / "out.mp4").replace(path)
