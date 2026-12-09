use std::time::Duration;

use chrono::{DateTime, Local};
use gpui_kit::{
    Context, Div, FontWeight, SharedString, Task, Window, black, div, linear_color_stop,
    linear_gradient, prelude::*, px, white,
};

use crate::ui::{self, player};

use super::{
    DetailSource, DetailView, Load, local_title,
    overlay::{DOCK_SIDE_INSET, ExpandedLayout},
};

const HEADER_SCRIM_HEIGHT: f32 = 44.;
const MINUTE_MILLIS: i64 = 60_000;

struct Clock {
    time: SharedString,
    _tick: Task<()>,
}

impl Clock {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            time: time_label(Local::now()),
            _tick: cx.spawn(async move |clock, cx| {
                loop {
                    cx.background_executor()
                        .timer(until_next_minute(Local::now()))
                        .await;
                    if clock
                        .update(cx, |clock, cx| {
                            clock.time = time_label(Local::now());
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }),
        }
    }
}

fn time_label(at: DateTime<Local>) -> SharedString {
    at.format("%H:%M").to_string().into()
}

fn until_next_minute(at: DateTime<Local>) -> Duration {
    Duration::from_millis((MINUTE_MILLIS - at.timestamp_millis().rem_euclid(MINUTE_MILLIS)) as u64)
}

impl DetailView {
    pub(crate) fn theater_title(&self) -> String {
        if let Some(season) = &self.season {
            return format!("{} · {}", season.work.title, season.episode().title);
        }
        match (&self.source, &self.detail, &self.card) {
            (DetailSource::File(path), _, _) => local_title(path),
            (_, Load::Ready(video), _) => {
                let detail = &video.detail;
                if detail.parts().len() > 1
                    && let Ok(part) = detail.part(self.selected_part())
                    && !part.title.is_empty()
                    && part.title != detail.title
                {
                    return format!("{} · {}", detail.title, part.title);
                }
                detail.title.clone()
            }
            (_, _, Some(card)) => card.title.clone(),
            _ => String::new(),
        }
    }

    pub(super) fn fullscreen_header(
        &self,
        layout: ExpandedLayout,
        opacity: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let clock = window.use_keyed_state(("fullscreen-clock", cx.entity_id()), cx, |_, cx| {
            Clock::new(cx)
        });
        let (title, owner) = match (&self.source, &self.detail, &self.card) {
            (DetailSource::File(path), _, _) => (local_title(path), None),
            (_, Load::Ready(video), _) => (
                video.detail.title.clone(),
                Some(video.detail.owner.as_str()).filter(|owner| !owner.is_empty()),
            ),
            (_, _, Some(card)) => (
                card.title.clone(),
                Some(card.owner.as_str()).filter(|owner| !owner.is_empty()),
            ),
            _ => (String::new(), None),
        };
        let title = div()
            .min_w_0()
            .truncate()
            .text_size(px(15.))
            .font_weight(FontWeight::MEDIUM)
            .child(title);
        let owner = owner.map(|owner| {
            div()
                .max_w(px(200.))
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .text_color(white().opacity(0.68))
                .child(format!("· {owner}"))
        });
        let back = player::vod::icon_control("fullscreen-back", "arrow-left", "退出全屏", cx)
            .tooltip(player::EXIT_FULLSCREEN_TOOLTIP)
            .on_click(cx.listener(|view, _, window, cx| view.toggle_fullscreen(window, cx)));
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(HEADER_SCRIM_HEIGHT))
            .pl(px(DOCK_SIDE_INSET))
            .pr(px(DOCK_SIDE_INSET + layout.overlay_inset()))
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .opacity(opacity)
            .bg(linear_gradient(
                180.,
                linear_color_stop(black().opacity(0.40), 0.),
                linear_color_stop(black().opacity(0.), 1.),
            ))
            .text_color(white())
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(back)
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .child(title)
                            .children(owner),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(13.))
                    .font_features(ui::tabular_numbers())
                    .text_color(white().opacity(0.68))
                    .child(clock.read(cx).time.clone()),
            )
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Timelike};

    use super::*;

    #[test]
    fn clock_uses_local_hours_and_updates_on_the_minute() {
        let now = Local.timestamp_nanos(59_750_000_000);
        assert_eq!(until_next_minute(now), Duration::from_millis(250));
        let time = time_label(now);
        assert_eq!(
            time.as_ref(),
            format!("{:02}:{:02}", now.hour(), now.minute())
        );
    }
}
