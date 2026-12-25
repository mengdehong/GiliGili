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
    pub vip: bool,
    pub verified: Option<String>,
}
impl Identity {
    pub fn view(
        &self,
        scale: f32,
        details: impl IntoElement,
        live: Option<impl IntoElement>,
    ) -> View {
        let white = rgb(0xf7f7f8);
        let badge = |s: String, color| {
            view()
                .rounded(px(4.))
                .bg(rgb(0).opacity(0.46))
                .px(px(4. * scale))
                .child(
                    text(s)
                        .text_size(px(11. * scale))
                        .text_color(color)
                        .font_weight(FontWeight::SEMIBOLD)
                        .number_of_lines(1),
                )
        };
        view()
            .flex_row()
            .min_w_0()
            .items_center()
            .gap(px(12. * scale))
            .child(UserCard::avatar(self.avatar.clone(), 56. * scale))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4. * scale))
                    .child(
                        view()
                            .flex_row()
                            .min_w_0()
                            .items_center()
                            .gap(px(6. * scale))
                            .child(
                                text(self.name.clone())
                                    .min_w_0()
                                    .flex_shrink(1.)
                                    .text_size(px(17. * scale))
                                    .font_weight(FontWeight::MEDIUM)
                                    .number_of_lines(1)
                                    .text_color(white)
                                    .test_id("creator-name"),
                            )
                            .children(
                                self.level
                                    .map(|level| badge(format!("LV{level}"), rgb(0xffce70))),
                            )
                            .children(self.vip.then(|| badge("大会员".into(), rgb(0xff91b6))))
                            .children(self.verified.clone().map(|s| badge(s, white)))
                            .children(live),
                    )
                    .child(details),
            )
    }
}

pub fn backdrop(url: Option<String>, narrow: bool) -> View {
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
pub fn profile(narrow: bool, identity: View, actions: View) -> View {
    view()
        .w_full()
        .px(px(16.))
        .pb(px(12.))
        .gap(px(4.))
        .when(!narrow, |v| v.flex_row().items_center())
        .child(identity.when(!narrow, |v| v.flex_1()))
        .child(actions)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Follow,
    Whisper,
    Block,
}
impl Action {
    pub fn view(
        self,
        ctx: Memo<impl ControlContext>,
        active: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let caption = match (self, active) {
            (Self::Follow, false) => "关注",
            (Self::Follow, true) => "已关注",
            (Self::Whisper, _) => "私信",
            (Self::Block, false) => "拉黑",
            (Self::Block, true) => "解除拉黑",
        };
        button(
            ctx,
            None,
            caption,
            if self == Self::Follow && !active {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Ghost
            },
            focused,
            move || active,
            || true,
            press,
        )
    }
}

#[derive(PartialEq)]
pub struct Collection {
    pub title: String,
    pub description: String,
    pub uploads: bool,
    pub menu: bool,
    pub scale: f32,
}
impl Collection {
    pub fn view(&self, cover: Option<impl IntoElement>, rich: Option<impl IntoElement>) -> View {
        let scale = self.scale;
        let labels = view()
            .min_w_0()
            .gap(px(4. * scale))
            .p(px(if self.uploads {
                7. * scale
            } else {
                10. * scale
            }))
            .when(self.menu, |v| v.pr(px(24. * scale)))
            .children(rich.is_none().then(|| {
                text(self.title.clone())
                    .text_size(px(13. * scale))
                    .text_color(tokens::INK)
                    .font_weight(FontWeight::SEMIBOLD)
                    .number_of_lines(2)
            }))
            .children(rich)
            .children((!self.description.is_empty()).then(|| {
                text(self.description.clone())
                    .text_color(tokens::MUTED)
                    .text_size(px(12. * scale))
                    .number_of_lines(3)
            }));
        crate::VideoCard::content(self.title.clone(), view().w_full().children(cover), labels)
    }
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
