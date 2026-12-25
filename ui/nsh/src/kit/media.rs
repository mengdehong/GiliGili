mod rail;
mod tile;

pub use rail::MediaRail;
pub use tile::{TileState, VideoTile};

use super::{
    controls::cover_scrim,
    focus::{focus_card_chrome, focus_chrome, focus_ring_only, reveal_focused, shows_focus},
    style::*,
};
use crate::{
    policy::{UiContext, UiFamily},
    tokens::{self, TypeScale},
};
use nsh_core::{element::ImageSrc, prelude::*};
use std::{rc::Rc, time::Duration};
use ui_model::design;

pub(crate) fn avatar(raw: Option<&str>, size: f32) -> impl IntoElement {
    let source = raw.and_then(|s| mobile_client::rich::thumbnail(s, 96));
    let show_icon = signal(true);
    view()
        .size(px(size))
        .flex_none()
        .overflow_hidden()
        .rounded(px(size * 0.5))
        .bg(RAISED)
        .items_center()
        .justify_center()
        .child(when(show_icon, move || {
            icon(PROFILE, size * 0.76, || MUTED.rgba())
        }))
        .child(source.map(|s| {
            image(ImageSrc::from(s))
                .on_load(move |_: &Size<DevicePixels>| show_icon.set(false))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ResizeMode::Cover)
        }))
}

pub use app_core::list::Progress as WatchProgress;

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Video {
    pub title: String,
    pub owner: String,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub views: Option<u64>,
    pub danmaku: Option<u64>,
    pub published: Option<String>,
    pub progress: Option<WatchProgress>,
    pub history: bool,
    pub badge: Option<String>,
    pub fallback: Option<(&'static str, String)>,
}

impl Video {
    pub fn fraction(&self) -> f32 {
        match self.progress {
            Some(WatchProgress::Completed) => 1.,
            Some(WatchProgress::Elapsed(position)) => self
                .duration
                .filter(|d| !d.is_zero())
                .map_or(0., |d| (position.as_secs_f32() / d.as_secs_f32()).min(1.)),
            None => 0.,
        }
    }
    fn watched(&self, rail: bool) -> Option<String> {
        match self.progress {
            Some(WatchProgress::Completed) => Some("已看完".into()),
            Some(WatchProgress::Elapsed(time)) if !time.is_zero() => Some(format!(
                "{} {}",
                if rail { "已看" } else { "看到" },
                clock(time.as_secs())
            )),
            _ => None,
        }
    }
    fn badge(&self, phone_grid: bool) -> Option<String> {
        let duration = self
            .duration
            .filter(|d| !d.is_zero())
            .map(|d| clock(d.as_secs()));
        if phone_grid {
            self.watched(false).or(duration)
        } else {
            duration
        }
        .or_else(|| {
            self.badge
                .as_ref()
                .filter(|s| !phone_grid || s.as_str() != "直播中")
                .cloned()
        })
    }
    pub fn metadata(&self) -> String {
        match (self.owner.is_empty(), self.views) {
            (false, Some(v)) => format!("{}  ·  {} 播放", self.owner, number(v)),
            (true, Some(v)) => format!("{} 播放", number(v)),
            (_, None) => self.owner.clone(),
        }
    }
    pub fn summary(&self) -> String {
        let mut result = self.title.clone();
        if !self.owner.is_empty() {
            result.push_str(&format!("，{}", self.owner));
        }
        if let Some(n) = self.views {
            result.push_str(&format!("，{} 次播放", number(n)));
        }
        if let Some(n) = self.danmaku {
            result.push_str(&format!("，{} 条弹幕", number(n)));
        }
        if let Some(label) = self.watched(false).or_else(|| self.badge(false)) {
            result.push_str(&format!("，{label}"));
        }
        result
    }
}

#[derive(Clone, Copy)]
pub struct VideoCover {
    ctx: Memo<UiContext>,
    data: Memo<Rc<Video>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Grid,
    Rail,
    Row,
    Compact,
    Playlist,
}

impl VideoCover {
    pub fn new(ctx: Memo<UiContext>, read: impl Fn() -> Video + 'static) -> Self {
        Self {
            ctx,
            data: computed(move || Rc::new(read())),
        }
    }

    pub fn playlist_entry(self, selected: impl Fn() -> bool + Copy + 'static) -> View {
        let ctx = self.ctx;
        let data = self.data;
        let tv = ctx.get_untracked().is_tv();
        let width = if tv { 76. } else { 60. };
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(
                self.render(Format::Playlist, || 0., || false)
                    .w(px(width))
                    .flex_none(),
            )
            .child(
                text(move || data.get().title.clone())
                    .flex_1()
                    .min_w_0()
                    .text_size(px(if tv { 16. } else { 13. }))
                    .number_of_lines(1)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        (if selected() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                        .rgba()
                    }),
            )
            .child(label(
                move || {
                    data.get()
                        .duration
                        .map_or_else(String::new, |d| clock(d.as_secs()))
                },
                if tv { 14. } else { 12. },
                tokens::META,
            ))
    }
    pub fn thumbnail(self) -> View {
        self.render(
            Format::Row,
            move || TypeScale::for_distance(self.ctx.get().distance).badge,
            || false,
        )
    }

    fn render(
        self,
        format: Format,
        size: impl Fn() -> f32 + Copy + 'static,
        portrait: impl Fn() -> bool + 'static,
    ) -> View {
        let Self { ctx, data } = self;
        let large = ctx.get_untracked().family() == UiFamily::LargeScreen;
        let grid = format == Format::Grid;
        let compact = format == Format::Compact;
        let url = computed(move || data.with(|v| v.cover.clone()));
        let failed = signal(None);
        let badge = computed(move || {
            data.with(|v| {
                if grid && large && v.history {
                    ui_model::format::history_duration(v.duration, v.progress)
                        .or_else(|| v.watched(false))
                } else if format == Format::Playlist || (grid && large && v.duration.is_none()) {
                    None
                } else {
                    v.badge(grid && !large)
                }
            })
        });
        let radius = if large {
            design::COVER_RADIUS
        } else if grid || format == Format::Rail {
            tokens::radius::MD
        } else {
            tokens::radius::SM
        };
        view()
            .aspect_ratio(move || {
                if portrait() {
                    0.75_f32
                } else if compact {
                    1.6
                } else {
                    16. / 9.
                }
            })
            .overflow_hidden()
            .rounded(px(radius))
            .bg(tokens::RAISED)
            .child(when(
                move || url.with(Option::is_some),
                move || {
                    image(move || ImageSrc::from(url.get().unwrap_or_default()))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ResizeMode::Cover)
                        .on_load(move |_: &Size<DevicePixels>| failed.set(None))
                        .on_error(move |_: &str| failed.set(url.get_untracked()))
                },
            ))
            .child(when(
                move || url.with(Option::is_none) || failed.get() == url.get(),
                move || {
                    view()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .when(grid, |v| v.bg(tokens::SELECTION))
                        .child(dynamic(move || {
                            let glyph =
                                data.with(|v| v.fallback.as_ref().map_or(PLAY, |pair| pair.0));
                            let size = if !grid {
                                22.
                            } else if ctx.get().is_tv() {
                                44.
                            } else {
                                32.
                            };
                            icon(glyph, size, move || {
                                (if grid { tokens::ACCENT } else { tokens::MUTED }).rgba()
                            })
                        }))
                        .child(when(
                            move || data.with(|v| v.fallback.is_some()),
                            move || {
                                text(move || {
                                    data.with(|v| {
                                        v.fallback
                                            .as_ref()
                                            .map(|pair| pair.1.clone())
                                            .unwrap_or_default()
                                    })
                                })
                                .mt(px(5.))
                                .number_of_lines(1)
                                .text_color(tokens::MUTED)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                            },
                        ))
                },
            ))
            .child(when(
                move || data.with(|v| v.fraction() > 0.),
                move || {
                    view()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .h(px(if grid && !large { 3. } else { 2. }))
                        .bg(tokens::ACCENT)
                        .w(move || relative(data.with(|v| v.fraction())))
                },
            ))
            .child(when(
                move || badge.with(Option::is_some),
                move || {
                    view()
                        .absolute()
                        .inset_0()
                        .pointer_events(PointerEvents::None)
                        .child(
                            (compact || grid && !large)
                                .then(|| cover_scrim(if compact { 30. } else { 34. })),
                        )
                        .child(
                            view()
                                .absolute()
                                .right(px(if grid { 6. } else { 4. }))
                                .bottom(px(if grid { 6. } else { 4. }))
                                .when(!compact, |v| {
                                    v.px(px(if grid && !large { 6. } else { 4. }))
                                        .py(px(if grid && large { 0. } else { 2. }))
                                        .rounded(px(if large {
                                            design::COVER_RADIUS
                                        } else {
                                            tokens::radius::SM
                                        }))
                                        .bg(rgb(tokens::player::COVER_BADGE)
                                            .opacity(tokens::player::COVER_BADGE_ALPHA))
                                })
                                .child(
                                    text(move || badge.get().unwrap_or_default())
                                        .when(grid && large, |v| {
                                            v.line_height(move || px(size() * 14. / 11.))
                                        })
                                        .text_size(move || px(size()))
                                        .text_color(rgb(tokens::player::INK))
                                        .number_of_lines(1),
                                ),
                        )
                },
            ))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TileMetrics {
    pub width: f32,
    pub portrait: bool,
    pub title: f32,
    pub metadata: f32,
    pub scale: f32,
    pub estimated: f32,
}

impl TileMetrics {
    pub const INSET: f32 = 5.;
    fn menu_width(self) -> f32 {
        if self.width / self.scale >= 208. {
            28. * self.scale
        } else {
            22. * self.scale
        }
    }
    pub fn fits_title(self, title: &str) -> bool {
        !title.contains('\n')
            && measure_text(&format!("600 {}px sans-serif", self.title), title).0
                <= self.width - 2. * Self::INSET - 2.
    }
    pub fn row_gap(self) -> f32 {
        design::ROW_GAP * self.scale - 2. * Self::INSET
    }

    pub fn new(ctx: UiContext, width: f32, portrait: bool) -> Self {
        let ratio = if portrait { 4. / 3. } else { 9. / 16. };
        let (title, metadata, estimated, scale) = if ctx.family() == UiFamily::LargeScreen {
            let distance = if ctx.is_tv() { 1.2 } else { 1. };
            let inner = (width - 2. * Self::INSET).max(1.);
            let (metric_scale, title_scale) = design::feed_scales(inner, distance);
            let title = design::CARD_TITLE * title_scale;
            let metadata = match inner / metric_scale {
                ..180. => 10.,
                ..208. => 11.,
                _ => 12.,
            } * metric_scale;
            let estimated = inner * ratio
                + design::TITLE_LINE * 2. * title_scale
                + (design::TITLE_GAP + design::METADATA_HEIGHT) * metric_scale
                + 2. * Self::INSET;
            (title, metadata, estimated, metric_scale)
        } else {
            let scale = TypeScale::for_distance(ctx.distance);
            (
                scale.card_title,
                scale.meta,
                (width - 10.).max(1.) * ratio + scale.card_title * 2.85 + scale.meta * 2. + 18.,
                1.,
            )
        };
        Self {
            width,
            portrait,
            title,
            metadata,
            estimated,
            scale,
        }
    }
}

#[derive(Clone, Copy)]
pub struct VideoRow {
    pub cover: VideoCover,
    pub width: Memo<f32>,
}
impl VideoRow {
    pub fn sidebar(
        self,
        index: impl Fn() -> usize + Copy + 'static,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
        options: impl Fn() + Copy + 'static,
    ) -> View {
        let ctx = self.cover.ctx;
        let data = self.cover.data;
        let scale = if ctx.get_untracked().is_tv() { 1.2 } else { 1. };
        let row = ui_nsh_widgets::RelatedStyle {
            scale,
            ink: tokens::INK,
            meta: tokens::META,
            gap: 12.,
            inset: 4.,
            menu: 30.,
            owner_size: 12.,
        }
        .row(
            self.cover
                .thumbnail()
                .w(move || px(self.width.get()))
                .flex_none(),
            move || data.get().title.clone(),
            move || data.get().owner.clone(),
        )
        .label(move || data.get().summary())
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .on_press(press)
        .on_long_press(options);
        view()
            .w_full()
            .child(focus_chrome(
                row,
                ctx,
                focused,
                || false,
                tokens::radius::SM,
            ))
            .child(when(
                move || !ctx.get().is_tv() || focused(),
                move || {
                    more_button("更多操作", options)
                        .bind_test_id(move || format!("detail-related-menu-{}", index()))
                        .right_0()
                        .bottom_0()
                        .size(px(34.))
                        .items_center()
                        .justify_center()
                        .child(icon(MORE_HORIZ, 16., || tokens::MUTED.rgba()))
                },
            ))
    }

    pub fn compact(
        self,
        index: impl Fn() -> usize + Copy + 'static,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
        options: impl Fn() + Copy + 'static,
    ) -> View {
        view()
            .w_full()
            .child(
                self.render(true, focused, || false, press)
                    .bind_test_id(move || format!("related-{}", index()))
                    .on_long_press(options),
            )
            .child(
                more_button("更多操作", options)
                    .bottom(px(2.))
                    .right(px(2.))
                    .size(px(38.))
                    .items_center()
                    .justify_center()
                    .bind_test_id(move || format!("related-more-{}", index()))
                    .child(icon(MORE_VERT, 17., || tokens::MUTED.rgba())),
            )
    }

    pub fn render(
        self,
        compact: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        active: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let VideoCover { ctx, data } = self.cover;
        let scale = move || TypeScale::for_distance(ctx.get().distance);
        let format = if compact {
            Format::Compact
        } else {
            Format::Row
        };
        let base = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(if compact { 10. } else { tokens::space::MD }))
            .px(px(if compact { 12. } else { 6. }))
            .py(px(6.))
            .role(AccessibilityRole::Button)
            .label(move || data.get().summary())
            .accessibility_state(move || selection(active() || shows_focus(ctx.get(), focused())))
            .hover(|s| s.bg(tokens::HOVER))
            .active(|s| s.opacity(0.80))
            .bg(move || {
                if active() {
                    tokens::SELECTION.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .on_press(press)
            .child(
                self.cover
                    .render(
                        format,
                        move || if compact { 11. } else { scale().badge },
                        || false,
                    )
                    .w(move || px(self.width.get()))
                    .flex_none(),
            )
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(if compact { 3. } else { 6. }))
                    .child(
                        text(move || data.get().title.clone())
                            .text_size(move || px(if compact { 14. } else { scale().card_title }))
                            .text_color(tokens::INK)
                            .number_of_lines(2)
                            .when(compact, |v| v.line_height(px(19.)))
                            .when(!compact, |v| v.font_weight(FontWeight::MEDIUM)),
                    )
                    .child(
                        text(move || {
                            let v = data.get();
                            if compact {
                                return v.owner.clone();
                            }
                            v.metadata()
                        })
                        .number_of_lines(1)
                        .text_color(tokens::MUTED)
                        .text_size(move || px(if compact { 12. } else { scale().meta }))
                        .when(compact, |v| v.mr(px(24.))),
                    )
                    .child(compact.then(|| {
                        label(
                            move || {
                                data.get()
                                    .views
                                    .map_or_else(String::new, |n| format!("{} 播放", number(n)))
                            },
                            12.,
                            tokens::MUTED,
                        )
                        .mr(px(24.))
                    })),
            );
        focus_ring_only(base, ctx, focused, tokens::radius::SM)
    }
}

fn more_button(name: &'static str, press: impl Fn() + 'static) -> View {
    view()
        .absolute()
        .role(AccessibilityRole::Button)
        .label(name)
        .tooltip(super::controls::icon_hint(name))
        .rounded(px(tokens::radius::MD))
        .hover(|s| s.bg(tokens::HOVER))
        .active(|s| s.bg(tokens::PRESSED))
        .on_press(press)
}
