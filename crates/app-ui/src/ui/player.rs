use std::time::Duration;

use gpui_kit::{
    App, Context, Div, ElementId, Pixels, SharedString, Task, Window,
    base::motion::{Presence, PresenceSample, Transition},
    component::{
        ActiveTheme, Icon, Sizable, Size,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb, rgba,
};

use crate::navigation::chrome::INSET;

use super::theme::player as color;

pub(crate) const CONTROL_SIZE: f32 = 32.;
pub(crate) const VOD_STRIP: f32 = 68.;
pub(crate) const LIVE_STRIP: f32 = 48.;

pub(crate) fn control_delay(long: bool) -> Duration {
    Duration::from_secs(if long { 30 } else { 3 })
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

pub(crate) fn text_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    control(id, cx).label(label)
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
    control(id, cx)
        .w(px(CONTROL_SIZE))
        .px_0()
        .icon(
            Icon::empty()
                .path(format!("iconoir/{icon}.svg"))
                .size(px(16.)),
        )
        .accessibility_label(label)
}

fn control(id: impl Into<ElementId>, cx: &App) -> Button {
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(rgb(color::INK).into())
                .hover(rgb(color::HOVER).into())
                .active(rgb(color::PRESSED).into()),
        )
        .with_size(Size::Size(px(CONTROL_SIZE)))
        .h(px(CONTROL_SIZE))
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
                .border_t_1()
                .border_color(rgb(color::BORDER))
        })
}

pub(crate) fn presence(
    id: &'static str,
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
    Presence::new(id, visible)
        .transition(Transition::new(duration))
        .sample(window, cx)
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

#[derive(IntoElement)]
pub(crate) struct Waiting(pub(crate) &'static str);

impl gpui_kit::RenderOnce for Waiting {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        struct State {
            visible: bool,
            _delay: Task<()>,
        }

        let state = window.use_keyed_state("player-wait", cx, |_, cx| State {
            visible: false,
            _delay: cx.spawn(async move |state, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let _ = state.update(cx, |state: &mut State, cx| {
                    state.visible = true;
                    cx.notify();
                });
            }),
        });
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .when(state.read(cx).visible, |waiting| {
                waiting.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(px(6.))
                        .bg(rgba(color::OVERLAY))
                        .text_color(rgb(color::INK))
                        .when(!cx.reduce_motion(), |pill| {
                            pill.child(gpui_kit::component::spinner::Spinner::new().small().ease(
                                |turn| {
                                    turn - 0.32 * (turn * std::f32::consts::TAU).sin()
                                        / std::f32::consts::TAU
                                },
                            ))
                        })
                        .child(self.0),
                )
            })
    }
}
