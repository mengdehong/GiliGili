use crate::{
    UserCard,
    controls::{ButtonVariant, button, selection},
    focus::{focus_chrome, reveal_focused},
    icons::*,
    library_list::flow,
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;
use std::num::NonZeroU64;
#[derive(Clone, PartialEq)]
pub struct Author {
    pub id: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
    pub room: Option<NonZeroU64>,
    pub has_update: bool,
}
pub fn following_strip(
    ctx: Memo<impl ControlContext>,
    large: bool,
    authors: &[Author],
    selected: Option<NonZeroU64>,
    focus: impl Fn(usize) -> bool + Copy + 'static,
    press: impl Fn(usize) + Copy + 'static,
) -> View {
    if !large {
        return view().w_full().h(px(82.)).child(
            scroll()
                .horizontal()
                .scrollbar(false)
                .w_full()
                .h(px(82.))
                .test_id("following-strip")
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .px(px(tokens::space::SM))
                        .children((0..=authors.len() + 1).map(move |index| {
                            let person = index.checked_sub(1).and_then(|i| authors.get(i));
                            let active = if index == 0 {
                                selected.is_none()
                            } else {
                                person.is_some_and(|a| Some(a.id) == selected)
                            };
                            let live = person.is_some_and(|a| a.room.is_some());
                            let update = person.is_some_and(|a| a.has_update);
                            let name = person.map_or_else(
                                || {
                                    if index == 0 {
                                        "全部".to_owned()
                                    } else {
                                        "全部关注".to_owned()
                                    }
                                },
                                |a| a.name.clone(),
                            );
                            let focused = move || focus(index);
                            let face = view()
                                .size(px(46.))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .border(px(2.))
                                .border_color(if live {
                                    tokens::ACCENT.rgba()
                                } else if active {
                                    tokens::INK.rgba().opacity(0.38)
                                } else {
                                    tokens::transparent()
                                })
                                .child(if let Some(author) = person {
                                    UserCard::avatar(author.avatar.clone(), 38.).into_element()
                                } else {
                                    icon(LIST, 23., || tokens::MUTED.rgba()).into_element()
                                })
                                .children(live.then(|| {
                                    view()
                                        .absolute()
                                        .bottom(px(-3.))
                                        .bg(tokens::ACCENT)
                                        .rounded(px(tokens::radius::SM))
                                        .px(px(4.))
                                        .child(
                                            text("直播中")
                                                .text_size(px(10.))
                                                .text_color(rgb(0xffffff)),
                                        )
                                }))
                                .children((!live && update).then(|| {
                                    view()
                                        .absolute()
                                        .right(px(0.))
                                        .top(px(0.))
                                        .size(px(7.))
                                        .rounded_full()
                                        .bg(rgb(0xe65360))
                                }));
                            let base = view()
                                .w(px(66.))
                                .h(px(78.))
                                .items_center()
                                .justify_center()
                                .gap(px(5.))
                                .test_id(&format!("following-{index}"))
                                .element_ref(&reveal_focused(ctx, focused))
                                .role(AccessibilityRole::Button)
                                .label(if live {
                                    format!("{name}，直播中")
                                } else if update {
                                    format!("{name}，有新动态")
                                } else {
                                    name.clone()
                                })
                                .accessibility_state(move || selection(active || focused()))
                                .on_press(move || {
                                    press(index);
                                })
                                .child(face)
                                .child(
                                    text(name)
                                        .text_size(px(12.))
                                        .text_color(if active {
                                            tokens::INK
                                        } else {
                                            tokens::MUTED
                                        })
                                        .number_of_lines(1)
                                        .max_w(px(62.)),
                                );
                            focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
                        })),
                ),
        );
    }
    let scale = ctx.get().controls().typography;
    let chip = move |i: usize, name: String, person: Option<&Author>, active: bool| {
        let focused = move || focus(i);
        let base = view()
            .test_id(&format!("following-{i}"))
            .h(px(
                if ctx.get_untracked().controls().layout == tokens::ControlLayout::Tv {
                    40.
                } else {
                    36.
                },
            ))
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .px(px(10.))
            .element_ref(&reveal_focused(ctx, focused))
            .role(AccessibilityRole::Button)
            .label(name.clone())
            .accessibility_state(move || selection(active || focused()))
            .on_press(move || {
                press(i);
            })
            .child(person.map(|person| {
                view()
                    .child(UserCard::avatar(person.avatar.clone(), scale.body * 1.55))
                    .child(person.has_update.then(|| {
                        view()
                            .absolute()
                            .top_0()
                            .right_0()
                            .size(px(7.))
                            .rounded_full()
                            .bg(rgb(0xe65360))
                    }))
            }))
            .child(
                text(name)
                    .max_w(px(132.))
                    .number_of_lines(1)
                    .text_color(tokens::INK)
                    .text_size(px(scale.label)),
            );
        focus_chrome(
            base.when(active, |v| v.bg(tokens::RAISED)),
            ctx,
            focused,
            || false,
            tokens::radius::SM,
        )
    };
    view()
        .test_id("following-strip")
        .px(px(12.))
        .h(px(52.))
        .flex_row()
        .items_center()
        .gap(px(4.))
        .child(chip(0, "全部动态".into(), None, selected.is_none()))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .mr(px(10.))
                .child(
                    scroll()
                        .horizontal()
                        .w_full()
                        .min_w_0()
                        .scrollbar(false)
                        .child(view().flex_row().gap(px(6.)).children(
                            authors.iter().enumerate().map(|(i, author)| {
                                chip(
                                    i + 1,
                                    author.name.clone(),
                                    Some(author),
                                    selected == Some(author.id),
                                )
                            }),
                        )),
                )
                .child(
                    view()
                        .absolute()
                        .right_0()
                        .top_0()
                        .bottom_0()
                        .w(px(32.))
                        .pointer_events(PointerEvents::None)
                        .bg_linear_to_r()
                        .gradient_from(move || tokens::BG.rgba().opacity(0.))
                        .gradient_to(move || tokens::BG.rgba()),
                ),
        )
        .child(chip(authors.len() + 1, "更多".into(), None, false))
        .child(view().w(px(1.)).h(px(16.)).bg(tokens::hairline))
        .child(chip(authors.len() + 2, "我的动态".into(), None, false))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Filter {
    Following(bool),
    Fans(bool),
}
impl Filter {
    pub fn labels(self) -> [&'static str; 2] {
        match self {
            Self::Following(_) => ["最近关注", "最常访问"],
            Self::Fans(_) => ["全部", "互相关注"],
        }
    }
    pub fn render(
        self,
        ctx: Memo<impl ControlContext>,
        busy: bool,
        press: impl Fn(Self) + Copy + 'static,
    ) -> View {
        flow().children(self.labels().into_iter().enumerate().map(|(i, title)| {
            let option = match self {
                Self::Following(_) => Self::Following(i == 1),
                Self::Fans(_) => Self::Fans(i == 1),
            };
            button(
                ctx,
                None,
                title,
                ButtonVariant::Ghost,
                || false,
                move || option == self,
                move || !busy,
                move || press(option),
            )
        }))
    }
}
pub fn connection_tabs(
    ctx: Memo<impl ControlContext>,
    fans: bool,
    counts: [Option<String>; 2],
    busy: bool,
    press: impl Fn(bool) + Copy + 'static,
) -> View {
    flow().children(["关注", "粉丝"].into_iter().zip(counts).enumerate().map(
        |(i, (title, count))| {
            let name = count.map_or_else(|| title.to_string(), |n| format!("{title} {n}"));
            button(
                ctx,
                None,
                name,
                ButtonVariant::Ghost,
                || false,
                move || fans == (i == 1),
                move || !busy,
                move || press(i == 1),
            )
            .role(AccessibilityRole::Tab)
        },
    ))
}
#[derive(Clone, Copy, PartialEq)]
pub enum ConnectionAction {
    Open,
    Follow,
    Unfollow,
    Group,
    Whisper,
    RemoveFan,
    Unblock,
    Unhide,
}
impl ConnectionAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "个人空间",
            Self::Follow => "关注",
            Self::Unfollow => "取消关注",
            Self::Group => "设置分组",
            Self::Whisper => "私信",
            Self::RemoveFan => "移除粉丝",
            Self::Unblock => "解除拉黑",
            Self::Unhide => "解除本地屏蔽",
        }
    }
}
pub fn follow_button(
    ctx: Memo<impl ControlContext>,
    following: impl Fn() -> bool + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn(ConnectionAction) + 'static,
) -> View {
    UserCard::follow_button(ctx, following, busy, enabled, move || {
        press(if following() {
            ConnectionAction::Unfollow
        } else {
            ConnectionAction::Follow
        })
    })
}

#[derive(Clone, PartialEq)]
pub struct ConnectionRow {
    pub name: String,
    pub avatar: Option<String>,
    pub signature: Option<String>,
    pub actions: Vec<ConnectionAction>,
    pub busy: bool,
}
impl ConnectionRow {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        press: impl Fn(ConnectionAction) + Copy + 'static,
    ) -> View {
        let style = ctx.get_untracked().controls().typography;
        let size = style.body * 2.7;
        let busy = self.busy;
        flow()
            .w_full()
            .child(
                UserCard::new(size, style.body, style.meta)
                    .identity(
                        UserCard::avatar(self.avatar.clone(), size),
                        self.name.clone(),
                        self.signature.clone().map(text),
                        None,
                        None::<View>,
                    )
                    .flex_1()
                    .on_press(move || press(ConnectionAction::Open)),
            )
            .children(self.actions.iter().copied().map(|action| {
                button(
                    ctx,
                    None,
                    action.label(),
                    ButtonVariant::Ghost,
                    || false,
                    || false,
                    move || !busy,
                    move || press(action),
                )
            }))
    }
}
pub fn profile_field(title: &'static str, scale: f32) -> View {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8. * scale))
        .px(px(14. * scale))
        .py(px(8. * scale))
        .child(
            text(title)
                .number_of_lines(1)
                .text_color(tokens::INK)
                .text_size(px(14. * scale))
                .w(px(68. * scale)),
        )
}
pub fn record(title: String, details: String, extra: Option<String>, scale: f32) -> View {
    view()
        .w_full()
        .p(px(12. * scale))
        .border_b_1()
        .border_color(tokens::hairline)
        .flex_row()
        .items_center()
        .gap(px(6. * scale))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .gap(px(4. * scale))
                .child(
                    text(title)
                        .text_color(tokens::INK)
                        .text_size(px(14. * scale)),
                )
                .child((!details.is_empty()).then(|| {
                    text(details)
                        .text_color(tokens::MUTED)
                        .text_size(px(13. * scale))
                })),
        )
        .child(extra.map(|value| {
            let color = if value.starts_with('-') {
                tokens::status::DANGER
            } else if value.starts_with('+') {
                tokens::ACCENT
            } else {
                tokens::MUTED
            };
            text(value).text_color(color).text_size(px(13. * scale))
        }))
}

#[derive(Default, Clone, PartialEq)]
pub struct ReviewRow {
    pub author: String,
    pub avatar: Option<String>,
    pub date: Option<String>,
    pub stars: Option<u8>,
    pub title: Option<String>,
    pub content: String,
    pub article: bool,
    pub images: bool,
    pub likes: Option<u64>,
}
impl ReviewRow {
    pub fn render(&self, s: f32) -> View {
        let stars = self.stars.filter(|n| (1..=5).contains(n)).map(|n| {
            view().label(format!("{n} 星")).child(
                text(format!(
                    "{}{}",
                    "★".repeat(n.into()),
                    "☆".repeat((5 - n).into())
                ))
                .text_color(tokens::status::WARNING)
                .text_size(px(16. * s)),
            )
        });
        view()
            .w_full()
            .gap(px(8. * s))
            .rounded(px(6. * s))
            .border_1()
            .border_color(tokens::BORDER)
            .bg(tokens::SURFACE)
            .p(px(14. * s))
            .child(
                flow()
                    .child(
                        self.avatar
                            .as_ref()
                            .map(|url| UserCard::avatar(Some(url.clone()), 24. * s)),
                    )
                    .child(
                        text(self.author.clone())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens::INK)
                            .text_size(px(14. * s))
                            .number_of_lines(1)
                            .min_w_0(),
                    )
                    .child(
                        self.date.clone().map(|date| {
                            text(date).text_color(tokens::MUTED).text_size(px(12. * s))
                        }),
                    )
                    .child(view().flex_1())
                    .child(stars),
            )
            .child(self.title.clone().map(|title| {
                text(title)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens::INK)
                    .text_size(px(16. * s))
            }))
            .child((!self.content.is_empty()).then(|| {
                let body = text(self.content.clone())
                    .text_size(px(14. * s))
                    .line_height(px(22. * s))
                    .text_color(tokens::INK);
                if self.article {
                    body.number_of_lines(3)
                } else {
                    body.selectable(true)
                }
            }))
            .child(self.article.then(|| {
                flow()
                    .child(self.likes.map(|n| {
                        text(format!("{n} 赞"))
                            .text_color(tokens::MUTED)
                            .text_size(px(12. * s))
                    }))
                    .child(self.images.then(|| {
                        text("含配图")
                            .text_color(tokens::MUTED)
                            .text_size(px(12. * s))
                    }))
                    .child(view().flex_1())
                    .child(
                        text("阅读全文 ›")
                            .text_color(tokens::ACCENT)
                            .text_size(px(13. * s)),
                    )
            }))
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum ReviewAction {
    Short(bool),
    Newest(bool),
    Refresh,
    Write,
    Score(u8),
    Share,
    Cancel,
    Save,
    Load(bool),
}
#[derive(PartialEq)]
pub struct ReviewEditor {
    pub score: Option<u8>,
    pub count: usize,
    pub limit: usize,
    pub share: Option<bool>,
    pub busy: bool,
}
#[derive(PartialEq)]
pub struct Reviews {
    pub title: String,
    pub rating: Option<(f32, Option<u64>)>,
    pub short: bool,
    pub total: Option<u64>,
    pub newest: bool,
    pub refresh: bool,
    pub write: (&'static str, bool),
    pub notice: Option<String>,
    pub editor: Option<ReviewEditor>,
    pub own: Option<ReviewRow>,
    pub own_error: Option<String>,
}
impl Reviews {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        s: f32,
        input: impl IntoElement,
        press: impl Fn(ReviewAction) + Copy + 'static,
    ) -> View {
        use ReviewAction as A;
        let control = move |name: String, action: A, selected: bool, enabled: bool| {
            button(
                ctx,
                None,
                name,
                if matches!(action, A::Write | A::Save) {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                },
                || false,
                move || selected,
                move || enabled,
                move || press(action),
            )
        };
        let tabs = ["长评", "短评"].into_iter().enumerate().map(|(i, name)| {
            let selected = self.short == (i == 1);
            let label = self
                .total
                .filter(|_| selected)
                .map_or_else(|| name.to_owned(), |count| format!("{name} {count}"));
            control(label, A::Short(i == 1), selected, true).role(AccessibilityRole::Tab)
        });
        let header = flow()
            .child(
                text(self.title.clone())
                    .text_color(tokens::INK)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(20. * s)),
            )
            .child(self.rating.map(|(score, count)| {
                flow()
                    .child(
                        text(format!("★ {score:.1}"))
                            .text_color(tokens::status::WARNING)
                            .text_size(px(17. * s)),
                    )
                    .child(count.map(|n| {
                        text(format!("· {n} 人评价"))
                            .text_color(tokens::MUTED)
                            .text_size(px(13. * s))
                    }))
            }))
            .child(view().flex_1())
            .child(control(self.write.0.into(), A::Write, false, self.write.1));
        let options = flow()
            .children(tabs)
            .child(view().flex_1())
            .child(control("默认".into(), A::Newest(false), !self.newest, true))
            .child(control("最新".into(), A::Newest(true), self.newest, true))
            .child(control("刷新".into(), A::Refresh, false, self.refresh));
        view()
            .w_full()
            .gap(px(12. * s))
            .child(header)
            .child(options)
            .child(crate::controls::divider())
            .child(
                self.notice
                    .clone()
                    .map(|value| text(value).text_color(tokens::MUTED).text_size(px(13. * s))),
            )
            .child(self.editor.as_ref().map(|draft| {
                let edit = draft.share.is_none();
                view()
                    .w_full()
                    .gap(px(8. * s))
                    .p(px(12. * s))
                    .border_1()
                    .border_color(tokens::BORDER)
                    .rounded(px(6. * s))
                    .child(
                        flow()
                            .child(
                                text(if edit { "编辑短评" } else { "写短评" })
                                    .text_color(tokens::INK),
                            )
                            .children((1..=5).map(|n| {
                                control(
                                    format!("{n} 星"),
                                    A::Score(n),
                                    draft.score == Some(n),
                                    !draft.busy,
                                )
                            })),
                    )
                    .child(input)
                    .child(
                        flow()
                            .child(
                                text(format!("{} / {}", draft.count, draft.limit))
                                    .text_color(if draft.count > draft.limit {
                                        tokens::status::DANGER
                                    } else {
                                        tokens::MUTED
                                    })
                                    .text_size(px(13. * s)),
                            )
                            .child(draft.share.map(|share| {
                                control("分享到动态".into(), A::Share, share, !draft.busy)
                            }))
                            .child(view().flex_1())
                            .child(control("取消".into(), A::Cancel, false, !draft.busy))
                            .child(control(
                                if draft.busy {
                                    "正在提交…"
                                } else if edit {
                                    "保存修改"
                                } else {
                                    "发布短评"
                                }
                                .into(),
                                A::Save,
                                false,
                                !draft.busy && draft.score.is_some() && draft.count <= draft.limit,
                            )),
                    )
            }))
            .child(self.own.as_ref().map(|own| own.render(s)))
            .child(
                self.own_error
                    .clone()
                    .map(|error| crate::status::Notice::Error.inline(ctx, error)),
            )
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum RelationAction {
    Tab(bool),
    Filter(Filter),
    Group(Option<i64>),
    Search,
    Manage,
    NewGroup,
    Move(i64, bool),
    Rename(i64),
    Delete(i64),
    User(NonZeroU64, ConnectionAction),
    Retry,
    RetryGroups,
    RetryStatus,
    RetryPage,
    Page(NonZeroU64),
    Save,
    Cancel,
    Assign(i64),
    Content(usize),
    Reason(usize),
    Hide,
}
#[derive(PartialEq)]
pub struct Connections {
    pub counts: [Option<String>; 2],
    pub fans: bool,
    pub filter: Option<Filter>,
    pub busy: bool,
}
impl Connections {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        native: impl IntoElement,
        manage: impl IntoElement,
        press: impl Fn(RelationAction) + Copy + 'static,
    ) -> View {
        flow()
            .child(connection_tabs(
                ctx,
                self.fans,
                self.counts.clone(),
                self.busy,
                move |fans| press(RelationAction::Tab(fans)),
            ))
            .child(view().flex_1())
            .child(native)
            .child(self.filter.map(|filter| {
                filter.render(ctx, self.busy, move |f| press(RelationAction::Filter(f)))
            }))
            .child(manage)
    }
}

#[derive(PartialEq)]
pub struct Groups {
    pub options: Vec<(i64, String)>,
    pub selected: Option<i64>,
    pub search: Option<String>,
    pub frequent: bool,
    pub managing: bool,
    pub busy: bool,
}
impl Groups {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        input: impl IntoElement,
        press: impl Fn(RelationAction) + Copy + 'static,
    ) -> View {
        use RelationAction as A;
        let busy = self.busy;
        let control = |label: String, action: A, active: bool| {
            button(
                ctx,
                None,
                label,
                ButtonVariant::Ghost,
                || false,
                move || active,
                move || !busy,
                move || press(action),
            )
        };
        let filters = flow()
            .child(control(
                "全部关注".into(),
                A::Group(None),
                self.search.is_none() && self.selected.is_none(),
            ))
            .children(self.options.iter().map(|(id, name)| {
                control(
                    name.clone(),
                    A::Group(Some(*id)),
                    self.selected == Some(*id),
                )
            }));
        view()
            .gap(px(6.))
            .child(
                flow()
                    .child(input)
                    .child(control("搜索".into(), A::Search, false))
                    .child(control("管理分组".into(), A::Manage, self.managing)),
            )
            .child(filters)
            .child(if let Some(term) = &self.search {
                view().child(text(format!("“{term}”的搜索结果")).text_color(tokens::MUTED))
            } else {
                Filter::Following(self.frequent)
                    .render(ctx, busy, move |filter| press(A::Filter(filter)))
            })
    }
}
pub fn group_row(
    ctx: Memo<impl ControlContext>,
    id: i64,
    name: String,
    allowed: [bool; 2],
    busy: bool,
    press: impl Fn(RelationAction) + Copy + 'static,
) -> View {
    use RelationAction as A;
    flow()
        .child(
            text(name)
                .text_size(move || px(ctx.get().controls().typography.body))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens::INK)
                .min_w_0()
                .flex_1(),
        )
        .children(
            [
                ("上移", allowed[0], A::Move(id, false)),
                ("下移", allowed[1], A::Move(id, true)),
                ("重命名", true, A::Rename(id)),
                ("删除分组", true, A::Delete(id)),
            ]
            .map(|(name, allowed, action)| {
                button(
                    ctx,
                    None,
                    name,
                    ButtonVariant::Ghost,
                    || false,
                    || false,
                    move || allowed && !busy,
                    move || press(action),
                )
            }),
        )
}

#[derive(PartialEq)]
pub struct RelationEditor {
    pub title: String,
    pub hint: Option<String>,
    pub groups: Vec<(i64, String, bool)>,
    pub report: Vec<(&'static str, bool)>,
    pub reasons: Vec<(&'static str, bool)>,
    pub hide: bool,
    pub save: Option<(&'static str, bool)>,
    pub busy: bool,
}
impl RelationEditor {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        field: impl IntoElement,
        press: impl Fn(RelationAction) + Copy + 'static,
    ) -> View {
        use RelationAction as A;
        let busy = self.busy;
        let control = |title: String, action: A, active: bool, enabled: bool| {
            button(
                ctx,
                None,
                title,
                if action == A::Save {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                },
                || false,
                move || active,
                move || enabled && !busy,
                move || press(action),
            )
        };
        let options =
            |title: &'static str, choices: &[(&'static str, bool)], action: fn(usize) -> A| {
                (!choices.is_empty()).then(|| {
                    flow()
                        .child(text(title).text_color(tokens::MUTED))
                        .children(choices.iter().enumerate().map(|(i, (name, active))| {
                            control(name.to_string(), action(i), *active, true)
                        }))
                })
            };
        view()
            .w_full()
            .p(px(10.))
            .gap(px(6.))
            .border_1()
            .border_color(tokens::BORDER)
            .rounded(px(6.))
            .child(
                text(self.title.clone())
                    .text_color(tokens::INK)
                    .text_size(move || px(ctx.get().controls().typography.section))
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(field)
            .child((!self.groups.is_empty()).then(|| {
                flow().children(self.groups.iter().map(|(id, label, active)| {
                    control(label.clone(), A::Assign(*id), *active, true)
                }))
            }))
            .child(options(
                "举报内容（必选，可多选）",
                &self.report,
                A::Content,
            ))
            .child(options("举报理由（可选）", &self.reasons, A::Reason))
            .child(self.hint.clone().map(|hint| {
                text(hint)
                    .text_color(tokens::MUTED)
                    .text_size(move || px(ctx.get().controls().typography.label))
            }))
            .child(
                flow()
                    .child(
                        self.hide
                            .then(|| control("本地屏蔽".into(), A::Hide, false, true)),
                    )
                    .child(
                        self.save
                            .map(|(label, enabled)| control(label.into(), A::Save, false, enabled)),
                    )
                    .child(control(
                        if self.save.is_some() {
                            "取消"
                        } else {
                            "关闭"
                        }
                        .into(),
                        A::Cancel,
                        false,
                        true,
                    )),
            )
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum AccountAction {
    Avatar,
    Sex(usize),
    Save,
    Experience(bool),
    Retry,
    Devices,
    Logins,
}
#[derive(PartialEq)]
pub struct ProfileForm {
    pub avatar: Option<String>,
    pub sex: [(&'static str, bool); 3],
    pub changed: bool,
    pub name_changed: bool,
    pub busy: bool,
    pub status: Option<String>,
}
impl ProfileForm {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        s: f32,
        field: impl Fn(usize) -> View,
        press: impl Fn(AccountAction) + Copy + 'static,
    ) -> View {
        use AccountAction as A;
        let busy = self.busy;
        let enabled = self.changed && !busy;
        let state = self.status.clone().unwrap_or_else(|| {
            if busy {
                "处理中…"
            } else if enabled {
                "有未保存的修改"
            } else {
                "未修改"
            }
            .into()
        });
        let row = |name| profile_field(name, s);
        let choices = self
            .sex
            .into_iter()
            .enumerate()
            .map(|(i, (label, active))| {
                button(
                    ctx,
                    None,
                    label,
                    ButtonVariant::Ghost,
                    || false,
                    move || active,
                    move || !busy,
                    move || press(A::Sex(i)),
                )
            });
        view()
            .w_full()
            .border_1()
            .border_color(tokens::BORDER)
            .rounded(px(6. * s))
            .child(
                row("头像")
                    .child(UserCard::avatar(self.avatar.clone(), 44. * s))
                    .child(button(
                        ctx,
                        None,
                        "更换头像",
                        ButtonVariant::Ghost,
                        || false,
                        || false,
                        move || !busy,
                        move || press(A::Avatar),
                    )),
            )
            .child(row("昵称").child(field(0)))
            .child(self.name_changed.then(|| {
                text("修改昵称可能消耗 6 个硬币。")
                    .text_size(px(12. * s))
                    .text_color(tokens::MUTED)
                    .px(px(14. * s))
            }))
            .child(row("个性签名").child(field(1)))
            .child(row("性别").child(flow().children(choices)))
            .child(row("出生日期").child(field(2)))
            .child(crate::controls::divider())
            .child(
                flow()
                    .p(px(10. * s))
                    .child(
                        text(state)
                            .text_color(tokens::MUTED)
                            .text_size(px(13. * s))
                            .flex_1(),
                    )
                    .child(button(
                        ctx,
                        None,
                        "保存资料",
                        ButtonVariant::Primary,
                        || false,
                        || false,
                        move || enabled,
                        move || press(A::Save),
                    )),
            )
    }
}

#[derive(PartialEq)]
pub struct Records {
    pub title: Option<&'static str>,
    pub rows: Vec<(String, String, Option<String>)>,
    pub error: Option<String>,
    pub loading: bool,
}
impl Records {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        s: f32,
        retry: AccountAction,
        press: impl Fn(AccountAction) + Copy + 'static,
    ) -> View {
        view()
            .w_full()
            .gap(px(4. * s))
            .child(
                self.title
                    .map(|title| crate::controls::section_header(title, ctx)),
            )
            .child(if let Some(error) = &self.error {
                flow()
                    .child(crate::status::Notice::Error.inline(ctx, error.clone()))
                    .child(crate::controls::pill_button(
                        ctx,
                        None,
                        "重试",
                        || false,
                        || false,
                        move || press(retry),
                    ))
            } else if self.loading {
                crate::status::Notice::Loading.inline(ctx, "正在加载…")
            } else if self.rows.is_empty() {
                crate::status::Notice::Empty.inline(ctx, "暂无记录")
            } else {
                view()
                    .w_full()
                    .children(self.rows.iter().map(|(name, description, extra)| {
                        record(name.clone(), description.clone(), extra.clone(), s)
                    }))
            })
    }
}

pub fn feedback(
    ctx: Memo<impl ControlContext>,
    message: String,
    actions: &[(&'static str, RelationAction)],
    busy: bool,
    press: impl Fn(RelationAction) + Copy + 'static,
) -> View {
    flow()
        .child(
            text(message)
                .text_size(move || px(ctx.get().controls().typography.label))
                .text_color(tokens::MUTED),
        )
        .children(actions.iter().copied().map(|(title, event)| {
            button(
                ctx,
                None,
                title,
                ButtonVariant::Ghost,
                || false,
                || false,
                move || !busy,
                move || press(event),
            )
        }))
}
