use std::time::Duration;

use app_core::links::VideoId;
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

fn title_with_suffix(title: &str, suffix: Option<&str>) -> String {
    let title = title.trim();
    match suffix.map(str::trim).filter(|suffix| !suffix.is_empty()) {
        Some(suffix) if title.is_empty() => suffix.to_owned(),
        Some(suffix) if suffix != title => format!("{title} · {suffix}"),
        _ => title.to_owned(),
    }
}

fn preview_title(title: Option<&str>, id: &VideoId) -> String {
    title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map_or_else(
            || match id {
                VideoId::Bv(bvid) => bvid.to_string(),
                VideoId::Av(aid) => format!("av{aid}"),
            },
            str::to_owned,
        )
}

impl DetailView {
    pub(crate) fn playback_title(&self) -> String {
        if let Some(season) = &self.season {
            let title = title_with_suffix(&season.work.title, Some(&season.episode().title));
            if !title.is_empty() {
                return title;
            }
        }
        let link = match &self.source {
            DetailSource::Video(link) => link,
            DetailSource::File(path) => return local_title(path),
        };
        if let Load::Ready(video) = &self.detail
            && !video.detail.title.trim().is_empty()
        {
            let detail = &video.detail;
            let part = (detail.parts().len() > 1)
                .then(|| detail.part(self.selected_part()).ok())
                .flatten();
            return title_with_suffix(&detail.title, part.map(|part| part.title.as_str()));
        }
        preview_title(self.card.as_ref().map(|card| card.title.as_str()), &link.id)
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
        let owner = match (&self.source, &self.detail, &self.card) {
            (DetailSource::File(_), _, _) => None,
            (_, Load::Ready(video), _) => Some(video.detail.owner.as_str()),
            (_, _, Some(card)) => Some(card.owner.as_str()),
            _ => None,
        }
        .filter(|owner| !owner.is_empty());
        let title = div()
            .min_w_0()
            .truncate()
            .text_size(px(15.))
            .font_weight(FontWeight::MEDIUM)
            .child(self.playback_title());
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
    use app_core::links::VideoLink;
    use chrono::{TimeZone, Timelike};

    use super::*;

    #[test]
    fn playback_titles_append_only_distinct_nonempty_suffixes() {
        assert_eq!(
            title_with_suffix("作品名", Some("分集名")),
            "作品名 · 分集名"
        );
        assert_eq!(title_with_suffix("视频名", Some("视频名")), "视频名");
        assert_eq!(title_with_suffix("视频名", Some("  ")), "视频名");
    }

    #[test]
    fn playback_preview_prefers_a_card_title_and_falls_back_to_the_video_id() {
        for id in ["BV1xx411c7mD", "av42"] {
            let link = VideoLink::parse(id).unwrap();
            assert_eq!(preview_title(Some("预览标题"), &link.id), "预览标题");
            assert_eq!(preview_title(Some("  "), &link.id), id);
            assert_eq!(preview_title(None, &link.id), id);
        }
    }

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
