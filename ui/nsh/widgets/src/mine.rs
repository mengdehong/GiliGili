use crate::{
    UserCard,
    controls::{ButtonVariant, button},
    icons::*,
    library_list::flow,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlacklistTab {
    #[default]
    Local,
    Platform,
    Search,
}

pub fn blacklist_tabs(
    ctx: Memo<impl ControlContext>,
    active: BlacklistTab,
    press: impl Fn(BlacklistTab) + Copy + 'static,
) -> View {
    use BlacklistTab::*;
    flow().children(
        [(Local, "本地"), (Platform, "平台"), (Search, "仅搜索")].map(|(tab, label)| {
            button(
                ctx,
                None,
                label,
                ButtonVariant::Ghost,
                || false,
                move || active == tab,
                || true,
                move || press(tab),
            )
            .role(AccessibilityRole::Tab)
        }),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Favorites,
    Following,
    Blacklist,
}
pub fn shortcuts(
    ctx: Memo<impl ControlContext>,
    press: impl Fn(Shortcut) + Copy + 'static,
) -> View {
    flow().children(
        [
            (Shortcut::Favorites, SAVE, "收藏夹"),
            (Shortcut::Following, PROFILE, "我的关注"),
            (Shortcut::Blacklist, SHIELD, "黑名单"),
        ]
        .map(|(action, glyph, title)| {
            button(
                ctx,
                Some(glyph),
                title,
                ButtonVariant::Ghost,
                || false,
                || false,
                || true,
                move || press(action),
            )
        }),
    )
}
pub fn strip_heading(title: &'static str, size: f32, actions: impl IntoElement) -> View {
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
                    .child(label("查看全部", style.label, MUTED)),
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

#[derive(Clone, Copy, PartialEq)]
pub enum BlacklistAction {
    Tab(BlacklistTab),
    Add(BlacklistTab),
    Manage,
    Retry(BlacklistTab),
    Settings,
}
#[derive(PartialEq)]
pub struct Blacklist {
    pub tab: BlacklistTab,
    pub selecting: bool,
    pub busy: bool,
    pub can_add: bool,
    pub feedback: Option<String>,
}
impl Blacklist {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        input: impl IntoElement,
        tools: impl IntoElement,
        press: impl Fn(BlacklistAction) + Copy + 'static,
    ) -> View {
        let tab = self.tab;
        let managing = self.selecting;
        let busy = self.busy;
        let can_add = self.can_add;
        view()
            .w_full()
            .gap(px(6.))
            .child(
                flow()
                    .child(
                        text("黑名单")
                            .text_color(PRIMARY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(move || px(ctx.get().controls().typography.section)),
                    )
                    .child(blacklist_tabs(ctx, tab, move |t| {
                        press(BlacklistAction::Tab(t))
                    }))
                    .child(view().flex_1())
                    .child(input)
                    .child((tab != BlacklistTab::Platform).then(|| {
                        button(
                            ctx,
                            None,
                            "添加",
                            ButtonVariant::Primary,
                            || false,
                            || false,
                            move || can_add,
                            move || press(BlacklistAction::Add(tab)),
                        )
                    }))
                    .child(tools)
                    .child((tab == BlacklistTab::Local).then(|| {
                        button(
                            ctx,
                            None,
                            if managing { "完成" } else { "批量管理" },
                            ButtonVariant::Ghost,
                            || false,
                            move || managing,
                            move || !busy,
                            move || press(BlacklistAction::Manage),
                        )
                    })),
            )
            .child(self.feedback.clone().map(|message| {
                text(message)
                    .text_color(MUTED)
                    .text_size(move || px(ctx.get().controls().typography.meta))
            }))
    }
}

pub fn login(
    ctx: Memo<impl ControlContext>,
    first: bool,
    compact: bool,
    press: impl Fn() + 'static,
) -> View {
    let style = ctx.get_untracked().controls().typography;
    view()
        .w_full()
        .when(!compact, |v| v.flex_row())
        .items_center()
        .gap(px(12.))
        .p(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(tokens::BORDER)
        .bg(tokens::SURFACE)
        .child(UserCard::avatar(None, 32.))
        .child(
            view()
                .when(!compact, |v| v.flex_1())
                .min_w_0()
                .gap(px(4.))
                .child(
                    label("登录哔哩哔哩", style.section, PRIMARY).font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text(if first {
                        "同步观看进度、稍后再看和收藏。"
                    } else {
                        "查看主账号的稍后再看和收藏。"
                    })
                    .text_size(px(style.label))
                    .text_color(MUTED),
                ),
        )
        .child(button(
            ctx,
            None,
            "登录主账号",
            ButtonVariant::Primary,
            || false,
            || false,
            || true,
            press,
        ))
}

pub fn offline_tabs(
    ctx: Memo<impl ControlContext>,
    counts: [usize; 2],
    queue: bool,
    press: impl Fn(bool) + Copy + 'static,
) -> View {
    flow().children(
        ["已缓存", "下载任务"]
            .into_iter()
            .zip(counts)
            .enumerate()
            .map(|(i, (title, count))| {
                button(
                    ctx,
                    None,
                    format!("{title} · {count}"),
                    ButtonVariant::Ghost,
                    || false,
                    move || queue == (i == 1),
                    || true,
                    move || press(i == 1),
                )
                .role(AccessibilityRole::Tab)
            }),
    )
}

#[derive(Clone, Copy, PartialEq)]
pub enum TaskAction {
    Activate,
    Delete,
    CopyLink,
    CopyId,
    Toggle,
}

#[derive(Clone, Default, PartialEq)]
pub struct TaskItem {
    pub row: crate::downloads::TaskRow,
    pub selected: Option<bool>,
    pub error: Option<String>,
}

pub fn download_tasks<K: Clone + Eq + std::hash::Hash + 'static>(
    ctx: Memo<impl ControlContext>,
    rows: Signal<Vec<(K, TaskItem)>>,
    version: Signal<u64>,
    format: fn(u64) -> String,
    press: impl Fn(K, TaskAction) + Copy + 'static,
) -> View {
    use crate::downloads::{self, RowAction};
    let handle = element_ref();
    let width = signal(0.);
    effect(move || {
        version.get();
        handle.scroll_to_offset(px(0.), false);
    });
    let key = move |index: usize| rows.with(|rows| rows.get(index).map(|r| r.0.clone()));
    let tile = move |at: Position| {
        let anchor = element_ref();
        let menu = signal(None::<K>);
        let item = computed(move || {
            rows.with(|rows| {
                rows.get(at.index())
                    .map(|r| r.1.clone())
                    .unwrap_or_default()
            })
        });
        let data = computed(move || item.with(|i| i.row.clone()));
        let selected = move || item.with(|i| i.selected);
        let dispatch = move |action| {
            if let Some(k) = key(at.index()) {
                press(k, action);
            }
        };
        let action = move |action| match action {
            RowAction::Menu => menu.set(key(at.index())),
            RowAction::Primary => dispatch(TaskAction::Activate),
            RowAction::Delete => dispatch(TaskAction::Delete),
            RowAction::Folder => (),
        };
        view()
            .w_full()
            .element_ref(&anchor)
            .child(dynamic(move || {
                if let Some(checked) = selected() {
                    return button(
                        ctx,
                        None,
                        move || {
                            data.with(|r| {
                                format!("{} {}", if checked { "☑" } else { "☐" }, r.title)
                            })
                        },
                        ButtonVariant::Ghost,
                        || false,
                        move || checked,
                        || true,
                        move || dispatch(TaskAction::Toggle),
                    )
                    .w_full()
                    .min_w_0()
                    .justify_start()
                    .min_h(px(52.));
                }
                downloads::task_row(
                    ctx,
                    at,
                    data,
                    move || width.get(),
                    format,
                    |_| false,
                    action,
                )
            }))
            .child(dynamic(move || {
                item.with(|i| i.error.clone())
                    .map(|error| crate::status::Notice::Error.inline(ctx, error))
            }))
            .child(dynamic(move || {
                let target = menu.get()?;
                if Some(target.clone()) != key(at.index()) || selected().is_some() {
                    return None;
                }
                let dismiss = move || menu.set(None);
                let panel = view().children(
                    [
                        ("复制链接", TaskAction::CopyLink),
                        ("复制 BV 号", TaskAction::CopyId),
                        ("删除", TaskAction::Delete),
                    ]
                    .map(|(title, action)| {
                        let k = target.clone();
                        button(
                            ctx,
                            None,
                            title,
                            ButtonVariant::Ghost,
                            || false,
                            || false,
                            || true,
                            move || {
                                dismiss();
                                press(k.clone(), action)
                            },
                        )
                    }),
                );
                Some(crate::sheet::anchored_popover(
                    anchor,
                    panel,
                    || px(8.),
                    signal(None),
                    |_| {},
                    dismiss,
                ))
            }))
    };
    view()
        .size_full()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(downloads::tasks(
            ctx,
            handle,
            move || rows.with(Vec::len),
            key,
            tile,
            || {},
        ))
}
