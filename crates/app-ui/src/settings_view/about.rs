use gpui_kit::{
    App, Div, FontWeight,
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
    },
    div, img,
    prelude::*,
    rems,
};

use crate::{
    APP_NAME, REPOSITORY_URL,
    ui::{
        icons::APP_LOGO,
        settings::{LABEL_SIZE, hint, row_inset},
    },
};

use super::choices;

const SUPPORT_TEXT: &str = "如果觉得好用，求个免费的 Star 支持～";
const STAR_BUTTON: &str = "repository-star";
const FEEDBACK: &str = "问题反馈";
pub(super) const SUPPORT_KEYWORDS: [&str; 3] = [SUPPORT_TEXT, "GitHub Star", FEEDBACK];

pub(super) fn logo() -> impl IntoElement {
    img(APP_LOGO).size_8().flex_none()
}

pub(super) fn identity(version: String, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(LABEL_SIZE)
        .font_weight(FontWeight::SEMIBOLD)
        .child(APP_NAME)
        .child(
            div()
                .px_1p5()
                .rounded_sm()
                .bg(cx.theme().muted)
                .text_color(cx.theme().muted_foreground)
                .text_xs()
                .child(version),
        )
}

pub(super) fn repository_footer(cx: &App) -> Div {
    let star = div()
        .relative()
        .size_3()
        .flex_none()
        .child(
            div()
                .id("star-outline")
                .absolute()
                .inset_0()
                .group_hover(STAR_BUTTON, |icon| icon.opacity(0.))
                .child(Icon::new(IconName::Star).size_3()),
        )
        .child(
            div()
                .id("star-filled")
                .absolute()
                .inset_0()
                .opacity(0.)
                .group_hover(STAR_BUTTON, |icon| icon.opacity(1.))
                .child(
                    Icon::default()
                        .path("icons/star-fill.svg")
                        .size_3()
                        .text_color(cx.theme().warning),
                ),
        );
    let actions = choices([
        Button::new("repository-issues")
            .secondary()
            .outline()
            .small()
            .label(FEEDBACK)
            .child(IconName::ExternalLink)
            .on_click(|_, _, cx| cx.open_url(&format!("{REPOSITORY_URL}/issues"))),
        Button::new(STAR_BUTTON)
            .secondary()
            .outline()
            .small()
            .group(STAR_BUTTON)
            .accessibility_label("在 GitHub 上点 Star")
            .child(star)
            .child("Star")
            .child(IconName::ExternalLink)
            .on_click(|_, _, cx| cx.open_url(REPOSITORY_URL)),
    ]);
    row_inset()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            hint(SUPPORT_TEXT, cx)
                .flex_1()
                .min_w(rems(12.))
                .max_w_full(),
        )
        .child(actions.ml_auto())
}
