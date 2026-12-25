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
    px, rgb,
};

use super::CardMenu;
use crate::ui::{self, Palette, browse::nsh_host};

use ui_core::{design, format::published_label};

#[derive(PartialEq)]
struct Artwork {
    height: f32,
    scale: f32,
    opacity: f32,
    duration: Option<String>,
}

impl Artwork {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        use ui_nsh_widgets::VideoCard;
        let scale = self.scale;
        VideoCard::cover(nsh_host::slot(0).size_full(), design::COVER_RADIUS)
            .w_full()
            .h(px(self.height))
            .children(self.duration.as_ref().map(|label| {
                VideoCard::duration(
                    label.clone(),
                    move || scale,
                    nsh_core::color::rgba(design::COVER_TIME),
                    rgb(design::player::INK),
                )
                .opacity(self.opacity)
            }))
    }
}

#[derive(PartialEq)]
struct Face {
    cover: Artwork,
    gap: f32,
    title: f32,
    metadata: Option<f32>,
    label: String,
}

impl nsh_host::Widget for Face {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        let cover = self.cover.render().flex_none();
        let labels = view()
            .w_full()
            .mt(px(self.gap))
            .child(nsh_host::slot(1).w_full().h(px(self.title)))
            .children(self.metadata.map(|h| nsh_host::slot(2).w_full().h(px(h))));
        ui_nsh_widgets::VideoCard::content(self.label.clone(), cover, labels)
    }
}

pub struct GridItem<T> {
    pub card: T,
    duration: Option<Duration>,
    opacity: f32,
}

impl<T> GridItem<T> {
    pub fn plain(card: T) -> Self {
        Self { card, duration: None, opacity: 1. }
    }
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> GridItem<U> {
        GridItem {
            card: f(self.card),
            duration: self.duration,
            opacity: self.opacity,
        }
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
    ) -> GridItem<Div> {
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
    ) -> GridItem<Div> {
        let art = div()
            .relative()
            .w_full()
            .h(self.cover_height)
            .rounded(ui::COVER_RADIUS)
            .overflow_hidden()
            .child(cover.image)
            .children(preview.map(|frame| div().absolute().inset_0().child(frame)))
            .child(ui::CoverOutline(ui::COVER_RADIUS));
        GridItem { card: art, duration, opacity: cover.visual.opacity }
    }

    pub fn card(
        self,
        card: Stateful<Div>,
        palette: Palette,
        background: Div,
        cover: GridItem<Div>,
        (summary, title): (&str, impl IntoElement),
        metadata: Div,
    ) -> Stateful<Div> {
        card.group(super::CardOverlay::GROUP)
            .relative()
            .w_full()
            .min_w_0()
            .child(background)
            .text_color(rgb(palette.panel_ink()))
            .child(self.face(
                cover,
                summary,
                title,
                self.title_line * self.title_lines as f32,
                palette,
                1.,
                Some(metadata),
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn face(
        self,
        cover: GridItem<impl IntoElement>,
        title: &str,
        label: impl IntoElement,
        height: Pixels,
        palette: Palette,
        opacity: f32,
        metadata: Option<Div>,
    ) -> Div {
        let has_meta = metadata.is_some();
        let model = Face {
            cover: Artwork {
                height: self.cover_height.into(),
                scale: self.scale,
                opacity: cover.opacity,
                duration: cover.duration.map(ui::page::duration_label),
            },
            gap: self.title_margin.into(),
            title: height.into(),
            metadata: has_meta.then_some(self.metadata_height.into()),
            label: title.to_owned(),
        };
        let title = self
            .title_block(height)
            .text_color(rgb(palette.panel_ink()))
            .when(!has_meta, |t| {
                t.whitespace_normal()
                    .opacity(opacity)
                    .group_hover("play-card", move |title| title.text_color(rgb(palette.panel_accent())))
            })
            .child(label);
        let mut slots = vec![cover.card.into_any_element(), title.into_any_element()];
        slots.extend(metadata.map(IntoElement::into_any_element));
        div()
            .w_full()
            .min_w_0()
            .when(!has_meta, |face| face.group("play-card"))
            .child(nsh_host::Surface { id: "video-face".into(), model, palette, slots })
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
        self.play_button_with_title(
            GridItem::plain(cover),
            &title,
            title.clone(),
            height,
            palette,
            opacity,
        )
    }

    pub fn play_button_with_title(
        self,
        cover: GridItem<impl IntoElement>,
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
            .child(self.face(cover, title, label, height, palette, opacity, None))
    }

    pub fn title_container(self, height: Pixels, palette: Palette) -> Div {
        self.title_block(height)
            .mt(self.title_margin)
            .text_color(rgb(palette.panel_ink()))
    }

    fn title_block(self, height: Pixels) -> Div {
        div()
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
    fn native_art_stays_visible_behind_the_duration() {
        use gpui_kit::{TestAppContext, TestDispatcher, Context};
        struct Card;
        impl Render for Card {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let tile = VideoTile::new(320., 1., window);
                let cover = GridItem {
                    card: div().size_full().bg(rgb(0x12ab34)),
                    duration: Some(Duration::from_secs(30)),
                    opacity: 1.,
                };
                div().w(px(320.)).child(tile.play_button_with_title(
                    cover,
                    "视频",
                    "视频",
                    tile.title_line,
                    Palette::DARK,
                    1.,
                ))
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|_, _| Card);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let art: gpui::Background = rgb(0x12ab34).into();
            let mut quads = window.painted_quads().into_iter();
            let cover = quads.find(|q| q.background == art).unwrap();
            assert!(!quads.any(|q| q.bounds == cover.bounds
                && q.background.as_solid().is_some_and(|color| color.a == 1.)));
        });
    }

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
