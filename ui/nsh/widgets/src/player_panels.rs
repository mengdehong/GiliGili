use super::{INK, TRACK, floating_btn_bg, floating_icon_button};
use crate::{
    controls::selection,
    focus::shows_focus,
    icons,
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

pub fn touch_level_indicator(
    brightness: bool,
    title: impl IntoReactive<SharedString>,
    value: impl Fn() -> u16 + Copy + 'static,
    muted: impl Fn() -> bool + Copy + 'static,
) -> View {
    const ICON_SIZE: f32 = 21.;
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .pointer_events(PointerEvents::None)
        .child(
            view()
                .test_id("player-level")
                .label(title)
                .flex_row()
                .items_center()
                .opacity(0.8_f32)
                .w(px(248.))
                .max_w(relative(0.68))
                .gap(px(tokens::space::SM))
                .child(dynamic(move || {
                    let glyph = if brightness {
                        icons::SUN
                    } else if muted() {
                        icons::MUTE
                    } else {
                        icons::SOUND
                    };
                    let shadow = icons::icon_bold(glyph, ICON_SIZE, || rgb(0).opacity(0.65));
                    view()
                        .size(px(ICON_SIZE))
                        .flex_none()
                        .child(view().absolute().top(px(1.)).child(shadow))
                        .child(icons::icon_bold(glyph, ICON_SIZE, || rgb(INK)))
                }))
                .child(
                    view()
                        .flex_1()
                        .h(px(5.))
                        .rounded_full()
                        .bg(rgb(tokens::player::SCRIM).opacity(0.40))
                        .shadow_sm()
                        .child(
                            view()
                                .h_full()
                                .w(move || relative(f32::from(value().min(100)) / 100.))
                                .rounded_full()
                                .bg(tokens::PLAYER_ACCENT),
                        ),
                )
                .child(
                    text(move || format!("{}%", value()))
                        .w(|| px(38. * font_scale()))
                        .tabular_nums()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .number_of_lines(1)
                        .text_color(rgb(INK))
                        .map(tokens::overlay_text),
                ),
        )
}

pub fn sleep_badge(ctx: Memo<impl ControlContext>, caption: Signal<String>) -> View {
    let tv = ctx.get().controls().layout == ControlLayout::Tv;
    view()
        .test_id("sleep-badge")
        .px(px(tokens::space::SM))
        .py(px(2.))
        .rounded(px(tokens::radius::SM))
        .items_center()
        .justify_center()
        .when(tv, |v| {
            v.bg(floating_btn_bg())
                .border_1()
                .border_color(tokens::hairline_strong)
        })
        .pointer_events(PointerEvents::None)
        .child(
            nsh_core::prelude::text(move || caption.get())
                .text_size(move || px(ctx.get().controls().typography.badge))
                .text_color(if tv {
                    tokens::ACCENT
                } else {
                    tokens::PLAYER_ACCENT
                })
                .when(!tv, tokens::overlay_text)
                .number_of_lines(1),
        )
}
pub fn unlock_button(ctx: Memo<impl ControlContext>, unlock: impl Fn() + 'static) -> View {
    let focused = move || shows_focus(ctx.get(), true);
    floating_icon_button(ctx, icons::LOCK, "解锁控件", focused, || true, unlock)
        .bg(move || {
            if focused() {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::PLAYER_ACCENT.rgba().opacity(0.28)
            }
        })
        .border_color(move || {
            if focused() {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::PLAYER_ACCENT.rgba()
            }
        })
        .test_id("unlock-controls")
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

pub fn buffering_label(buffering: bool) -> &'static str {
    if buffering { "缓冲中" } else { "加载中" }
}

pub fn waiting_spinner(tv: bool, label: impl IntoReactive<SharedString>) -> View {
    let spinner_size = if tv { 26. } else { 22. };
    let padding = if tv { 14. } else { tokens::space::SM };
    view()
        .test_id("player-wait-pill")
        .label(label)
        .pointer_events(PointerEvents::None)
        .items_center()
        .justify_center()
        .p(px(padding))
        .rounded(px(tokens::radius::PILL))
        .bg(rgb(tokens::player::SCRIM).opacity(if tv {
            0.68
        } else {
            tokens::player::COVER_ICON_BG_ALPHA
        }))
        .when(tv, |v| {
            v.border_1().border_color(rgb(0xffffff).opacity(0.12))
        })
        .child(crate::controls::loading_spinner(spinner_size, || {
            rgb(0xffffff)
        }))
}

pub fn buffering_message(
    buffering: Memo<bool>,
    _audio: impl Fn() -> bool + 'static,
    tv: bool,
) -> View {
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .pointer_events(PointerEvents::None)
        .child(waiting_spinner(tv, move || {
            buffering_label(buffering.get())
        }))
}
