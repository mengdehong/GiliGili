from pathlib import Path
import subprocess

_staging = Path(defines["staging"])
_app = "GiliGili.app"
_applications = "Applications"
_width, _window_height = 500, 280
_background_height = 195
_center = _width // 2
_icon_y = 88

format = "UDZO"
filesystem = "APFS"
files = [str(_staging / _app)]
symlinks = {_applications: "/Applications"}
window_rect = ((200, 160), (_width, _window_height))
icon_size = 88
text_size = 13
icon_locations = {
    _app: (_center - 115, _icon_y),
    _applications: (_center + 115, _icon_y),
}

background = str(_staging / "installer.png")
for _scale, _suffix in ((1, ""), (2, "@2x")):
    _svg = _staging / "installer.svg"
    _svg.write_text(
        f"""<svg xmlns="http://www.w3.org/2000/svg"
width="{_width * _scale}" height="{_background_height * _scale}" viewBox="0 0 {_width} {_background_height}">
<path d="M {_center - 38} {_icon_y} H {_center + 38} m -9 -9 l 9 9 -9 9"
fill="none" stroke="#747983" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>
<text x="{_center}" y="{_background_height - 13}" text-anchor="middle"
font-family="PingFang SC, sans-serif" font-size="16" fill="#494d56">将 GiliGili 拖到「应用程序」</text>
</svg>""",
        encoding="utf-8",
    )
    subprocess.run(
        [
            "/usr/bin/sips",
            "-s", "format", "png",
            str(_svg),
            "--out", str(_staging / f"installer{_suffix}.png"),
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )
