mod keyboard;

use std::{cell::Cell, ops::Range, rc::Rc};

pub(crate) use keyboard::GridSelection;
use keyboard::KeyboardRows;

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Point, ScrollHandle, Style, Window, div,
    point, prelude::*, px, relative, size,
};

use crate::{navigation::chrome::CARD_GAP, preferences::Settings};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CardGrid {
    pub(crate) columns: u16,
    pub(crate) gap: f32,
    pub(crate) width: f32,
}

impl CardGrid {
    pub(crate) fn browse(width: f32, settings: &Settings) -> Self {
        Self::fit(width, settings.home_card_width, settings)
    }

    pub(crate) fn pgc(width: f32, settings: &Settings) -> Self {
        Self::fit(width, 170, settings)
    }

    pub(crate) fn list(width: f32, settings: &Settings) -> Self {
        Self::fit(width, settings.list_card_width, settings)
    }

    fn fit(width: f32, minimum: u16, settings: &Settings) -> Self {
        let scale = settings.scale();
        let gap = CARD_GAP * scale;
        let columns = if settings.wide_layout {
            ((width + gap) / (f32::from(minimum) * scale + gap))
                .floor()
                .clamp(1., f32::from(u16::MAX)) as u16
        } else {
            1
        };
        Self {
            columns,
            gap,
            width: ((width - gap * f32::from(columns - 1)) / f32::from(columns)).max(1.),
        }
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
    ) -> VirtualGrid<impl Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static>
    {
        self.visible_rows_with_heights(
            count,
            std::iter::repeat_n(row_height, count.div_ceil(usize::from(self.columns))),
            scale,
            window,
            build,
        )
    }

    pub(crate) fn visible_rows_with_heights(
        self,
        count: usize,
        heights: impl Iterator<Item = Pixels>,
        scale: f32,
        window: &Window,
        build: impl Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> VirtualGrid<impl Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static>
    {
        let gap = window.pixel_snap(px(24. * scale));
        let mut offset = px(0.);
        VirtualGrid {
            grid: self,
            count,
            rows: heights
                .map(|height| {
                    let row = GridRow { offset, height };
                    offset += height + gap;
                    row
                })
                .collect(),
            build,
            keyboard: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BrowseCardLayout {
    pub(crate) cover: Pixels,
    pub(crate) gap: Pixels,
    pub(crate) metadata_gap: Pixels,
    pub(crate) title: Pixels,
    pub(crate) metadata: Pixels,
}

impl BrowseCardLayout {
    pub(crate) fn new(cover_height: f32, scale: f32, window: &Window) -> Self {
        let gap = window.pixel_snap(px(6. * scale));
        Self {
            cover: window.pixel_snap(px(cover_height)),
            gap,
            metadata_gap: gap,
            title: window.pixel_snap(px(44. * scale)),
            metadata: window.pixel_snap(px(18. * scale)),
        }
    }

    pub(crate) fn compact_poster(cover_height: f32, scale: f32, window: &Window) -> Self {
        Self {
            cover: window.pixel_snap(px(cover_height)),
            gap: window.pixel_snap(px(8. * scale)),
            metadata_gap: window.pixel_snap(px(4. * scale)),
            title: window.pixel_snap(px(20. * scale)),
            metadata: window.pixel_snap(px(18. * scale)),
        }
    }

    pub(crate) fn height(self) -> Pixels {
        self.cover + self.gap + self.title + self.metadata_gap + self.metadata
    }
}

#[derive(Clone, Copy)]
struct GridRow {
    offset: Pixels,
    height: Pixels,
}

pub(crate) struct VisibleRows<'a> {
    grid: CardGrid,
    count: usize,
    layout: &'a [GridRow],
    bounds: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    rows: Range<usize>,
}

impl VisibleRows<'_> {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn origin(&self, row: usize) -> Point<Pixels> {
        self.bounds.origin + point(px(0.), self.layout[row].offset)
    }

    pub(crate) fn cover_visible(&self, row: usize, height: Pixels) -> bool {
        Bounds::new(self.origin(row), size(self.bounds.size.width, height))
            .intersects(&self.viewport)
    }

    pub(crate) fn render(&self, mut card: impl FnMut(usize) -> AnyElement) -> Vec<AnyElement> {
        self.render_with_height(|index, _| card(index))
    }

    pub(crate) fn render_with_height(
        &self,
        mut card: impl FnMut(usize, Pixels) -> AnyElement,
    ) -> Vec<AnyElement> {
        let columns = usize::from(self.grid.columns);
        self.rows
            .clone()
            .map(|row| {
                let first = row * columns;
                let height = self.layout[row].height;
                self.grid
                    .container()
                    .h(height)
                    .children(
                        (first..self.count.min(first + columns)).map(|index| card(index, height)),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

pub(crate) struct VirtualGrid<F> {
    grid: CardGrid,
    count: usize,
    rows: Rc<[GridRow]>,
    build: F,
    keyboard: Option<KeyboardRows>,
}

impl<F> VirtualGrid<F> {
    pub(crate) fn keyboard<K: Clone + Eq>(
        mut self,
        first: usize,
        scroll: &ScrollHandle,
        selection: &mut GridSelection<K>,
    ) -> Self {
        let layout = KeyboardRows {
            first,
            count: self.count,
            columns: usize::from(self.grid.columns),
            rows: self.rows.clone(),
            bounds: Rc::new(Cell::new(None)),
            scroll: scroll.clone(),
        };
        selection.track(layout.clone());
        self.keyboard = Some(layout);
        self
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
        let height = self
            .rows
            .last()
            .map_or(px(0.), |row| row.offset + row.height);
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
        if let Some(layout) = &self.keyboard {
            let mut origin = bounds.origin;
            origin.y -= layout.scroll.offset().y;
            layout.bounds.set(Some(Bounds::new(origin, bounds.size)));
        }
        let viewport = window.content_mask().bounds;
        let visible = bounds.intersect(&viewport);
        let rows = if visible.size.width > px(0.) && visible.size.height > px(0.) {
            let top = visible.top() - bounds.top();
            let bottom = visible.bottom() - bounds.top();
            let first = self
                .rows
                .partition_point(|row| row.offset + row.height <= top);
            let end = self.rows.partition_point(|row| row.offset < bottom);
            let first = first.saturating_sub(1);
            let end = (end + 1).min(self.rows.len());
            first..end
        } else {
            0..0
        };
        let visible = VisibleRows {
            grid: self.grid,
            count: self.count,
            layout: &self.rows,
            bounds,
            viewport,
            rows,
        };
        let mut elements = (self.build)(&visible, window, cx);
        for (row, element) in visible.rows.clone().zip(&mut elements) {
            let available = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::Definite(self.rows[row].height),
            );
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
