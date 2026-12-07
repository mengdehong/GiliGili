use app_core::VideoCard;
use gpui_kit::{
    Context, Div, FontWeight, Stateful,
    assets::IconName,
    component::button::{Button, ButtonCustomVariant, ButtonVariants},
    div,
    prelude::*,
    px, rgb, white,
};

use super::{DetailView, OpenRelated};
use crate::ui::{self, Palette};

pub(super) const MAX_FINISHED_RECOMMENDATIONS: usize = 3;
const TITLE_LINE_HEIGHT: f32 = 17.;
const META_LINE_HEIGHT: f32 = 16.;

impl DetailView {
    pub(in crate::detail) fn playback_finished(&self, size: [f32; 2], cx: &Context<Self>) -> Div {
        const CARD_GAP: f32 = 12.;
        const MIN_CARD_WIDTH: f32 = 128.;
        const MAX_CARD_WIDTH: f32 = 206.;
        const HEADER_HEIGHT: f32 = 32.;
        const VERTICAL_INSETS: f32 =
            HEADER_HEIGHT + CARD_GAP + 2. * TITLE_LINE_HEIGHT + META_LINE_HEIGHT + 40.;
        let [width, height] = size;
        let row_width = (width - 40.).max(0.);
        let cards = self.related_cards();
        let count = ((((row_width + CARD_GAP) / (MIN_CARD_WIDTH + CARD_GAP)) as usize)
            .min(MAX_FINISHED_RECOMMENDATIONS))
        .min(cards.len());
        let replay = Button::new("playback-replay")
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(white().into())
                    .hover(white().opacity(0.21))
                    .active(white().opacity(0.26)),
            )
            .h(px(HEADER_HEIGHT))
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
            .bg(gpui_kit::black().opacity(0.78))
            .text_color(white())
            .flex()
            .items_center()
            .justify_center();
        let max_width = ((height - VERTICAL_INSETS) * ui::player::ASPECT_RATIO).min(MAX_CARD_WIDTH);
        if count == 0 || max_width < MIN_CARD_WIDTH {
            return overlay.child(replay);
        }
        let card_width =
            ((row_width - (count - 1) as f32 * CARD_GAP) / count as f32).min(max_width);
        overlay.child(
            div()
                .flex()
                .flex_col()
                .gap(px(CARD_GAP))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child("相关推荐"),
                        )
                        .child(replay),
                )
                .child(
                    div().flex().gap(px(CARD_GAP)).children(
                        cards
                            .iter()
                            .take(count)
                            .map(|card| finished_card(card, card_width, self.palette, cx)),
                    ),
                ),
        )
    }
}

fn finished_card(
    card: &VideoCard,
    card_width: f32,
    palette: Palette,
    cx: &Context<DetailView>,
) -> Stateful<Div> {
    let target = card.clone();
    let views = card.views.map(ui::abbreviated_count);
    let metadata = match (card.owner.is_empty(), views) {
        (true, views) => views.unwrap_or_default(),
        (false, Some(views)) => format!("{} · {views}", card.owner),
        (false, None) => card.owner.clone(),
    };
    div()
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
        .hover(|card| {
            card.bg(rgb(0x1e2128).opacity(0.88))
                .border_color(white().opacity(0.22))
        })
        .focus_visible(|card| card.border_color(white().opacity(0.7)))
        .child(
            div()
                .w_full()
                .h(px((card_width - 2.) / ui::player::ASPECT_RATIO))
                .child(ui::finished_recommendation_cover(
                    card.cover.as_ref(),
                    card.duration,
                    palette,
                )),
        )
        .child(
            div()
                .px_2()
                .py_1()
                .child(
                    div()
                        .h(px(2. * TITLE_LINE_HEIGHT))
                        .text_sm()
                        .line_height(px(TITLE_LINE_HEIGHT))
                        .line_clamp(2)
                        .child(card.title.clone()),
                )
                .child(
                    div()
                        .h(px(META_LINE_HEIGHT))
                        .text_xs()
                        .line_height(px(META_LINE_HEIGHT))
                        .text_color(white().opacity(0.66))
                        .truncate()
                        .child(metadata),
                ),
        )
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.emit(OpenRelated {
                card: target.clone(),
                play_now: true,
            });
        }))
}
