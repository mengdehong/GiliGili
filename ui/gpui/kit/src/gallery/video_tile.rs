use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use gpui_kit::{
    AnyElement, Div, FontWeight, Pixels, SharedString, Stateful, TextOverflow, Window,
    assets::IconName,
    component::{
        Icon, Sizable, Size,
        button::{Button, ButtonVariants},
        tooltip::{ManagedTooltipExt, Tooltip},
    },
    div,
    prelude::*,
    px, rgb, rgba,
};

use super::CardMenu;
use crate::ui::{self, Palette};

use ui_core::{design, format::published_label};

#[derive(Clone)]
pub struct GridItem<T> {
    pub card: T,
    #[cfg(feature = "nsh")]
    pub tile: Option<std::sync::Arc<ui::nsh::GridCard>>,
}

impl<T> std::ops::Deref for GridItem<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.card
    }
}

impl<T> GridItem<T> {
    pub fn plain(card: T) -> Self {
        Self {
            card,
            #[cfg(feature = "nsh")]
            tile: None,
        }
    }

    pub fn rail(cards: Vec<T>, _labels: impl Fn(&T) -> (String, String)) -> Vec<Self> {
        #[cfg(feature = "nsh")]
        let mut tiles = ui::nsh::media_rail(cards.iter().map(_labels)).into_iter().flatten();
        cards
            .into_iter()
            .map(|card| Self {
                #[cfg(feature = "nsh")]
                tile: tiles.next().map(std::sync::Arc::new),
                card,
            })
            .collect()
    }

    pub fn prepare(cards: Vec<T>, _labels: impl Fn(&T) -> Option<(&str, &str)>) -> Vec<Self> {
        #[cfg(feature = "nsh")]
        let mut tiles = ui::nsh::video_grid(cards.iter().filter_map(&_labels))
            .into_iter()
            .flatten();
        cards
            .into_iter()
            .map(|card| Self {
                #[cfg(feature = "nsh")]
                tile: _labels(&card).and_then(|_| tiles.next()).map(std::sync::Arc::new),
                card,
            })
            .collect()
    }

    #[cfg(feature = "playback-test")]
    pub fn mounted(&self, _cx: &gpui_kit::App) -> bool {
        #[cfg(feature = "nsh")]
        return self.grid_card(_cx).is_some();
        #[cfg(not(feature = "nsh"))]
        false
    }

    #[cfg(feature = "nsh")]
    pub fn grid_card(&self, _cx: &gpui_kit::App) -> Option<&ui::nsh::GridCard> {
        #[cfg(feature = "playback-test")]
        if super::probe::reference(_cx) {
            return None;
        }
        self.tile.as_deref()
    }
}

#[derive(Clone, Copy)]
pub struct VideoTile {
    pub width: f32,
    pub scale: f32,
    pub cover_height: Pixels,
    title_margin: Pixels,
    pub title_size: Pixels,
    pub title_line: Pixels,
    pub title_weight: FontWeight,
    pub title_lines: usize,
    pub owner_size: Pixels,
    pub owner_weight: FontWeight,
    metadata_height: Pixels,
    metric_size: Pixels,
    metadata_gap: Pixels,
    menu_size: Pixels,
}

impl VideoTile {
    pub const TITLE_WEIGHT: FontWeight = FontWeight(design::CARD_WEIGHT as f32);

    pub fn new(width: f32, scale: f32, window: &Window) -> Self {
        Self::measure(width, scale, scale, |value| window.pixel_snap(px(value)))
    }

    pub fn feed(width: f32, scale: f32, window: &Window) -> Self {
        Self::feed_metrics(width, scale, |value| window.pixel_snap(px(value)))
    }

    #[cfg(feature = "nsh")]
    pub fn with_grid_style(mut self, tile: &ui::nsh::GridCard, scale: f32, window: &Window) -> Self {
        let (_, title_scale) = Self::feed_scales(self.width, scale);
        self.title_margin = window.pixel_snap(px(tile.title_gap * self.scale));
        self.title_size = px(tile.title.size * title_scale);
        self.title_line = window.pixel_snap(px(tile.title.line_height * title_scale));
        self.title_weight = FontWeight(f32::from(tile.title.weight));
        self.title_lines = tile.title.max_lines;
        self.metadata_height = window.pixel_snap(px(tile.metadata_height * self.scale));
        self.owner_size = px(tile.owner.size * self.scale);
        self.owner_weight = FontWeight(f32::from(tile.owner.weight));
        self
    }

    pub(crate) fn feed_scales(width: f32, scale: f32) -> (f32, f32) {
        design::feed_scales(width, scale)
    }

    fn feed_metrics(width: f32, scale: f32, snap: impl Fn(f32) -> Pixels) -> Self {
        let (metrics, title) = Self::feed_scales(width, scale);
        Self::measure(width, metrics, title, snap)
    }

    pub(crate) fn feed_stride(width: f32, scale: f32) -> f32 {
        let tile = Self::feed_metrics(width, scale, px);
        f32::from(tile.height_without_title() + tile.title_line * 1.5) + tile.row_gap()
    }

    pub fn row_gap(self) -> f32 {
        design::ROW_GAP * self.scale
    }

    fn measure(width: f32, scale: f32, title_scale: f32, snap: impl Fn(f32) -> Pixels) -> Self {
        let (metric_size, metadata_gap, menu_size) = match width / scale {
            ..180. => (10., 1., 20.),
            ..208. => (11., 2., 20.),
            _ => (12., 4., 28.),
        };
        Self {
            width,
            scale,
            cover_height: snap(width * 9. / 16.),
            title_margin: snap(design::TITLE_GAP * scale),
            title_size: px(design::CARD_TITLE * title_scale),
            title_line: snap(design::TITLE_LINE * title_scale),
            title_weight: Self::TITLE_WEIGHT,
            title_lines: 2,
            owner_size: px(12. * scale),
            owner_weight: FontWeight::MEDIUM,
            metadata_height: snap(design::METADATA_HEIGHT * scale),
            metric_size: px(metric_size * scale),
            metadata_gap: px(metadata_gap * scale),
            menu_size: snap(menu_size * scale),
        }
    }

    pub fn height_without_title(self) -> Pixels {
        self.cover_height + self.title_margin + self.metadata_height
    }

    pub fn cover(
        self,
        image: Option<&str>,
        preview: Option<AnyElement>,
        duration: Option<Duration>,
    ) -> Div {
        self.cover_content(
            ui::reveal::CoverTile {
                image: ui::feed_cover(image),
                visual: ui::reveal::CoverVisual::SHOWN,
            },
            preview,
            duration,
        )
    }

    pub fn cover_content(
        self,
        cover: ui::reveal::CoverTile,
        preview: Option<AnyElement>,
        duration: Option<Duration>,
    ) -> Div {
        let scale = self.scale;
        div()
            .relative()
            .w_full()
            .h(self.cover_height)
            .rounded(ui::COVER_RADIUS)
            .overflow_hidden()
            .child(cover.image)
            .children(preview.map(|frame| div().absolute().inset_0().child(frame)))
            .child(ui::CoverOutline(ui::COVER_RADIUS))
            .children(duration.map(|time| {
                div()
                    .absolute()
                    .opacity(cover.visual.opacity)
                    .bottom(px(6. * scale))
                    .right(px(6. * scale))
                    .max_w_full()
                    .truncate()
                    .px(px(4. * scale))
                    .rounded(px(4.))
                    .text_size(px(11. * scale))
                    .line_height(px(14. * scale))
                    .bg(rgba(ui::theme::COVER_TIME))
                    .text_color(rgb(ui::theme::player::INK))
                    .child(ui::page::duration_label(time))
            }))
    }

    pub fn card(
        self,
        card: Stateful<Div>,
        palette: Palette,
        background: Div,
        cover: Div,
        title: impl IntoElement,
        metadata: Div,
    ) -> Stateful<Div> {
        card.group(super::CardOverlay::GROUP)
            .relative()
            .w_full()
            .min_w_0()
            .child(background)
            .child(cover)
            .text_color(rgb(palette.panel_ink()))
            .child(self.title_block(self.title_line * self.title_lines as f32).child(title))
            .child(metadata)
    }

    pub fn play_button(
        self,
        cover: impl IntoElement,
        title: impl Into<SharedString>,
        height: Pixels,
        palette: Palette,
        opacity: f32,
    ) -> Button {
        let title = title.into();
        self.play_button_with_title(cover, &title, title.clone(), height, palette, opacity)
    }

    pub fn play_button_with_title(
        self,
        cover: impl IntoElement,
        title: &str,
        label: impl IntoElement,
        height: Pixels,
        palette: Palette,
        opacity: f32,
    ) -> Button {
        Button::new("play-card")
            .ghost()
            .p_0()
            .w_full()
            .h_auto()
            .cursor_pointer()
            .accessibility_label(format!("播放 {title}"))
            .child(
                div().group("play-card").w_full().min_w_0().child(cover).child(
                    self.title_container(height, palette)
                        .whitespace_normal()
                        .opacity(opacity)
                        .group_hover("play-card", move |title| {
                            title.text_color(rgb(palette.panel_accent()))
                        })
                        .child(label),
                ),
            )
    }

    pub fn title_container(self, height: Pixels, palette: Palette) -> Div {
        self.title_block(height).text_color(rgb(palette.panel_ink()))
    }

    fn title_block(self, height: Pixels) -> Div {
        div()
            .mt(self.title_margin)
            .w_full()
            .h(height)
            .overflow_hidden()
            .text_size(self.title_size)
            .font_weight(self.title_weight)
            .line_height(self.title_line)
            .line_clamp(self.title_lines)
            .text_overflow(TextOverflow::Truncate("...".into()))
    }

    pub fn video_metadata(
        self,
        palette: Palette,
        creator: impl IntoElement,
        views: Option<u64>,
        published: Option<DateTime<Utc>>,
        menu: Option<&CardMenu>,
    ) -> Div {
        self.video_metadata_at(palette, creator, views, published.map(|date| (date, Local::now())), menu)
    }

    pub fn video_metadata_at(
        self,
        palette: Palette,
        creator: impl IntoElement,
        views: Option<u64>,
        published: Option<(DateTime<Utc>, DateTime<Local>)>,
        menu: Option<&CardMenu>,
    ) -> Div {
        self.metadata(palette, creator)
            .children(views.map(|count| self.metric(IconName::Eye, count)))
            .when(views.is_some() && published.is_some(), |row| row.child("·"))
            .children(published.map(|(date, now)| {
                let date = date.with_timezone(&Local);
                div()
                    .id("video-published")
                    .flex_none()
                    .whitespace_nowrap()
                    .child(published_label(date, now))
                    .managed_tooltip(move |window, cx| {
                        Tooltip::new(date.format("%Y-%m-%d %H:%M").to_string()).build(window, cx)
                    })
            }))
            .children(menu.map(|menu| menu.trigger(self.more_button("video-more"))))
    }

    pub fn metadata(self, palette: Palette, creator: impl IntoElement) -> Div {
        div()
            .flex()
            .items_center()
            .min_w_0()
            .w_full()
            .h(self.metadata_height)
            .gap(self.metadata_gap)
            .text_size(self.metric_size)
            .line_height(px(18. * self.scale))
            .text_color(rgb(palette.panel_muted()))
            .when(palette.has_wallpaper(), |row| row.font_weight(FontWeight::MEDIUM))
            .child(
                div()
                    .flex_1()
                    .min_w(px(12. * self.scale))
                    .truncate()
                    .text_size(self.owner_size)
                    .font_weight(self.owner_weight)
                    .text_color(rgb(palette.panel_ink()))
                    .child(creator),
            )
    }

    pub fn metric(self, icon: IconName, count: u64) -> Div {
        div()
            .flex()
            .min_w_0()
            .items_center()
            .whitespace_nowrap()
            .gap(self.metadata_gap)
            .child(Icon::new(icon).size(self.metric_size).flex_none())
            .child(div().min_w_0().truncate().child(ui::abbreviated_count(count)))
    }

    pub fn more_button(self, id: &'static str) -> Button {
        Button::new(id)
            .ghost()
            .with_size(Size::Size(self.menu_size))
            .icon(IconName::Ellipsis)
            .accessibility_label("更多卡片操作")
            .tooltip("更多")
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone};

    use super::*;

    #[test]
    fn feed_titles_and_metadata_grow_more_slowly_than_covers() {
        let small = VideoTile::feed_metrics(280., 1., px);
        let large = VideoTile::feed_metrics(700., 1., px);
        let title = f32::from(large.title_size) / f32::from(small.title_size);
        let metadata = f32::from(large.metric_size) / f32::from(small.metric_size);
        assert!(1. < metadata && metadata < title && title < large.width / small.width);
        assert_eq!(large.cover_height, px(700. * 9. / 16.));
        assert!(large.title_line > small.title_line);
        assert!(large.row_gap() > small.row_gap());
        let scaled = VideoTile::feed_metrics(560., 2., px);
        assert_eq!(scaled.title_size, small.title_size * 2.);
        assert_eq!(scaled.metric_size, small.metric_size * 2.);
    }

    #[test]
    fn recent_publications_use_elapsed_time_even_across_new_year() {
        let now = Local.with_ymd_and_hms(2026, 1, 1, 1, 30, 0).unwrap();
        for (seconds, expected) in [
            (0, "刚刚"),
            (59, "刚刚"),
            (60, "1分钟前"),
            (3599, "59分钟前"),
            (3600, "1小时前"),
            (10800, "3小时前"),
            (86399, "23小时前"),
            (86400, "2025-12-31"),
        ] {
            assert_eq!(published_label(now - TimeDelta::seconds(seconds), now), expected);
        }
    }

    #[test]
    fn calendar_dates_omit_only_the_current_year() {
        let now = Local.with_ymd_and_hms(2026, 12, 19, 14, 30, 0).unwrap();
        assert_eq!(published_label(now - TimeDelta::hours(24), now), "12-18");
        let old = Local.with_ymd_and_hms(2022, 7, 25, 14, 30, 0).unwrap();
        assert_eq!(published_label(old, now), "2022-07-25");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn narrow_card_keeps_the_menu_in_bounds_and_shows_a_tooltip_only_on_the_date() {
        use std::{cell::Cell, rc::Rc, sync::Arc};
        use gpui_kit::{
            Context, TestAppContext, TestDispatcher,
            component::{ActiveTheme, Root},
        };

        struct Row(Rc<Cell<gpui::Point<Pixels>>>);

        impl Render for Row {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let date_center = self.0.clone();
                let menu = CardMenu::new(None, |menu, _, _| menu);
                let tile = VideoTile::new(160., 1., window);
                let date = Local.with_ymd_and_hms(2022, 7, 25, 14, 30, 0).unwrap();
                let row = tile.video_metadata(
                    Palette::LIGHT,
                    "这是一个需要截断的 UP 主名称",
                    Some(59_237_000),
                    Some(date.into()),
                    Some(&menu),
                );
                div()
                    .w(px(tile.width))
                    .child(row.on_children_prepainted(move |children, _, _| {
                        let [author, views, _, date, menu] = children.as_slice() else {
                            panic!()
                        };
                        assert!(author.size.width >= px(12.));
                        assert!(author.right() <= views.left());
                        assert!(date.right() <= menu.left());
                        assert!(menu.right() <= px(tile.width));
                        date_center.set(date.center());
                    }))
            }
        }

        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            Arc::new(gpui_platform_macos::AppleTextSystem::new()),
        );
        app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let date = Rc::new(Cell::default());
        let view = app.update(|cx| cx.new(|_| Row(date.clone())));
        let executor = app.executor();
        let (_, cx) = app.add_window_view(|window, cx| Root::new(view, window, cx));
        cx.run_until_parked();
        for (point, visible) in [(gpui::point(px(30.), date.get().y), false), (date.get(), true)] {
            cx.simulate_mouse_move(point, None, Default::default());
            executor.advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                let bg: gpui::Background = cx.theme().tokens.popover.into();
                let tooltip = window.painted_quads().iter().any(|quad| {
                    quad.background == bg
                        && quad.bounds.top().0 / window.scale_factor() > f32::from(date.get().y)
                });
                assert_eq!(tooltip, visible);
            });
        }
    }
}
