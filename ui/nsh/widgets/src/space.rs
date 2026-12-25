use crate::{
    UserCard,
    controls::{ButtonVariant, button},
    tokens::{self, ControlContext},
};
use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<u8>,
}
impl Identity {
    pub fn view(&self, details: impl IntoElement) -> View {
        let white = rgb(0xf7f7f8);
        let badge = |s: String, color| {
            view()
                .rounded(px(4.))
                .bg(rgb(0).opacity(0.46))
                .px(px(4.))
                .child(
                    text(s)
                        .text_size(px(11.))
                        .text_color(color)
                        .font_weight(FontWeight::SEMIBOLD)
                        .number_of_lines(1),
                )
        };
        view()
            .flex_row()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .child(UserCard::avatar(self.avatar.clone(), 56.))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        view()
                            .flex_row()
                            .min_w_0()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                text(self.name.clone())
                                    .min_w_0()
                                    .flex_shrink(1.)
                                    .text_size(px(17.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .number_of_lines(1)
                                    .text_color(white)
                                    .test_id("creator-name"),
                            )
                            .children(
                                self.level
                                    .map(|level| badge(format!("LV{level}"), rgb(0xffce70))),
                            ),
                    )
                    .child(details),
            )
    }
}

fn backdrop(url: Option<String>, narrow: bool) -> View {
    view()
        .w_full()
        .rounded(px(tokens::radius::MD))
        .overflow_hidden()
        .bg(rgb(0x242631))
        .min_h(px(150.))
        .justify_end()
        .child(url.map(|s| {
            image(ImageSrc::from(s))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ResizeMode::Cover)
        }))
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_t()
                .gradient_from(rgb(tokens::player::SCRIM).opacity(0.83))
                .gradient_via(rgb(tokens::player::SCRIM).opacity(0.5))
                .gradient_via_position(Percentage(if narrow { 0.6 } else { 0.35 }))
                .gradient_to(tokens::transparent())
                .pointer_events(PointerEvents::None),
        )
}
pub fn banner(url: Option<String>, narrow: bool, identity: View, actions: View) -> View {
    backdrop(url, narrow).child(profile(narrow, identity, actions))
}
fn profile(narrow: bool, identity: View, actions: View) -> View {
    view()
        .w_full()
        .px(px(16.))
        .pb(px(12.))
        .gap(px(4.))
        .when(!narrow, |v| v.flex_row().items_center())
        .child(identity.when(!narrow, |v| v.flex_1()))
        .child(actions)
}

pub fn whisper_button(
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    button(
        ctx,
        None,
        "私信",
        ButtonVariant::Ghost,
        focused,
        || false,
        || true,
        press,
    )
}

#[derive(Default)]
pub struct Stats {
    pub following: Option<u64>,
    pub fans: Option<u64>,
    pub likes: Option<u64>,
}
impl Stats {
    pub fn summary(&self, sign: &str, format: impl Fn(u64) -> String) -> String {
        [
            (self.fans, "粉丝"),
            (self.following, "关注"),
            (self.likes, "获赞"),
        ]
        .into_iter()
        .filter_map(|(value, label)| value.map(|n| format!("{} {label}", format(n))))
        .chain((!sign.trim().is_empty()).then(|| sign.to_owned()))
        .collect::<Vec<_>>()
        .join("   ·   ")
    }
}
