use gpui_kit::{Bounds, CursorStyle, Pixels, Point, Size, point, px, size};
use platform::desktop::PipZoom;

const DEFAULT_SIZE: Size<Pixels> = size(px(360.), px(420.));
const MIN_SIZE: Size<Pixels> = size(px(164.), px(108.));
const MARGIN: Pixels = px(24.);
const SNAP: Pixels = px(12.);
pub(super) const RESIZE_BORDER: Pixels = px(8.);
pub(super) const RESIZE_CORNER: Pixels = px(20.);

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Aspect(f32);

impl Aspect {
    pub(super) fn new([width, height]: [u32; 2]) -> Option<Self> {
        (width > 0 && height > 0).then(|| Self(width as f32 / height as f32))
    }

    pub(super) fn place(
        self,
        previous: Option<Bounds<Pixels>>,
        area: Bounds<Pixels>,
        zoom: PipZoom,
    ) -> Bounds<Pixels> {
        let size = self.fit_width(self.default_width(area.size) * zoom.factor(), area.size);
        let origin = match previous {
            Some(previous) => point(
                anchored_origin(
                    previous.left(),
                    previous.right(),
                    area.left(),
                    area.right(),
                    size.width,
                ),
                anchored_origin(
                    previous.top(),
                    previous.bottom(),
                    area.top(),
                    area.bottom(),
                    size.height,
                ),
            ),
            None => point(
                area.right() - size.width - MARGIN,
                area.bottom() - size.height - MARGIN,
            ),
        };
        keep_inside(Bounds::new(origin, size), area)
    }

    pub(super) fn zoom_for(self, width: Pixels, area: Size<Pixels>) -> PipZoom {
        PipZoom::new(width / self.default_width(area)).unwrap_or_default()
    }

    pub(super) fn picture_size(self, viewport: Size<Pixels>, scale_factor: f32) -> Size<Pixels> {
        let fitted = size(
            viewport.width.min(viewport.height * self.0),
            viewport.height.min(viewport.width / self.0),
        );
        let remainder = (viewport.width - fitted.width).max(viewport.height - fitted.height);
        if remainder * scale_factor <= px(1.) {
            viewport
        } else {
            fitted
        }
    }

    fn default_width(self, limit: Size<Pixels>) -> Pixels {
        self.fit_width(DEFAULT_SIZE.width.min(DEFAULT_SIZE.height * self.0), limit)
            .width
    }

    pub(super) fn fit_width(self, width: Pixels, limit: Size<Pixels>) -> Size<Pixels> {
        let maximum = limit.width.min(limit.height * self.0);
        let minimum = MIN_SIZE.width.max(MIN_SIZE.height * self.0).min(maximum);
        let width = width.clamp(minimum, maximum);
        size(width, width / self.0)
    }
}

fn anchored_origin(
    start: Pixels,
    end: Pixels,
    area_start: Pixels,
    area_end: Pixels,
    size: Pixels,
) -> Pixels {
    if area_end - end < start - area_start {
        end - size
    } else {
        start
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Start,
    Center,
    End,
}

impl Anchor {
    fn position(self, length: Pixels) -> Pixels {
        match self {
            Self::Start => Pixels::ZERO,
            Self::Center => length * 0.5,
            Self::End => length,
        }
    }

    fn limit(self, fixed: Pixels, start: Pixels, end: Pixels) -> Pixels {
        match self {
            Self::Start => end - fixed,
            Self::Center => (fixed - start).min(end - fixed) * 2.,
            Self::End => fixed - start,
        }
    }

    fn growth(self, delta: Pixels) -> Pixels {
        match self {
            Self::Start => delta,
            Self::Center => Pixels::ZERO,
            Self::End => -delta,
        }
    }

    fn hit_span(self, length: Pixels, corner: Pixels, thickness: Pixels) -> (Pixels, Pixels) {
        match self {
            Self::Start => (length - thickness, thickness),
            Self::Center => (corner, length - corner * 2.),
            Self::End => (Pixels::ZERO, thickness),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ResizeGrip {
    x: Anchor,
    y: Anchor,
}

impl ResizeGrip {
    pub(super) const CORNERS: [Self; 4] = [
        Self::new(Anchor::End, Anchor::End),
        Self::new(Anchor::Start, Anchor::End),
        Self::new(Anchor::End, Anchor::Start),
        Self::new(Anchor::Start, Anchor::Start),
    ];
    pub(super) const EDGES: [Self; 4] = [
        Self::new(Anchor::End, Anchor::Center),
        Self::new(Anchor::Start, Anchor::Center),
        Self::new(Anchor::Center, Anchor::End),
        Self::new(Anchor::Center, Anchor::Start),
    ];

    const fn new(x: Anchor, y: Anchor) -> Self {
        Self { x, y }
    }

    pub(super) fn hitbox(self, viewport: Size<Pixels>) -> Bounds<Pixels> {
        let corner_width = RESIZE_CORNER.min(viewport.width * 0.5);
        let corner_height = RESIZE_CORNER.min(viewport.height * 0.5);
        let width = if self.y == Anchor::Center {
            RESIZE_BORDER.min(corner_width)
        } else {
            corner_width
        };
        let height = if self.x == Anchor::Center {
            RESIZE_BORDER.min(corner_height)
        } else {
            corner_height
        };
        let (x, width) = self.x.hit_span(viewport.width, corner_width, width);
        let (y, height) = self.y.hit_span(viewport.height, corner_height, height);
        Bounds::new(point(x, y), size(width, height))
    }

    pub(super) fn cursor(self) -> CursorStyle {
        match (self.x, self.y) {
            (_, Anchor::Center) => CursorStyle::ResizeLeftRight,
            (Anchor::Center, _) => CursorStyle::ResizeUpDown,
            (x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }

    pub(super) fn resize(
        self,
        rect: Bounds<Pixels>,
        delta: Point<Pixels>,
        area: Bounds<Pixels>,
        aspect: Aspect,
    ) -> Bounds<Pixels> {
        let fixed = self.anchor(rect);
        let dx = self.x.growth(delta.x);
        let dy = self.y.growth(delta.y);
        let ratio = aspect.0;
        let change = match (self.x, self.y) {
            (_, Anchor::Center) => dx,
            (Anchor::Center, _) => dy * ratio,
            _ => (dx * ratio + dy) * (ratio / (1. + ratio * ratio)),
        };
        let limit = size(
            self.x.limit(fixed.x, area.left(), area.right()),
            self.y.limit(fixed.y, area.top(), area.bottom()),
        )
        .max(&rect.size);
        let size = aspect.fit_width(rect.size.width + change, limit);
        Bounds::new(
            fixed - point(self.x.position(size.width), self.y.position(size.height)),
            size,
        )
    }

    fn anchor(self, rect: Bounds<Pixels>) -> Point<Pixels> {
        rect.origin
            + point(
                self.x.position(rect.size.width),
                self.y.position(rect.size.height),
            )
    }
}

pub(super) fn keep_inside(mut rect: Bounds<Pixels>, area: Bounds<Pixels>) -> Bounds<Pixels> {
    rect.origin = rect.origin.max(&area.origin).min(&point(
        area.right() - rect.size.width,
        area.bottom() - rect.size.height,
    ));
    rect
}

pub(super) fn snap(mut rect: Bounds<Pixels>, area: Bounds<Pixels>) -> Bounds<Pixels> {
    let left = (rect.left() - area.left()).abs() <= SNAP;
    let right = (rect.right() - area.right()).abs() <= SNAP;
    let top = (rect.top() - area.top()).abs() <= SNAP;
    let bottom = (rect.bottom() - area.bottom()).abs() <= SNAP;
    if (left || right) && (top || bottom) {
        rect.origin = point(
            if left {
                area.left()
            } else {
                area.right() - rect.size.width
            },
            if top {
                area.top()
            } else {
                area.bottom() - rect.size.height
            },
        );
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_window_does_not_enlarge_the_next_landscape_video() {
        let area = Bounds::new(point(px(100.), px(30.)), size(px(900.), px(800.)));
        let tall = Aspect::new([1, 4])
            .unwrap()
            .place(None, area, PipZoom::default());
        let landscape = Aspect::new([4, 3])
            .unwrap()
            .place(Some(tall), area, PipZoom::default());

        assert_eq!(tall.size, size(px(164.), px(656.)));
        assert_eq!(landscape.size, size(px(360.), px(270.)));
        assert_eq!(landscape.right(), tall.right());
        assert_eq!(landscape.bottom(), tall.bottom());
    }

    #[test]
    fn a_manual_resize_is_carried_as_a_relative_zoom() {
        let area = Bounds::new(Point::default(), size(px(1200.), px(900.)));
        let portrait = Aspect::new([9, 16]).unwrap();
        let wide = Aspect::new([16, 9]).unwrap();
        let zoom = portrait.zoom_for(px(295.3125), area.size);
        let resized = portrait.place(None, area, zoom);
        let wide = wide.place(Some(resized), area, zoom);

        assert_eq!(resized.size, size(px(295.3125), px(525.)));
        assert_eq!(wide.size, size(px(450.), px(253.125)));
        assert_eq!(portrait.place(Some(wide), area, zoom), resized);
    }

    #[test]
    fn a_picture_keeps_its_ratio_while_the_window_is_resizing() {
        let square = Aspect::new([1, 1]).unwrap();
        let viewport = size(px(360.), px(202.5));

        assert_eq!(
            square.picture_size(viewport, 2.),
            size(px(202.5), px(202.5))
        );
        assert_eq!(
            Aspect::new([16, 9])
                .unwrap()
                .picture_size(size(px(360.), px(203.)), 2.),
            size(px(360.), px(203.)),
        );
    }

    #[test]
    fn moving_near_a_corner_aligns_both_edges() {
        let area = Bounds::new(point(px(100.), px(30.)), size(px(700.), px(500.)));
        let window = Bounds::new(point(px(557.), px(103.)), size(px(236.), px(420.)));
        assert_eq!(snap(window, area).origin, point(px(564.), px(110.)));
        let edge_only = Bounds::new(point(px(557.), px(90.)), window.size);
        assert_eq!(snap(edge_only, area), edge_only);
    }

    #[test]
    fn resizing_keeps_ratio_and_the_opposite_edge_or_corner_anchored() {
        let area = Bounds::new(Point::default(), size(px(900.), px(650.)));
        let aspect = Aspect::new([9, 16]).unwrap();
        let initial = Bounds::new(point(px(250.), px(100.)), size(px(225.), px(400.)));

        for grip in ResizeGrip::CORNERS.into_iter().chain(ResizeGrip::EDGES) {
            let drag = point(grip.x.growth(px(18.)), grip.y.growth(px(32.)));
            let resized = grip.resize(initial, drag, area, aspect);
            assert_eq!(resized.size, size(px(243.), px(432.)));
            assert_eq!(grip.anchor(resized), grip.anchor(initial));
        }
    }

    #[test]
    fn resize_hitboxes_cover_each_corner_and_the_middle_of_each_edge() {
        let viewport = size(px(320.), px(200.));
        let [left, right, top, bottom] = ResizeGrip::EDGES.map(|grip| grip.hitbox(viewport));
        assert!(left.contains(&point(px(7.), px(100.))));
        assert!(right.contains(&point(px(313.), px(100.))));
        assert!(top.contains(&point(px(160.), px(7.))));
        assert!(bottom.contains(&point(px(160.), px(193.))));
        assert!(!bottom.contains(&point(px(160.), px(191.))));
        for (grip, position) in ResizeGrip::CORNERS.into_iter().zip([
            point(px(17.), px(17.)),
            point(px(303.), px(17.)),
            point(px(17.), px(183.)),
            point(px(303.), px(183.)),
        ]) {
            assert!(grip.hitbox(viewport).contains(&position));
        }
    }
}
