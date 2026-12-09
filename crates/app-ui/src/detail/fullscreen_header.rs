use app_core::links::VideoId;
use gpui_kit::{Context, Div, Window};

use crate::ui::player;

use super::{
    DetailSource, DetailView, Load, local_title,
    overlay::{DOCK_SIDE_INSET, ExpandedLayout},
};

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
        let owner = match (&self.source, &self.detail, &self.card) {
            (DetailSource::File(_), _, _) => None,
            (_, Load::Ready(video), _) => Some(video.detail.owner.as_str()),
            (_, _, Some(card)) => Some(card.owner.as_str()),
            _ => None,
        }
        .filter(|owner| !owner.is_empty());
        let back = player::vod::icon_control("fullscreen-back", "arrow-left", "退出全屏", cx)
            .tooltip(player::EXIT_FULLSCREEN_TOOLTIP)
            .on_click(cx.listener(|view, _, window, cx| view.toggle_fullscreen(window, cx)));
        player::FullscreenHeader {
            title: self.playback_title(),
            owner,
            marker: None,
            back,
            opacity,
            inset: DOCK_SIDE_INSET,
            right_inset: layout.overlay_inset(),
        }
        .render(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use app_core::links::VideoLink;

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
}
