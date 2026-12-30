mod rail;
mod tile;

pub use rail::MediaRail;

pub(crate) fn rail_window(offset: f32, width: f32, stride: f32) -> std::ops::Range<usize> {
    let stride = stride.max(1.);
    let x = offset.max(0.);
    let start = (x / stride).floor() as usize;
    let end = ((x + width.max(1.)) / stride).ceil() as usize;
    start.saturating_sub(1)..end.saturating_add(1)
}

pub(crate) use tile::CardPreview;
pub use tile::{TileState, VideoTile};

use super::{
    controls::{cover_scrim, with_card_menu},
    focus::{focus_card_chrome, focus_chrome, focus_ring_only, reveal_focused, shows_focus},
    reveal::RevealSlot,
    style::*,
};
use crate::{
    policy::{UiContext, UiFamily},
    tokens::{self, TypeScale},
};
use nsh_core::prelude::*;
use std::{rc::Rc, time::Duration};
use ui_model::design;
use ui_nsh_widgets::{PosterCard, VideoCard};

pub(crate) fn avatar(raw: Option<&str>, size: f32) -> impl IntoElement {
    let source = raw.and_then(|s| nsh_client::rich::thumbnail(s, 96));
    ui_nsh_widgets::UserCard::avatar(source, size)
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

fn fraction(progress: Option<WatchProgress>, duration: Option<Duration>) -> f32 {
    match progress {
        Some(WatchProgress::Completed) => 1.,
        Some(WatchProgress::Elapsed(position)) => duration
            .filter(|d| !d.is_zero())
            .map_or(0., |d| (position.as_secs_f32() / d.as_secs_f32()).min(1.)),
        None => 0.,
    }
}

pub(crate) fn finished(progress: Option<WatchProgress>, duration: Option<Duration>) -> bool {
    fraction(progress, duration) >= 0.9
}

impl Video {
    pub fn fraction(&self) -> f32 {
        fraction(self.progress, self.duration)
    }
    pub fn finished(&self) -> bool {
        finished(self.progress, self.duration)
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
        duration.or_else(|| {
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

#[derive(Clone, Copy)]
enum Format {
    Grid(Memo<TileMetrics>),
    Rail(f32, Option<Memo<bool>>),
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

    fn history_actions(self, index: Rc<dyn Fn() -> usize>, options: Rc<dyn Fn()>) -> View {
        let data = self.data;
        let size = move || px(TypeScale::for_distance(self.ctx.get().distance).meta);
        let complete =
            computed(move || data.with(|v| v.progress == Some(WatchProgress::Completed)));
        let ink = move || {
            if complete.get() {
                tokens::MUTED
            } else {
                tokens::ACCENT
            }
            .rgba()
        };
        view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(
                view()
                    .pointer_events(PointerEvents::None)
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded_full()
                    .bg(move || {
                        if complete.get() {
                            tokens::transparent()
                        } else {
                            tokens::SELECTION.rgba()
                        }
                    })
                    .child(dynamic(move || {
                        icon(if complete.get() { REPEAT } else { PLAY_SOLID }, 14., ink)
                    }))
                    .child(
                        text(move || {
                            data.with(|v| match v.progress {
                                Some(WatchProgress::Completed) => "重新播放".to_owned(),
                                Some(WatchProgress::Elapsed(time))
                                    if app_core::history::resumable_position(time).is_some() =>
                                {
                                    format!("继续 {}", clock(time.as_secs()))
                                }
                                _ => "开始观看".to_owned(),
                            })
                        })
                        .number_of_lines(1)
                        .tabular_nums()
                        .text_size(size)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink),
                    ),
            )
            .child(view().flex_1().min_w_0().child(when(
                move || complete.get(),
                move || {
                    text("已看完")
                        .number_of_lines(1)
                        .text_size(size)
                        .text_color(tokens::MUTED)
                },
            )))
            .child(
                more_button("记录选项", move || options())
                    .bind_test_id(move || format!("history-more-{}", index()))
                    .right_0()
                    .size(px(32.))
                    .hit_slop(EdgeInsets::all(px(6.)))
                    .items_center()
                    .justify_center()
                    .child(icon(MORE_HORIZ, 18., || tokens::MUTED.rgba())),
            )
            .pr(px(36.))
            .min_h(px(32.))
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
            .child(self.render(Format::Playlist).w(px(width)).flex_none())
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
        self.render(Format::Row)
    }

    pub(crate) fn thumbnail_revealed(self, reveal: Option<RevealSlot>) -> View {
        self.render_revealed(Format::Row, reveal)
    }

    fn render(self, format: Format) -> View {
        self.render_inner(format, None)
    }

    fn render_revealed(self, format: Format, reveal: Option<RevealSlot>) -> View {
        self.render_inner(format, reveal)
    }

    fn render_inner(self, format: Format, reveal: Option<RevealSlot>) -> View {
        let Self { ctx, data } = self;
        let large = ctx.get_untracked().family() == UiFamily::LargeScreen;
        let grid = matches!(format, Format::Grid(_));
        let history_grid = grid && !ctx.get_untracked().is_tv();
        let compact = matches!(format, Format::Compact);
        let size = move || match format {
            Format::Grid(geo) if large => 11. * geo.get().scale,
            Format::Grid(_) | Format::Row => TypeScale::for_distance(ctx.get().distance).badge,
            Format::Rail(size, _) => size,
            Format::Compact => 11.,
            Format::Playlist => 0.,
        };
        let badge = computed(move || {
            data.with(|v| {
                if history_grid && v.history {
                    None
                } else if !ctx.get().is_tv() && v.history && matches!(format, Format::Row) {
                    v.duration
                        .filter(|d| !d.is_zero())
                        .map(|d| clock(d.as_secs()))
                } else if grid && large && v.history {
                    ui_model::format::history_duration(v.duration, v.progress)
                        .or_else(|| v.watched(false))
                } else if matches!(format, Format::Playlist)
                    || (grid && large && v.duration.is_none())
                {
                    None
                } else {
                    v.badge(grid && !large)
                }
            })
        });
        let radius = TileMetrics::cover_radius(large);
        let placeholder = matches!(format, Format::Row) && ctx.get_untracked().is_tablet();
        let fallback = move || {
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .when(grid, |v| v.bg(tokens::SELECTION))
                .child(dynamic(move || {
                    let glyph = data.with(|v| v.fallback.as_ref().map_or(PLAY, |pair| pair.0));
                    let size = if !grid {
                        22.
                    } else if ctx.get().is_tv() {
                        44.
                    } else {
                        32.
                    };
                    icon_bold(glyph, size, move || {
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
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    },
                ))
        };
        let source = move || {
            if let Format::Rail(_, Some(visible)) = format
                && !visible.get()
            {
                return None;
            }
            data.with(|v| v.cover.clone())
        };
        let art = if let Some(slot) = reveal {
            VideoCard::cover_image_observed(
                source,
                placeholder,
                fallback,
                move || slot.on_load(),
                move || slot.on_error(),
            )
        } else {
            VideoCard::cover_image(source, placeholder, fallback)
        };
        let progress = VideoCard::progress(
            move || {
                data.with(|v| {
                    if matches!(format, Format::Row) && v.history && !ctx.get().is_tv() {
                        0.
                    } else {
                        v.fraction()
                    }
                })
            },
            2.,
        )
        .bg(move || {
            if !large && data.with(|video| video.finished()) {
                tokens::status::SUCCESS.rgba()
            } else {
                tokens::ACCENT.rgba()
            }
        });
        let history_overlay = history_grid.then(move || {
            dynamic(move || {
                let video = data.get();
                video.history.then(|| history_badges(&video))
            })
        });
        let badge_overlay = when(
            move || badge.with(Option::is_some),
            move || {
                if grid {
                    return VideoCard::duration(
                        move || badge.get().unwrap_or_default(),
                        move || size() / 11.,
                        rgb(tokens::player::COVER_BADGE).opacity(tokens::player::COVER_BADGE_ALPHA),
                        rgb(tokens::player::INK),
                    );
                }
                view()
                    .absolute()
                    .inset_0()
                    .pointer_events(PointerEvents::None)
                    .child(compact.then(|| cover_scrim(30.)))
                    .child(
                        view()
                            .absolute()
                            .right(px(4.))
                            .bottom(px(4.))
                            .when(!compact, |v| {
                                v.px(px(4.))
                                    .py(px(2.))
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
                                    .text_size(move || px(size()))
                                    .text_color(rgb(tokens::player::INK))
                                    .number_of_lines(1),
                            ),
                    )
            },
        );
        let content = if let Some(slot) = reveal {
            view()
                .absolute()
                .inset_0()
                .bind_motion(&slot.cover)
                .child(art)
                .child(progress)
                .child(history_overlay)
                .child(badge_overlay)
        } else {
            view()
                .absolute()
                .inset_0()
                .child(art)
                .child(progress)
                .child(history_overlay)
                .child(badge_overlay)
        };
        VideoCard::cover(content, radius)
            .bg(tokens::RAISED)
            .aspect_ratio(move || {
                let portrait = matches!(format, Format::Grid(geo) if geo.get().portrait);
                if compact && !portrait {
                    1.6
                } else {
                    TileMetrics::aspect_ratio(portrait)
                }
            })
    }
}

fn history_badges(video: &Video) -> View {
    let badge = |label: String| {
        view()
            .min_w_0()
            .px(px(4.))
            .rounded(px(tokens::radius::XS))
            .bg(rgb(tokens::player::COVER_BADGE).opacity(tokens::player::COVER_BADGE_ALPHA))
            .child(
                text(label)
                    .number_of_lines(1)
                    .line_height(px(15.))
                    .text_size(px(11.))
                    .text_color(rgb(tokens::player::INK)),
            )
    };
    let duration = ui_model::format::history_duration(video.duration, video.progress)
        .or_else(|| video.watched(true).filter(|_| !video.finished()));
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .child(
            video
                .finished()
                .then(|| badge("已看完".into()).absolute().left(px(5.)).top(px(5.))),
        )
        .child(
            view()
                .absolute()
                .left(px(5.))
                .right(px(5.))
                .bottom(px(5.))
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(
                    video
                        .badge
                        .clone()
                        .map(|label| badge(label).flex_shrink(1.)),
                )
                .child(view().flex_1())
                .child(duration.map(|label| badge(label).flex_none())),
        )
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TileMetrics {
    pub width: f32,
    pub portrait: bool,
    pub title: f32,
    pub title_line: f32,
    inner_width: f32,
    pub metadata: f32,
    metadata_height: f32,
    pub scale: f32,
    pub estimated: f32,
}

impl TileMetrics {
    pub const INSET: f32 = 5.;

    pub(crate) fn cover_size(self) -> (u16, bool) {
        let display = self.width * pixel_ratio();
        let width = if display <= 352. {
            352
        } else if display <= 480. {
            480
        } else {
            640
        };
        (width, self.portrait)
    }

    fn aspect_ratio(portrait: bool) -> f32 {
        if portrait { 0.75 } else { 16. / 9. }
    }

    fn cover_radius(large: bool) -> f32 {
        if large {
            design::COVER_RADIUS
        } else {
            tokens::radius::SM
        }
    }

    pub(crate) fn skeleton(self, large: bool, steady_cover: bool) -> View {
        let bar = |width: f32, height: f32| {
            view()
                .w(relative(width))
                .h(px(height))
                .rounded(px(tokens::radius::XS))
                .bg(tokens::hairline)
        };
        view()
            .flex_1()
            .min_w_0()
            .p(px(Self::inset(large)))
            .h(px(self.estimated))
            .child(
                VideoCard::cover(view(), Self::cover_radius(large))
                    .aspect_ratio(Self::aspect_ratio(self.portrait))
                    .w_full()
                    .flex_none()
                    .bg(move || {
                        if steady_cover {
                            tokens::RAISED.rgba()
                        } else {
                            tokens::hairline()
                        }
                    }),
            )
            .child(
                view()
                    .flex_1()
                    .justify_evenly()
                    .child(bar(0.9, self.title * 0.8))
                    .child(bar(0.65, self.title * 0.8))
                    .child(bar(0.42, self.metadata * 0.8)),
            )
    }

    fn menu_width(self) -> f32 {
        if self.width / self.scale >= 208. {
            28. * self.scale
        } else {
            22. * self.scale
        }
    }
    pub fn fits_title(self, title: &str) -> bool {
        !title.contains('\n')
            && measure_text(
                &format!(
                    "{} {}px sans-serif",
                    design::CARD_WEIGHT,
                    self.title * font_scale()
                ),
                title,
            )
            .0 <= self.inner_width - 2.
    }
    pub fn row_gap(self) -> f32 {
        design::ROW_GAP * self.scale - 2. * Self::INSET
    }

    fn inset(large: bool) -> f32 {
        if large {
            Self::INSET
        } else {
            tokens::focus::POINTER_BORDER
        }
    }

    pub fn new(ctx: UiContext, width: f32, portrait: bool) -> Self {
        let ratio = Self::aspect_ratio(portrait).recip();
        let large = ctx.family() == UiFamily::LargeScreen;
        let inset = Self::inset(large);
        let inner = (width - 2. * inset).max(1.);
        let wide_phone = ctx.is_phone() && width >= 300.;
        let (title, metadata, scale) = if large {
            let distance = if ctx.is_tv() { 1.2 } else { 1. };
            let (metric_scale, title_scale) = design::feed_scales(inner, distance);
            let title = design::CARD_TITLE * title_scale;
            let metadata = match inner / metric_scale {
                ..180. => 10.,
                ..208. => 11.,
                _ => 12.,
            } * metric_scale;
            (title, metadata, metric_scale)
        } else {
            let scale = TypeScale::for_distance(ctx.distance);
            let title = if wide_phone {
                scale.section
            } else {
                scale.card_title
            };
            let metadata = if width < 175. {
                scale.badge
            } else {
                scale.meta
            };
            (title, metadata, 1.)
        };
        let title_line = title * design::TITLE_LINE / design::CARD_TITLE;
        let title = if portrait || ctx.is_tv() || wide_phone {
            title
        } else {
            title - 0.5
        };
        let metadata_height = if large {
            design::METADATA_HEIGHT * scale
        } else {
            2. * metadata
        };
        let estimated = inner * ratio
            + 2. * title_line
            + metadata_height
            + 2. * inset
            + design::TITLE_GAP * scale;
        Self {
            width,
            portrait,
            title,
            title_line,
            inner_width: inner,
            metadata,
            metadata_height,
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

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct RowState {
    pub focused: bool,
    pub creator: bool,
    pub history_actions: bool,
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
        let policy = ctx.get_untracked();
        let scale = if policy.is_tv() { 1.2 } else { 1. };
        let show_menu = policy.card_shows_overflow_button();
        let row = ui_nsh_widgets::RelatedStyle {
            scale,
            ink: tokens::INK,
            meta: tokens::META,
            gap: 12.,
            inset: 4.,
            menu: if show_menu || policy.is_tv() { 30. } else { 0. },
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
        .map(move |row| with_card_menu(row, options));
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
                move || show_menu || (policy.is_tv() && focused()),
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
        let row = self
            .render(true, focused, || false, press)
            .bind_test_id(move || format!("related-{}", index()));
        view().w_full().child(with_card_menu(row, options)).child(
            self.cover
                .ctx
                .get_untracked()
                .card_shows_overflow_button()
                .then(|| {
                    more_button("更多操作", options)
                        .bottom(px(2.))
                        .right(px(2.))
                        .size(px(38.))
                        .items_center()
                        .justify_center()
                        .bind_test_id(move || format!("related-more-{}", index()))
                        .child(icon(MORE_VERT, 17., || tokens::MUTED.rgba()))
                }),
        )
    }

    pub fn render(
        self,
        compact: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        active: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        self.render_inner(compact, focused, active, press, None::<RowCreator>)
    }

    pub fn render_with_creator(
        self,
        index: impl Fn() -> usize + Copy + 'static,
        state: impl Fn() -> RowState + 'static,
        press: impl Fn() + 'static,
        options: impl Fn() + Copy + 'static,
        creator: impl Fn() + Copy + 'static,
    ) -> View {
        let state = computed(state);
        let row = self.render_inner(
            false,
            move || state.get().focused,
            || false,
            press,
            Some(RowCreator {
                index: Rc::new(index),
                state,
                options: Rc::new(options),
                open: Rc::new(creator),
            }),
        );
        with_card_menu(row, options)
    }

    fn render_inner(
        self,
        compact: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        active: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
        creator: Option<RowCreator>,
    ) -> View {
        let ctx = self.cover.ctx;
        let base = self
            .content(compact, creator)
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
            .on_press(press);
        focus_ring_only(base, ctx, focused, tokens::radius::SM)
    }

    fn content(self, compact: bool, creator: Option<RowCreator>) -> View {
        let VideoCover { ctx, data } = self.cover;
        let scale = move || TypeScale::for_distance(ctx.get().distance);
        let format = if compact {
            Format::Compact
        } else {
            Format::Row
        };
        let cover = self
            .cover
            .render(format)
            .w(move || px(self.width.get()))
            .flex_none();
        let stats = compact.then(|| {
            text(move || {
                data.get()
                    .views
                    .map_or_else(String::new, |n| format!("{} 播放", number(n)))
            })
        });
        let mut title = text(move || data.get().title.clone())
            .number_of_lines(2)
            .text_color(tokens::INK);
        let trailing = if compact && ctx.get_untracked().card_shows_overflow_button() {
            24.
        } else {
            0.
        };
        if compact {
            title = title.text_size(px(14.)).line_height(px(19.));
        } else {
            title = title
                .text_size(move || px(scale().card_title))
                .font_weight(FontWeight::MEDIUM);
        }
        let actions = creator.as_ref().map(|row| {
            let state = row.state;
            let index = row.index.clone();
            let options = row.options.clone();
            when(
                move || data.with(|v| v.history) && state.get().history_actions,
                move || self.cover.history_actions(index.clone(), options.clone()),
            )
        });
        let owner_line: AnyElement = if let Some(creator) = creator {
            let policy = ctx.get_untracked();
            let index = creator.index;
            let state = creator.state;
            let options = creator.options;
            let open = creator.open;
            let owner_text = move || {
                text(move || data.get().owner.clone())
                    .number_of_lines(1)
                    .text_color(tokens::MUTED)
                    .text_size(move || px(scale().meta))
            };
            view()
                .flex_shrink(1.)
                .flex_grow(move || {
                    if data.with(|v| v.history) {
                        0_f32
                    } else {
                        1_f32
                    }
                })
                .min_w_0()
                .flex_row()
                .items_center()
                .child(
                    when(
                        move || state.get().creator,
                        move || {
                            let index = index.clone();
                            let options = options.clone();
                            let open = open.clone();
                            let trigger_options = move || options();
                            let trigger_open = move || open();
                            view()
                                .flex_shrink(1.)
                                .min_w_0()
                                .rounded(px(tokens::radius::XS))
                                .when(!policy.is_tv(), |v| {
                                    v.hit_slop(EdgeInsets {
                                        top: px(6.),
                                        bottom: px(8.),
                                        left: px(4.),
                                        right: px(4.),
                                    })
                                })
                                .role(AccessibilityRole::Button)
                                .bind_test_id(move || format!("card-owner-{}", index()))
                                .label(move || format!("打开 {} 的主页", data.get().owner))
                                .tooltip(super::controls::icon_hint("打开 UP 主空间"))
                                .on_press(trigger_open)
                                .when(!policy.is_tv(), move |v| {
                                    v.on_long_press({
                                        let options = trigger_options.clone();
                                        move || options()
                                    })
                                    .on_context_menu(move |_: &ContextMenuEvent| trigger_options())
                                })
                                .hover(|v| v.bg(tokens::SELECTION))
                                .active(|v| v.opacity(0.65))
                                .child(owner_text())
                        },
                    )
                    .otherwise(move || {
                        text(move || data.get().metadata())
                            .flex_shrink(1.)
                            .min_w_0()
                            .number_of_lines(1)
                            .text_color(tokens::MUTED)
                            .text_size(move || px(scale().meta))
                    }),
                )
                .child(when(
                    move || state.get().creator && data.with(|v| v.views.is_some()),
                    move || {
                        text(move || {
                            data.get()
                                .views
                                .map_or_else(String::new, |v| format!("  ·  {} 播放", number(v)))
                        })
                        .flex_none()
                        .number_of_lines(1)
                        .text_color(tokens::MUTED)
                        .text_size(move || px(scale().meta))
                    },
                ))
                .into_element()
        } else {
            let mut owner = text(move || {
                let video = data.get();
                if compact {
                    video.owner.clone()
                } else {
                    video.metadata()
                }
            })
            .number_of_lines(1)
            .text_color(tokens::MUTED);
            if compact {
                owner = owner.text_size(px(12.)).mr(px(trailing));
            } else {
                owner = owner.text_size(move || px(scale().meta));
            }
            owner.flex_1().min_w_0().into_element()
        };
        ui_nsh_widgets::VideoRow::new(
            false,
            if compact { 10. } else { tokens::space::MD },
            if compact { 3. } else { 6. },
        )
        .render(
            cover,
            title,
            Some(
                view()
                    .gap(px(3.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .child(owner_line)
                            .child(when(
                                move || {
                                    !ctx.get().is_tv()
                                        && data.with(|v| v.history && v.badge.is_some())
                                },
                                move || {
                                    text(move || {
                                        data.with(|v| {
                                            let time = v.badge.as_deref().unwrap_or_default();
                                            if v.owner.is_empty() {
                                                time.to_owned()
                                            } else {
                                                format!("  ·  {time}")
                                            }
                                        })
                                    })
                                    .text_size(move || px(scale().meta))
                                    .text_color(tokens::MUTED)
                                    .number_of_lines(1)
                                    .max_w(relative(0.55))
                                },
                            )),
                    )
                    .children(actions),
            ),
            stats.map(|t| {
                t.number_of_lines(1)
                    .text_size(px(12.))
                    .text_color(tokens::MUTED)
                    .mr(px(trailing))
            }),
        )
        .px(px(if compact { 12. } else { 6. }))
        .py(px(6.))
        .label(move || data.get().summary())
    }
}

struct RowCreator {
    index: Rc<dyn Fn() -> usize>,
    state: Memo<RowState>,
    options: Rc<dyn Fn()>,
    open: Rc<dyn Fn()>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_keeps_duration_visible_when_the_progress_changes() {
        let mut video = Video {
            duration: Some(Duration::from_secs(100)),
            ..Default::default()
        };
        let duration = video.badge(true);
        assert!(duration.is_some());
        for (seconds, finished) in [(0, false), (89, false), (90, true), (100, true)] {
            video.progress = Some(WatchProgress::Elapsed(Duration::from_secs(seconds)));
            assert_eq!(video.finished(), finished);
            assert_eq!(video.badge(true), duration);
        }
        video.duration = None;
        assert!(!video.finished());
        video.progress = Some(WatchProgress::Completed);
        assert!(video.finished());
    }

    #[test]
    fn video_progress_handles_missing_duration_and_clips_overrun() {
        let mut item = Video {
            title: "山川".into(),
            owner: "小林".into(),
            duration: Some(Duration::from_secs(120)),
            progress: Some(WatchProgress::Elapsed(Duration::from_secs(30))),
            views: Some(333),
            published: Some("昨天".into()),
            ..Default::default()
        };
        assert_eq!(item.fraction(), 0.25);
        assert_eq!(item.metadata(), "小林  ·  333 播放");
        item.views = None;
        assert_eq!(item.metadata(), "小林");
        item.owner.clear();
        assert_eq!(item.metadata(), "");
        item.duration = None;
        assert_eq!(item.fraction(), 0.);
        item.duration = Some(Duration::ZERO);
        assert_eq!(item.fraction(), 0.);
        item.duration = Some(Duration::from_secs(1));
        assert_eq!(item.fraction(), 1.);
        item.progress = Some(WatchProgress::Completed);
        assert_eq!(item.fraction(), 1.);
        assert!(item.summary().contains("已看完"));
    }
}
