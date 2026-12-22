use gpui_kit::{
    Context, Div, Entity, FocusHandle, Subscription, Window,
    base::{
        actions::Cancel,
        input::{Escape as InputEscape, InputEvent, InputState},
    },
    component::{
        Icon, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    rgb,
};

use ui_kit::ui;

use super::{DetailView, Playback, Status, chrome::ControlPanel, timestamp};

pub(super) struct SeekInput {
    input: Entity<InputState>,
    trigger: FocusHandle,
    error: Option<&'static str>,
    _events: Subscription,
}

impl SeekInput {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DetailView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("如 01:23.5"));
        let events = cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if view.control_menu.active() != Some(ControlPanel::Seek) {
                return;
            }
            match event {
                InputEvent::PressEnter { .. } => view.submit_seek(window, cx),
                InputEvent::Change if view.seek_input.error.take().is_some() => cx.notify(),
                _ => {}
            }
        });
        Self {
            input,
            trigger: cx.focus_handle(),
            error: None,
            _events: events,
        }
    }
}

impl DetailView {
    pub(super) fn seek_row(&self, cx: &Context<Self>) -> Div {
        if self.control_menu.active() != Some(ControlPanel::Seek) {
            let button = Button::new("timestamp-jump")
                .label("跳转到时间")
                .track_focus(&self.seek_input.trigger)
                .on_click(cx.listener(|view, _, window, cx| {
                    let Playback::Active { status, progress, .. } = &view.playback else {
                        return;
                    };
                    let current = format_time(progress.position(status.position));
                    view.control_menu.replace_content(ControlPanel::Seek);
                    view.seek_input.error = None;
                    view.seek_input.input.update(cx, |input, cx| {
                        input.set_value(current, window, cx);
                        input.focus(window, cx);
                        input.select_all(window, cx);
                    });
                    view.show_controls(window, cx);
                    cx.notify();
                }));
            return div().child(ui::player::menu_row(button, "clock"));
        }
        div()
            .flex()
            .items_center()
            .gap_1()
            .h(ui::player::MENU_ROW_HEIGHT)
            .capture_action(cx.listener(|view, _: &InputEscape, window, cx| {
                cx.stop_propagation();
                view.cancel_seek(window, cx);
            }))
            .on_action(cx.listener(|view, _: &Cancel, window, cx| view.cancel_seek(window, cx)))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.seek_input.input)
                        .small()
                        .aria_label("跳转到时间")
                        .w_full(),
                ),
            )
            .when_else(
                self.seek_input.error.is_some(),
                |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(self.palette.player().danger.ink))
                            .child(self.seek_input.error.unwrap_or_default()),
                    )
                },
                |row| {
                    row.child(
                        ui::player::menu_action(Button::new("submit-timestamp"))
                            .ghost()
                            .label("跳转")
                            .text_color(rgb(self.palette.player().accent))
                            .on_click(cx.listener(|view, _, window, cx| view.submit_seek(window, cx))),
                    )
                },
            )
            .child(
                ui::player::menu_action(Button::new("cancel-timestamp"))
                    .ghost()
                    .w(ui::player::MENU_ROW_HEIGHT)
                    .icon(Icon::empty().path("iconoir/xmark.svg"))
                    .accessibility_label("取消跳转")
                    .tooltip("取消跳转 (Esc)")
                    .on_click(cx.listener(|view, _, window, cx| view.cancel_seek(window, cx))),
            )
    }

    fn cancel_seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.control_menu.replace_content(ControlPanel::OtherTools);
        window.focus(&self.seek_input.trigger, cx);
        cx.notify();
    }

    fn submit_seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Playback::Active { status, .. } = &self.playback else {
            return;
        };
        if !can_seek(status) || self.interaction_waiting() {
            return;
        }
        let value = self.seek_input.input.read(cx).value();
        match parse_time(&value) {
            Some(position) if position <= status.duration => {
                self.seek_to(position);
                self.close_control_panel();
                self.seek_input.error = None;
                window.focus(&self.focus, cx);
                if window.is_fullscreen() {
                    self.show_controls(window, cx);
                }
            }
            Some(_) => self.seek_input.error = Some("超出时长"),
            None => self.seek_input.error = Some("格式错误"),
        }
        if self.seek_input.error.is_some() {
            self.seek_input.input.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }
}

pub(super) fn can_seek(status: &Status) -> bool {
    status.seekable && status.duration.is_finite() && status.duration > 0.
}

pub(super) fn format_time(position: f64) -> String {
    let millis = (position.max(0.) * 1000.).round() as u64;
    let clock = timestamp((millis / 1000) as f64);
    let fraction = millis % 1000;
    if fraction == 0 {
        clock
    } else {
        format!("{clock}.{fraction:03}").trim_end_matches('0').to_owned()
    }
}

pub(super) fn parse_time(value: &str) -> Option<f64> {
    let mut parts = value.trim().split(':').rev();
    let seconds = parts.next()?.parse::<f64>().ok()?;
    let Some(minutes) = parts.next() else {
        return (seconds.is_finite() && seconds >= 0.).then_some(seconds);
    };
    if !(0. ..60.).contains(&seconds) {
        return None;
    }
    let minutes = minutes.parse::<u64>().ok()?;
    let hours = match parts.next() {
        Some(hours) if minutes < 60 => hours.parse::<u64>().ok()?,
        Some(_) => return None,
        None => 0,
    };
    parts
        .next()
        .is_none()
        .then_some(hours as f64 * 3600. + minutes as f64 * 60. + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_seconds_and_clock_values_to_the_same_time() {
        assert_eq!(parse_time("62.25"), Some(62.25));
        assert_eq!(parse_time("1:02.25"), Some(62.25));
        assert_eq!(parse_time("1:01:02.25"), Some(3662.25));
        assert_eq!(parse_time(&format_time(59.9999)), Some(60.));
        assert_eq!(parse_time("0:60"), None);
        assert_eq!(parse_time("NaN"), None);
    }
}
