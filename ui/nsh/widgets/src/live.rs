use crate::{
    UserCard, VideoCard,
    controls::{self, ButtonVariant},
    sheet,
    status::Notice,
    tabs::{ScrollableTabs, TabItem},
    tokens::*,
};
use nsh_core::prelude::*;
use std::num::NonZeroU64;

#[path = "live_chat.rs"]
mod chat;
#[path = "emote_picker.rs"]
mod emote_picker;
pub use chat::*;

pub fn sidebar(width: f32, landscape: bool) -> Option<f32> {
    (landscape && width >= 820.).then(|| (width * 0.31).clamp(292., 480.))
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Follow {
    #[default]
    Hidden,
    Available {
        following: bool,
        busy: bool,
    },
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct Header {
    pub title: String,
    pub name: String,
    pub avatar: Option<String>,
    pub space: Option<NonZeroU64>,
    pub status: String,
    pub area: String,
    pub follow: Follow,
    pub share: bool,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct RoomInfo {
    pub title: String,
    pub room: Option<NonZeroU64>,
    pub description: String,
    pub tags: Vec<String>,
    pub notice: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    Follow,
    Space(NonZeroU64),
    CopyLink,
    CopyRoom,
    Browser,
    Refresh,
    Related(bool),
    Open(NonZeroU64),
    CopyRelated(NonZeroU64, bool),
    Tab(Tab),
    Rank(usize),
    ToggleEmotes,
    Close,
    Retry,
    Send(String),
    SendEmote(String),
    Feedback(String),
}

type Style = Memo<ControlStyle>;

fn button(
    style: Style,
    label: impl IntoReactive<SharedString>,
    action: Action,
    send: impl Fn(Action) + Copy + 'static,
) -> View {
    controls::button(
        style,
        None,
        label,
        ButtonVariant::Ghost,
        || false,
        || false,
        || true,
        move || send(action.clone()),
    )
    .h(px(30.))
    .px(px(6.))
}

fn line() -> View {
    view().flex_row().items_center().gap(px(4.)).min_w_0()
}
fn caption(s: impl IntoReactive<SharedString>) -> Text {
    text(s)
        .text_color(MUTED)
        .text_size(px(12.))
        .number_of_lines(1)
}

pub fn anchor_bar(style: Style, h: Header, send: impl Fn(Action) + Copy + 'static) -> View {
    let follow = match h.follow {
        Follow::Hidden => None,
        Follow::Available { following, busy } => Some(
            UserCard::follow_button(
                style,
                move || following,
                move || busy,
                || true,
                move || send(Action::Follow),
            )
            .test_id("live-follow"),
        ),
    };
    let title = text(h.title)
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(INK)
        .number_of_lines(1);
    let byline = UserCard::new(34., 14., 12.)
        .identity(
            UserCard::avatar(h.avatar, 34.),
            h.name,
            Some(caption(h.area)),
            None,
            Some(UserCard::badge(h.status, ACCENT)),
        )
        .flex_1()
        .when_some(h.space, |v, id| v.on_press(move || send(Action::Space(id))));
    let mut identity = line().child(byline).child(follow);
    if h.share {
        identity = identity.child(button(style, "分享", Action::CopyLink, send));
    }
    view()
        .w_full()
        .flex_none()
        .gap(px(5.))
        .p(px(8.))
        .child(title)
        .child(identity)
}

fn room_info(style: Style, info: RoomInfo, send: impl Fn(Action) + Copy + 'static) -> View {
    let panel = view()
        .gap(px(6.))
        .p(px(8.))
        .bg(CHROME)
        .rounded(px(6.))
        .child(
            text(info.title)
                .text_color(INK)
                .text_size(px(15.))
                .font_weight(TITLE_WEIGHT),
        )
        .child(
            info.notice
                .map(|s| text(s).text_color(INK).text_size(px(14.))),
        )
        .child((!info.description.trim().is_empty()).then(|| {
            text(format!("主播简介\n{}", info.description))
                .text_color(MUTED)
                .text_size(px(13.))
        }))
        .child(
            line()
                .flex_wrap()
                .children(info.tags.into_iter().map(|s| UserCard::badge(s, MUTED))),
        );
    let actions = line()
        .flex_wrap()
        .child(
            info.room
                .map(|id| button(style, format!("房间 {id}"), Action::CopyRoom, send)),
        )
        .child(button(style, "重新连接", Action::Refresh, send))
        .child(button(style, "在浏览器中打开", Action::Browser, send));
    panel.child(actions)
}

#[derive(Clone, PartialEq, Eq)]
pub struct RoomCard {
    pub id: NonZeroU64,
    pub title: String,
    pub cover: Option<String>,
    pub streamer: String,
    pub online: Option<String>,
}
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Related {
    pub nearby: String,
    pub following: bool,
    pub status: Option<String>,
    pub retry: bool,
    pub cards: Vec<RoomCard>,
}

fn related_strip(style: Style, model: Related, send: impl Fn(Action) + Copy + 'static) -> View {
    let following = model.following;
    let nearby = stored(model.nearby);
    let tabs = ScrollableTabs::new().view(
        style,
        move || vec![TabItem::new(nearby.get()), TabItem::new("关注在播")],
        move || usize::from(following),
        || None,
        move |i| send(Action::Related(i == 1)),
    );
    let mut body = view()
        .w_full()
        .flex_none()
        .gap(px(6.))
        .child(line().child(tabs));
    if let Some(status) = model.status {
        body = body.child(
            line().child(Notice::Empty.inline(style, status)).child(
                model
                    .retry
                    .then(|| button(style, "重试", Action::Related(following), send)),
            ),
        );
    }
    if !model.cards.is_empty() {
        body = body.child(
            line()
                .items_start()
                .flex_none()
                .children(model.cards.into_iter().map(|card| {
                    let cover = stored(card.cover);
                    let id = card.id;
                    let art = view()
                        .w_full()
                        .overflow_hidden()
                        .rounded(px(6.))
                        .child(view().w_full().aspect_ratio(16. / 9.))
                        .child(VideoCard::image(
                            move || cover.get(),
                            || view().size_full().bg(CHROME),
                        ))
                        .child(card.online.map(|s| {
                            VideoCard::duration(s, || 1., rgb(0).opacity(0.64), rgb(0xffffff))
                        }));
                    let tile = VideoCard::content(
                        card.title.clone(),
                        art.flex_none(),
                        view()
                            .flex_none()
                            .pt(px(4.))
                            .gap(px(3.))
                            .child(
                                text(card.title)
                                    .number_of_lines(2)
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .text_color(INK),
                            )
                            .child(
                                caption(card.streamer)
                                    .text_size(px(12.))
                                    .line_height(px(16.)),
                            ),
                    );
                    let options = signal(false);
                    let anchor = element_ref();
                    let choose = move |action| {
                        options.set(false);
                        send(action)
                    };
                    let menu = when(options, move || {
                        let body = view()
                            .p(px(5.))
                            .gap(px(3.))
                            .child(button(style, "进入直播间", Action::Open(id), choose))
                            .child(button(
                                style,
                                "复制直播间链接",
                                Action::CopyRelated(id, false),
                                choose,
                            ))
                            .child(button(
                                style,
                                "复制房间号",
                                Action::CopyRelated(id, true),
                                choose,
                            ));
                        sheet::anchored_popover(
                            anchor,
                            body,
                            || px(6.),
                            signal(None),
                            |_| {},
                            move || options.set(false),
                        )
                    });
                    VideoCard::interactive(
                        tile,
                        || false,
                        transparent,
                        move || send(Action::Open(id)),
                        move || options.set(true),
                    )
                    .element_ref(&anchor)
                    .child(menu)
                    .flex_1()
                })),
        );
    }
    body
}
