use app_core::links::VideoId;
use gpui_kit::{Context, Div, Window, div, prelude::*, linear_color_stop, linear_gradient, rgb};
use ui_kit::ui::{
    self,
    nsh_host::{self, Surface, Widget},
};

use ui_kit::ui::player;
use ui_core::playlist::title_with_suffix;

use super::{
    DetailView, Load, local_title,
    overlay::{DOCK_SIDE_INSET, ExpandedLayout},
};

fn preview_title(title: Option<&str>, id: &VideoId) -> String {
    title.map(str::trim).filter(|title| !title.is_empty()).map_or_else(
        || match id {
            VideoId::Bv(bvid) => bvid.to_string(),
            VideoId::Av(aid) => format!("av{aid}"),
        },
        str::to_owned,
    )
}

impl DetailView {
    pub fn playback_title(&self) -> String {
        let (title, part) = self.playback_titles();
        title_with_suffix(&title, part)
    }

    pub(super) fn playback_titles(&self) -> (String, Option<&str>) {
        if let Some(season) = self.mode.season() {
            if !season.work.title.trim().is_empty() {
                return (season.work.title.trim().to_owned(), Some(&season.episode().title));
            }
            if !season.episode().title.trim().is_empty() {
                return (season.episode().title.trim().to_owned(), None);
            }
        }
        if let Some(path) = self.mode.file_path() {
            return (local_title(path), None);
        }
        if let Load::Ready(video) = &self.detail
            && !video.detail.title.trim().is_empty()
        {
            let detail = &video.detail;
            let part = (detail.parts().len() > 1)
                .then(|| detail.part(self.selected_part()).ok())
                .flatten();
            return (detail.title.trim().to_owned(), part.map(|part| part.title.as_str()));
        }
        let title = self.mode.video_link().map_or_else(String::new, |link| {
            preview_title(self.card.as_ref().map(|card| card.title.as_str()), &link.id)
        });
        (title, None)
    }

    pub(super) fn playback_owner(&self) -> Option<&str> {
        match (&self.detail, &self.card) {
            _ if self.playback_kind().is_local_file() => None,
            (Load::Ready(video), _) => Some(video.detail.owner.as_str()),
            (_, Some(card)) => Some(card.owner.as_str()),
            _ => None,
        }
        .map(str::trim)
        .filter(|owner| !owner.is_empty())
    }

    pub(super) fn fullscreen_header(
        &self,
        layout: ExpandedLayout,
        opacity: f32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let owner = self.playback_owner();
        let back = player::vod::icon_control("fullscreen-back", "arrow-left", "退出全屏", cx)
            .tooltip(player::EXIT_FULLSCREEN_TOOLTIP)
            .on_click(cx.listener(|view, _, window, cx| view.toggle_fullscreen(window, cx)));
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .opacity(opacity)
            .h(ui::rem(player::FULLSCREEN_HEADER_HEIGHT))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(ui_nsh_widgets::tokens::player::SCRIM).opacity(0.4), 0.),
                linear_color_stop(rgb(ui_nsh_widgets::tokens::player::SCRIM).opacity(0.), 1.),
            ))
            .child(Surface {
                id: "vod-header".into(),
                palette: self.palette.player(),
                slots: vec![back.into_any_element()],
                model: Header {
                    title: self.playback_title(),
                    owner: owner.map(str::to_owned),
                    right: layout.overlay_inset(),
                },
            })
    }
}

#[derive(PartialEq)]
struct Header {
    title: String,
    owner: Option<String>,
    right: f32,
}
impl Widget for Header {
    fn render(&self) -> nsh_core::element::View {
        use chrono::Local;
        use nsh_core::prelude::*;
        use ui_nsh_widgets::player as widgets;
        let scale = nsh_host::desktop_scale();
        let clock = when(
            || lifecycle() != nsh_core::platform::Lifecycle::Background,
            move || {
                let now = || Local::now().format("%H:%M").to_string();
                let clock = signal(now());
                spawn(async move {
                    loop {
                        let wait = 60_000 - Local::now().timestamp_millis().rem_euclid(60_000);
                        timer(std::time::Duration::from_millis(wait as u64)).await;
                        clock.set(now());
                    }
                });
                text(move || clock.get())
                    .font_feature_settings("tnum")
                    .text_size(px(13. * scale))
                    .text_color(rgb(widgets::INK).opacity(0.68))
                    .flex_none()
            },
        );
        let height = player::FULLSCREEN_HEADER_HEIGHT * scale;
        view().w_full().h(px(height)).child(
            widgets::fullscreen_header(
                self.title.clone(),
                self.owner.clone(),
                scale,
                nsh_host::slot(0)
                    .size(px(player::vod::CONTROL_SIZE * scale))
                    .flex_none(),
                view().flex_none().child(clock),
                None::<View>,
            )
            .pl(px(DOCK_SIDE_INSET))
            .pr(px(DOCK_SIDE_INSET + self.right)),
        )
    }
}

#[cfg(test)]
mod tests {
    use app_core::links::VideoLink;

    use super::*;

    #[test]
    fn playback_preview_prefers_a_card_title_and_falls_back_to_the_video_id() {
        for id in ["BV1xx411c7mD", "av42"] {
            let link = VideoLink::parse(id).unwrap();
            assert_eq!(preview_title(Some("预览标题"), &link.id), "预览标题");
            assert_eq!(preview_title(Some("  "), &link.id), id);
            assert_eq!(preview_title(None, &link.id), id);
        }
    }
}
