pub(crate) mod input;
pub(crate) mod menu;
pub(crate) mod pip;
pub(crate) mod statistics;
pub(crate) mod volume;

use std::{
    f32::consts::TAU,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Context, Div, ElementId, FontWeight, PathBuilder, Pixels, SharedString, Stateful, Task,
    Window,
    assets::IconName,
    base::motion::{Presence, PresenceSample, Transition},
    black, canvas,
    component::{
        ActiveTheme, Icon, Selectable, Sizable, Size,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    div, point,
    prelude::*,
    px, rgb, rgba, white,
};
use media_core::playback::Phase;

use crate::navigation::chrome::INSET;

use super::{Palette, theme::player as color};

pub(crate) const ASPECT_RATIO: f32 = 16. / 9.;
pub(crate) const AUDIO_HEIGHT: f32 = 154.;
pub(crate) const CONTROL_SIZE: f32 = 32.;
pub(crate) const VOD_STRIP: f32 = vod::TIMELINE_HEIGHT + vod::CONTROL_SIZE + 6.;
pub(crate) const LIVE_STRIP: f32 = 48.;
pub(crate) const EXIT_FULLSCREEN_TOOLTIP: &str = "退出全屏  [Esc]";
const FRAME_RADIUS: f32 = 6.;

pub(crate) mod vod {
    use gpui_kit::{App, ElementId, SharedString, component::button::Button, prelude::*, px};

    use super::{control, control_glyph};

    pub(crate) const CONTROL_SIZE: f32 = 28.;
    pub(crate) const WAVE_TOP: f32 = 2.;
    pub(crate) const WAVE_HEIGHT: f32 = 18.;
    pub(crate) const WAVE_BOTTOM: f32 = WAVE_TOP + WAVE_HEIGHT;
    pub(crate) const WATCHED_HEIGHT: f32 = 3.;
    pub(crate) const WATCHED_TOP: f32 = WAVE_BOTTOM - WATCHED_HEIGHT;
    pub(crate) const RAIL_TOP: f32 = WAVE_BOTTOM + 2.;
    pub(crate) const RAIL_HEIGHT: f32 = 4.;
    pub(crate) const TIMELINE_HEIGHT: f32 = RAIL_TOP + RAIL_HEIGHT + 8.;

    pub(crate) fn text_button(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        cx: &App,
    ) -> Button {
        control(id, CONTROL_SIZE, cx).label(label)
    }

    pub(crate) fn icon_control(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
        cx: &App,
    ) -> Button {
        control(id, CONTROL_SIZE, cx)
            .w(px(CONTROL_SIZE))
            .px_0()
            .child(control_glyph(icon))
            .accessibility_label(label)
    }
}

pub(crate) fn control_delay(long: bool) -> Duration {
    Duration::from_secs(if long { 30 } else { 2 })
}

#[derive(Clone, Copy)]
pub(crate) enum MediaLayout {
    Video,
    Live,
}

impl MediaLayout {
    const SIDEBAR_MIN: f32 = 240.;
    const SIDEBAR_MAX: f32 = 480.;

    pub(crate) fn columns(
        self,
        available: f32,
        scale: f32,
        requested: Option<f32>,
    ) -> (f32, Option<f32>) {
        let width = (available - 2. * INSET * scale).max(1.);
        let maximum = self.sidebar_limit(available, scale);
        if maximum < Self::SIDEBAR_MIN {
            return (width, None);
        }
        let sidebar = requested
            .unwrap_or_else(|| (width / scale * 0.28).clamp(Self::SIDEBAR_MIN, 320.))
            .clamp(Self::SIDEBAR_MIN, maximum)
            * scale;
        (width - INSET * scale - sidebar, Some(sidebar))
    }

    pub(crate) fn resize_sidebar(
        self,
        available: f32,
        scale: f32,
        width: Option<Pixels>,
        requested: &mut Option<f32>,
    ) -> bool {
        let maximum = self.sidebar_limit(available, scale).max(Self::SIDEBAR_MIN);
        let width = width.map(|width| (f32::from(width) / scale).clamp(Self::SIDEBAR_MIN, maximum));
        std::mem::replace(requested, width) != width
    }

    fn sidebar_limit(self, available: f32, scale: f32) -> f32 {
        let player_minimum = match self {
            Self::Video => 600.,
            Self::Live => 440.,
        };
        (available / scale - 3. * INSET - player_minimum).min(Self::SIDEBAR_MAX)
    }
}

pub(crate) fn title(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .text_size(px(20.))
        .line_height(px(30.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

pub(crate) fn frame(palette: Palette) -> Div {
    div()
        .relative()
        .w_full()
        .rounded(px(FRAME_RADIUS))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(palette.ink).opacity(0.08))
        .bg(rgb(palette.background))
}

pub(crate) fn stage(height: f32, embedded: bool) -> Div {
    div()
        .relative()
        .w_full()
        .h(px(height))
        .flex_none()
        .overflow_hidden()
        .bg(rgb(color::CANVAS))
        .when(embedded, |stage| stage.rounded_t(px(FRAME_RADIUS - 1.)))
}

pub(crate) fn poster(cover: impl IntoElement) -> Div {
    div().absolute().inset_0().child(cover).child(
        div()
            .absolute()
            .inset_0()
            .bg(rgb(color::CANVAS).opacity(0.36)),
    )
}

pub(crate) fn audio_card(
    palette: Palette,
    cover: impl IntoElement,
    label: &'static str,
    title: Option<String>,
) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .gap_4()
        .px_5()
        .bg(rgb(palette.surface))
        .child(
            div()
                .size(px(112.))
                .flex_none()
                .rounded_md()
                .overflow_hidden()
                .child(cover),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().text_color(rgb(palette.muted)).child(label))
                .children(title.map(|title| {
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .child(title)
                })),
        )
}

pub(crate) fn sidebar(width: f32) -> Div {
    div().relative().w(px(width)).min_w_0().flex_none().pl_3()
}

pub(crate) fn sidebar_tabs(palette: Palette) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .min_h_8()
        .gap_1()
        .pb_1()
        .border_b_1()
        .border_color(rgb(palette.border))
}

pub(crate) const SIDEBAR_ROW_HEIGHT: f32 = 32.;
pub(crate) const SIDEBAR_COLUMN_GAP: Pixels = px(10.);
const SIDEBAR_TOOL_SIZE: Pixels = px(28.);

pub(crate) fn sidebar_toolbar(summary: impl IntoElement, actions: Div, palette: Palette) -> Div {
    div()
        .h(SIDEBAR_TOOL_SIZE)
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .pl_2()
        .text_xs()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(palette.muted))
                .child(summary),
        )
        .child(actions.flex_none().flex().items_center().gap(px(2.)))
}

pub(crate) fn sidebar_tool_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: impl Into<SharedString>,
) -> Button {
    let label = label.into();
    Button::new(id)
        .ghost()
        .size(SIDEBAR_TOOL_SIZE)
        .px_0()
        .rounded(px(4.))
        .flex_none()
        .child(control_glyph(icon).size(px(14.)))
        .accessibility_label(label.clone())
        .tooltip(label)
}

pub(crate) fn control_row() -> Div {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
}

pub(crate) fn control_group() -> Div {
    div().flex_none().flex().items_center().gap_1()
}

pub(crate) fn menu_row(button: Button, icon: &'static str) -> Button {
    button
        .ghost()
        .small()
        .w_full()
        .justify_start()
        .icon(
            Icon::empty()
                .path(format!("iconoir/{icon}.svg"))
                .size(px(16.)),
        )
        .child(div().flex_1())
}

pub(crate) fn menu_choice(
    id: impl Into<ElementId>,
    selected: bool,
    palette: Palette,
    content: Div,
) -> Button {
    let accent = rgb(palette.accent);
    Button::new(id)
        .ghost()
        .small()
        .w_full()
        .px_1()
        .justify_start()
        .toggled(selected)
        .selected(selected)
        .when(selected, |row| {
            row.bg(accent.opacity(0.09)).text_color(rgb(palette.ink))
        })
        .child(content.flex_1().min_w_0())
        .child(div().flex_none().w(px(14.)).children(
            selected.then(|| Icon::new(IconName::Check).size(px(14.)).text_color(accent)),
        ))
}

pub(crate) fn popover_scroll(id: &'static str, width: f32, height: f32) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(width))
        .max_w_full()
        .max_h(px(height))
        .overflow_y_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

pub(crate) fn text_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    control(id, CONTROL_SIZE, cx).label(label)
}

pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let label = label.into();
    icon_control(id, icon, label.clone(), cx).tooltip(label)
}

pub(crate) fn icon_control(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    control(id, CONTROL_SIZE, cx)
        .w(px(CONTROL_SIZE))
        .px_0()
        .icon(control_glyph(icon))
        .accessibility_label(label)
}

fn control_glyph(icon: &'static str) -> Icon {
    Icon::empty()
        .path(format!("iconoir/{icon}.svg"))
        .size(px(16.))
}

fn control(id: impl Into<ElementId>, size: f32, cx: &App) -> Button {
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(rgb(color::INK).into())
                .hover(rgb(color::HOVER).into())
                .active(rgb(color::PRESSED).into()),
        )
        .with_size(Size::Size(px(size)))
        .h(px(size))
        .flex_none()
        .text_size(px(13.))
        .line_height(px(18.))
}

pub(crate) fn strip(height: f32, fullscreen: bool) -> Div {
    div()
        .w_full()
        .h(px(height))
        .flex_none()
        .flex()
        .flex_col()
        .text_color(rgb(color::INK))
        .when(fullscreen, |strip| strip.bg(rgba(color::OVERLAY)))
        .when(!fullscreen, |strip| {
            strip
                .bg(rgb(color::STRIP))
                .rounded_b(px(FRAME_RADIUS - 1.))
                .border_t_1()
                .border_color(rgb(color::BORDER))
        })
}

pub(crate) fn presence(
    id: impl Into<ElementId>,
    visible: bool,
    immediate: bool,
    window: &mut Window,
    cx: &mut App,
) -> PresenceSample {
    let tokens = cx.theme().motion_tokens();
    let duration = if immediate {
        tokens.duration_instant
    } else if visible {
        tokens.duration_fast
    } else {
        tokens.duration_normal
    };
    Presence::new(id.into(), visible)
        .transition(Transition::new(duration))
        .sample(window, cx)
}

pub(crate) fn fullscreen_presence(
    id: &'static str,
    visible: bool,
    keyboard: bool,
    window: &mut Window,
    cx: &mut App,
) -> PresenceSample {
    if window.is_fullscreen_transitioning() {
        return Presence::new(id, false).sample(window, cx);
    }
    presence(id, visible, keyboard, window, cx)
}

pub(crate) fn danmaku_hint(enabled: bool) -> &'static str {
    if enabled {
        "弹幕已开启"
    } else {
        "弹幕已关闭"
    }
}

#[derive(Default)]
pub(crate) struct Hint {
    message: Option<String>,
    visible: bool,
    timer: Option<Task<()>>,
}

impl Hint {
    pub(crate) fn clear(&mut self) {
        self.timer.take();
        self.message = None;
        self.visible = false;
    }

    pub(crate) fn show<T: 'static>(
        get: fn(&mut T) -> &mut Hint,
        text: impl Into<String>,
        window: &Window,
        cx: &mut Context<T>,
    ) -> Self {
        Self {
            message: Some(text.into()),
            visible: true,
            timer: Some(cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = view.update_in(cx, |view, _, cx| {
                    let hint = get(view);
                    hint.visible = false;
                    cx.notify();
                });
            })),
        }
    }

    pub(crate) fn render(&self, window: &mut Window, cx: &mut App) -> Option<Div> {
        let opacity = presence("player-hint-fade", self.visible, false, window, cx);
        if !opacity.should_render() {
            return None;
        }
        let message = self.message.as_ref()?;
        Some(
            div()
                .absolute()
                .top(px(24.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .opacity(opacity.progress)
                .child(
                    div()
                        .rounded(px(6.))
                        .bg(rgba(color::OVERLAY))
                        .text_color(rgb(color::INK))
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .px(px(12.))
                        .py(px(8.))
                        .child(message.clone()),
                ),
        )
    }
}

const WAIT_DELAY: Duration = Duration::from_millis(200);
const WAIT_SCRIM_EXIT: Duration = Duration::from_millis(150);
const WAIT_SPINNER_PERIOD: Duration = Duration::from_millis(900);

#[derive(IntoElement)]
pub(crate) struct Waiting(Option<SharedString>);

impl Waiting {
    pub(crate) fn loading() -> Self {
        Self::from_label(Some("加载中"))
    }

    pub(crate) fn from_label(label: Option<&'static str>) -> Self {
        Self(label.map(SharedString::from))
    }

    pub(crate) fn video(
        phase: &Phase,
        waiting_for_first_paint: bool,
        quality_switch: Option<&SharedString>,
    ) -> Self {
        match phase {
            Phase::Ended | Phase::Failed(_) => Self(None),
            _ if waiting_for_first_paint => match quality_switch {
                Some(quality) => Self(Some(format!("切换 {quality}").into())),
                None => Self::loading(),
            },
            Phase::Buffering => Self::from_label(Some("缓冲中")),
            _ => Self(None),
        }
    }
}

impl gpui_kit::RenderOnce for Waiting {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        struct Wait {
            since: Instant,
            _wakes: Task<()>,
        }

        let now = cx.background_executor().now();
        let visible = self.0.and_then(|label| {
            let state = window.use_keyed_state("player-wait", cx, |_, cx| Wait {
                since: now,
                _wakes: cx.spawn(async move |state, cx| {
                    cx.background_executor().timer(WAIT_DELAY).await;
                    let _ = state.update(cx, |_, cx| cx.notify());
                }),
            });
            let elapsed = now.saturating_duration_since(state.read(cx).since);
            (elapsed >= WAIT_DELAY).then_some((label, elapsed))
        });
        let duration = if visible.is_some() {
            Duration::ZERO
        } else {
            WAIT_SCRIM_EXIT
        };
        let scrim = Presence::new("player-wait-scrim", visible.is_some())
            .transition(Transition::new(duration))
            .sample(window, cx);
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .when(scrim.should_render(), |waiting| {
                waiting.bg(black().opacity(0.25 * scrim.progress))
            })
            .children(visible.map(|(label, elapsed)| {
                let angle = if cx.reduce_motion() {
                    -TAU / 4.
                } else {
                    window.request_animation_frame();
                    TAU * (elapsed.as_secs_f32() / WAIT_SPINNER_PERIOD.as_secs_f32()).fract()
                        - TAU / 4.
                };
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(white().opacity(0.12))
                    .bg(rgba(color::OVERLAY))
                    .text_color(white())
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let center = bounds.center();
                                let radius = px(5.75);
                                let at = |angle: f32| {
                                    center + point(radius * angle.cos(), radius * angle.sin())
                                };
                                let mut arc = PathBuilder::stroke(px(1.5));
                                arc.move_to(at(angle));
                                arc.arc_to(
                                    point(radius, radius),
                                    px(0.),
                                    true,
                                    true,
                                    at(angle + 0.75 * TAU),
                                );
                                if let Ok(arc) = arc.build() {
                                    window.paint_path(arc, white());
                                }
                            },
                        )
                        .size(px(14.))
                        .flex_none(),
                    )
                    .child(label)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_and_rebuffering_use_distinct_labels() {
        assert_eq!(
            Waiting::video(&Phase::Buffering, true, None).0.as_deref(),
            Some("加载中")
        );
        assert_eq!(
            Waiting::video(&Phase::Buffering, false, None).0.as_deref(),
            Some("缓冲中")
        );
        assert!(Waiting::video(&Phase::Playing, false, None).0.is_none());
    }

    #[test]
    fn a_quality_switch_uses_its_target_until_the_first_frame() {
        let target = SharedString::from("4K");
        assert_eq!(
            Waiting::video(&Phase::Buffering, true, Some(&target))
                .0
                .as_deref(),
            Some("切换 4K")
        );
        assert_eq!(
            Waiting::video(&Phase::Buffering, false, Some(&target))
                .0
                .as_deref(),
            Some("缓冲中")
        );
        assert!(
            Waiting::video(&Phase::Ended, true, Some(&target))
                .0
                .is_none()
        );
    }
}
