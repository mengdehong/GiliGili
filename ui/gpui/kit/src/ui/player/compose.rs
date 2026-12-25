use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, Entity, FocusHandle, Focusable, Pixels, Stateful, Window,
    base::{Popup, input::InputState},
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    px, rgb, white,
};

use ui_core::{
    services::CurrentSettings,
    shortcuts::{DANMAKU_INPUT_CONTEXT, SEND_DANMAKU_SHORTCUT, SendDanmaku, display_key},
};

use ui_nsh_widgets::player::SendState;
use crate::ui::{
    nsh_host::{self, Surface, Widget},
    Palette, rem,
    theme::player as color,
};

const FLOATING_WIDTH: gpui_kit::Rems = rem(360.);
pub const FLOATING_HEIGHT: gpui_kit::Rems = rem(34.);
pub const FLOATING_GAP: Pixels = px(8.);

pub enum ToolbarEditor {
    Inline(AnyElement),
    Trigger(AnyElement),
}

pub struct EditorFocus {
    pub trigger: FocusHandle,
    pub scope: FocusHandle,
}

impl EditorFocus {
    pub fn new(cx: &App) -> Self {
        Self {
            trigger: cx.focus_handle(),
            scope: cx.focus_handle(),
        }
    }

    pub fn editing(&self, input: &Entity<InputState>, window: &Window, cx: &App) -> bool {
        input.focus_handle(cx).is_focused(window)
            || self.scope.is_focused(window)
            || self.scope.contains_focused(window, cx)
    }

    pub fn restore(&self, fallback: &FocusHandle, window: &mut Window, cx: &mut App) {
        let origin = if self.trigger.is_rendered(window) {
            &self.trigger
        } else {
            fallback
        };
        window.focus(origin, cx);
    }
}

pub struct Editor<'a> {
    pub input: &'a Entity<InputState>,
    pub input_id: &'static str,
    pub focus: &'a FocusHandle,
    pub unavailable: Option<&'a str>,
    pub busy: bool,
    pub prefix: Option<AnyElement>,
    pub preview: Option<AnyElement>,
    pub shortcut_hint: Option<gpui_kit::SharedString>,
    pub palette: Palette,
}

impl Editor<'_> {
    pub fn render<T: 'static>(
        self,
        send: fn(&mut T, &mut Window, &mut Context<T>),
        window: &Window,
        cx: &Context<T>,
    ) -> Stateful<Div> {
        let focused = self.unavailable.is_none() && self.input.focus_handle(cx).is_focused(window);
        let state =
            SendState::new(self.unavailable.is_none(), self.busy, self.input.read(cx).value().as_ref());
        let can_send = state == SendState::Ready;
        let input = if let Some(message) = self.unavailable {
            div()
                .px_1()
                .text_size(rem(12.))
                .truncate()
                .text_color(white().opacity(0.55))
                .child(message.to_owned())
                .into_any_element()
        } else {
            Input::new(self.input)
                .accessibility_id(self.input_id)
                .appearance(false)
                .small()
                .size_full()
                .text_color(rgb(color::INK))
                .disabled(self.busy)
                .into_any_element()
        };
        let shortcut = cx
            .global::<CurrentSettings>()
            .0
            .shortcuts
            .fixed_keys(&SEND_DANMAKU_SHORTCUT)
            .next()
            .map(|key| display_key(key, cx.platform_info().os));
        let button = Button::new("send-danmaku")
            .label(state.label())
            .w_full()
            .when_some(shortcut, |button, key| button.tooltip(format!("发送  [{key}]")))
            .when_else(
                can_send,
                |button| button.primary(),
                |button| {
                    button
                        .ghost()
                        .bg(self.palette.subtle_fill())
                        .text_color(rgb(self.palette.muted))
                },
            )
            .disabled(!can_send)
            .small()
            .h(rem(22.))
            .flex_none()
            .on_click(cx.listener(move |view, _, window, cx| send(view, window, cx)));
        let input_state = self.input.clone();
        let field = div()
            .key_context(DANMAKU_INPUT_CONTEXT)
            .on_action(cx.listener(move |view, _: &SendDanmaku, window, cx| {
                if !input_state.read(cx).is_composing() {
                    send(view, window, cx);
                }
            }))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(if focused {
                rgb(self.palette.accent).into()
            } else {
                white().opacity(0.)
            })
            .child(input)
            .children(self.preview)
            .when_some(
                self.shortcut_hint.filter(|_| self.unavailable.is_none() && !focused),
                |field, key| {
                    field.relative().child(
                        div()
                            .absolute()
                            .right_1()
                            .child(crate::ui::keycaps::hint_cap(key, 1., cx)),
                    )
                },
            );
        let prefix = self.prefix.is_some();
        let slots = vec![field.into_any_element(), button.into_any_element()]
            .into_iter()
            .chain(self.prefix)
            .collect();
        div()
            .id("danmaku-editor")
            .track_focus(self.focus)
            .flex_1()
            .min_w_0()
            .h_full()
            .child(Surface {
                id: "danmaku-send-bar".into(),
                palette: self.palette,
                slots,
                model: SendBar { state, prefix },
            })
    }
}

pub fn popup(
    trigger: impl IntoElement,
    editor: Option<Stateful<Div>>,
    width: f32,
    offset: Pixels,
    palette: Palette,
) -> Popup {
    let popup = Popup::new("danmaku-compose-popup", trigger)
        .anchor(Anchor::BottomCenter)
        .offset(offset + FLOATING_GAP);
    let Some(editor) = editor else {
        return popup;
    };
    popup.content(
        div()
            .w(FLOATING_WIDTH)
            .max_w(px(width))
            .h(FLOATING_HEIGHT)
            .flex()
            .items_center()
            .p(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.popover))
            .shadow_md()
            .child(editor),
    )
}

#[derive(PartialEq)]
struct SendBar {
    state: SendState,
    prefix: bool,
}
impl Widget for SendBar {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        use nsh_host::slot;
        ui_nsh_widgets::player::composer(
            nsh_host::desktop_scale(),
            self.prefix.then(|| slot(2).size_full()),
            slot(0).size_full(),
            slot(1).size_full(),
            self.state,
        )
    }
}
