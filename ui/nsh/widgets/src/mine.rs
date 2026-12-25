use crate::{
    UserCard,
    icons::*,
    tokens::{self, ACCENT, ControlContext, INK as PRIMARY, MUTED},
};
use nsh_core::prelude::*;
use std::num::NonZeroU64;
fn label(s: impl IntoReactive<SharedString>, size: f32, color: tokens::Tone) -> Text {
    text(s)
        .text_size(px(size))
        .text_color(color)
        .number_of_lines(1)
}
#[derive(Clone, Default, PartialEq)]
pub struct User {
    pub id: Option<NonZeroU64>,
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<u32>,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub vip: bool,
    pub coins: Option<String>,
    pub bcoins: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rail {
    History,
    Later,
    Coins,
    Likes,
    Downloads,
}
impl Rail {
    pub fn name(self) -> &'static str {
        match self {
            Self::History => "history",
            Self::Later => "later",
            Self::Coins => "coins",
            Self::Likes => "likes",
            Self::Downloads => "downloads",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::History => "继续观看",
            Self::Later => "稍后再看",
            Self::Coins => "最近投币",
            Self::Likes => "最近点赞",
            Self::Downloads => "离线缓存",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Media,
    AllReactions,
    AllFolders,
    AllFollowing,
    Folder(NonZeroU64),
    Creator(NonZeroU64),
    Account,
    Messages,
    Settings,
    Favorites,
    Space,
    Cloud,
    PlayLater,
    Section(Rail),
    Video(Rail, usize),
}
use Entry::*;

impl Entry {
    pub fn id(self) -> String {
        let key = match self {
            Media => "media",
            AllReactions => "all-reactions",
            AllFolders => "all-folders",
            AllFollowing => "all-following",
            Folder(id) => return format!("mine-folder-{id}"),
            Creator(id) => return format!("mine-creator-{id}"),
            Account => "account",
            Messages => "messages",
            Settings => "settings",
            Favorites => "favorites",
            Space => "space",
            Cloud => "cloud",
            PlayLater => "play-later",
            Section(rail) => rail.name(),
            Video(rail, i) => return format!("mine-{}-{i}", rail.name()),
        };
        format!("mine-{key}")
    }
}

pub fn header(
    user: Signal<User>,
    unread: Memo<u64>,
    secure: bool,
    button: impl Fn(Entry, View, &'static str) -> View + Copy + 'static,
) -> impl IntoElement {
    let signed_in = move || user.with(|profile| profile.id.is_some());
    dynamic(move || {
        let guest = secure && !signed_in();
        let bar = view()
            .w_full()
            .h(px(if guest { 50. } else { 68. }))
            .flex_row()
            .items_center()
            .px(px(8.))
            .child(if secure && !guest {
                button(
                    Account,
                    view()
                        .flex_1()
                        .min_w_0()
                        .h(px(64.))
                        .flex_row()
                        .items_center()
                        .px(px(4.))
                        .gap(px(8.))
                        .child(dynamic(move || {
                            UserCard::avatar(user.get().avatar, 42.).into_element()
                        }))
                        .child(
                            view()
                                .flex_1()
                                .min_w_0()
                                .gap(px(3.))
                                .child(
                                    label(
                                        move || {
                                            user.with(|profile| {
                                                if profile.name.is_empty() {
                                                    "账号".into()
                                                } else {
                                                    profile.name.clone()
                                                }
                                            })
                                        },
                                        16.,
                                        tokens::INK,
                                    )
                                    .font_weight(FontWeight::MEDIUM),
                                )
                                .child(when(signed_in, move || {
                                    label(
                                        move || {
                                            user.with(|profile| {
                                                profile.level.map_or_else(
                                                    || "切换账号".to_owned(),
                                                    |level| format!("LV{level}  ·  切换账号"),
                                                )
                                            })
                                        },
                                        11.,
                                        MUTED,
                                    )
                                })),
                        ),
                    "登录或管理账号",
                )
            } else {
                view().flex_1()
            })
            .child(when(signed_in, move || {
                button(
                    Space,
                    view()
                        .min_w(px(44.))
                        .h(px(44.))
                        .items_center()
                        .justify_center()
                        .child(label("空间", 13., MUTED)),
                    "个人空间",
                )
            }))
            .child(secure.then(|| {
                button(
                    Favorites,
                    view()
                        .size(px(44.))
                        .items_center()
                        .justify_center()
                        .child(icon(SAVE, 20., || PRIMARY.rgba())),
                    "收藏夹",
                )
            }))
            .child(button(
                Messages,
                view()
                    .size(px(44.))
                    .items_center()
                    .justify_center()
                    .child(icon(BELL, 20., || PRIMARY.rgba()))
                    .child(when(
                        move || unread.get() > 0,
                        || {
                            view()
                                .absolute()
                                .top(px(9.))
                                .right(px(9.))
                                .size(px(6.))
                                .rounded(px(3.))
                                .bg(tokens::ACCENT)
                        },
                    )),
                "消息",
            ))
            .child(button(
                Settings,
                view()
                    .size(px(44.))
                    .items_center()
                    .justify_center()
                    .child(icon(SETTINGS, 20., || PRIMARY.rgba())),
                "设置",
            ));
        let mut root = view().w_full().child(bar);
        if guest {
            root = root.child(
                view().px(px(14.)).pb(px(12.)).child(
                    view()
                        .bg(tokens::SURFACE)
                        .rounded(px(9.))
                        .border_1()
                        .border_color(tokens::hairline)
                        .child(button(
                            Account,
                            view()
                                .w_full()
                                .min_h(px(76.))
                                .p(px(12.))
                                .flex_row()
                                .items_center()
                                .gap(px(9.))
                                .child(UserCard::avatar(None, 38.))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(4.))
                                        .child(
                                            label("登录哔哩哔哩", 16., PRIMARY)
                                                .font_weight(FontWeight::MEDIUM),
                                        )
                                        .child(
                                            text("同步观看进度、稍后再看与收藏")
                                                .text_size(px(12.))
                                                .text_color(MUTED)
                                                .number_of_lines(2),
                                        ),
                                )
                                .child(
                                    view()
                                        .px(px(14.))
                                        .h(px(32.))
                                        .justify_center()
                                        .rounded(px(6.))
                                        .bg(ACCENT)
                                        .child(label("登录", 14., tokens::ON_ACCENT)),
                                ),
                            "登录哔哩哔哩",
                        )),
                ),
            );
        }
        root
    })
    .into_element()
}

pub fn account_strip(
    ctx: Memo<impl ControlContext>,
    user: Signal<User>,
    width: impl Fn() -> f32 + Copy + 'static,
    format_count: fn(u64) -> String,
) -> View {
    let scale = ctx.get_untracked().controls().typography;
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .p(px(10.))
        .child(dynamic(move || {
            UserCard::avatar(
                user.get().avatar,
                if ctx.get().controls().layout == tokens::ControlLayout::Tv {
                    48.
                } else {
                    40.
                },
            )
            .into_element()
        }))
        .child(dynamic(move || {
            let profile = user.get();
            if profile.id.is_none() {
                return view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(label(
                                if profile.name == "登录" {
                                    "登录哔哩哔哩".to_string()
                                } else if profile.name.is_empty() {
                                    "正在读取主账号…".into()
                                } else {
                                    profile.name
                                },
                                scale.section,
                                tokens::INK,
                            ))
                            .child(when(
                                move || width() >= 520.,
                                move || {
                                    label(
                                        "同步观看进度、稍后再看和收藏。",
                                        scale.meta,
                                        tokens::MUTED,
                                    )
                                },
                            )),
                    )
                    .child(
                        label("登录主账号", scale.label, tokens::ON_ACCENT)
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(5.))
                            .bg(tokens::ACCENT),
                    );
            }
            let details = [
                profile
                    .following
                    .map(|v| format!("{} 关注", format_count(v))),
                profile
                    .followers
                    .map(|v| format!("{} 粉丝", format_count(v))),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("   ");
            view()
                .flex_1()
                .min_w_0()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    text(profile.name)
                        .flex_shrink(1.)
                        .min_w_0()
                        .text_size(px(scale.section))
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::MEDIUM)
                        .number_of_lines(1),
                )
                .child(icon(CHEVRON_DOWN, 14., || tokens::MUTED.rgba()))
                .child(
                    profile
                        .level
                        .map(|v| label(format!("LV{v}"), scale.meta, tokens::ACCENT)),
                )
                .child(
                    profile
                        .vip
                        .then(|| label("大会员", scale.meta, tokens::ACCENT)),
                )
                .child(profile.coins.map(|coin| {
                    when(
                        move || width() >= 600.,
                        move || label(format!("硬币 {coin}"), scale.meta, tokens::MUTED),
                    )
                }))
                .child(view().flex_1())
                .child(when(
                    move || width() >= 690.,
                    move || label(details.clone(), scale.label, tokens::MUTED),
                ))
                .child(icon(MORE_HORIZ, 16., || tokens::MUTED.rgba()))
        }))
}

pub fn strips(later: bool, reaction: Option<Rail>, downloads: bool) -> Vec<Rail> {
    [
        Some(Rail::History),
        later.then_some(Rail::Later),
        reaction.filter(|r| matches!(r, Rail::Likes | Rail::Coins)),
        downloads.then_some(Rail::Downloads),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn strip_heading(title: &'static str, size: f32, actions: impl IntoElement) -> View {
    crate::MediaRail::heading(
        label(title, size, PRIMARY).font_weight(FontWeight::MEDIUM),
        actions,
        6.,
    )
}
pub fn strip_empty(rail: Rail, title: &'static str, size: f32) -> View {
    let glyph = match rail {
        Rail::History => HISTORY,
        Rail::Downloads => DOWNLOAD,
        _ => CLOCK,
    };
    view()
        .test_id(&format!("mine-empty-{}", rail.name()))
        .h(px(64.))
        .flex_row()
        .items_center()
        .px(px(16.))
        .gap(px(12.))
        .bg(tokens::SURFACE)
        .border_1()
        .border_color(tokens::hairline)
        .rounded(px(6.))
        .child(icon(glyph, 22., || MUTED.rgba()))
        .child(label(title, size, PRIMARY))
}

#[derive(Clone, Default, PartialEq)]
pub struct Preview {
    pub folders: Vec<(NonZeroU64, String, u64)>,
    pub following: Vec<(NonZeroU64, String, Option<String>)>,
}
impl Preview {
    pub const LIMIT: usize = 10;
    pub fn lines(&self) -> Vec<Vec<Entry>> {
        let mut lines = vec![];
        if !self.folders.is_empty() {
            lines.push(
                self.folders
                    .iter()
                    .map(|(id, ..)| Folder(*id))
                    .chain([AllFolders])
                    .collect(),
            );
        }
        if !self.following.is_empty() {
            lines.push(
                self.following
                    .iter()
                    .map(|(id, ..)| Creator(*id))
                    .chain([AllFollowing])
                    .collect(),
            );
        }
        lines
    }
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        wrap: impl Fn(Entry, View, String) -> View + Copy + 'static,
    ) -> View {
        let style = ctx.get_untracked().controls().typography;
        let section = |title: &'static str, all: Entry, items: Vec<View>| {
            let more = wrap(
                all,
                view()
                    .h(px(style.body * 2.5))
                    .justify_center()
                    .px(px(8.))
                    .flex_row()
                    .items_center()
                    .gap(px(3.))
                    .child(label("查看全部", style.label, MUTED))
                    .child(icon(crate::icons::CHEVRON_RIGHT, 12., || MUTED.rgba())),
                format!("{title} 查看全部"),
            );
            view()
                .w_full()
                .gap(px(4.))
                .child(strip_heading(title, style.section, more))
                .child(
                    scroll()
                        .horizontal()
                        .w_full()
                        .scrollbar(false)
                        .h(px(style.body * 4.6))
                        .child(crate::MediaRail::strip(8., items)),
                )
        };
        let tile = || {
            view()
                .w(px(style.body * 11.))
                .h(px(style.body * 4.4))
                .flex_row()
                .items_center()
                .px(px(10.))
                .gap(px(8.))
                .border_1()
                .border_color(tokens::BORDER)
                .rounded(px(6.))
        };
        view()
            .w_full()
            .gap(px(12.))
            .child((!self.folders.is_empty()).then(|| {
                section(
                    "收藏夹",
                    AllFolders,
                    self.folders
                        .iter()
                        .map(|(id, name, count)| {
                            wrap(
                                Folder(*id),
                                tile()
                                    .child(icon(SAVE, style.section, || ACCENT.rgba()))
                                    .child(
                                        view()
                                            .flex_1()
                                            .min_w_0()
                                            .child(label(name.clone(), style.body, PRIMARY))
                                            .child(label(
                                                format!("{count} 个视频"),
                                                style.meta,
                                                MUTED,
                                            )),
                                    ),
                                name.clone(),
                            )
                        })
                        .collect(),
                )
            }))
            .child((!self.following.is_empty()).then(|| {
                section(
                    "我的关注",
                    AllFollowing,
                    self.following
                        .iter()
                        .map(|(id, name, avatar)| {
                            wrap(
                                Creator(*id),
                                tile()
                                    .child(UserCard::avatar(avatar.clone(), style.body * 2.6))
                                    .child(
                                        label(name.clone(), style.body, PRIMARY).flex_1().min_w_0(),
                                    ),
                                name.clone(),
                            )
                        })
                        .collect(),
                )
            }))
    }
}
