use crate::{
    UserCard,
    controls::{ButtonVariant, button, pill_button, selection, sized_icon_button},
    focus::{focus_chrome, reveal_focused},
    icons::*,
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FollowingAction {
    All,
    Posts(NonZeroU64),
    Live(NonZeroU64),
    More,
    Mine,
}

impl Author {
    pub fn primary_action(&self, large: bool) -> FollowingAction {
        if !large && self.room.is_some() {
            FollowingAction::Live(self.id)
        } else {
            FollowingAction::Posts(self.id)
        }
    }
}

fn author_label(name: &str, person: Option<&Author>, tv: bool) -> String {
    let Some(person) = person else {
        return name.to_owned();
    };
    let action = if tv {
        "查看视频投稿"
    } else {
        "查看动态"
    };
    if person.has_update {
        format!("{name}，有新动态，{action}")
    } else {
        format!("{name}，{action}")
    }
}

pub fn following_strip(
    ctx: Memo<impl ControlContext>,
    large: bool,
    authors: &[Author],
    has_more: bool,
    selected: Option<NonZeroU64>,
    focus: impl Fn(FollowingAction) -> bool + Copy + 'static,
    press: impl Fn(FollowingAction) + Copy + 'static,
) -> View {
    use FollowingAction::{All, Live, Mine, More, Posts};
    if !large {
        return view().w_full().h(px(78.)).child(
            scroll()
                .horizontal()
                .scrollbar(false)
                .w_full()
                .h(px(78.))
                .test_id("following-strip")
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .px(px(tokens::space::SM))
                        .children((0..=authors.len()).map(move |index| {
                            let person = index.checked_sub(1).and_then(|i| authors.get(i));
                            let active = if index == 0 {
                                selected.is_none()
                            } else {
                                person.is_some_and(|a| Some(a.id) == selected)
                            };
                            let live = person.is_some_and(|a| a.room.is_some());
                            let update = person.is_some_and(|a| a.has_update);
                            let name = person.map_or_else(|| "全部".to_owned(), |a| a.name.clone());
                            let entry = person.map_or(All, |a| a.primary_action(false));
                            let focused = move || focus(entry);
                            let face = view()
                                .size(px(46.))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .border(px(2.))
                                .border_color(if live {
                                    tokens::status::DANGER.rgba()
                                } else if active || update {
                                    tokens::ACCENT.rgba()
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
                                        .bg(tokens::status::DANGER)
                                        .rounded(px(tokens::radius::SM))
                                        .px(px(4.))
                                        .child(
                                            text("直播中")
                                                .text_size(px(10.))
                                                .text_color(rgb(0xffffff)),
                                        )
                                }));
                            let base = view()
                                .flex_none()
                                .w(px(62.))
                                .h(px(74.))
                                .items_center()
                                .justify_center()
                                .gap(px(5.))
                                .test_id(&format!("following-{index}"))
                                .element_ref(&reveal_focused(ctx, focused))
                                .role(AccessibilityRole::Button)
                                .label(if live {
                                    format!("{name}，直播中，进入直播间")
                                } else {
                                    author_label(&name, person, false)
                                })
                                .accessibility_state(move || selection(active || focused()))
                                .on_press(move || press(entry))
                                .child(face)
                                .child(
                                    text(name)
                                        .text_size(px(12.))
                                        .text_color(if active {
                                            tokens::ACCENT
                                        } else {
                                            tokens::MUTED
                                        })
                                        .number_of_lines(1)
                                        .max_w(px(58.)),
                                );
                            focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
                        })),
                ),
        );
    }
    let controls = ctx.get().controls();
    let scale = controls.typography;
    let tv = controls.layout == tokens::ControlLayout::Tv;
    let live_button = move |i: usize, author: &Author| {
        let entry = Live(author.id);
        let focused = move || focus(entry);
        let button = view()
            .test_id(&format!("following-live-{i}"))
            .flex_none()
            .min_w(px(tokens::MIN_TOUCH_TARGET))
            .h(px(if tv { 40. } else { tokens::MIN_TOUCH_TARGET }))
            .items_center()
            .justify_center()
            .element_ref(&reveal_focused(ctx, focused))
            .role(AccessibilityRole::Button)
            .label(format!("进入 {} 的直播间", author.name))
            .accessibility_state(move || selection(focused()))
            .on_press(move || press(entry))
            .child(
                view()
                    .px(px(if tv { 8. } else { 3. }))
                    .py(px(2.))
                    .rounded(px(tokens::radius::SM))
                    .bg(move || tokens::status::DANGER.rgba().opacity(0.12))
                    .child(
                        text("直播中")
                            .number_of_lines(1)
                            .text_size(px(if tv { scale.label } else { 12. }))
                            .text_color(tokens::status::DANGER),
                    ),
            );
        focus_chrome(button, ctx, focused, || false, tokens::radius::SM)
    };
    let pill = move |i: usize, name: String, person: Option<&Author>, active: bool| {
        let entry = person.map_or(if i == 0 { All } else { More }, |a| Posts(a.id));
        let focused = move || focus(entry);
        let radius = if tv {
            tokens::radius::SM
        } else {
            tokens::radius::PILL
        };
        let avatar_size = if tv { scale.body * 1.55 } else { 22. };
        let base = view()
            .test_id(&format!("following-{i}"))
            .h(px(if tv { 40. } else { 32. }))
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .px(px(if tv { 10. } else { 11. }))
            .element_ref(&reveal_focused(ctx, focused))
            .role(AccessibilityRole::Button)
            .label(author_label(&name, person, tv))
            .accessibility_state(move || selection(active || focused()))
            .on_press(move || press(entry))
            .child(person.map(|person| {
                view()
                    .child(UserCard::avatar(person.avatar.clone(), avatar_size))
                    .child(person.has_update.then(|| {
                        view()
                            .absolute()
                            .top_0()
                            .right_0()
                            .size(px(if tv { 7. } else { 6. }))
                            .rounded_full()
                            .bg(tokens::ACCENT)
                    }))
            }))
            .child(
                text(name)
                    .max_w(px(if tv { 132. } else { 120. }))
                    .number_of_lines(1)
                    .text_color(move || {
                        (if active && !tv {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                        .rgba()
                    })
                    .text_size(px(if tv { scale.label } else { 13. })),
            );
        let base = focus_chrome(base, ctx, focused, move || active, radius);
        if let Some(author) = person.filter(|a| a.room.is_some()) {
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .child(base)
                .child(live_button(i, author))
        } else {
            base
        }
    };
    let ghost = move |i: usize, name: String, entry: FollowingAction| {
        let focused = move || focus(entry);
        let base = view()
            .test_id(&format!("following-{i}"))
            .h(px(if tv { 40. } else { 32. }))
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .px(px(10.))
            .element_ref(&reveal_focused(ctx, focused))
            .role(AccessibilityRole::Button)
            .label(name.clone())
            .accessibility_state(move || selection(focused()))
            .on_press(move || press(entry))
            .child(
                text(name)
                    .number_of_lines(1)
                    .text_color(tokens::INK)
                    .text_size(px(if tv { scale.label } else { 13. })),
            )
            .child((entry == More).then(|| icon(CHEVRON_RIGHT, 13., || tokens::MUTED.rgba())));
        focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
    };
    let show_more = tv || has_more;
    view()
        .test_id("following-strip")
        .px(px(if tv { 16. } else { 0. }))
        .h(px(if tv { 52. } else { 44. }))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(pill(
            0,
            if tv { "全部视频" } else { "全部" }.into(),
            None,
            selected.is_none(),
        ))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(
                    scroll()
                        .horizontal()
                        .w_full()
                        .min_w_0()
                        .scrollbar(false)
                        .child(view().flex_row().items_center().gap(px(6.)).children(
                            authors.iter().enumerate().map(|(i, author)| {
                                pill(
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
                        .w(px(28.))
                        .pointer_events(PointerEvents::None)
                        .bg_linear_to_r()
                        .gradient_from(move || tokens::BG.rgba().opacity(0.))
                        .gradient_to(move || tokens::BG.rgba()),
                ),
        )
        .children(show_more.then(|| {
            if tv {
                pill(authors.len() + 1, "更多".into(), None, false)
            } else {
                ghost(authors.len() + 1, "更多".into(), More)
            }
        }))
        .when(!tv, |v| {
            let mine_index = if show_more {
                authors.len() + 2
            } else {
                authors.len() + 1
            };
            v.child(view().w(px(1.)).h(px(16.)).bg(tokens::BORDER))
                .child(ghost(mine_index, "我的动态".into(), Mine))
        })
}

#[derive(Clone, Copy, PartialEq)]
pub enum ConnectionAction {
    Follow,
    Unfollow,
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

pub fn profile_field(title: &'static str) -> View {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .py(px(8.))
        .child(
            text(title)
                .number_of_lines(1)
                .text_color(tokens::INK)
                .text_size(px(14.))
                .w(px(68.)),
        )
}
pub fn record_header(title: &'static str) -> View {
    view().w_full().px(px(12.)).pt(px(14.)).pb(px(6.)).child(
        text(title)
            .text_color(tokens::MUTED)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .number_of_lines(1),
    )
}

pub fn record_entry(
    title: String,
    details: String,
    trailing: Option<(String, tokens::Tone)>,
) -> View {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .p(px(12.))
        .border_b_1()
        .border_color(tokens::hairline)
        .min_w_0()
        .child(
            view()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(text(title).text_color(tokens::INK).text_size(px(14.)))
                .child(
                    (!details.is_empty())
                        .then(|| text(details).text_color(tokens::MUTED).text_size(px(13.))),
                ),
        )
        .child(trailing.map(|(caption, tone)| {
            text(caption)
                .flex_none()
                .text_color(tone)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1)
        }))
}

pub fn record(title: String, details: String) -> View {
    record_entry(title, details, None)
}

#[derive(Clone, PartialEq, Eq)]
pub struct FollowGroupChip {
    pub id: Option<i64>,
    pub label: String,
    pub count: Option<u64>,
    pub active: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn group_filter_bar(
    ctx: Memo<impl ControlContext>,
    chips: Vec<FollowGroupChip>,
    loading: bool,
    error: Option<String>,
    show_manage_groups: bool,
    batch_enabled: bool,
    busy: bool,
    on_select: impl Fn(Option<i64>) + Copy + 'static,
    on_retry: impl Fn() + Copy + 'static,
    on_manage_groups: impl Fn() + Copy + 'static,
    on_toggle_batch: impl Fn() + Copy + 'static,
) -> View {
    let items = view()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .children(chips.into_iter().enumerate().map(move |(index, chip)| {
            let active = chip.active;
            let id = chip.id;
            let title = match chip.count {
                Some(count) => format!("{} {count}", chip.label),
                None => chip.label,
            };
            pill_button(
                ctx,
                None,
                title,
                || false,
                move || active,
                move || {
                    if !busy {
                        on_select(id);
                    }
                },
            )
            .test_id(&format!("follow-group-tab-{index}"))
            .disabled(busy)
        }))
        .children(loading.then(|| {
            text("正在读取分组…")
                .text_size(px(12.))
                .text_color(tokens::MUTED)
        }))
        .children(error.map(move |message| {
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    text(message)
                        .text_size(px(12.))
                        .text_color(tokens::status::DANGER)
                        .number_of_lines(1),
                )
                .child(
                    pill_button(ctx, None, "重试分组", || false, || false, on_retry)
                        .test_id("follow-groups-retry"),
                )
        }));
    let phone = ctx.get().controls().layout == tokens::ControlLayout::Phone;
    let manage_button = show_manage_groups.then(move || {
        pill_button(
            ctx,
            Some(EDIT),
            "管理分组",
            || false,
            || false,
            move || {
                if !busy {
                    on_manage_groups();
                }
            },
        )
        .test_id("relation-manage-groups")
        .disabled(busy)
    });
    let batch_button = batch_enabled.then(move || {
        pill_button(
            ctx,
            Some(LIST),
            "批量管理",
            || false,
            || false,
            move || {
                if !busy {
                    on_toggle_batch();
                }
            },
        )
        .test_id("relation-batch-toggle")
        .disabled(busy)
    });
    if phone {
        let has_actions = show_manage_groups || batch_enabled;
        return view()
            .test_id("relation-toolbar")
            .w_full()
            .flex_col()
            .gap(px(6.))
            .py(px(6.))
            .child(
                view()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(scroll().horizontal().scrollbar(false).w_full().child(items)),
            )
            .children(has_actions.then(|| {
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(manage_button)
                    .children(batch_button)
            }));
    }
    view()
        .test_id("relation-toolbar")
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .py(px(6.))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(scroll().horizontal().scrollbar(false).w_full().child(items)),
        )
        .children(manage_button)
        .children(batch_button)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RelationBatchAction {
    AssignGroups,
    Unfollow,
    RemoveFan,
    Unblock,
}

impl RelationBatchAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::AssignGroups => "设置分组",
            Self::Unfollow => "批量取消关注",
            Self::RemoveFan => "批量移除粉丝",
            Self::Unblock => "批量解除拉黑",
        }
    }

    pub fn test_id(self) -> &'static str {
        match self {
            Self::AssignGroups => "relation-batch-assign",
            Self::Unfollow => "relation-batch-unfollow",
            Self::RemoveFan => "relation-batch-remove-fan",
            Self::Unblock => "relation-batch-unblock",
        }
    }

    pub fn is_danger(self) -> bool {
        matches!(self, Self::Unfollow | Self::RemoveFan)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn batch_action_bar(
    ctx: Memo<impl ControlContext>,
    selected_count: usize,
    all_selected: bool,
    actions: Vec<RelationBatchAction>,
    busy: bool,
    on_select_all: impl Fn() + Copy + 'static,
    on_action: impl Fn(RelationBatchAction) + Copy + 'static,
    on_done: impl Fn() + Copy + 'static,
) -> View {
    let has_selection = selected_count > 0;
    let phone = ctx.get().controls().layout == tokens::ControlLayout::Phone;
    let count_label = text(format!("已选 {selected_count} 位"))
        .text_size(px(13.))
        .text_color(tokens::INK)
        .font_weight(FontWeight::MEDIUM)
        .test_id("relation-batch-count");
    let select_all_button = pill_button(
        ctx,
        None,
        if all_selected {
            "取消全选"
        } else {
            "全选已加载"
        },
        || false,
        || false,
        move || {
            if !busy {
                on_select_all();
            }
        },
    )
    .test_id("relation-select-all")
    .disabled(busy);
    let action_buttons = actions.into_iter().map(move |action| {
        let enabled = has_selection && !busy;
        button(
            ctx,
            None,
            action.label(),
            if action.is_danger() {
                ButtonVariant::Destructive
            } else {
                ButtonVariant::Primary
            },
            || false,
            || false,
            move || enabled,
            move || on_action(action),
        )
        .test_id(action.test_id())
    });
    let done_button = pill_button(
        ctx,
        None,
        "完成",
        || false,
        || false,
        move || {
            if !busy {
                on_done();
            }
        },
    )
    .test_id("relation-batch-done")
    .disabled(busy);
    if phone {
        return view()
            .test_id("relation-batch-bar")
            .w_full()
            .flex_col()
            .gap(px(6.))
            .py(px(6.))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(count_label)
                    .child(select_all_button)
                    .child(view().flex_1())
                    .child(done_button),
            )
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(action_buttons),
            );
    }
    view()
        .test_id("relation-batch-bar")
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .py(px(6.))
        .child(count_label)
        .child(select_all_button)
        .child(view().flex_1())
        .children(action_buttons)
        .child(done_button)
}

pub fn batch_status_banner(
    ctx: Memo<impl ControlContext>,
    message: String,
    is_error: bool,
    busy: bool,
    on_dismiss: Option<Box<dyn Fn()>>,
) -> View {
    let tint = if is_error {
        tokens::status::DANGER
    } else if busy {
        tokens::ACCENT
    } else {
        tokens::INK
    };
    view()
        .test_id("relation-batch-status")
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(8.))
        .rounded(px(tokens::radius::SM))
        .bg(tokens::SURFACE)
        .border_1()
        .border_color(if is_error {
            tokens::status::DANGER.rgba().opacity(0.45)
        } else {
            tokens::hairline()
        })
        .child(
            text(message)
                .flex_1()
                .min_w_0()
                .text_size(px(13.))
                .text_color(tint)
                .number_of_lines(2),
        )
        .children(on_dismiss.map(move |dismiss| {
            sized_icon_button(ctx, CLOSE, "关闭提示", 28., || false, || false, dismiss)
                .test_id("relation-batch-status-close")
        }))
}

#[allow(clippy::too_many_arguments)]
pub fn group_management_row(
    ctx: Memo<impl ControlContext>,
    index: usize,
    name: String,
    count: u64,
    can_up: bool,
    can_down: bool,
    busy: bool,
    on_up: impl Fn() + 'static,
    on_down: impl Fn() + 'static,
    on_rename: impl Fn() + 'static,
    on_delete: impl Fn() + 'static,
) -> View {
    let icon_action = |id: String,
                       glyph: &'static str,
                       title: &'static str,
                       enabled: bool,
                       press: Box<dyn Fn()>| {
        focus_chrome(
            view()
                .test_id(&id)
                .flex_none()
                .size(px(32.))
                .items_center()
                .justify_center()
                .role(AccessibilityRole::Button)
                .label(title)
                .disabled(!enabled)
                .opacity(if enabled { 1. } else { 0.35 })
                .accessibility_state(move || AccessibilityState {
                    disabled: !enabled,
                    ..Default::default()
                })
                .on_press(move || {
                    if enabled {
                        press();
                    }
                })
                .child(icon(glyph, 16., || tokens::INK.rgba())),
            ctx,
            || false,
            || false,
            tokens::radius::SM,
        )
    };
    view()
        .test_id(&format!("follow-group-row-{index}"))
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .px(px(12.))
        .py(px(8.))
        .border_b_1()
        .border_color(tokens::hairline)
        .child(
            view()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    text(name)
                        .text_size(px(14.))
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::MEDIUM)
                        .number_of_lines(1),
                )
                .child(
                    text(format!("{count} 位关注"))
                        .text_size(px(12.))
                        .text_color(tokens::MUTED),
                ),
        )
        .child(icon_action(
            format!("follow-group-up-{index}"),
            MOVE_UP,
            "上移分组",
            can_up && !busy,
            Box::new(on_up),
        ))
        .child(icon_action(
            format!("follow-group-down-{index}"),
            MOVE_DOWN,
            "下移分组",
            can_down && !busy,
            Box::new(on_down),
        ))
        .child(icon_action(
            format!("follow-group-rename-{index}"),
            EDIT,
            "重命名分组",
            !busy,
            Box::new(on_rename),
        ))
        .child(icon_action(
            format!("follow-group-delete-{index}"),
            ERASE,
            "删除分组",
            !busy,
            Box::new(on_delete),
        ))
}

pub fn selection_badge(checked: bool) -> View {
    view()
        .size(px(22.))
        .flex_none()
        .border_1()
        .border_color(if checked {
            tokens::ACCENT.rgba()
        } else {
            tokens::MUTED.rgba()
        })
        .rounded(px(tokens::radius::SM))
        .bg(if checked {
            tokens::ACCENT.rgba()
        } else {
            tokens::BG.rgba().opacity(0.8)
        })
        .items_center()
        .justify_center()
        .children(checked.then(|| icon(DONE, 15., || tokens::ON_ACCENT.rgba())))
}

#[allow(clippy::too_many_arguments)]
pub fn reorder_row(
    ctx: Memo<impl ControlContext>,
    index: usize,
    title: String,
    subtitle: String,
    movable: bool,
    can_up: bool,
    can_down: bool,
    busy: bool,
    on_top: impl Fn() + 'static,
    on_up: impl Fn() + 'static,
    on_down: impl Fn() + 'static,
    on_bottom: impl Fn() + 'static,
) -> View {
    let phone = ctx.get().controls().layout == tokens::ControlLayout::Phone;
    let index_label = text(format!("{}", index + 1))
        .w(px(28.))
        .text_size(px(12.))
        .text_color(tokens::MUTED);
    let info = view()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(
            text(title)
                .text_size(px(14.))
                .text_color(tokens::INK)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
        .children((!subtitle.is_empty()).then(|| {
            text(subtitle)
                .text_size(px(12.))
                .text_color(tokens::MUTED)
                .number_of_lines(1)
        }));
    if !movable {
        return view()
            .test_id(&format!("reorder-row-{index}"))
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(index_label)
            .child(info)
            .child(
                view()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(tokens::radius::SM))
                    .bg(tokens::CHROME)
                    .child(text("固定").text_size(px(12.)).text_color(tokens::MUTED)),
            );
    }
    let action = |id: String, label_text: &'static str, enabled: bool, press: Box<dyn Fn()>| {
        button(
            ctx,
            None,
            label_text,
            ButtonVariant::Subtle,
            || false,
            || false,
            move || enabled,
            press,
        )
        .test_id(&id)
    };
    let top_btn = action(
        format!("reorder-top-{index}"),
        "置顶",
        can_up && !busy,
        Box::new(on_top),
    );
    let up_btn = action(
        format!("reorder-up-{index}"),
        "上移",
        can_up && !busy,
        Box::new(on_up),
    );
    let down_btn = action(
        format!("reorder-down-{index}"),
        "下移",
        can_down && !busy,
        Box::new(on_down),
    );
    let bottom_btn = action(
        format!("reorder-bottom-{index}"),
        "置底",
        can_down && !busy,
        Box::new(on_bottom),
    );
    if phone {
        return view()
            .test_id(&format!("reorder-row-{index}"))
            .w_full()
            .flex_col()
            .gap(px(6.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(index_label)
                    .child(info),
            )
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .child(top_btn)
                    .child(up_btn)
                    .child(down_btn)
                    .child(bottom_btn),
            );
    }
    view()
        .test_id(&format!("reorder-row-{index}"))
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(8.))
        .border_b_1()
        .border_color(tokens::hairline)
        .child(index_label)
        .child(info)
        .child(top_btn)
        .child(up_btn)
        .child(down_btn)
        .child(bottom_btn)
}
