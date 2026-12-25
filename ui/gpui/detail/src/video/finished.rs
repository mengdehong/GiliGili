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
use ui_kit::ui::{self, grid::Region};

pub(super) const MAX_FINISHED_RECOMMENDATIONS: usize = 3;
const CARD_GAP: f32 = 12.;
const WINDOWED_MAX_CARD_WIDTH: f32 = 206.;
const HEADER_HEIGHT: f32 = 32.;
const TITLE_LINE_HEIGHT: f32 = 17.;
const META_LINE_HEIGHT: f32 = 16.;

struct RecommendationRow {
    count: usize,
    card_width: f32,
}

impl RecommendationRow {
    fn fit([width, height]: [f32; 2], fullscreen: bool, available: usize) -> Option<Self> {
        const MIN_CARD_WIDTH: f32 = 128.;
        const FULLSCREEN_MAX_CARD_WIDTH: f32 = 240.;
        const VIEWPORT_INSETS: f32 = 40.;
        const VERTICAL_INSETS: f32 =
            HEADER_HEIGHT + CARD_GAP + 2. * TITLE_LINE_HEIGHT + META_LINE_HEIGHT + VIEWPORT_INSETS;

        let row_width = (width - VIEWPORT_INSETS).max(0.);
        let count = (((row_width + CARD_GAP) / (MIN_CARD_WIDTH + CARD_GAP)) as usize)
            .min(MAX_FINISHED_RECOMMENDATIONS)
            .min(available);
        let width_limit = if fullscreen {
            FULLSCREEN_MAX_CARD_WIDTH
        } else {
            WINDOWED_MAX_CARD_WIDTH
        };
        let max_width = ((height - VERTICAL_INSETS) * ui::player::ASPECT_RATIO).min(width_limit);
        if count == 0 || max_width < MIN_CARD_WIDTH {
            return None;
        }
        let card_width = ((row_width - (count - 1) as f32 * CARD_GAP) / count as f32).min(max_width);
        Some(Self { count, card_width })
    }
}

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
        let overlay = div()
            .absolute()
            .inset_0()
            .pr(px(sidebar_inset))
            .bg(gpui_kit::black().opacity(0.78))
            .text_color(white())
            .flex()
            .items_center()
            .justify_center();
        let row = RecommendationRow::fit(
            [(width - sidebar_inset) / scale, height / scale],
            fullscreen.is_some(),
            cards.len(),
        );
        #[cfg(feature = "playback-test")]
        let overlay = {
            let replay_only = row.is_none();
            overlay.on_children_prepainted(move |bounds, _, cx| {
                if cx.has_global::<crate::playback_test::RelatedRows>() {
                    let sample = cx.global_mut::<crate::playback_test::RelatedRows>();
                    sample.overlay = bounds.first().copied();
                    if replay_only {
                        sample.replay = sample.overlay;
                    }
                }
            })
        };
        let Some(RecommendationRow { count, card_width }) = row else {
            return overlay.child(replay);
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("相关推荐"))
            .child(replay);
        #[cfg(feature = "playback-test")]
        let header = header.on_children_prepainted(|bounds, _, cx| {
            if cx.has_global::<crate::playback_test::RelatedRows>() {
                cx.global_mut::<crate::playback_test::RelatedRows>().replay = bounds.get(1).copied();
            }
        });
        let region = Region::new("finished-recommendations", cx);
        let width = card_width * scale;
        let cards = cards
            .iter()
            .take(count)
            .enumerate()
            .map(|(index, card)| self.finished_card(index, &region, card, width, scale, cx))
            .collect();
        overlay.child(
            div()
                .flex()
                .flex_col()
                .gap(ui::rem(CARD_GAP))
                .child(header)
                .child(FinishedRow { region, width, gap: CARD_GAP * scale, cards }),
        )
    }
}

#[derive(IntoElement)]
struct FinishedRow {
    region: Region,
    width: f32,
    gap: f32,
    cards: Vec<AnyElement>,
}

impl gpui_kit::RenderOnce for FinishedRow {
    fn render(self, window: &mut gpui_kit::Window, _: &mut gpui_kit::App) -> impl IntoElement {
        #[cfg(feature = "playback-test")]
        if self.region.is_reference() {
            return div().flex().gap(ui::rem(CARD_GAP)).children(self.cards);
        }
        let width = window.pixel_snap(px(self.width));
        let gap = window.pixel_snap(px(self.gap));
        let count = self.cards.len() as f32;
        div()
            .w(width * count + gap * (count - 1.))
            .flex_none()
            .child(self.region.rail(px(0.), width.into(), None, gap.into(), self.cards))
    }
}

fn metadata(card: &VideoCard) -> String {
    let views = card.views.map(ui::abbreviated_count);
    match (card.owner.is_empty(), views) {
        (true, views) => views.unwrap_or_default(),
        (false, Some(views)) => format!("{} · {views}", card.owner),
        (false, None) => card.owner.clone(),
    }
}

fn caption(title: AnyElement, metadata: AnyElement) -> Div {
    div()
        .px_2()
        .py_1()
        .child(
            div()
                .h(ui::rem(2. * TITLE_LINE_HEIGHT))
                .text_sm()
                .line_height(ui::rem(TITLE_LINE_HEIGHT))
                .line_clamp(2)
                .child(title),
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
        )
}

impl DetailView {
    fn finished_card(
        &self,
        index: usize,
        region: &Region,
        card: &VideoCard,
        card_width: f32,
        scale: f32,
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
        let (title, detail) = region.title(index).finished_labels(
            &card.title,
            metadata(card),
            [TITLE_LINE_HEIGHT, META_LINE_HEIGHT],
        );
        let id = format!("after-play-{}", card.bvid);
        let mut handles = self.tools.related_focus.borrow_mut();
        let focus = handles
            .entry((true, id.clone()))
            .or_insert_with(|| cx.focus_handle().tab_stop(true));
        let element = div()
            .id(id)
            .w(px(card_width))
            .flex_none()
            .rounded(px(6.))
            .border_1()
            .border_color(white().opacity(0.08))
            .bg(rgb(0x121418).opacity(0.78))
            .overflow_hidden()
            .cursor_pointer()
            .track_focus(focus)
            .tab_stop(true)
            .role(gpui_kit::accesskit::Role::Button)
            .aria_label(format!("播放 {}", card.title))
            .hover(|card| card.bg(rgb(0x1e2128).opacity(0.88)).border_color(white().opacity(0.22)))
            .focus_visible(|card| card.border_color(white().opacity(0.7)))
            .child(
                div()
                    .w_full()
                    .h(px((card_width - 2.) / ui::player::ASPECT_RATIO))
                    .child(ui::finished_recommendation_cover(
                        card.cover.as_ref(),
                        card.duration,
                        self.palette,
                    )),
            )
            .child(caption(title, detail))
            .on_click(cx.listener(move |_, event, window, cx| {
                if opener.handle_click(event, window, cx) {
                    return;
                }
                cx.emit(OpenRelated {
                    card: target.clone(),
                    action: RelatedAction::ContinueInPlayer,
                });
            }));
        #[cfg(feature = "playback-test")]
        let element = crate::playback_test::track_related(
            element,
            index,
            crate::playback_test::RelatedTarget::Finished(card.bvid.clone()),
            cx,
        );
        video.attach(element, scale, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_fullscreen_fits_three_cards_in_744_pixels() {
        let row = RecommendationRow::fit([1920., 1080.], true, 5).unwrap();
        assert_eq!(row.count, 3);
        assert_eq!(row.card_width * 3. + 2. * CARD_GAP, 744.);
    }

    #[test]
    fn windowed_cards_keep_their_original_width() {
        let row = RecommendationRow::fit([1920., 1080.], false, 3).unwrap();
        assert_eq!(row.count, 3);
        assert_eq!(row.card_width, 206.);
    }

    #[test]
    fn fullscreen_cards_fit_narrow_and_short_viewports() {
        let narrow = RecommendationRow::fit([440., 900.], true, 3).unwrap();
        assert_eq!(narrow.count, 2);
        assert_eq!(narrow.card_width * 2. + CARD_GAP, 400.);

        let short = RecommendationRow::fit([1280., 242.], true, 3).unwrap();
        assert_eq!(short.count, 3);
        assert_eq!(short.card_width, 192.);
    }

    #[test]
    fn fullscreen_omits_cards_when_missing_or_too_large_to_fit() {
        assert_eq!(RecommendationRow::fit([1920., 1080.], true, 1).unwrap().count, 1);
        assert!(RecommendationRow::fit([1920., 1080.], true, 0).is_none());
        assert!(RecommendationRow::fit([160., 900.], true, 3).is_none());
        assert!(RecommendationRow::fit([1280., 200.], true, 3).is_none());
    }
}
