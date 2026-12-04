use gpui_kit::component::button::Button;
use gpui_kit::{
    Context, Div, Entity, Subscription, Window,
    base::input::{InputEvent, InputState},
    component::input::Input,
    div,
    prelude::*,
    px, rgb,
};

use crate::ui;

use super::{DetailView, Playback, Status, timestamp};

pub(super) struct SeekInput {
    input: Entity<InputState>,
    error: Option<&'static str>,
    _events: Subscription,
}

impl SeekInput {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DetailView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("如 01:23.5"));
        let events = cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && view.control_menu.active() == Some(super::chrome::ControlPanel::Seek)
            {
                view.submit_seek(window, cx);
            }
        });
        Self {
            input,
            error: None,
            _events: events,
        }
    }
}

impl DetailView {
    pub(super) fn seek_button(&self, cx: &Context<Self>) -> Button {
        ui::button("timestamp-jump", "跳转到时间", false).on_click(cx.listener(
            |view, _, window, cx| {
                view.control_menu
                    .replace_content(super::chrome::ControlPanel::Seek);
                view.seek_input.error = None;
                if let Playback::Active {
                    status, progress, ..
                } = &view.playback
                {
                    let current = format_time(progress.position(status.position));
                    view.seek_input.input.update(cx, |input, cx| {
                        input.set_value(current, window, cx);
                        input.focus(window, cx);
                    });
                } else {
                    window.focus(&view.focus, cx);
                }
                if window.is_fullscreen() {
                    view.show_controls(window, cx);
                }
                cx.notify();
            },
        ))
    }

    pub(super) fn seek_editor(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(Input::new(&self.seek_input.input).w(px(125.)))
            .child(
                ui::button("submit-timestamp", "跳转", true)
                    .on_click(cx.listener(|view, _, window, cx| view.submit_seek(window, cx))),
            )
            .children(self.seek_input.error.map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.ink))
                    .child(error)
            }))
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
            Some(_) => self.seek_input.error = Some("时间超过了播放时长。"),
            None => self.seek_input.error = Some("请输入秒数或时:分:秒，例如 1:23.5。"),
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
        format!("{clock}.{fraction:03}")
            .trim_end_matches('0')
            .to_owned()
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
