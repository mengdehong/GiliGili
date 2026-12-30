mod keyboard;

use std::{cell::Cell, ops::Range, rc::Rc};

pub use keyboard::GridSelection;
use keyboard::KeyboardRows;

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Point, ScrollHandle, Style, TextStyle, Window,
    div, point, prelude::*, px, relative, rgb, size,
};

use super::{
    Palette,
    image_cache::ImageCache,
    image_policy::{Visibility, grid_motion},
};
use crate::gallery::VideoTile;
use ui_core::preferences::{CardDensity, GridKind, Settings};

const CARD_GAP: f32 = ui_core::design::GUTTER;
const POSTER_WIDTH: u16 = 170;
const ROW_GAP: f32 = ui_core::design::ROW_GAP;

#[derive(Clone, Copy)]
struct TitleWidth {
    measured_size: f32,
    wrap_width: f32,
}

impl TitleWidth {
    const UNMEASURED: Self = Self { measured_size: 0., wrap_width: 0. };

    fn is_measured(self) -> bool {
        self.measured_size > 0.
    }

    fn wraps(self, width: f32, size: Pixels) -> Option<bool> {
        if !self.is_measured() {
            return None;
        }
        if self.wrap_width.is_infinite() {
            return Some(self.wrap_width.is_sign_positive());
        }
        let target = f32::from(size);
        if self.measured_size == target {
            return Some(self.wrap_width > width);
        }
        let margin = scaled_wrap_margin(self.wrap_width, self.measured_size, target)?;
        let estimated = self.wrap_width * (target / self.measured_size);
        if estimated + margin <= width {
            Some(false)
        } else if estimated - margin > width {
            Some(true)
        } else {
            None
        }
    }
}

fn scaled_wrap_margin(wrap_width: f32, measured_size: f32, target_size: f32) -> Option<f32> {
    if !wrap_width.is_finite() || measured_size <= 0. || target_size <= 0. {
        return None;
    }
    let scale = target_size / measured_size;
    if !(0.5..=2.0).contains(&scale) {
        return None;
    }
    let optical_switch = (measured_size < 20.) != (target_size < 20.);
    let relative = if optical_switch {
        0.15
    } else {
        (0.03 + 0.25 * (scale - 1.).abs()).min(0.15)
    };
    Some(wrap_width * scale * relative + 2.)
}

fn measure_wrap_width(title: &str, size: Pixels, style: &TextStyle, window: &Window) -> f32 {
    if title.is_empty() {
        return f32::NEG_INFINITY;
    }
    if title.contains('\n') {
        return f32::INFINITY;
    }
    let layout = window
        .text_system()
        .layout_line(title, size, &[style.to_run(title.len())], None);
    let mut glyphs = layout
        .runs
        .iter()
        .enumerate()
        .flat_map(|(run_ix, run)| {
            run.glyphs
                .iter()
                .enumerate()
                .map(move |(glyph_ix, glyph)| (run_ix, glyph_ix, glyph.index, glyph.position.x))
        })
        .peekable();
    let mut previous_index = None;
    let mut threshold = f32::NEG_INFINITY;
    while let Some((run_ix, glyph_ix, index, _)) = glyphs.next() {
        if previous_index == Some(index) {
            continue;
        }
        previous_index = Some(index);
        while glyphs.peek().is_some_and(|&(_, _, next_index, _)| next_index == index) {
            glyphs.next();
        }
        if run_ix > 0 || glyph_ix > 0 {
            let next_x = f32::from(glyphs.peek().map_or(layout.width, |&(_, _, _, x)| x));
            if next_x > threshold {
                threshold = next_x;
            }
        }
    }
    threshold
}

pub struct TitleLayout {
    style: TextStyle,
    width: f32,
    size: Pixels,
    widths: Vec<TitleWidth>,
}

impl TitleLayout {
    pub fn prepare(
        cache: &mut Option<Self>,
        count: usize,
        width: f32,
        size: Pixels,
        style: TextStyle,
    ) -> &mut Self {
        if cache.as_ref().is_some_and(|layout| layout.style.font() != style.font()) {
            *cache = None;
        }
        let layout = cache.get_or_insert_with(|| Self { style, width, size, widths: Vec::new() });
        layout.width = width;
        layout.size = size;
        layout.widths.resize(count, TitleWidth::UNMEASURED);
        layout
    }

    pub fn wraps(&mut self, index: usize, title: &str, window: &Window) -> bool {
        if let Some(wraps) = self.known_wraps(index) {
            return wraps;
        }
        let measured = TitleWidth {
            measured_size: f32::from(self.size),
            wrap_width: measure_wrap_width(title, self.size, &self.style, window),
        };
        self.widths[index] = measured;
        measured.wrap_width > self.width
    }

    fn known_wraps(&self, index: usize) -> Option<bool> {
        self.widths[index].wraps(self.width, self.size)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct CardGrid {
    pub columns: u16,
    pub gap: f32,
    pub width: f32,
}

impl CardGrid {
    pub fn browse(width: f32, settings: &Settings) -> Self {
        GridFit::new(settings.home_card_width, settings).layout(width)
    }

    pub fn minimum_width(kind: GridKind, settings: &Settings) -> f32 {
        kind.minimum_width(settings.home_card_width) * settings.scale()
    }

    pub fn search_posters(width: f32, settings: &Settings) -> Self {
        GridFit::new(POSTER_WIDTH, settings).layout(width)
    }

    pub fn list(width: f32, settings: &Settings) -> Self {
        GridFit::new(settings.list_card_width, settings).layout(width)
    }

    pub fn media_rail(width: f32, settings: &Settings) -> Self {
        let minimum = settings.home_card_width.saturating_mul(4) / 5;
        let grid = GridFit::new(minimum, settings).layout(width);
        Self::fit(width, grid.gap, grid.columns.min(7))
    }

    pub fn library(width: f32, settings: &Settings) -> Self {
        let grid = Self::browse(width, settings);
        Self::fit(width, grid.gap, grid.columns.min(5))
    }

    pub fn fit(width: f32, gap: f32, columns: u16) -> Self {
        let columns = columns.max(1);
        Self {
            columns,
            gap,
            width: ((width - gap * f32::from(columns - 1)) / f32::from(columns)).max(1.),
        }
    }

    pub fn container(self) -> Div {
        div().grid().grid_cols(self.columns).w_full().gap_x(px(self.gap))
    }

    pub fn row_gap(scale: f32, window: &Window) -> Pixels {
        window.pixel_snap(px(ROW_GAP * scale))
    }

    pub fn visible_rows(
        self,
        count: usize,
        row_height: Pixels,
        scale: f32,
        window: &Window,
        build: impl Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> VirtualGrid<impl Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static> {
        let gap = Self::row_gap(scale, window);
        self.uniform_rows(count, row_height, gap, build)
    }

    pub fn uniform_rows<F>(self, count: usize, height: Pixels, gap: Pixels, build: F) -> VirtualGrid<F>
    where
        F: Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    {
        VirtualGrid {
            grid: self,
            count,
            rows: GridRows::Uniform {
                count: count.div_ceil(usize::from(self.columns)),
                height,
                stride: height + gap,
            },
            build,
            keyboard: None,
            overscan: 0,
        }
    }

    pub fn items<
        V: 'static,
        F: Fn(&mut V, usize, &gpui_kit::Context<V>) -> Option<AnyElement> + 'static,
    >(
        self,
        count: usize,
        height: Pixels,
        cx: &gpui_kit::Context<V>,
        item: F,
    ) -> impl IntoElement + use<V, F> {
        self.items_with_row_gap(count, height, px(self.gap), cx, item)
    }

    pub fn items_with_row_gap<
        V: 'static,
        F: Fn(&mut V, usize, &gpui_kit::Context<V>) -> Option<AnyElement> + 'static,
    >(
        self,
        count: usize,
        height: Pixels,
        row_gap: Pixels,
        cx: &gpui_kit::Context<V>,
        item: F,
    ) -> impl IntoElement + use<V, F> {
        let rows = GridRows::Uniform {
            count: count.div_ceil(usize::from(self.columns)),
            height,
            stride: height + row_gap,
        };
        self.items_in_rows(count, rows, cx, item)
    }

    fn items_in_rows<
        V: 'static,
        F: Fn(&mut V, usize, &gpui_kit::Context<V>) -> Option<AnyElement> + 'static,
    >(
        self,
        count: usize,
        rows: GridRows,
        cx: &gpui_kit::Context<V>,
        item: F,
    ) -> impl IntoElement + use<V, F> {
        let owner = cx.weak_entity();
        let build = move |rows: &VisibleRows, _: &mut Window, cx: &mut App| {
            if rows.is_empty() {
                return Vec::new();
            }
            owner
                .update(cx, |view, cx| {
                    rows.render(|index| {
                        item(view, index, cx).unwrap_or_else(|| div().into_any_element())
                    })
                })
                .unwrap_or_default()
        };
        VirtualGrid {
            grid: self,
            count,
            rows,
            build,
            keyboard: None,
            overscan: 1,
        }
    }

    pub fn horizontal_items<V: 'static>(
        self,
        count: usize,
        height: Pixels,
        cx: &gpui_kit::Context<V>,
        item: impl Fn(&V, usize, &gpui_kit::Context<V>) -> Option<AnyElement> + 'static,
    ) -> Div {
        let owner = cx.weak_entity();
        let stride = self.width + self.gap;
        let width = (stride * count as f32 - self.gap).max(0.);
        let row = self.uniform_rows(usize::from(count > 0), height, px(0.), move |rows, window, cx| {
            if rows.is_empty() {
                return Vec::new();
            }
            let left = f32::from(rows.viewport.left() - rows.bounds.left()).max(0.);
            let right = f32::from(rows.viewport.right() - rows.bounds.left());
            let motion = ImageCache::motion(window, cx);
            let width = f32::from(rows.viewport.size.width);
            let (before, after) = if motion.horizontal {
                (motion.band(false), motion.band(true))
            } else {
                (0., 0.5)
            };
            let start = (((left - before * width) / stride).floor() as usize)
                .saturating_sub(usize::from(!motion.horizontal));
            let end = (((right + after * width) / stride).ceil() as usize).min(count);
            owner
                .update(cx, |view, cx| {
                    let row = div()
                        .flex()
                        .h(height)
                        .w_full()
                        .gap_x(px(self.gap))
                        .pl(px(start as f32 * stride))
                        .children((start..end).map(|index| {
                            item(view, index, cx).unwrap_or_else(|| {
                                div().w(px(self.width)).flex_none().into_any_element()
                            })
                        }));
                    vec![row.into_any_element()]
                })
                .unwrap_or_default()
        });
        div().w(px(width)).flex_none().child(row)
    }

    pub fn visible_rows_with_row_gap<F>(
        self,
        count: usize,
        heights: impl Iterator<Item = Pixels>,
        gap: Pixels,
        build: F,
    ) -> VirtualGrid<F>
    where
        F: Fn(&VisibleRows, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    {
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
            overscan: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct GridFit {
    minimum: u16,
    scale: f32,
}

impl GridFit {
    fn new(minimum: u16, settings: &Settings) -> Self {
        Self { minimum, scale: settings.scale() }
    }

    fn layout(self, width: f32) -> CardGrid {
        let gap = CARD_GAP * self.scale;
        self.fit(width, f32::from(self.minimum) * self.scale, gap, None)
    }

    fn fit(self, width: f32, minimum: f32, gap: f32, previous: Option<u16>) -> CardGrid {
        let columns = ui_core::design::browse_columns(width, minimum, gap, previous, self.scale);
        CardGrid::fit(width, gap, columns)
    }
}

#[derive(Default)]
pub struct BrowseColumns(Option<(GridFit, u16)>);

impl BrowseColumns {
    pub fn count(&self) -> usize {
        self.0.map_or(1, |(_, columns)| usize::from(columns))
    }

    pub fn layout(
        &mut self,
        kind: GridKind,
        width: f32,
        height: f32,
        adaptive: bool,
        settings: &Settings,
    ) -> (f32, CardGrid) {
        let posters = kind == GridKind::Posters;
        let fit = GridFit::new(settings.home_card_width, settings);
        let previous = self.0.filter(|(last, _)| *last == fit).map(|(_, columns)| columns);
        let minimum = CardGrid::minimum_width(kind, settings);
        let density = f32::from(CardDensity::Standard.widths().0) / f32::from(settings.home_card_width);
        let tile = ui_core::design::browse_tile_width(height, minimum, density, posters, |width| {
            if posters {
                BrowseCardLayout::poster_stride(width, fit.scale)
            } else {
                VideoTile::feed_stride(width, fit.scale)
            }
        });
        let gap = CARD_GAP
            * if posters {
                BrowseCardLayout::poster_scale(tile, fit.scale)
            } else {
                ui_core::design::feed_scales(tile, fit.scale).0
            };
        let (stage, preferred) =
            ui_core::design::browse_grid_fit(width, tile, minimum, density, gap, posters, adaptive);
        let grid = fit.fit(stage, preferred, gap, previous);
        self.0 = Some((fit, grid.columns));
        (stage, grid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_grid_and_variable_list_build_only_near_the_viewport() {
        use gpui_kit::{
            Context, ListAlignment, ListState, ListOffset, TestAppContext, TestDispatcher,
            component::Root,
        };
        struct View {
            scroll: ScrollHandle,
            state: ListState,
            cards: Vec<usize>,
            rows: RefCell<Vec<usize>>,
        }
        use std::cell::RefCell;
        impl Render for View {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let grid = CardGrid::fit(300., 0., 3);
                let cards = grid.items(10000, px(30.), cx, |view, index, _| {
                    view.cards.push(index);
                    Some(div().into_any_element())
                });
                let rows = crate::ui::virtual_list("variable", &self.state, cx, |view, index, _| {
                    view.rows.borrow_mut().push(index);
                    Some(div().h(px(if index % 2 == 0 { 25. } else { 35. })).into_any_element())
                });
                div()
                    .w(px(300.))
                    .h(px(240.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("grid")
                            .h(px(120.))
                            .flex_none()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(cards),
                    )
                    .child(rows)
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mut entity = None;
        let (_, cx) = app.add_window_view(|window, cx| {
            let view = cx.new(|_| View {
                scroll: ScrollHandle::new(),
                state: ListState::new(10000, ListAlignment::Top, px(90.)),
                cards: Vec::new(),
                rows: RefCell::default(),
            });
            entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let entity = entity.unwrap();
        cx.run_until_parked();
        cx.update(|_, cx| {
            entity.update(cx, |view, cx| {
                assert!(view.cards.contains(&0));
                assert!(view.cards.iter().all(|&index| index < 24));
                assert!(view.rows.borrow().contains(&0));
                assert!(view.rows.borrow().iter().all(|&index| index < 24));
                view.cards.clear();
                view.rows.get_mut().clear();
                view.scroll.set_offset(point(px(0.), px(-60000.)));
                view.state
                    .scroll_to(ListOffset { item_ix: 8000, offset_in_item: px(0.) });
                cx.notify();
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let view = entity.read(cx);
            assert!(view.cards.contains(&6000));
            assert!(view.cards.iter().all(|index| (5997..6021).contains(index)));
            assert!(view.rows.borrow().contains(&8000));
            assert!(view.rows.borrow().iter().all(|index| (7980..8020).contains(index)));
        });
    }

    #[test]
    fn adjacent_rows_prefetch_covers_without_building_offscreen_cards() {
        use gpui_kit::{Context, TestAppContext, TestDispatcher, component::Root};
        use std::cell::RefCell;

        #[derive(Default)]
        struct View {
            scroll: ScrollHandle,
            built: RefCell<Vec<usize>>,
            nearby: RefCell<Vec<usize>>,
        }

        impl Render for View {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let grid = CardGrid::fit(300., 0., 3);
                let owner = cx.entity();
                let cards = grid.uniform_rows(14, px(60.), px(0.), move |rows, window, cx| {
                    let nearby = RefCell::new(Vec::new());
                    rows.preload_covers(
                        px(50.),
                        super::super::reveal::CoverStyle::Feed(size(px(100.), px(50.))),
                        |i| {
                            nearby.borrow_mut().push(i);
                            None
                        },
                        window,
                        cx,
                    );
                    let view = owner.read(cx);
                    view.nearby.replace(nearby.into_inner());
                    view.built.borrow_mut().clear();
                    rows.render(|index| {
                        view.built.borrow_mut().push(index);
                        div().into_any_element()
                    })
                });
                div()
                    .id("grid")
                    .w(px(300.))
                    .h(px(120.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(cards)
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mut entity = None;
        let (_, cx) = app.add_window_view(|window, cx| {
            let view = cx.new(|_| View::default());
            entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let entity = entity.unwrap();
        for (offset, built, nearby) in [
            (0., 0..6, vec![6, 7, 8]),
            (-120., 6..12, vec![3, 4, 5, 12, 13]),
            (-180., 9..14, vec![6, 7, 8]),
        ] {
            cx.update(|_, cx| {
                entity.update(cx, |view, cx| {
                    view.scroll.set_offset(point(px(0.), px(offset)));
                    cx.notify();
                })
            });
            cx.run_until_parked();
            cx.update(|_, cx| {
                let view = entity.read(cx);
                assert_eq!(*view.built.borrow(), built.collect::<Vec<_>>());
                assert_eq!(*view.nearby.borrow(), nearby);
            });
        }
    }

    #[test]
    fn visible_covers_exclude_prefetch_rows_and_rows_showing_only_titles() {
        let layout = [0., 140., 300., 440.].map(|y| GridRow { offset: px(y), height: px(130.) });
        let mut rows = VisibleRows {
            grid: CardGrid::fit(640., 16., 3),
            count: 11,
            layout: &GridRows::Variable(layout.into()),
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(640.), px(570.))),
            viewport: Bounds::new(point(px(0.), px(90.)), size(px(640.), px(240.))),
            rows: 0..4,
        };
        assert_eq!(rows.visible_cover_range(px(80.)), 3..9);
        rows.viewport.origin.y = px(250.);
        assert_eq!(rows.visible_cover_range(px(80.)), 6..11);
        rows.viewport.size.height = px(20.);
        assert!(rows.visible_cover_range(px(80.)).is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn title_measurement_reflows_after_a_resize_or_font_change() {
        use gpui_kit::{Context, TestAppContext, TestDispatcher};
        struct TitleProbe;
        impl Render for TitleProbe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }
        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            std::sync::Arc::new(gpui_platform_macos::AppleTextSystem::new()),
        );
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|_, _| TitleProbe);
        cx.update(|window, _| {
            let mut cache = None;
            let mut wraps = |width, size| {
                let layout = TitleLayout::prepare(&mut cache, 2, width, px(size), window.text_style());
                assert!(!layout.wraps(0, "短片", window));
                layout.wraps(1, "紫罗兰永恒花园外传 永远与自动手记人偶", window)
            };
            assert!(wraps(170., 14.));
            assert!(!wraps(440., 14.));
            assert!(wraps(440., 28.));
        });
    }

    #[test]
    fn poster_density_balances_portrait_artwork_in_wide_windows() {
        let mut settings = Settings::default();
        for (density, expected) in [
            (CardDensity::Standard, 7),
            (CardDensity::Spacious, 6),
            (CardDensity::Compact, 9),
        ] {
            settings.set_card_density(density);
            let (_, grid) =
                BrowseColumns::default().layout(GridKind::Posters, 1762., 1340., false, &settings);
            assert_eq!(grid.columns, expected, "{density:?}");
        }
    }

    #[test]
    fn poster_grid_reflows_and_scales_without_discarding_manual_width() {
        let settings = Settings::default();
        let mut columns = BrowseColumns::default();
        let (stage, wide) = columns.layout(GridKind::Posters, 2460., 1340., true, &settings);
        let (short, small) = columns.layout(GridKind::Posters, 2460., 800., true, &settings);
        assert!(stage < 2460. && short < stage);
        assert!(wide.width > small.width);
        assert!(BrowseCardLayout::poster_scale(wide.width, 1.) > 1.);
        let (manual, full) = columns.layout(GridKind::Posters, 2460., 1340., false, &settings);
        assert_eq!(manual, 2460.);
        assert!(full.columns > wide.columns);
        let (narrow, one) = columns.layout(GridKind::Posters, 270., 1340., true, &settings);
        assert_eq!((narrow, one.columns), (270., 1));
        let zoomed = Settings { scale: 200, ..settings };
        let (double, large) = columns.layout(GridKind::Posters, 4920., 2680., true, &zoomed);
        assert_eq!(large.columns, wide.columns);
        assert!((double - stage * 2.).abs() < 10.);
        assert!((large.width - wide.width * 2.).abs() < 2.);
    }

    #[test]
    fn home_balances_visible_rows_and_columns_on_wide_displays() {
        for (density, range) in [
            (CardDensity::Compact, 18.0..=24.0),
            (CardDensity::Standard, 12.0..=16.0),
            (CardDensity::Spacious, 8.0..=12.0),
        ] {
            let mut settings = Settings::default();
            settings.set_card_density(density);
            let mut columns = BrowseColumns::default();
            for (width, height) in [(1800., 1000.), (2460., 1360.), (3720., 2080.)] {
                let (stage, grid) = columns.layout(GridKind::Home, width, height, true, &settings);
                let capacity = f32::from(grid.columns) * height / VideoTile::feed_stride(grid.width, 1.);
                assert!(range.contains(&capacity), "{density:?} {width}: {capacity}");
                assert!(stage < width);
                let (_, manual) = columns.layout(GridKind::Home, stage, height, false, &settings);
                assert_eq!(manual.columns, grid.columns);
                let (full, expanded) = columns.layout(GridKind::Home, width, height, false, &settings);
                assert_eq!(full, width);
                assert!(expanded.columns >= grid.columns);
            }
        }
    }

    #[test]
    fn home_reflows_in_tall_windows_and_respects_manual_width_and_zoom() {
        let mut columns = BrowseColumns::default();
        let settings = Settings::default();
        let (wide, landscape) = columns.layout(GridKind::Home, 3720., 2080., true, &settings);
        let (short, ultrawide) = columns.layout(GridKind::Home, 3720., 1000., true, &settings);
        let (narrow, portrait) = columns.layout(GridKind::Home, 1000., 1800., true, &settings);
        assert!(short < wide && ultrawide.width < landscape.width);
        assert_eq!(narrow, 1000.);
        assert!(portrait.columns < landscape.columns);
        assert_eq!(columns.layout(GridKind::Home, 350., 1000., true, &settings).1.columns, 1);
        let (manual, grid) = columns.layout(GridKind::Home, 3720., 1000., false, &settings);
        assert_eq!(manual, 3720.);
        assert!(grid.columns > ultrawide.columns);
        let scaled = Settings { scale: 200, ..settings };
        let (zoomed, grid) = columns.layout(GridKind::Home, 7440., 2000., true, &scaled);
        assert!((zoomed - 2. * short).abs() < 5.);
        assert_eq!(grid.columns, ultrawide.columns);
    }

    #[test]
    fn custom_minimum_does_not_disable_adaptive_sizing() {
        let mut settings = Settings::default();
        let mut columns = BrowseColumns::default();
        let (_, baseline) = columns.layout(GridKind::Home, 3720., 2080., true, &settings);
        settings.home_card_width += 1;
        let (_, custom) = columns.layout(GridKind::Home, 3720., 2080., true, &settings);
        assert_eq!(custom.columns, baseline.columns);
        assert!((custom.width - baseline.width).abs() < 10.);
    }

    #[test]
    fn browse_columns_have_separate_grow_and_shrink_breakpoints() {
        let settings = Settings::default();
        let mut columns = BrowseColumns::default();
        for (width, expected) in [
            (975., 3),
            (976., 4),
            (975., 4),
            (949., 4),
            (948., 3),
            (975., 3),
            (976., 4),
            (720., 3),
            (700., 2),
            (1224., 5),
        ] {
            assert_eq!(
                columns.layout(GridKind::Home, width, 600., false, &settings).1.columns,
                expected,
                "width {width}"
            );
        }
        let grid = columns.layout(GridKind::Home, 950., 600., false, &settings).1;
        assert_eq!((grid.columns, grid.width), (4, 225.5));
        assert_eq!(CardGrid::browse(950., &settings).columns, 3);
    }

    #[test]
    fn density_reflows_browsing_and_search_together() {
        let mut settings = Settings::default();
        let mut columns = BrowseColumns::default();
        for (density, browse, search) in [
            (CardDensity::Compact, 6, 5),
            (CardDensity::Standard, 5, 4),
            (CardDensity::Spacious, 4, 3),
        ] {
            settings.set_card_density(density);
            assert_eq!(
                columns.layout(GridKind::Home, 1280., 600., false, &settings).1.columns,
                browse
            );
            assert_eq!(CardGrid::list(1280., &settings).columns, search);
            assert_eq!(CardGrid::list(240., &settings).columns, 1);
        }
    }

    #[test]
    fn browse_columns_reset_when_fit_settings_change() {
        let mut settings = Settings::default();
        let mut columns = BrowseColumns::default();
        assert_eq!(columns.layout(GridKind::Home, 976., 600., false, &settings).1.columns, 4);
        settings.home_card_width += 1;
        assert_eq!(columns.layout(GridKind::Home, 976., 600., false, &settings).1.columns, 3);
        settings.home_card_width -= 1;
        assert_eq!(columns.layout(GridKind::Home, 976., 600., false, &settings).1.columns, 4);
        settings.scale = 150;
        assert_eq!(columns.layout(GridKind::Home, 1450., 600., false, &settings).1.columns, 3);
        assert_eq!(columns.layout(GridKind::Home, 1464., 600., false, &settings).1.columns, 4);
        assert_eq!(columns.layout(GridKind::Home, 1423., 600., false, &settings).1.columns, 4);
        assert_eq!(columns.layout(GridKind::Home, 1422., 600., false, &settings).1.columns, 3);
        assert_eq!(columns.layout(GridKind::Home, 1464., 600., false, &settings).1.columns, 4);
        assert_eq!(columns.layout(GridKind::Home, 320., 600., false, &settings).1.columns, 1);
        assert_eq!(columns.layout(GridKind::Home, 1464., 600., false, &settings).1.columns, 4);
    }

    #[test]
    fn title_layout_reuses_widths_on_resize_and_matches_shape_text() {
        use gpui::{
            DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem,
            PlatformTextSystem, RenderGlyphParams, Result as GpuiResult, Size as GpuiSize,
            TextRenderingMode,
        };
        use gpui_kit::{Context, FontWeight, TestAppContext, TestDispatcher};
        use std::{
            borrow::Cow,
            sync::{
                Arc,
                atomic::{AtomicUsize, Ordering},
            },
        };

        struct CountingTextSystem {
            inner: NoopTextSystem,
            layout_calls: Arc<AtomicUsize>,
        }

        impl PlatformTextSystem for CountingTextSystem {
            fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> GpuiResult<()> {
                self.inner.add_fonts(fonts)
            }
            fn all_font_names(&self) -> Vec<String> {
                self.inner.all_font_names()
            }
            fn font_id(&self, descriptor: &Font) -> GpuiResult<FontId> {
                Ok(FontId(if descriptor.weight == FontWeight::BOLD {
                    2
                } else {
                    1
                }))
            }
            fn font_metrics(&self, font_id: FontId) -> FontMetrics {
                self.inner.font_metrics(font_id)
            }
            fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> GpuiResult<Bounds<f32>> {
                self.inner.typographic_bounds(font_id, glyph_id)
            }
            fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> GpuiResult<GpuiSize<f32>> {
                self.inner.advance(font_id, glyph_id)
            }
            fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
                self.inner.glyph_for_char(font_id, ch)
            }
            fn glyph_raster_bounds(
                &self,
                params: &RenderGlyphParams,
            ) -> GpuiResult<Bounds<DevicePixels>> {
                self.inner.glyph_raster_bounds(params)
            }
            fn rasterize_glyph(
                &self,
                params: &RenderGlyphParams,
                raster_bounds: Bounds<DevicePixels>,
            ) -> GpuiResult<(GpuiSize<DevicePixels>, Vec<u8>)> {
                self.inner.rasterize_glyph(params, raster_bounds)
            }
            fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
                self.layout_calls.fetch_add(1, Ordering::Relaxed);
                self.inner.layout_line(text, font_size, runs)
            }
            fn recommended_rendering_mode(
                &self,
                font_id: FontId,
                font_size: Pixels,
            ) -> TextRenderingMode {
                self.inner.recommended_rendering_mode(font_id, font_size)
            }
        }

        struct Probe;
        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }

        let layout_calls = Arc::new(AtomicUsize::new(0));
        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            Arc::new(CountingTextSystem {
                inner: NoopTextSystem::new(),
                layout_calls: layout_calls.clone(),
            }),
        );
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|_, _| Probe);
        let samples = [
            "",
            "短",
            "短片",
            "trailing ",
            "line1\nline2",
            "\n",
            "🎉",
            "紫罗兰永恒花园外传 永远与自动手记人偶",
            "Rust + GPUI Layout Cache Equivalence Check 1234567890",
        ];

        cx.update(|window, _| {
            let style = window.text_style();
            let shape_wraps = |title: &str, width: f32, font_size: Pixels, st: &TextStyle| {
                window
                    .text_system()
                    .shape_text(
                        title.to_owned().into(),
                        font_size,
                        &[st.to_run(title.len())],
                        Some(px(width)),
                        Some(2),
                    )
                    .is_ok_and(|lines| {
                        lines.len() > 1
                            || lines.first().is_some_and(|line| !line.wrap_boundaries().is_empty())
                    })
            };

            let mut cache = None;
            let layout = TitleLayout::prepare(&mut cache, samples.len(), 120., px(14.), style.clone());
            let initial: Vec<_> = samples
                .iter()
                .enumerate()
                .map(|(i, title)| layout.wraps(i, title, window))
                .collect();
            for (title, got) in samples.iter().zip(initial) {
                assert_eq!(got, shape_wraps(title, 120., px(14.), &style), "init {title:?}");
            }

            layout_calls.store(0, Ordering::Relaxed);
            for width in [5., 10., 40., 121., 180., 300., 600.] {
                let layout =
                    TitleLayout::prepare(&mut cache, samples.len(), width, px(14.), style.clone());
                let cached_results: Vec<_> = samples
                    .iter()
                    .enumerate()
                    .map(|(i, title)| layout.wraps(i, title, window))
                    .collect();
                assert_eq!(layout_calls.load(Ordering::Relaxed), 0, "resize to {width} shaped text");
                for (title, got) in samples.iter().zip(cached_results) {
                    assert_eq!(
                        got,
                        shape_wraps(title, width, px(14.), &style),
                        "width {width} {title:?}"
                    );
                }
                layout_calls.store(0, Ordering::Relaxed);
            }

            let mut bold = style.clone();
            bold.font_weight = FontWeight::BOLD;
            let layout = TitleLayout::prepare(&mut cache, samples.len(), 120., px(14.), bold.clone());
            let _ = layout.wraps(2, samples[2], window);
            assert!(layout_calls.load(Ordering::Relaxed) > 0);

            for font_size in [px(14.5), px(20.5), px(28.)] {
                let layout =
                    TitleLayout::prepare(&mut cache, samples.len(), 160., font_size, style.clone());
                for (i, title) in samples.iter().enumerate() {
                    let got = layout.wraps(i, title, window);
                    assert_eq!(
                        got,
                        shape_wraps(title, 160., font_size, &style),
                        "size {font_size:?} {title:?}"
                    );
                }
            }

            TitleLayout::prepare(&mut cache, 2, 160., px(14.), style.clone());
            let layout = TitleLayout::prepare(&mut cache, 4, 160., px(14.), style.clone());
            assert!(layout.known_wraps(2).is_none());
            assert!(layout.known_wraps(3).is_none());
        });
    }
}

#[derive(Clone, Copy)]
pub struct BrowseCardLayout {
    pub cover: Pixels,
    pub gap: Pixels,
    pub metadata_gap: Pixels,
    pub title: Pixels,
    pub metadata: Pixels,
}

impl BrowseCardLayout {
    pub fn poster_scale(width: f32, scale: f32) -> f32 {
        scale * (width / (f32::from(POSTER_WIDTH) * scale)).sqrt().clamp(1., 1.5)
    }

    fn poster_stride(width: f32, scale: f32) -> f32 {
        let scale = Self::poster_scale(width, scale);
        f32::from(Self::poster_metrics(width, scale, px).height()) + ROW_GAP * scale
    }

    pub fn poster(width: f32, scale: f32, window: &Window) -> Self {
        Self::poster_metrics(width, scale, |value| window.pixel_snap(px(value)))
    }

    fn poster_metrics(width: f32, scale: f32, snap: impl Fn(f32) -> Pixels) -> Self {
        Self {
            cover: snap(width * 4. / 3.),
            gap: snap(6. * scale),
            metadata_gap: snap(4. * scale),
            title: snap(20. * scale) * 2.,
            metadata: snap(20. * scale),
        }
    }

    pub fn height(self) -> Pixels {
        self.cover + self.gap + self.title + self.metadata_gap + self.metadata
    }
}

#[derive(Clone, Copy)]
struct GridRow {
    offset: Pixels,
    height: Pixels,
}

#[derive(Clone)]
enum GridRows {
    Uniform { count: usize, height: Pixels, stride: Pixels },
    Variable(std::sync::Arc<[GridRow]>),
}

impl FromIterator<GridRow> for GridRows {
    fn from_iter<T: IntoIterator<Item = GridRow>>(rows: T) -> Self {
        Self::Variable(rows.into_iter().collect())
    }
}

impl GridRows {
    fn len(&self) -> usize {
        match self {
            Self::Uniform { count, .. } => *count,
            Self::Variable(rows) => rows.len(),
        }
    }

    fn row(&self, index: usize) -> GridRow {
        match self {
            Self::Uniform { height, stride, .. } => {
                GridRow { offset: *stride * index as f32, height: *height }
            }
            Self::Variable(rows) => rows[index],
        }
    }

    fn partition_point(&self, test: impl Fn(GridRow) -> bool) -> usize {
        let mut range = 0..self.len();
        while !range.is_empty() {
            let mid = range.start + range.len() / 2;
            if test(self.row(mid)) {
                range.start = mid + 1;
            } else {
                range.end = mid;
            }
        }
        range.start
    }
}

#[derive(Clone, Copy)]
pub struct VideoGrid {
    grid: CardGrid,
    layout: super::page::MediaLayout,
    palette: Palette,
    metrics: super::MediaRow,
}

impl VideoGrid {
    pub fn new(
        grid: CardGrid,
        layout: super::page::MediaLayout,
        palette: Palette,
        window: &Window,
    ) -> Self {
        let scale = super::scale(window);
        let metrics = super::MediaRow::new(grid.width / scale, scale);
        Self { grid, layout, palette, metrics }
    }

    pub fn row(self, id: impl Into<ElementId>) -> super::page::VideoRow {
        super::page::VideoRow::new(id, self.layout, self.metrics, self.palette)
    }
}

#[derive(Default)]
pub struct VideoRows(std::cell::RefCell<Option<Box<VideoRowLayout>>>);

struct VideoRowLayout {
    grid: CardGrid,
    titles: Option<TitleLayout>,
    rows: Option<GridRows>,
}

impl VideoRows {
    pub fn items<
        'a,
        V: 'static,
        F: Fn(&mut V, usize, &gpui_kit::Context<V>) -> Option<AnyElement> + 'static,
    >(
        &self,
        video: VideoGrid,
        count: usize,
        title: impl Fn(usize) -> std::borrow::Cow<'a, str>,
        window: &Window,
        cx: &gpui_kit::Context<V>,
        item: F,
    ) -> AnyElement {
        let VideoGrid { grid, layout, palette, metrics } = video;
        let scale = super::scale(window);
        let columns = usize::from(grid.columns);
        if layout == super::page::MediaLayout::List {
            return grid.items(count, metrics.height, cx, item).into_any_element();
        }
        let mut style = window.text_style();
        style.font_weight = palette.title_weight();
        if let (Some(fonts), Some(settings)) = (
            cx.try_global::<super::theme::InterfaceFonts>(),
            cx.try_global::<ui_core::services::CurrentSettings>(),
        ) {
            style.font_family = fonts.resolve(&settings.0).to_owned().into();
        }
        let padding = 2. + 8. * scale;
        let width = (grid.width - padding).max(1.);
        let size = window.rem_size() * 0.875;
        let mut cache = self.0.borrow_mut();
        let cached =
            cache.get_or_insert_with(|| Box::new(VideoRowLayout { grid, titles: None, rows: None }));
        if cached.grid == grid
            && let Some(titles) = &cached.titles
            && titles.size == size
            && titles.style.font() == style.font()
            && titles.widths.len() == count
            && let Some(rows) = &cached.rows
        {
            return grid.items_in_rows(count, rows.clone(), cx, item).into_any_element();
        }
        let measure = TitleLayout::prepare(&mut cached.titles, count, width, size, style);
        let base = width * 9. / 16. + padding + (8. + 4. + 18.) * scale;
        let mut offset = px(0.);
        let rows = (0..count)
            .step_by(columns)
            .map(|start| {
                let wraps = (start..(start + columns).min(count)).any(|i| {
                    measure
                        .known_wraps(i)
                        .unwrap_or_else(|| measure.wraps(i, &title(i), window))
                });
                let lines = if wraps { 2. } else { 1. };
                let height = px((base + lines * super::page::GRID_TITLE_LINE * scale).ceil());
                let row = GridRow { offset, height };
                offset += height + px(grid.gap);
                row
            })
            .collect::<GridRows>();
        cached.grid = grid;
        cached.rows = Some(rows.clone());
        grid.items_in_rows(count, rows, cx, item).into_any_element()
    }
}

pub struct VisibleRows<'a> {
    grid: CardGrid,
    count: usize,
    layout: &'a GridRows,
    bounds: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    rows: Range<usize>,
}

impl VisibleRows<'_> {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn card_range(&self) -> Range<usize> {
        let columns = usize::from(self.grid.columns);
        self.rows.start * columns..(self.rows.end * columns).min(self.count)
    }

    fn origin(&self, row: usize) -> Point<Pixels> {
        self.bounds.origin + point(px(0.), self.layout.row(row).offset)
    }

    pub fn cover_visible(&self, row: usize, height: Pixels) -> bool {
        Bounds::new(self.origin(row), size(self.bounds.size.width, height)).intersects(&self.viewport)
    }

    pub fn preload_covers<'a>(
        &self,
        height: Pixels,
        style: super::reveal::CoverStyle,
        url: impl Fn(usize) -> Option<&'a String>,
        window: &Window,
        cx: &mut App,
    ) {
        if self.rows.is_empty() {
            return;
        }
        let columns = usize::from(self.grid.columns);
        let motion = ImageCache::motion(window, cx);
        let top =
            self.viewport.top() - self.bounds.top() - self.viewport.size.height * motion.band(false);
        let bottom =
            self.viewport.bottom() - self.bounds.top() + self.viewport.size.height * motion.band(true);
        let first = self.layout.partition_point(|row| row.offset + height <= top);
        let end = self.layout.partition_point(|row| row.offset < bottom);
        for row in (first..self.rows.start).chain(self.rows.end..end) {
            let bounds = Bounds::new(self.origin(row), size(px(self.grid.width), height));
            if let Visibility::Nearby(distance) = Visibility::for_window(bounds, window, cx) {
                let start = row * columns;
                for source in (start..self.count.min(start + columns)).filter_map(&url) {
                    style.preload(source, distance, window, cx);
                }
            }
        }
    }

    pub fn cover_viewport(&self, height: Pixels, scroll: &ScrollHandle) -> super::reveal::CoverViewport {
        super::reveal::CoverViewport {
            positions: self.visible_cover_range(height),
            columns: usize::from(self.grid.columns),
            offset: scroll.offset().y,
        }
    }

    fn visible_cover_range(&self, height: Pixels) -> Range<usize> {
        let mut rows = self.rows.clone().filter(|&row| self.cover_visible(row, height));
        let Some(first) = rows.next() else {
            return 0..0;
        };
        let last = rows.next_back().unwrap_or(first);
        let columns = usize::from(self.grid.columns);
        first * columns..((last + 1) * columns).min(self.count)
    }

    pub fn render(&self, mut card: impl FnMut(usize) -> AnyElement) -> Vec<AnyElement> {
        self.render_with_height(|index, _| card(index))
    }

    pub fn render_with_height(
        &self,
        mut card: impl FnMut(usize, Pixels) -> AnyElement,
    ) -> Vec<AnyElement> {
        self.render_rows(|indices, height, row| row.children(indices.map(|index| card(index, height))))
    }

    pub fn render_rows(
        &self,
        mut cards: impl FnMut(Range<usize>, Pixels, Div) -> Div,
    ) -> Vec<AnyElement> {
        let columns = usize::from(self.grid.columns);
        self.rows
            .clone()
            .map(|row| {
                let first = row * columns;
                let height = self.layout.row(row).height;
                cards(
                    first..self.count.min(first + columns),
                    height,
                    self.grid.container().h(height),
                )
                .into_any_element()
            })
            .collect()
    }
}

pub struct VirtualGrid<F> {
    grid: CardGrid,
    count: usize,
    rows: GridRows,
    build: F,
    keyboard: Option<KeyboardRows>,
    overscan: usize,
}

impl<F> VirtualGrid<F> {
    pub fn with_adjacent_rows(mut self) -> Self {
        self.overscan = 1;
        self
    }

    pub fn keyboard<K: Clone + Eq>(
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
        let height = self.rows.len().checked_sub(1).map_or(px(0.), |index| {
            let row = self.rows.row(index);
            row.offset + row.height
        });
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
            let first = self.rows.partition_point(|row| row.offset + row.height <= top);
            let end = self.rows.partition_point(|row| row.offset < bottom);
            let first = first.saturating_sub(self.overscan);
            let end = (end + self.overscan).min(self.rows.len());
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
        let previous = if !visible.is_empty() && cx.has_global::<ImageCache>() {
            let first = self.keyboard.as_ref().map_or(0, |layout| layout.first);
            let motion = grid_motion(first, bounds, viewport, window);
            Some(ImageCache::set_motion(motion, window, cx))
        } else {
            None
        };
        let mut elements = (self.build)(&visible, window, cx);
        for (row, element) in visible.rows.clone().zip(&mut elements) {
            let available = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::Definite(self.rows.row(row).height),
            );
            element.prepaint_as_root(visible.origin(row), available, window, cx);
        }
        if let Some(previous) = previous {
            ImageCache::set_motion(previous, window, cx);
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

pub fn adjacent_category<T: Copy + Eq>(categories: &[T], active: T, next: bool) -> Option<T> {
    let index = categories.iter().position(|category| *category == active)?;
    let target = if next { index + 1 } else { index.checked_sub(1)? };
    categories.get(target).copied()
}

pub fn selection_outline(palette: Palette) -> Div {
    div()
        .absolute()
        .inset_0()
        .border_2()
        .border_color(rgb(palette.accent))
        .rounded(px(4.))
}
