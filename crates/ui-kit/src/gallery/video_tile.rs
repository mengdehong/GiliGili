use std::time::Duration;

use chrono::{DateTime, Datelike, Local, Utc};
use gpui_kit::{
    AnyElement, Div, FontWeight, Pixels, SharedString, TextOverflow, TextStyle, Window,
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

fn published_label(date: DateTime<Local>, now: DateTime<Local>) -> String {
    let age = now.signed_duration_since(date);
    match age.num_seconds() {
        0..60 => "刚刚".into(),
        60..3600 => format!("{}分钟前", age.num_minutes()),
        3600..86400 => format!("{}小时前", age.num_hours()),
        _ if date.year() == now.year() => date.format("%m-%d").to_string(),
        _ => date.format("%Y-%m-%d").to_string(),
    }
}

#[derive(Clone, Copy)]
pub struct VideoTile {
    pub width: f32,
    pub scale: f32,
    pub cover_height: Pixels,
    title_margin: Pixels,
    title_size: Pixels,
    pub title_line: Pixels,
    metadata_height: Pixels,
    metric_size: Pixels,
    metadata_gap: Pixels,
    menu_size: Pixels,
}

impl VideoTile {
    pub const TITLE_WEIGHT: FontWeight = FontWeight::SEMIBOLD;

    pub fn new(width: f32, scale: f32, window: &Window) -> Self {
        let (metric_size, metadata_gap, menu_size) = match width / scale {
            ..180. => (10., 1., 20.),
            ..208. => (11., 2., 20.),
            _ => (12., 4., 28.),
        };
        Self {
            width,
            scale,
            cover_height: window.pixel_snap(px(width * 9. / 16.)),
            title_margin: window.pixel_snap(px(6. * scale)),
            title_size: px(15. * scale),
            title_line: window.pixel_snap(px(22. * scale)),
            metadata_height: window.pixel_snap(px(28. * scale)),
            metric_size: px(metric_size * scale),
            metadata_gap: px(metadata_gap * scale),
            menu_size: window.pixel_snap(px(menu_size * scale)),
        }
    }

    pub fn height_without_title(self) -> Pixels {
        self.cover_height + self.title_margin + self.metadata_height
    }

    pub fn title_wraps(self, title: &str, style: &TextStyle, window: &Window) -> bool {
        window
            .text_system()
            .shape_text(
                title.into(),
                self.title_size,
                &[style.to_run(title.len())],
                Some(px(self.width)),
                Some(2),
            )
            .is_ok_and(|lines| {
                lines.len() > 1
                    || lines
                        .first()
                        .is_some_and(|line| line.size(self.title_line).height > self.title_line)
            })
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

    pub fn title(self, title: impl Into<SharedString>, height: Pixels, palette: Palette) -> Div {
        self.title_container(height, palette).child(title.into())
    }

    pub fn title_container(self, height: Pixels, palette: Palette) -> Div {
        div()
            .mt(self.title_margin)
            .w_full()
            .h(height)
            .overflow_hidden()
            .text_size(self.title_size)
            .text_color(rgb(palette.panel_ink()))
            .font_weight(Self::TITLE_WEIGHT)
            .line_height(self.title_line)
            .line_clamp(2)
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
        self.metadata(palette, creator)
            .children(views.map(|count| self.metric(IconName::Eye, count)))
            .when(views.is_some() && published.is_some(), |row| row.child("·"))
            .children(published.map(|date| {
                let date = date.with_timezone(&Local);
                div()
                    .id("video-published")
                    .flex_none()
                    .whitespace_nowrap()
                    .child(published_label(date, Local::now()))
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
                    .text_size(px(12. * self.scale))
                    .font_weight(FontWeight::MEDIUM)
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
