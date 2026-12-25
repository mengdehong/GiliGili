use super::{INK, TRACK, floating_btn_bg};
use crate::{
    controls::selection,
    focus::{focus_border_width, shows_focus},
    icons::{self, icon},
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::prelude::*;

pub fn level_indicator(
    title: impl IntoReactive<SharedString>,
    value: impl Fn() -> u16 + 'static,
) -> View {
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .pointer_events(PointerEvents::None)
        .child(
            view()
                .test_id("player-level")
                .w(px(224.))
                .max_w(relative(0.9))
                .rounded(px(tokens::radius::LG))
                .gap(px(tokens::space::SM + 2.))
                .p(px(tokens::space::LG))
                .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::TV_DRAWER_ALPHA))
                .border_1()
                .border_color(tokens::hairline)
                .child(
                    text(title)
                        .text_size(px(16.))
                        .text_color(rgb(INK))
                        .number_of_lines(1),
                )
                .child(
                    view()
                        .h(px(4.))
                        .w_full()
                        .rounded_full()
                        .bg(rgb(TRACK))
                        .child(
                            view()
                                .h_full()
                                .rounded_full()
                                .bg(tokens::ACCENT)
                                .w(move || relative(f32::from(value()) / 100.)),
                        ),
                ),
        )
}
pub fn sleep_badge(ctx: Memo<impl ControlContext>, caption: Signal<String>) -> View {
    view()
        .test_id("sleep-badge")
        .px(px(tokens::space::SM))
        .py(px(2.))
        .rounded_full()
        .items_center()
        .justify_center()
        .bg(floating_btn_bg())
        .border_1()
        .border_color(tokens::hairline_strong)
        .pointer_events(PointerEvents::None)
        .child(
            nsh_core::prelude::text(move || caption.get())
                .text_size(move || px(ctx.get().controls().typography.badge))
                .text_color(tokens::ACCENT)
                .number_of_lines(1),
        )
}
pub fn unlock_button(ctx: Memo<impl ControlContext>, unlock: impl Fn() + 'static) -> View {
    let focused = move || shows_focus(ctx.get(), true);
    view()
        .test_id("unlock-controls")
        .role(AccessibilityRole::Button)
        .label("解锁控件")
        .accessibility_state(move || selection(focused()))
        .flex_row()
        .items_center()
        .justify_center()
        .h(move || px(ctx.get().controls().scale.button))
        .px(px(tokens::space::LG))
        .gap(px(tokens::space::SM))
        .rounded_full()
        .bg(move || {
            if focused() {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                floating_btn_bg()
            }
        })
        .border(move || px(focus_border_width(ctx.get())))
        .border_color(move || {
            if focused() {
                tokens::FOCUS_RING.rgba()
            } else {
                rgb(0xffffff).opacity(0.14)
            }
        })
        .hover(|v| v.bg(rgb(0x292e34).opacity(0.86)))
        .on_press(move || {
            unlock();
        })
        .child(dynamic(move || {
            let size = ctx.get().controls().scale.icon;
            icon(icons::UNLOCK, size, || tokens::ACCENT.rgba())
        }))
        .child(
            text("解锁控件")
                .text_size(move || px(ctx.get().controls().typography.label))
                .text_color(rgb(INK))
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReportPhase {
    Waiting,
    Received,
    Unavailable,
}

pub fn statistics<const N: usize>(
    ctx: Memo<impl ControlContext>,
    phase: Signal<ReportPhase>,
    reader: ElementRef,
    offset: Stored<f32>,
    labels: [&'static str; N],
    rows: [Signal<Option<String>>; N],
) -> View {
    view()
        .flex_1()
        .p(px(tokens::space::MD))
        .child(when(
            move || phase.get() == ReportPhase::Waiting,
            move || {
                nsh_core::prelude::text("正在读取播放器信息…")
                    .text_size(move || px(ctx.get().controls().typography.body))
                    .text_color(tokens::MUTED)
            },
        ))
        .child(when(
            move || phase.get() == ReportPhase::Unavailable,
            move || {
                nsh_core::prelude::text("播放器未响应，可关闭后重试")
                    .text_size(move || px(ctx.get().controls().typography.body))
                    .text_color(tokens::MUTED)
                    .number_of_lines(2)
            },
        ))
        .child(when(
            move || phase.get() == ReportPhase::Received,
            move || {
                scroll()
                    .element_ref(&reader)
                    .flex_1()
                    .scrollbar(false)
                    .on_scroll(move |e: &ScrollEvent| {
                        offset.replace(e.offset.y.0);
                    })
                    .child(labels.into_iter().zip(rows).map(move |(key, row)| {
                        let visible = computed(move || row.with(Option::is_some));
                        when(visible, move || {
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(tokens::space::SM))
                                .px(px(tokens::space::XS))
                                .py(move || {
                                    px(if ctx.get().controls().layout == ControlLayout::Tv {
                                        10.
                                    } else {
                                        9.
                                    })
                                })
                                .border_b_1()
                                .border_color(tokens::hairline)
                                .child(
                                    nsh_core::prelude::text(key)
                                        .text_size(move || px(ctx.get().controls().typography.meta))
                                        .text_color(tokens::MUTED)
                                        .w(move || {
                                            px(
                                                if ctx.get().controls().layout == ControlLayout::Tv
                                                {
                                                    84.
                                                } else {
                                                    68.
                                                },
                                            )
                                        })
                                        .number_of_lines(1),
                                )
                                .child(
                                    nsh_core::prelude::text(move || row.get().unwrap_or_default())
                                        .text_size(move || {
                                            px(ctx.get().controls().typography.label)
                                        })
                                        .text_color(rgb(INK))
                                        .number_of_lines(3)
                                        .flex_1(),
                                )
                        })
                    }))
            },
        ))
}

pub fn transcript_line(
    tv: bool,
    stamp: impl Fn() -> String + Copy + 'static,
    value: impl Fn() -> String + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_select: impl Fn() + 'static,
) -> View {
    view()
        .w_full()
        .p(px(10.))
        .rounded(px(6.))
        .gap(px(4.))
        .role(AccessibilityRole::Button)
        .label(move || format!("{}，{}", stamp(), value()))
        .accessibility_state(move || selection(active()))
        .border_2()
        .border_color(move || {
            if focused() {
                tokens::ACCENT.rgba()
            } else {
                tokens::transparent()
            }
        })
        .bg(move || {
            if active() {
                tokens::SELECTION.rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|v| v.bg(tokens::RAISED))
        .active(|v| v.opacity(0.7))
        .on_press(on_select)
        .child(
            text(stamp)
                .text_size(px(if tv { 15. } else { 13. }))
                .text_color(tokens::ACCENT)
                .number_of_lines(1),
        )
        .child(
            text(value)
                .text_size(px(if tv { 18. } else { 15. }))
                .text_color(tokens::INK),
        )
}

pub fn chapter_heading(
    stamp: String,
    title: String,
    active: bool,
    hovered: Signal<bool>,
    scale: f32,
) -> View {
    let rule = || {
        view().flex_1().min_w(px(12.)).h(px(1.)).bg(move || {
            if active {
                tokens::ACCENT.rgba().opacity(0.48)
            } else {
                tokens::BORDER.rgba()
            }
        })
    };
    view()
        .w_full()
        .flex_row()
        .gap(px(7. * scale))
        .py(px(7. * scale))
        .items_center()
        .justify_center()
        .child(rule())
        .child(
            text(stamp)
                .flex_none()
                .text_size(px(11. * scale))
                .font_feature_settings("tnum")
                .text_color(if active {
                    tokens::ACCENT
                } else {
                    tokens::MUTED
                }),
        )
        .child(
            text(title)
                .min_w_0()
                .text_size(px(13. * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || {
                    if active || hovered.get() {
                        tokens::ACCENT.rgba()
                    } else {
                        tokens::INK.rgba()
                    }
                }),
        )
        .child(rule())
}

#[derive(PartialEq)]
pub struct Statistic {
    pub label: &'static str,
    pub value: String,
    pub drops: Option<(String, bool)>,
}

pub fn report(groups: &[Vec<Statistic>], empty: &'static str, scale: f32) -> View {
    let body = view().w_full().flex_col();
    if groups.iter().all(Vec::is_empty) {
        return body.p(px(7. * scale)).child(
            text(empty)
                .text_size(px(13. * scale))
                .text_color(tokens::MUTED),
        );
    }
    body.children(groups.iter().filter(|g| !g.is_empty()).map(|group| {
        view()
            .w_full()
            .px(px(7. * scale))
            .py(px(3.5 * scale))
            .border_t_1()
            .border_color(tokens::BORDER)
            .children(group.iter().map(|row| {
                let label = |s: String| {
                    text(s)
                        .min_w_0()
                        .number_of_lines(1)
                        .text_size(px(12. * scale))
                        .font_feature_settings("tnum")
                };
                view()
                    .flex_row()
                    .items_center()
                    .h(px(22. * scale))
                    .w_full()
                    .child(
                        label(row.label.into())
                            .w(px(84. * scale))
                            .flex_none()
                            .text_color(tokens::MUTED),
                    )
                    .child(label(row.value.clone()).text_color(tokens::INK))
                    .children(row.drops.as_ref().map(|(s, warning)| {
                        label(format!(" · {s}")).text_color(if *warning {
                            tokens::Tone::Warning
                        } else {
                            tokens::INK
                        })
                    }))
            }))
    }))
}

pub const DANMAKU_COLORS: [(u32, &str); 8] = [
    (0xffffff, "白色"),
    (0xfe5a61, "红色"),
    (0xffa136, "橙色"),
    (0xffda56, "黄色"),
    (0x6add83, "绿色"),
    (0x63dddb, "青色"),
    (0x5bb5ff, "蓝色"),
    (0xcc93ff, "紫色"),
];

#[derive(Clone, Copy, PartialEq)]
pub enum Swatch {
    Solid(u32),
    Gradient(Rgba, Rgba),
}

pub fn color_picker<E: IntoElement>(
    scale: f32,
    selected: Swatch,
    member: Option<Swatch>,
    target: impl Fn(usize) -> E,
) -> View {
    let swatch = |i, choice| {
        let fill = view().size_full().rounded_full();
        let fill = match choice {
            Swatch::Solid(color) => fill.bg(rgb(color)),
            Swatch::Gradient(a, b) => fill.bg_linear_to_r().gradient_from(a).gradient_to(b),
        };
        view()
            .size(px(23. * scale))
            .items_center()
            .justify_center()
            .flex_none()
            .child(target(i))
            .child(
                view()
                    .size(px(21. * scale))
                    .p(px(2.))
                    .rounded_full()
                    .border_1()
                    .border_color(if selected == choice {
                        tokens::INK.rgba()
                    } else {
                        tokens::transparent()
                    })
                    .child(fill),
            )
    };
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(7. * scale))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .flex_row()
                .justify_between()
                .children(
                    DANMAKU_COLORS
                        .iter()
                        .enumerate()
                        .map(|(i, (c, _))| swatch(i, Swatch::Solid(*c))),
                ),
        )
        .children(member.map(|choice| {
            view()
                .flex_row()
                .items_center()
                .gap(px(7. * scale))
                .child(view().w(px(1.)).h(px(14.)).bg(tokens::BORDER))
                .child(swatch(DANMAKU_COLORS.len(), choice))
        }))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SendState {
    Disabled,
    Busy,
    Ready,
}
impl SendState {
    pub fn new(available: bool, busy: bool, draft: &str) -> Self {
        if busy {
            Self::Busy
        } else if !available || draft.trim().is_empty() {
            Self::Disabled
        } else {
            Self::Ready
        }
    }
    pub fn label(self) -> &'static str {
        if self == Self::Busy {
            "发送中…"
        } else {
            "发送"
        }
    }
}

pub fn composer(
    scale: f32,
    prefix: Option<impl IntoElement>,
    editor: impl IntoElement,
    send: impl IntoElement,
    state: SendState,
) -> View {
    view()
        .flex_row()
        .w_full()
        .h(px(28. * scale))
        .items_center()
        .gap(px(3.5 * scale))
        .pr(px(3.5 * scale))
        .children(prefix.map(|prefix| view().size(px(28. * scale)).flex_none().child(prefix)))
        .child(view().flex_1().min_w_0().h_full().child(editor))
        .child(
            view()
                .w(px(if state == SendState::Busy { 66. } else { 44. } * scale))
                .h(px(22. * scale))
                .flex_none()
                .child(send),
        )
}

#[derive(Clone, PartialEq)]
pub enum SegmentFields {
    Full(String),
    Point,
    Interval,
}
impl SegmentFields {
    pub fn boundaries(&self) -> &'static [&'static str] {
        match self {
            Self::Full(_) => &[],
            Self::Point => &["开始时间"],
            Self::Interval => &["开始时间", "结束时间"],
        }
    }
    pub fn editor<E: IntoElement>(
        &self,
        scale: f32,
        index: usize,
        actions: impl IntoElement,
        boundary: impl Fn(usize) -> E,
    ) -> View {
        let label = |s: String| {
            text(s)
                .text_size(px(13. * scale))
                .text_color(tokens::INK)
                .number_of_lines(1)
                .flex_none()
        };
        let row = || {
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(7. * scale))
                .min_h(px(32. * scale))
        };
        let body = view().w_full().gap(px(7. * scale)).child(
            row()
                .child(label(format!("片段 {}", index + 1)))
                .child(view().flex_1().min_w_0().child(actions)),
        );
        match self {
            Self::Full(time) => body.child(label(time.clone())),
            _ => body.children(self.boundaries().iter().enumerate().map(|(i, key)| {
                row()
                    .child(label((*key).into()))
                    .child(view().flex_1().min_w_0().child(boundary(i)))
            })),
        }
    }
}

pub fn segment_summary(title: String, description: Option<String>, scale: f32) -> View {
    view()
        .w_full()
        .gap(px(3.5 * scale))
        .child(
            text(title)
                .text_color(tokens::INK)
                .text_size(px(13. * scale)),
        )
        .children(description.map(|s| text(s).text_color(tokens::MUTED).text_size(px(13. * scale))))
}

pub fn setting_row(scale: f32, label: String, value: String, control: impl IntoElement) -> View {
    view()
        .w_full()
        .h(px(32. * scale))
        .flex_row()
        .items_center()
        .gap(px(7. * scale))
        .child(
            text(label)
                .flex_none()
                .text_size(px(13. * scale))
                .text_color(tokens::INK),
        )
        .child(
            view()
                .flex_1()
                .min_w_0()
                .h_full()
                .justify_center()
                .child(control),
        )
        .when(!value.is_empty(), |v| {
            v.child(
                text(value)
                    .text_size(px(13. * scale))
                    .text_color(tokens::INK)
                    .font_feature_settings("tnum")
                    .number_of_lines(1)
                    .flex_none(),
            )
        })
}

#[derive(PartialEq)]
pub struct CastPicker {
    pub protocol: &'static str,
    pub status: Option<String>,
    pub session: Option<String>,
    pub message: Option<String>,
    pub devices: usize,
}
impl CastPicker {
    pub fn view<E: IntoElement>(&self, scale: f32, slot: impl Fn(usize) -> E) -> View {
        let row = || {
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(7. * scale))
                .min_h(px(32. * scale))
        };
        let message = |s: &String| {
            text(s.clone())
                .text_size(px(13. * scale))
                .text_color(tokens::MUTED)
                .number_of_lines(3)
        };
        let button = |i, width| {
            view()
                .w(px(width * scale))
                .h_full()
                .flex_none()
                .child(slot(i))
        };
        view()
            .w_full()
            .gap(px(7. * scale))
            .child(
                row()
                    .child(
                        text(self.protocol)
                            .text_color(tokens::INK)
                            .text_size(px(14. * scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(button(0, 84.))
                    .child(button(1, 58.)),
            )
            .children(self.status.as_ref().map(message))
            .when(self.devices > 0, |v| {
                v.child(
                    view()
                        .w_full()
                        .h(px((self.devices as f32 * 36. * scale).min(216.)))
                        .child(slot(2)),
                )
            })
            .children(self.session.as_ref().map(|name| {
                row()
                    .child(
                        text(format!("正在投屏到 {name}"))
                            .number_of_lines(1)
                            .text_size(px(13. * scale))
                            .text_color(tokens::INK)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(button(3, 84.))
            }))
            .children(self.message.as_ref().map(message))
    }
}

pub fn cast_devices<E: IntoElement>(
    devices: &[(String, bool)],
    busy: bool,
    scale: f32,
    target: impl Fn(usize) -> E,
) -> View {
    view()
        .w_full()
        .children(devices.iter().enumerate().map(|(i, (label, active))| {
            view()
                .w_full()
                .h(px(36. * scale))
                .justify_center()
                .px(px(8. * scale))
                .child(target(i))
                .child(
                    text(label.clone())
                        .number_of_lines(1)
                        .text_size(px(13. * scale))
                        .text_color(if *active {
                            tokens::ACCENT
                        } else if busy {
                            tokens::MUTED
                        } else {
                            tokens::INK
                        }),
                )
        }))
}

pub fn volume_panel(
    label: String,
    scale: f32,
    slider: impl IntoElement,
    mute: impl IntoElement,
) -> View {
    view()
        .w_full()
        .gap(px(7. * scale))
        .child(
            text(label)
                .text_size(px(13. * scale))
                .text_color(tokens::INK)
                .font_feature_settings("tnum"),
        )
        .child(
            view()
                .w_full()
                .px(px(10.5 * scale))
                .h(px(22. * scale))
                .justify_center()
                .child(slider),
        )
        .child(view().w_full().h(px(28. * scale)).child(mute))
}

#[derive(PartialEq)]
pub enum ListTools {
    Transcript {
        searching: bool,
        follow: bool,
        copied: bool,
        enabled: bool,
        can_follow: bool,
    },
    Danmaku {
        summary: String,
        page: u64,
        total: Option<u64>,
        refresh: bool,
        can_refresh: bool,
        busy: bool,
    },
}

impl ListTools {
    pub fn view<E: IntoElement>(&self, s: f32, slot: impl Fn(usize) -> E) -> View {
        let button = |i, src, active, enabled| {
            view()
                .size(px(28. * s))
                .flex_none()
                .items_center()
                .justify_center()
                .child(slot(i))
                .child(icon(src, 14. * s, move || {
                    let color = if active { tokens::ACCENT } else { tokens::INK };
                    color.rgba().opacity(if enabled { 1. } else { 0.45 })
                }))
        };
        let row = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .pl(px(7. * s));
        match *self {
            Self::Transcript {
                searching,
                follow,
                copied,
                enabled,
                can_follow,
            } => row
                .h(px(32. * s))
                .child(
                    view()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .mr(px(5. * s))
                        .child(slot(0)),
                )
                .child(button(
                    1,
                    if searching {
                        icons::CLOSE
                    } else {
                        icons::SEARCH
                    },
                    false,
                    enabled,
                ))
                .child(button(2, icons::LIST, follow, can_follow))
                .child(button(
                    3,
                    if copied { icons::DONE } else { icons::COPY },
                    copied,
                    enabled,
                )),
            Self::Danmaku {
                ref summary,
                page,
                total,
                refresh,
                can_refresh,
                busy,
            } => row
                .h(px(28. * s))
                .child(
                    text(summary.clone())
                        .text_size(px(11. * s))
                        .text_color(tokens::MUTED)
                        .flex_1()
                        .min_w_0()
                        .number_of_lines(1),
                )
                .when_some(total.filter(|&last| last > 1), |v, last| {
                    v.child(button(0, icons::BACK, false, page > 1 && !busy))
                        .child(
                            text(format!("{page} / {last}"))
                                .font_feature_settings("tnum")
                                .text_size(px(11. * s))
                                .text_color(tokens::MUTED)
                                .number_of_lines(1),
                        )
                        .child(button(1, icons::CHEVRON_RIGHT, false, page < last && !busy))
                })
                .when(refresh, |v| {
                    v.child(button(2, icons::REFRESH, false, can_refresh && !busy))
                }),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommentAction {
    Like,
    Copy,
    Recall,
    BlockExact,
    BlockSimilar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CommentMenu {
    pub liked: bool,
    pub own: bool,
    pub busy: bool,
}

impl CommentMenu {
    pub fn actions(self) -> impl Iterator<Item = CommentAction> {
        use CommentAction::*;
        [Like, Copy, Recall, BlockExact, BlockSimilar]
            .into_iter()
            .filter(move |&a| a != Recall || self.own)
    }
    pub fn enabled(self, action: CommentAction) -> bool {
        !self.busy || !matches!(action, CommentAction::Like | CommentAction::Recall)
    }
    pub fn caption(self, action: CommentAction) -> &'static str {
        match action {
            CommentAction::Like if self.liked => "取消点赞",
            CommentAction::Like => "点赞",
            CommentAction::Copy => "复制",
            CommentAction::Recall => "删除",
            CommentAction::BlockExact => "本P同文",
            CommentAction::BlockSimilar => "全局相似",
        }
    }
    fn button_width(self, action: CommentAction) -> f32 {
        30. + 12. * self.caption(action).chars().count() as f32
    }
    pub fn width(self) -> f32 {
        self.actions()
            .map(|a| self.button_width(a) + 2.)
            .sum::<f32>()
            + 5.
    }
    pub fn view<E: IntoElement>(self, scale: f32, slot: impl Fn(usize) -> E) -> View {
        view()
            .flex_row()
            .items_center()
            .h(px(24.))
            .gap(px(2. * scale))
            .children(self.actions().enumerate().map(|(i, action)| {
                let src = match action {
                    CommentAction::Like => icons::THUMB,
                    CommentAction::Copy => icons::COPY,
                    CommentAction::Recall => icons::ERASE,
                    _ => include_str!("../../../../assets/icons/iconoir/prohibition.svg"),
                };
                let color = rgb(0xf4f5f7).opacity(if !self.enabled(action) {
                    0.45
                } else if i >= 2 {
                    0.70
                } else {
                    1.
                });
                view()
                    .flex_row()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .w(px(self.button_width(action) * scale))
                    .gap(px(3.5 * scale))
                    .when(i == 2, |v| {
                        v.ml(px(7. * scale)).child(
                            view()
                                .absolute()
                                .left(px(-5. * scale))
                                .h(px(14.))
                                .w(px(1.))
                                .bg(rgb(0xffffff).opacity(0.12)),
                        )
                    })
                    .child(slot(i))
                    .child(icon(src, 13. * scale, move || color))
                    .child(
                        text(self.caption(action))
                            .text_size(px(12. * scale))
                            .text_color(color)
                            .number_of_lines(1),
                    )
            }))
    }
}

pub fn danmaku_presets<E: IntoElement>(
    s: f32,
    sizes: [(&'static str, bool); 2],
    modes: [(&'static str, bool); 3],
    slot: impl Fn(usize) -> E,
) -> View {
    let row = |label: &'static str, items: &[(&'static str, bool)], offset: usize| {
        view()
            .w_full()
            .flex_row()
            .gap(px(7. * s))
            .items_center()
            .child(
                text(label)
                    .w(px(74. * s))
                    .flex_none()
                    .text_size(px(13. * s))
                    .text_color(tokens::INK),
            )
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .p(px(2.))
                    .gap(px(2.))
                    .rounded(px(6. * s))
                    .border_1()
                    .border_color(tokens::BORDER)
                    .children(items.iter().enumerate().map(|(i, &(title, active))| {
                        view()
                            .flex_1()
                            .min_w_0()
                            .h(px(24. * s))
                            .items_center()
                            .justify_center()
                            .child(slot(offset + i))
                            .child(
                                text(title)
                                    .number_of_lines(1)
                                    .text_size(px(12. * s))
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if active { tokens::ACCENT } else { tokens::INK }),
                            )
                    })),
            )
    };
    view()
        .w_full()
        .gap(px(7. * s))
        .child(row("弹幕字号", &sizes, 0))
        .child(row("弹幕模式", &modes, sizes.len()))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepOption {
    Cancel,
    Current,
    ToggleWait,
    Custom,
    Minutes(u16),
}

pub fn sleep_choices(
    vod: bool,
    wait: bool,
    summary: Option<String>,
    minutes: &[u16],
) -> Vec<(SleepOption, String, String, bool)> {
    let mut rows = vec![];
    if let Some(summary) = summary {
        rows.push((SleepOption::Cancel, "取消定时".into(), summary, false));
    }
    if vod {
        rows.push((
            SleepOption::Current,
            "播完本集暂停".into(),
            "仅此一次".into(),
            false,
        ));
        rows.push((
            SleepOption::ToggleWait,
            "倒计时结束后".into(),
            if wait { "播完当集" } else { "立即暂停" }.into(),
            wait,
        ));
    }
    rows.push((
        SleepOption::Custom,
        "自定义时长".into(),
        "分钟或时:分:秒".into(),
        false,
    ));
    rows.extend(minutes.iter().map(|&m| {
        (
            SleepOption::Minutes(m),
            format!("{m} 分钟"),
            String::new(),
            false,
        )
    }));
    rows
}

pub fn buffering_message(
    buffering: Memo<bool>,
    audio: impl Fn() -> bool + 'static,
    tv: bool,
) -> View {
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .pointer_events(PointerEvents::None)
        .child(
            text(move || {
                if buffering.get() {
                    "正在缓冲…"
                } else if audio() {
                    "正在加载音频…"
                } else {
                    "正在加载视频…"
                }
            })
            .text_size(px(if tv {
                tokens::TypeScale::TEN_FOOT.label
            } else {
                14.
            }))
            .text_color(rgb(0xffffff))
            .number_of_lines(1),
        )
}
