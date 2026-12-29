use app_core::{
    VideoCard,
    links::{VideoId, VideoLink},
};
use ui_kit::gallery::{VideoCardMenu, VideoCreator};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight,
    assets::IconName,
    component::button::{Button, ButtonCustomVariant, ButtonVariants},
    div,
    prelude::*,
    px, rgb, white,
};

use super::{DetailView, OpenRelated};
use crate::{RelatedAction, overlay::PlayerLayout};
use ui_kit::ui::{self, Palette};

pub(super) use ui_core::design::finished::MAX_FINISHED_RECOMMENDATIONS;
use ui_core::design::finished::{
    CARD_GAP, HEADER_HEIGHT, META_LINE_HEIGHT, TITLE_LINE_HEIGHT, RecommendationRow,
};

impl DetailView {
    pub(crate) fn playback_finished(&self, layout: PlayerLayout, cx: &Context<Self>) -> Div {
        let scale = cx.global::<ui_core::services::CurrentSettings>().0.scale();
        let cards = self.related_cards();
        let [width, height] = layout.stage();
        let fullscreen = layout.fullscreen();
        let sidebar_inset = layout.overlay_inset();
        let replay = Button::new("playback-replay")
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(white())
                    .hover(white().opacity(0.21))
                    .active(white().opacity(0.26)),
            )
            .h(ui::rem(HEADER_HEIGHT))
            .flex_none()
            .rounded(px(6.))
            .border_1()
            .border_color(white().opacity(0.18))
            .bg(white().opacity(0.14))
            .label("重播")
            .icon(IconName::RotateCcw)
            .on_click(cx.listener(|view, _, window, cx| {
                window.focus(&view.focus, cx);
                view.toggle(window, cx);
            }));
        let replay =
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(replay)
                .children(self.mode.season().and_then(|season| {
                    let next = season.work.next_season(season.episode().id)?;
                    let id = next.id;
                    Some(
                        Button::new("play-next-season")
                            .label("播放下一季")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(crate::SeasonEvent::Advance(id));
                            })),
                    )
                }));
        let overlay = div()
            .absolute()
            .inset_0()
            .pr(px(sidebar_inset))
            .bg(gpui_kit::black().opacity(0.78))
            .text_color(white())
            .flex()
            .items_center()
            .justify_center();
        if let Some(source) = ui_core::format::PartialSource::from_access(self.media.access()) {
            return overlay.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(div().font_weight(FontWeight::MEDIUM).child(source.ending()))
                    .child(div().text_sm().child(source.duration()))
                    .child(replay.child(self.partial_actions(cx))),
            );
        }
        let Some(RecommendationRow { count, card_width }) = RecommendationRow::fit(
            [(width - sidebar_inset) / scale, height / scale],
            fullscreen.is_some(),
            cards.len(),
        ) else {
            return overlay.child(replay);
        };
        overlay.child(
            div()
                .flex()
                .flex_col()
                .gap(ui::rem(CARD_GAP))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("相关推荐"))
                        .child(replay),
                )
                .child(
                    div().flex().gap(ui::rem(CARD_GAP)).children(
                        cards.iter().take(count).map(|card| {
                            finished_card(card, card_width * scale, scale, self.palette, cx)
                        }),
                    ),
                ),
        )
    }
}

fn finished_card(
    card: &VideoCard,
    card_width: f32,
    scale: f32,
    palette: Palette,
    cx: &Context<DetailView>,
) -> AnyElement {
    let target = card.clone();
    let play = card.clone();
    let video = VideoCardMenu::new(
        VideoLink {
            id: VideoId::Bv(card.bvid.clone()),
            part: None,
            start: None,
        },
        &card.title,
        card.cover.as_deref(),
        VideoCreator::known(card.owner_id, &card.owner),
    )
    .metrics(card.duration, card.views, None)
    .on_play(cx.listener(move |_, _, _, cx| {
        cx.emit(OpenRelated {
            card: play.clone(),
            action: RelatedAction::ContinueInPlayer,
        });
    }));
    let opener = video.window_opener();
    let views = card.views.map(ui::abbreviated_count);
    let metadata = match (card.owner.is_empty(), views) {
        (true, views) => views.unwrap_or_default(),
        (false, Some(views)) => format!("{} · {views}", card.owner),
        (false, None) => card.owner.clone(),
    };
    let element = div()
        .id(format!("after-play-{}", card.bvid))
        .w(px(card_width))
        .flex_none()
        .rounded(px(6.))
        .border_1()
        .border_color(white().opacity(0.08))
        .bg(rgb(0x121418).opacity(0.78))
        .overflow_hidden()
        .cursor_pointer()
        .focusable()
        .tab_stop(true)
        .role(gpui_kit::accesskit::Role::Button)
        .aria_label(format!("播放 {}", card.title))
        .hover(|card| card.bg(rgb(0x1e2128).opacity(0.88)).border_color(white().opacity(0.22)))
        .focus_visible(|card| card.border_color(white().opacity(0.7)))
        .child(
            div()
                .w_full()
                .h(px((card_width - 2.) / ui::player::ASPECT_RATIO))
                .child(ui::finished_recommendation_cover(card.cover.as_ref(), card.duration, palette)),
        )
        .child(
            div()
                .px_2()
                .py_1()
                .child(
                    div()
                        .h(ui::rem(2. * TITLE_LINE_HEIGHT))
                        .text_sm()
                        .line_height(ui::rem(TITLE_LINE_HEIGHT))
                        .line_clamp(2)
                        .child(card.title.clone()),
                )
                .child(
                    div()
                        .h(ui::rem(META_LINE_HEIGHT))
                        .text_xs()
                        .pr(ui::rem(20.))
                        .line_height(ui::rem(META_LINE_HEIGHT))
                        .text_color(white().opacity(0.66))
                        .truncate()
                        .child(metadata),
                ),
        )
        .on_click(cx.listener(move |_, event, window, cx| {
            if opener.handle_click(event, window, cx) {
                return;
            }
            cx.emit(OpenRelated {
                card: target.clone(),
                action: RelatedAction::ContinueInPlayer,
            });
        }));
    video.attach(element, scale, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommendation_row_fits_windowed_fullscreen_and_constrained_viewports() {
        let fullscreen = RecommendationRow::fit([1920., 1080.], true, 5).unwrap();
        assert_eq!(fullscreen.count, 3);
        assert_eq!(fullscreen.card_width * 3. + 2. * CARD_GAP, 744.);

        let windowed = RecommendationRow::fit([1920., 1080.], false, 3).unwrap();
        assert_eq!(windowed.count, 3);
        assert_eq!(windowed.card_width, 206.);

        let narrow = RecommendationRow::fit([440., 900.], true, 3).unwrap();
        assert_eq!(narrow.count, 2);
        assert_eq!(narrow.card_width * 2. + CARD_GAP, 400.);

        let short = RecommendationRow::fit([1280., 242.], true, 3).unwrap();
        assert_eq!(short.count, 3);
        assert_eq!(short.card_width, 192.);

        assert_eq!(RecommendationRow::fit([1920., 1080.], true, 1).unwrap().count, 1);
        for (viewport, count) in [([1920., 1080.], 0), ([160., 900.], 3), ([1280., 200.], 3)] {
            assert!(RecommendationRow::fit(viewport, true, count).is_none());
        }
    }
}
