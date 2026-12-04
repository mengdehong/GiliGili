pub(crate) mod volume;

use std::{rc::Rc, time::Duration};

use gpui_kit::{
    Anchor, App, Context, Div, ElementId, FocusHandle, FontWeight, Pixels, SharedString, Stateful,
    Task, Window,
    assets::IconName,
    base::motion::{Presence, PresenceSample, Transition},
    component::{
        ActiveTheme, Icon, Selectable, Sizable, Size,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        popover::Popover,
    },
    div,
    prelude::*,
    px, rgb, rgba,
};

use crate::navigation::chrome::INSET;

use super::{Palette, theme::player as color};

pub(crate) const ASPECT_RATIO: f32 = 16. / 9.;
pub(crate) const AUDIO_HEIGHT: f32 = 154.;
pub(crate) const CONTROL_SIZE: f32 = 32.;
pub(crate) const VOD_STRIP: f32 = 68.;
pub(crate) const LIVE_STRIP: f32 = 48.;
const FRAME_RADIUS: f32 = 6.;
const MENU_DISMISS_DELAY: Duration = Duration::from_millis(250);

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuEvent {
    Trigger(bool),
    Content(bool),
    Press,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuRegion {
    Trigger,
    Content,
}

enum MenuPointer {
    Inside(MenuRegion),
    Leaving { _task: Task<()> },
}

pub(crate) struct MenuHover {
    pub(crate) focus: FocusHandle,
    pointer: MenuPointer,
}

impl MenuHover {
    pub(crate) fn begin(
        previous: Option<&Self>,
        menu_open: bool,
        player_focus: &FocusHandle,
        window: &Window,
        cx: &App,
    ) -> Self {
        let focus = previous
            .map(|hover| hover.focus.clone())
            .or_else(|| (!menu_open).then(|| window.focused(cx)).flatten())
            .unwrap_or_else(|| player_focus.clone());
        Self {
            focus,
            pointer: MenuPointer::Inside(MenuRegion::Trigger),
        }
    }

    pub(crate) fn update<T: 'static>(
        state: &mut Option<Self>,
        event: MenuEvent,
        window: &Window,
        cx: &mut Context<T>,
        dismiss: fn(&mut T, &Window, &mut Context<T>),
    ) {
        let (region, hovered) = match event {
            MenuEvent::Trigger(hovered) => (MenuRegion::Trigger, hovered),
            MenuEvent::Content(hovered) => (MenuRegion::Content, hovered),
            MenuEvent::Press => {
                state.take();
                return;
            }
        };
        let Some(hover) = state else {
            return;
        };
        if hovered {
            hover.pointer = MenuPointer::Inside(region);
        } else if matches!(hover.pointer, MenuPointer::Inside(current) if current == region) {
            hover.pointer = MenuPointer::Leaving {
                _task: cx.spawn_in(window, async move |view, cx| {
                    cx.background_executor().timer(MENU_DISMISS_DELAY).await;
                    let _ = view.update_in(cx, |view, window, cx| dismiss(view, window, cx));
                }),
            };
        }
    }
}

pub(crate) fn control_popover(id: &'static str, trigger: Button, open: bool) -> Popover {
    Popover::new(id)
        .anchor(Anchor::BottomCenter)
        .offset(px(6.))
        .open(open)
        .trigger(trigger.aria_expanded(open))
}

pub(crate) fn hover_popover<T: 'static>(
    id: &'static str,
    popover: Popover,
    content: Option<Stateful<Div>>,
    on_event: impl Fn(&mut T, &MenuEvent, &mut Window, &mut Context<T>) + 'static,
    cx: &Context<T>,
) -> Stateful<Div> {
    let on_event = Rc::new(cx.listener(on_event));
    let content = content.map(|content| {
        let on_hover = on_event.clone();
        let on_press = on_event.clone();
        div()
            .id("control-popover-content")
            .p_3()
            .on_hover(move |hovered, window, cx| {
                on_hover(&MenuEvent::Content(*hovered), window, cx);
            })
            .capture_any_mouse_down(move |_, window, cx| on_press(&MenuEvent::Press, window, cx))
            .child(content)
    });
    div()
        .id((ElementId::from("control-menu"), id))
        .on_hover(move |hovered, window, cx| on_event(&MenuEvent::Trigger(*hovered), window, cx))
        .child(popover.p_0().children(content))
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
                .rounded_b(px(FRAME_RADIUS - 1.))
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
