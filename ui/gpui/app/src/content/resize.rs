use gpui_kit::{Context, Div, ScrollHandle, Window, div, prelude::*, px};
use crate::{
    MainView,
    navigation::chrome::INSET,
    preferences::{BrowseWidth, GridKind, Settings},
    ui::{
        Palette,
        theme::SCROLLBAR_TRACK_WIDTH,
        width::{
            WidthHost, WidthPane, WidthRails, WidthResize, WidthTarget, GRID_RAIL_OFFSET, HIT_WIDTH,
            MIN_READING_WIDTH,
        },
    },
};
use ui_dynamics::ReadingPage;
use super::CardGrid;

pub(crate) type BrowseResize = WidthResize<ResizeTarget>;
type BrowsePane = WidthPane<ResizeTarget>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResizeTarget {
    Grid(GridKind),
    Reading(ReadingPage),
}

impl WidthTarget for ResizeTarget {
    fn delayed(self) -> bool {
        matches!(self, Self::Grid(_))
    }
}

fn grid_pane(pane: f32, kind: GridKind, settings: &Settings) -> BrowsePane {
    let scale = settings.scale();
    let inset = (INSET * scale).max(SCROLLBAR_TRACK_WIDTH + HIT_WIDTH);
    let maximum = (pane - 2. * inset).max(1.);
    BrowsePane {
        target: ResizeTarget::Grid(kind),
        viewport: pane,
        minimum: CardGrid::minimum_width(kind, settings).min(maximum),
        maximum,
    }
}

fn grid_rails(pane: BrowsePane, width: f32, scroll: Option<&ScrollHandle>) -> WidthRails<'_> {
    WidthRails {
        width,
        offset: (pane.gutter(width) - GRID_RAIL_OFFSET).max(SCROLLBAR_TRACK_WIDTH),
        scroll,
    }
}

fn reading_pane(page: ReadingPage, pane: f32, scale: f32) -> BrowsePane {
    let maximum = (pane - 2. * INSET * scale).max(1.);
    BrowsePane {
        target: ResizeTarget::Reading(page),
        viewport: pane,
        minimum: (MIN_READING_WIDTH * scale).min(maximum),
        maximum,
    }
}

fn saved_width(pane: BrowsePane, settings: &Settings) -> f32 {
    let width = match pane.target {
        ResizeTarget::Grid(kind) if settings.feed_max_width.adaptive(kind) => pane.maximum,
        ResizeTarget::Grid(kind) => return pane.fit(settings.feed_max_width.manual(kind)),
        ResizeTarget::Reading(page) => page.preference(settings).map_or_else(
            || page.default_width(pane.viewport, settings.scale()),
            |width| pane.viewport * width.fraction(),
        ),
    };
    width.clamp(pane.minimum, pane.maximum)
}

#[derive(Clone, Copy)]
pub(crate) struct GridPane<'a> {
    scroll: &'a ScrollHandle,
    geometry: BrowsePane,
    width: f32,
    interactive: bool,
    adaptive: bool,
}

impl GridPane<'_> {
    pub(crate) fn width(self) -> f32 {
        self.width
    }

    pub(super) fn browse_grid(
        &mut self,
        columns: &mut ui_kit::ui::grid::BrowseColumns,
        height: f32,
        settings: &Settings,
    ) -> CardGrid {
        let ResizeTarget::Grid(kind) = self.geometry.target else {
            unreachable!()
        };
        let (width, grid) = columns.layout(kind, self.width, height, self.adaptive, settings);
        self.width = width;
        grid
    }

    pub(super) fn column(self) -> Div {
        div().w_full().max_w(px(self.width)).mx_auto()
    }
}

impl MainView {
    pub(crate) fn cancel_browse_resize(&mut self) -> bool {
        self.browse_resize.cancel()
    }

    pub(crate) fn grid_pane<'a>(
        &mut self,
        viewport: f32,
        kind: GridKind,
        scroll: &'a ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> GridPane<'a> {
        let geometry = grid_pane(viewport, kind, &self.settings);
        let interactive = self.prepare_resize(geometry, window, cx);
        let preview = self.browse_resize.preview(geometry);
        GridPane {
            scroll,
            geometry,
            width: preview.map_or_else(|| saved_width(geometry, &self.settings), |(width, _)| width),
            interactive,
            adaptive: self.settings.feed_max_width.adaptive(kind) && preview.is_none(),
        }
    }

    pub(crate) fn grid_surface(
        &mut self,
        pane: GridPane<'_>,
        grid: CardGrid,
        body: impl IntoElement,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.grid_surface_inset(pane, grid, 0., body, palette, window, cx)
    }

    pub(crate) fn grid_surface_inset(
        &mut self,
        pane: GridPane<'_>,
        grid: CardGrid,
        inset_left: f32,
        body: impl IntoElement,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut surface = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(body);
        if pane.interactive {
            let overlay = self.grid_resize_overlay(pane, grid, palette, window, cx);
            let overlay = if inset_left > 0. {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(inset_left))
                    .right_0()
                    .child(overlay)
            } else {
                overlay
            };
            surface = surface.child(overlay);
        }
        surface
    }

    fn grid_resize_overlay(
        &mut self,
        GridPane { geometry: pane, width, scroll, adaptive, .. }: GridPane<'_>,
        grid: CardGrid,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let preview = self.browse_resize.preview(pane);
        let dragging = preview.is_some();

        let auto = !adaptive
            && matches!(pane.target, ResizeTarget::Grid(kind) if self.settings.feed_max_width.manual(kind).is_auto());
        let hud = self.browse_resize.hud(
            dragging,
            preview.map_or(auto, |(_, fill)| fill),
            || format!("{} 列 · {:.0} px", grid.columns, width),
            window,
            cx,
        );
        self.width_overlay(pane, grid_rails(pane, width, Some(scroll)), palette, window, cx)
            .children(hud)
    }

    pub(crate) fn reading_width_and_rails(
        &mut self,
        page: ReadingPage,
        available: f32,
        scroll: Option<&ScrollHandle>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> (f32, Div) {
        let pane = reading_pane(page, available, self.settings.scale());
        let available = self.prepare_resize(pane, window, cx);
        let preview = self.browse_resize.preview(pane);
        let width = preview.map_or_else(|| saved_width(pane, &self.settings), |(width, _)| width);

        let overlay = if available {
            let hud = if page == ReadingPage::DynamicsFeed {
                let grid = ReadingPage::grid(pane.viewport, width, self.settings.scale());
                self.browse_resize.hud(
                    preview.is_some(),
                    false,
                    || format!("{} 列 · {:.0} px", grid.columns, width),
                    window,
                    cx,
                )
            } else {
                None
            };
            self.width_overlay(
                pane,
                WidthRails {
                    width,
                    offset: pane.gutter(width) - HIT_WIDTH / 2.,
                    scroll,
                },
                palette,
                window,
                cx,
            )
            .children(hud)
        } else {
            div().absolute().inset_0()
        };
        (width, overlay)
    }
}

impl WidthHost for MainView {
    type Target = ResizeTarget;

    fn resize_state(&mut self) -> &mut BrowseResize {
        &mut self.browse_resize
    }

    fn resize_allowed(&self) -> bool {
        self.gallery.is_none()
    }

    fn resize_started(&mut self, target: ResizeTarget, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(target, ResizeTarget::Grid(_)) {
            self.stop_card_previews(Some(window), cx);
        }
    }

    fn commit_width(
        &mut self,
        pane: BrowsePane,
        value: Option<(f32, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pane.target {
            ResizeTarget::Grid(kind) => {
                let current = self.settings.feed_max_width;
                let next = current.resized(kind, value);
                if current != next {
                    self.edit_settings(window, cx, |settings| settings.feed_max_width = next);
                } else {
                    cx.notify();
                }
            }
            ResizeTarget::Reading(page) => {
                let next = value.map(|(width, fill)| {
                    if fill {
                        BrowseWidth::FILL
                    } else {
                        BrowseWidth::from_fraction(width / pane.viewport)
                    }
                });
                let next = page.resized(&self.settings, next);
                if page.preference(&self.settings) != next {
                    self.edit_settings(window, cx, |settings| page.save(settings, next));
                } else {
                    cx.notify();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::GridWidth;

    #[test]
    fn double_clicking_either_poster_rail_restores_the_manual_width() {
        use gpui_kit::{
            MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, TestDispatcher, component::Root,
            point,
        };

        struct Preview {
            settings: Settings,
            resize: BrowseResize,
        }

        impl WidthHost for Preview {
            type Target = ResizeTarget;

            fn resize_state(&mut self) -> &mut BrowseResize {
                &mut self.resize
            }

            fn commit_width(
                &mut self,
                pane: BrowsePane,
                value: Option<(f32, bool)>,
                _: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let ResizeTarget::Grid(kind) = pane.target else {
                    unreachable!()
                };
                self.settings.feed_max_width = self.settings.feed_max_width.resized(kind, value);
                cx.notify();
            }
        }

        impl Render for Preview {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let pane = grid_pane(720., GridKind::Posters, &self.settings);
                let width = saved_width(pane, &self.settings);
                let rails = grid_rails(pane, width, None);
                div().relative().w(px(720.)).h(px(120.)).child(self.width_overlay(
                    pane,
                    rails,
                    Palette::LIGHT,
                    window,
                    cx,
                ))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let view = app.update(|cx| {
            cx.new(|_| Preview {
                settings: Settings {
                    feed_max_width: GridWidth::default().resized(GridKind::Posters, Some((460., false))),
                    ..Settings::default()
                },
                resize: BrowseResize::default(),
            })
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(view.clone(), window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        for (x, expected) in [(104., 672.), (702., 460.)] {
            let position = point(px(x), px(60.));
            cx.simulate_event(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 2,
                ..Default::default()
            });
            cx.simulate_event(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 2,
                ..Default::default()
            });
            cx.run_until_parked();
            cx.update(|_, cx| {
                let settings = &view.read(cx).settings;
                assert_eq!(
                    saved_width(grid_pane(720., GridKind::Posters, settings), settings),
                    expected
                );
                assert!(settings.feed_max_width.adaptive(GridKind::Home));
            });
        }
    }

    #[test]
    fn grid_width_clamps_to_the_viewport_without_losing_the_saved_width() {
        let mut settings = Settings {
            feed_max_width: GridWidth::default().resized(GridKind::Shared, Some((900., false))),
            ..Settings::default()
        };
        let wide = grid_pane(1400., GridKind::Shared, &settings);
        let narrow = grid_pane(700., GridKind::Shared, &settings);
        assert_eq!(saved_width(wide, &settings), 900.);
        assert_eq!(saved_width(narrow, &settings), 652.);

        settings.feed_max_width = settings.feed_max_width.resized(GridKind::Shared, None);
        assert_eq!(saved_width(wide, &settings), 1352.);
        assert_eq!(saved_width(narrow, &settings), 652.);

        settings.feed_max_width = settings.feed_max_width.resized(GridKind::Shared, None);
        assert_eq!(saved_width(wide, &settings), 900.);
    }

    #[test]
    fn home_tabs_share_column_breakpoints_in_both_resize_directions() {
        use crate::{PageContent, content::HomeFeed, navigation::HomeTab};
        use app_core::feed::Source;

        let pages = HomeTab::ALL.map(|_| PageContent::HomeFeed(HomeFeed::new(Source::Web).into()));
        let settings = Settings::default();
        let mut home = ui_kit::ui::grid::BrowseColumns::default();
        let mut layout = |page: &PageContent, width| {
            let kind = page.grid_kind().unwrap();
            page.with_grid_columns(&mut home, |columns| {
                columns.layout(kind, width, 600., false, &settings).1
            })
        };
        assert_eq!(layout(&pages[0], 976.).columns, 4);
        for page in &pages {
            let grid = layout(page, 975.);
            assert_eq!(grid.columns, 4);
            assert_eq!(grid.width, 231.75);
        }
        assert_eq!(layout(&pages[1], 948.).columns, 3);
        for page in pages.iter().rev() {
            assert_eq!(layout(page, 975.).columns, 3);
        }
    }

    #[test]
    fn live_rooms_follow_window_height_and_keep_the_chosen_width() {
        let page = crate::PageContent::Live(Default::default());
        let scroll = ScrollHandle::default();
        let layout = |viewport, height, settings: &Settings| {
            let kind = page.grid_kind().unwrap();
            let geometry = grid_pane(viewport, kind, settings);
            let mut pane = GridPane {
                scroll: &scroll,
                geometry,
                width: saved_width(geometry, settings),
                interactive: true,
                adaptive: settings.feed_max_width.adaptive(kind),
            };
            let grid = page.with_grid_columns(&mut Default::default(), |columns| {
                pane.browse_grid(columns, height, settings)
            });
            (pane.width(), grid)
        };
        let mut settings = Settings::default();
        let (short, small) = layout(2560., 900., &settings);
        let (tall, large) = layout(2560., 1360., &settings);
        assert!(tall > short && large.width > small.width);
        assert_eq!(large.columns, 4);
        assert_eq!(layout(1064., 754., &settings).1.columns, 3);
        for (density, expected) in ui_core::preferences::CardDensity::ALL.into_iter().zip([5, 4, 3]) {
            let mut custom = Settings::default();
            custom.set_card_density(density);
            let (_, grid) = layout(2560., 1360., &custom);
            custom.scale = 150;
            let (_, zoomed) = layout(3840., 2040., &custom);
            assert_eq!(grid.columns, zoomed.columns);
            assert!((zoomed.width - grid.width * 1.5).abs() < 2.);
            assert_eq!(grid.columns, expected);
        }
        assert_eq!(layout(360., 900., &settings).1.columns, 1);
        settings.feed_max_width = settings.feed_max_width.resized(GridKind::Live, Some((1760., false)));
        let (width, grid) = layout(2560., 1360., &settings);
        assert_eq!(width, 1760.);
        assert!(grid.columns <= 4);
    }

    #[test]
    fn home_can_return_to_adaptive_without_losing_the_shared_grid_width() {
        let mut settings = Settings::default();
        let home = grid_pane(3800., GridKind::Home, &settings);
        let search = grid_pane(3800., GridKind::Shared, &settings);
        assert_eq!(saved_width(home, &settings), home.maximum);
        assert_eq!(saved_width(search, &settings), 1100.);
        settings.feed_max_width = settings.feed_max_width.resized(GridKind::Home, Some((1300., false)));
        assert_eq!(saved_width(home, &settings), 1300.);
        settings.feed_max_width = settings.feed_max_width.resized(GridKind::Home, None);
        assert_eq!(saved_width(home, &settings), home.maximum);
        assert_eq!(saved_width(search, &settings), 1300.);
    }

    #[test]
    fn reading_width_scales_defaults_and_respects_available_space() {
        let mut settings = Settings::default();
        let page = ReadingPage::DynamicsFeed;
        let baseline = saved_width(reading_pane(page, 1200., settings.scale()), &settings);
        settings.scale = 130;
        let scale = settings.scale();
        let wide = reading_pane(page, 1200., scale);
        let narrow = reading_pane(page, 620., scale);

        assert_eq!(saved_width(wide, &settings), baseline * scale);
        assert_eq!(saved_width(narrow, &settings), 620. - 2. * INSET * scale);

        page.save(&mut settings, Some(BrowseWidth::from_fraction(0.75)));
        assert_eq!(saved_width(wide, &settings), 900.);
        page.save(&mut settings, Some(BrowseWidth::FILL));
        assert_eq!(saved_width(narrow, &settings), 620. - 2. * INSET * scale);
    }

    #[test]
    fn dynamics_defaults_to_at_most_two_columns_and_remembers_wider_manual_layouts() {
        let mut settings = Settings::default();
        let feed = ReadingPage::DynamicsFeed;
        for (viewport, scale, columns) in
            [(1060., 100, 1), (1440., 100, 2), (1440., 125, 1), (3720., 100, 2)]
        {
            settings.scale = scale;
            let pane = reading_pane(feed, viewport, settings.scale());
            let width = saved_width(pane, &settings);
            assert_eq!(ReadingPage::grid(viewport, width, settings.scale()).columns, columns);
        }
        let pane = reading_pane(feed, 3720., 1.);
        let auto = saved_width(pane, &settings);
        feed.save(&mut settings, Some(BrowseWidth::FILL));
        assert!(ReadingPage::grid(pane.viewport, saved_width(pane, &settings), 1.).columns > 2);
        let next = feed.resized(&settings, None);
        assert_ne!(next, feed.preference(&settings));
        feed.save(&mut settings, next);
        assert_eq!(saved_width(pane, &settings), auto);
        let mut restored: Settings =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        let next = feed.resized(&restored, None);
        assert_ne!(next, feed.preference(&restored));
        feed.save(&mut restored, next);
        assert_eq!(saved_width(pane, &restored), pane.maximum);
        assert_eq!(
            saved_width(reading_pane(ReadingPage::DynamicDetail, 3720., 1.), &restored),
            720.
        );
    }

    #[test]
    fn grid_types_compute_their_columns_from_the_same_width() {
        let settings = Settings::default();
        let width = saved_width(grid_pane(1400., GridKind::Shared, &settings), &settings);
        assert_eq!(CardGrid::browse(width, &settings).columns, 4);
        assert_eq!(CardGrid::list(width, &settings).columns, 4);
        assert_eq!(CardGrid::search_posters(width, &settings).columns, 6);
    }
}
