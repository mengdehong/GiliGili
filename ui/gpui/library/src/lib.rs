use chrono::{DateTime, Local, Utc};
use gpui_kit::{App, AnyElement, Div, prelude::*};
use ui_core::services::CurrentSettings;
use ui_kit::{gallery::VideoCardMenu, ui::page::MediaLayout};

const REENTRY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

pub mod favorites_view;
pub mod library_view;
pub mod space_account_view;
pub mod relations_view;
pub mod pgc_reviews;
pub mod user_card;

pub fn relative_date(date: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let age = now.signed_duration_since(date);
    if age.num_seconds() < 0 || age.num_weeks() >= 4 {
        date.with_timezone(&Local).format("%Y-%m-%d").to_string()
    } else if age.num_weeks() > 0 {
        format!("{}周前", age.num_weeks())
    } else if age.num_days() > 0 {
        format!("{}天前", age.num_days())
    } else if age.num_hours() > 0 {
        format!("{}小时前", age.num_hours())
    } else if age.num_minutes() > 0 {
        format!("{}分钟前", age.num_minutes())
    } else {
        "刚刚".into()
    }
}

fn watch_later(
    layout: MediaLayout,
    cover: Div,
    video: Option<&VideoCardMenu>,
    cx: &App,
) -> (Div, Option<AnyElement>) {
    let Some(video) = video else {
        return (cover, None);
    };
    let later = video.later(cx);
    match layout {
        MediaLayout::List => {
            let scale = cx.global::<CurrentSettings>().0.scale();
            (cover.relative().child(later.overlay(scale)), None)
        }
        MediaLayout::Grid => (cover, Some(later.button().into_any_element())),
    }
}
