use std::ops::Range;

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Point, Style, Window, div, point,
    prelude::*, px, relative, size,
};

use crate::{navigation::chrome::CARD_GAP, preferences::Settings};

const MAX_BROWSE_COLUMNS: u16 = 5;
const MIN_POSTER_WIDTH: u16 = 144;
const MAX_POSTER_WIDTH: f32 = 192.;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CardGrid {
    pub(crate) columns: u16,
    pub(crate) gap: f32,
    pub(crate) width: f32,
}

impl CardGrid {
    pub(crate) fn videos(width: f32, settings: &Settings) -> Self {
        Self::fit(
            width,
            settings.home_card_width,
            settings,
            MAX_BROWSE_COLUMNS,
        )
    }

    pub(crate) fn posters(width: f32, settings: &Settings) -> Self {
        let mut grid = Self::fit(width, MIN_POSTER_WIDTH, settings, MAX_BROWSE_COLUMNS);
        grid.width = grid.width.min(MAX_POSTER_WIDTH * settings.scale());
        grid
    }

    pub(crate) fn list(width: f32, settings: &Settings) -> Self {
        Self::fit(width, settings.list_card_width, settings, u16::MAX)
    }

    fn fit(width: f32, minimum: u16, settings: &Settings, max_columns: u16) -> Self {
        let scale = settings.scale();
        let gap = CARD_GAP * scale;
        let columns = if settings.wide_layout {
            ((width + gap) / (f32::from(minimum) * scale + gap))
                .floor()
                .clamp(1., f32::from(max_columns)) as u16
        } else {
            1
        };
        Self {
            columns,
            gap,
            width: ((width - gap * f32::from(columns - 1)) / f32::from(columns)).max(1.),
        }
    }

    pub(crate) fn total_width(self) -> f32 {
        self.width * f32::from(self.columns) + self.gap * f32::from(self.columns - 1)
    }

    pub(crate) fn container(self) -> Div {
        div()
            .grid()
            .grid_cols(self.columns)
            .w_full()
            .gap_x(px(self.gap))
    }

    pub(crate) fn visible_rows(
        self,
        count: usize,
        row_height: Pixels,
        scale: f32,
        window: &Window,
        build: impl Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> impl IntoElement {
        VirtualGrid {
            grid: self,
            count,
            row_height,
            row_gap: window.pixel_snap(px(24. * scale)),
            build,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BrowseCardLayout {
    pub(crate) cover: Pixels,
    pub(crate) gap: Pixels,
    pub(crate) title: Pixels,
    pub(crate) metadata: Pixels,
}

impl BrowseCardLayout {
    pub(crate) fn new(cover_height: f32, scale: f32, window: &Window) -> Self {
        Self {
            cover: window.pixel_snap(px(cover_height)),
            gap: window.pixel_snap(px(6. * scale)),
            title: window.pixel_snap(px(44. * scale)),
            metadata: window.pixel_snap(px(18. * scale)),
        }
    }

    pub(crate) fn height(self) -> Pixels {
        self.cover + self.gap * 2. + self.title + self.metadata
    }
}

pub(crate) struct VisibleRows {
    grid: CardGrid,
    count: usize,
    row_height: Pixels,
    stride: Pixels,
    bounds: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    rows: Range<usize>,
}

impl VisibleRows {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn origin(&self, row: usize) -> Point<Pixels> {
        self.bounds.origin + point(px(0.), self.stride * row as f32)
    }

    pub(crate) fn cover_visible(&self, row: usize, height: Pixels) -> bool {
        Bounds::new(self.origin(row), size(self.bounds.size.width, height))
            .intersects(&self.viewport)
    }

    pub(crate) fn render(&self, mut card: impl FnMut(usize) -> AnyElement) -> Vec<AnyElement> {
        let columns = usize::from(self.grid.columns);
        self.rows
            .clone()
            .map(|row| {
                let first = row * columns;
                self.grid
                    .container()
                    .h(self.row_height)
                    .children((first..self.count.min(first + columns)).map(&mut card))
                    .into_any_element()
            })
            .collect()
    }
}

struct VirtualGrid<F> {
    grid: CardGrid,
    count: usize,
    row_height: Pixels,
    row_gap: Pixels,
    build: F,
}

impl<F> VirtualGrid<F> {
    fn row_count(&self) -> usize {
        self.count.div_ceil(usize::from(self.grid.columns))
    }
}

impl<F> Element for VirtualGrid<F>
where
    F: Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
{
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let rows = self.row_count();
        let height = self.row_height * rows as f32 + self.row_gap * rows.saturating_sub(1) as f32;
        let style = Style {
            size: size(relative(1.).into(), height.into()),
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let viewport = window.content_mask().bounds;
        let stride = self.row_height + self.row_gap;
        let visible = bounds.intersect(&viewport);
        let rows = if visible.size.width > px(0.) && visible.size.height > px(0.) {
            let row_at = |y| f32::from(y - bounds.top()) / f32::from(stride);
            let first = (row_at(visible.top()).floor() as usize).saturating_sub(1);
            let end = (row_at(visible.bottom()).ceil() as usize + 1).min(self.row_count());
            first..end
        } else {
            0..0
        };
        let visible = VisibleRows {
            grid: self.grid,
            count: self.count,
            row_height: self.row_height,
            stride,
            bounds,
            viewport,
            rows,
        };
        let mut elements = (self.build)(&visible, window, cx);
        let available = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::Definite(self.row_height),
        );
        for (row, element) in visible.rows.clone().zip(&mut elements) {
            element.prepaint_as_root(visible.origin(row), available, window, cx);
        }
        elements
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        rows: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in rows {
            row.paint(window, cx);
        }
    }
}
