from dataclasses import dataclass, field


@dataclass(frozen=True)
class WindowSize:
    width_pt: int = 1280
    height_pt: int = 800

    def bounds(self):
        return WindowBounds(64.0, 96.0, float(self.width_pt), float(self.height_pt))


WindowSize.DEFAULT = WindowSize()


@dataclass(frozen=True)
class WindowBounds:
    x_pt: float
    y_pt: float
    width_pt: float
    height_pt: float


@dataclass(frozen=True)
class Pixels:
    width: int
    height: int

    def __str__(self):
        return f"{self.width}×{self.height} px"


@dataclass
class Display:
    id: int
    index: int
    name: str
    main: bool
    physical_px: Pixels | None
    backing_px: Pixels
    bounds_pt: WindowBounds
    work_area_pt: WindowBounds
    fullscreen_safe_area_pt: WindowBounds | None = field(metadata={"omit_none": True})
    scale: float
    refresh_hz: float | None
    max_refresh_hz: float | None

    @classmethod
    def from_dict(cls, data):
        data = dict(data)
        for key in ("bounds_pt", "work_area_pt", "fullscreen_safe_area_pt"):
            data[key] = WindowBounds(**data[key]) if data.get(key) else None
        for key in ("physical_px", "backing_px"):
            data[key] = Pixels(**data[key]) if data.get(key) else None
        return cls(**data)
