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
pub use chat::*;

pub fn sidebar(width: f32, landscape: bool) -> Option<f32> {
    (landscape && width >= 820.).then(|| (width * 0.31).clamp(292., 480.))
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Follow {
    #[default]
    Hidden,
    Retry,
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
    pub area: Option<String>,
    pub popularity: Option<String>,
    pub watched: Option<String>,
    pub follow: Follow,
    pub info: RoomInfo,
    pub compact: bool,
    pub show_title: bool,
    pub expanded: bool,
    pub like: Option<String>,
    pub playback: bool,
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
    Share,
    CopyLink,
    CopyText,
    CopyRoom,
    Browser,
    Like,
    Details,
    Quality,
    Line,
    Fullscreen,
    Refresh,
    Dismiss,
    Related(bool),
    Open(NonZeroU64),
    OpenWindow(NonZeroU64, bool),
    CopyRelated(NonZeroU64, bool),
    FocusPlayerInput,
    PlayerSubmitted,
    Tab(Tab),
    Rank(usize),
    Toggle(Tool),
    Close,
    Retry,
    Send(String),
    SendEmote(String),
    Feedback(String),
    CancelReply,
    Select(u64),
    Clear,
    Save(u64),
    Message(MessageAction),
    AddShield(String, bool),
    RemoveKeyword(String),
    RemoveUser(NonZeroU64),
    AutoWear,
    Filter(usize),
    MedalDisplay(bool, bool),
    Wear(Option<NonZeroU64>),
    MoreMedals,
}

type Style = Memo<ControlStyle>;
trait Dispatch: Fn(Action) + Copy + 'static {}
impl<T: Fn(Action) + Copy + 'static> Dispatch for T {}

fn button(
    style: Style,
    label: impl IntoReactive<SharedString>,
    action: Action,
    send: impl Dispatch,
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
    let meta = [
        h.area,
        h.popularity.map(|s| format!("{s} 人气")),
        h.watched.map(|s| format!("{s} 看过")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let byline = UserCard::new(34., 14., 12.)
        .identity(
            UserCard::avatar(h.avatar, 34.),
            h.name,
            Some(caption(meta)),
            None,
            Some(UserCard::badge(h.status, ACCENT, 1., 1.)),
        )
        .flex_1()
        .when_some(h.space, |v, id| v.on_press(move || send(Action::Space(id))));
    let follow = match h.follow {
        Follow::Hidden => None,
        Follow::Retry => Some(button(style, "重试关注状态", Action::Follow, send)),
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
    let title = h.show_title.then(|| {
        text(h.title)
            .text_size(px(if h.compact { 14. } else { 17. }))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(INK)
            .number_of_lines(if h.compact { 1 } else { 2 })
    });
    let mut bar = view()
        .w_full()
        .flex_none()
        .gap(px(5.))
        .p(px(8.))
        .child(title);
    let mut identity = line().child(byline).child(follow);
    if h.compact {
        if h.share {
            identity = identity.child(button(style, "分享", Action::CopyLink, send));
        }
        return bar.child(identity);
    }
    let mut actions = line().flex_wrap();
    if let Some(label) = h.like {
        actions = actions.child(button(style, label, Action::Like, send));
    }
    if h.playback {
        actions = actions
            .child(button(style, "画质", Action::Quality, send))
            .child(button(style, "线路", Action::Line, send))
            .child(button(style, "全屏", Action::Fullscreen, send));
    }
    if h.share {
        let open = signal(false);
        let anchor = element_ref();
        let choose = move |action| {
            open.set(false);
            send(action)
        };
        actions = actions
            .child(
                controls::pill_button(
                    style,
                    Some(icons::SHARE),
                    "分享",
                    || false,
                    move || open.get(),
                    move || open.update(|v| *v = !*v),
                )
                .element_ref(&anchor),
            )
            .child(when(open, move || {
                sheet::anchored_popover(
                    anchor,
                    view()
                        .p(px(5.))
                        .child(button(style, "复制直播间链接", Action::CopyLink, choose))
                        .child(button(style, "复制分享文案", Action::CopyText, choose))
                        .child(button(style, "分享至站内私信", Action::Share, choose)),
                    || px(6.),
                    signal(None),
                    |_| {},
                    move || open.set(false),
                )
            }));
    }
    actions = actions.child(button(
        style,
        if h.expanded { "收起" } else { "详情" },
        Action::Details,
        send,
    ));
    bar = bar.child(
        line()
            .flex_wrap()
            .child(identity.min_w(px(215.)).flex_1())
            .child(actions),
    );
    if h.expanded {
        bar = bar.child(room_info(style, h.info, send, true));
    }
    bar
}

pub fn room_info(
    style: Style,
    info: RoomInfo,
    send: impl Fn(Action) + Copy + 'static,
    desktop: bool,
) -> View {
    let mut panel = view()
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
            line().flex_wrap().children(
                info.tags
                    .into_iter()
                    .map(|s| UserCard::badge(s, MUTED, 1., 1.)),
            ),
        );
    let mut actions = line().flex_wrap().child(
        info.room
            .map(|id| button(style, format!("房间 {id}"), Action::CopyRoom, send)),
    );
    if desktop {
        actions = actions
            .child(button(style, "复制直播间链接", Action::CopyLink, send))
            .child(button(style, "复制分享文案", Action::CopyText, send));
    }
    actions = actions
        .child(button(style, "重新连接", Action::Refresh, send))
        .child(button(style, "在浏览器中打开", Action::Browser, send));
    panel = panel.child(actions);
    panel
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
    pub window_actions: bool,
    pub nearby: String,
    pub following: bool,
    pub status: Option<String>,
    pub retry: bool,
    pub cards: Vec<RoomCard>,
}

pub fn related_strip(style: Style, model: Related, send: impl Fn(Action) + Copy + 'static) -> View {
    let following = model.following;
    let nearby = stored(model.nearby);
    let tabs = ScrollableTabs::new().view(
        style,
        move || vec![TabItem::new(nearby.get()), TabItem::new("关注在播")],
        move || usize::from(following),
        || None,
        move |i| send(Action::Related(i == 1)),
    );
    let mut body = view().w_full().gap(px(6.)).child(line().child(tabs));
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
        body = body.child(line().children(model.cards.into_iter().map(|card| {
            let cover = stored(card.cover);
            let id = card.id;
            let art = VideoCard::cover(
                view()
                    .size_full()
                    .child(VideoCard::image(
                        move || cover.get(),
                        || view().size_full().bg(CHROME),
                    ))
                    .child(card.online.map(|s| {
                        VideoCard::duration(s, || 1., rgb(0).opacity(0.64), rgb(0xffffff))
                    })),
                6.,
            );
            let tile = VideoCard::content(
                card.title.clone(),
                art,
                view()
                    .gap(px(3.))
                    .child(
                        text(card.title)
                            .number_of_lines(2)
                            .text_size(px(13.))
                            .text_color(INK),
                    )
                    .child(caption(card.streamer)),
            );
            let options = signal(false);
            let anchor = element_ref();
            let choose = move |action| {
                options.set(false);
                send(action)
            };
            let menu = when(options, move || {
                let mut body = view().p(px(5.)).gap(px(3.)).child(button(
                    style,
                    "进入直播间",
                    Action::Open(id),
                    choose,
                ));
                if model.window_actions {
                    body = body
                        .child(button(
                            style,
                            "在新窗口打开",
                            Action::OpenWindow(id, false),
                            choose,
                        ))
                        .child(button(
                            style,
                            "在独立窗口播放",
                            Action::OpenWindow(id, true),
                            choose,
                        ));
                }
                body = body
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
        })));
    }
    body
}

#[derive(Clone, PartialEq, Eq)]
pub enum PlaybackStatus {
    Loading(String),
    Offline,
    Failed(String),
}

pub fn playback_status(
    style: Style,
    status: PlaybackStatus,
    recovery: bool,
    send: impl Fn(Action) + Copy + 'static,
) -> View {
    let body = match status {
        PlaybackStatus::Loading(s) => Notice::Loading.panel(style, s, None),
        PlaybackStatus::Offline => Notice::Empty.panel(
            style,
            "直播间未开播",
            Some("主播开播后可在这里观看。".into()),
        ),
        PlaybackStatus::Failed(s) => Notice::Error.panel(style, "无法播放直播", Some(s)),
    };
    body.child(recovery.then(|| {
        line()
            .child(button(style, "刷新直播", Action::Refresh, send))
            .child(button(style, "关闭提示", Action::Dismiss, send))
    }))
}
