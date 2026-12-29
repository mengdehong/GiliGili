use std::{collections::BTreeSet, num::NonZeroU64, rc::Rc, sync::Arc};

use app_core::{
    comments::Picture,
    dynamics::{
        Access, CommentMode, DYNAMIC_REPORT_REASONS, DynamicAction, DynamicId, OTHER_REPORT_REASON,
        PICTURE_LIMIT, Post, Reservation, ReservationControl, TITLE_LIMIT, Topic, Vote, plain_text,
    },
};
use mobile_client::{
    article::Source as ArticleSource,
    catalog::Target,
    social::{self, ReactionItem, ReactionKind},
};
use nsh_core::{
    ResizeMode,
    element::{ImageSrc, input},
    file_dialog::FileFilter,
    picker::{FilePickRequest, PickedStatus},
    prelude::*,
};
use ui_nsh_widgets::UserCard;

use crate::{
    Priority, Shell, describe,
    kit::{
        controls::{ButtonVariant, button, pill_button},
        sheet::{SheetConfig, adaptive_sheet, confirmation_dialog, confirmation_key},
    },
    number,
    tokens::{self, TypeScale},
};

#[derive(Clone)]
pub(in crate::features) enum DynamicModal {
    Reactions {
        id: DynamicId,
        initial: ReactionKind,
    },
    Vote {
        post: DynamicId,
        vote: NonZeroU64,
        title: Option<String>,
    },
    Repost {
        id: DynamicId,
        author: String,
        snippet: String,
    },
    Compose {
        edit: Option<(DynamicId, Arc<Post>)>,
        initial_topic: Option<Topic>,
    },
    Report {
        id: DynamicId,
        author: NonZeroU64,
        author_name: String,
    },
    DeleteConfirm {
        id: DynamicId,
    },
}

#[derive(Clone)]
pub(in crate::features) struct DynamicCallbacks {
    pub on_close: Rc<dyn Fn()>,
    pub on_feedback: Rc<dyn Fn(String)>,
    pub on_open_target: Rc<dyn Fn(Target)>,
    pub on_published: Rc<dyn Fn()>,
    pub on_edited: Rc<dyn Fn(DynamicId)>,
    pub on_deleted: Rc<dyn Fn(DynamicId)>,
}

pub(in crate::features) fn toggle_vote_selection(
    selected: &mut BTreeSet<NonZeroU64>,
    choice: NonZeroU64,
    max_choices: usize,
) -> bool {
    if selected.remove(&choice) {
        return true;
    }
    let limit = max_choices.max(1);
    if limit == 1 {
        selected.clear();
    }
    if selected.len() < limit {
        selected.insert(choice);
        return true;
    }
    false
}

pub(in crate::features) fn vote_card(
    id: &str,
    title: Option<&str>,
    desktop: bool,
    open: impl Fn() + 'static,
) -> View {
    let heading = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("动态投票")
        .to_owned();
    view()
        .test_id(&format!("dynamic-vote-card-{id}"))
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .px(px(if desktop { 12. } else { 10. }))
        .py(px(if desktop { 8. } else { 10. }))
        .rounded(px(if desktop { tokens::radius::SM } else { 8. }))
        .bg(move || {
            if desktop {
                tokens::SURFACE.rgba().opacity(0.42)
            } else {
                tokens::SURFACE.rgba()
            }
        })
        .border_1()
        .border_color(if desktop {
            tokens::hairline_strong
        } else {
            || tokens::BORDER.rgba()
        })
        .role(AccessibilityRole::Button)
        .label(format!("投票 {heading}"))
        .on_press(open)
        .hover(|v| v.bg(tokens::HOVER))
        .active(|v| v.bg(tokens::PRESSED))
        .child(
            view()
                .px(px(7.))
                .py(px(3.))
                .rounded(px(4.))
                .bg(tokens::SELECTION)
                .child(
                    text("投票")
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens::ACCENT),
                ),
        )
        .child(
            text(heading)
                .flex_1()
                .min_w_0()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens::INK)
                .number_of_lines(2),
        )
        .child(
            text("参与投票 ›")
                .text_size(px(12.))
                .text_color(tokens::ACCENT),
        )
}

pub(in crate::features) fn reservation_card(
    id: &str,
    reservation: &Reservation,
    busy: impl Fn() -> bool + Copy + 'static,
    desktop: bool,
    on_toggle: impl Fn() + 'static,
    on_link: impl Fn(String) + 'static,
) -> View {
    let mut meta = Vec::new();
    if let Some(time) = reservation.time.as_deref().filter(|s| !s.trim().is_empty()) {
        meta.push(time.trim().to_owned());
    }
    if let Some(part) = reservation
        .participation
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        meta.push(part.trim().to_owned());
    } else if let Some(total) = reservation.total {
        meta.push(format!("{} 人预约", number(total)));
    }
    let subtitle = meta.join(if desktop { "  " } else { "  ·  " });
    let control = match &reservation.control {
        ReservationControl::Toggle(toggle) => {
            let reserved = toggle.reserved();
            let active = !reserved;
            let label = if reserved {
                if toggle.check_label.trim().is_empty() {
                    "已预约".to_owned()
                } else {
                    toggle.check_label.clone()
                }
            } else if toggle.uncheck_label.trim().is_empty() {
                "预约".to_owned()
            } else {
                toggle.uncheck_label.clone()
            };
            view()
                .test_id(&format!("dynamic-reservation-toggle-{id}"))
                .flex_none()
                .role(AccessibilityRole::Button)
                .label(label.clone())
                .px(px(if desktop { 10. } else { 12. }))
                .when(desktop, |v| v.py(px(4.)).rounded(px(tokens::radius::PILL)))
                .when(!desktop, |v| v.h(px(32.)).rounded(px(6.)))
                .items_center()
                .justify_center()
                .bg(move || {
                    if desktop {
                        if active {
                            tokens::SELECTION.rgba()
                        } else {
                            tokens::transparent()
                        }
                    } else if reserved {
                        tokens::SELECTION.rgba()
                    } else {
                        tokens::ACCENT_FILL.rgba()
                    }
                })
                .disabled(busy)
                .opacity(move || if busy() { 0.6_f32 } else { 1. })
                .on_press(move || {
                    if !untracked(busy) {
                        on_toggle();
                    }
                })
                .child(
                    text(move || {
                        if busy() {
                            "处理中…".into()
                        } else {
                            label.clone()
                        }
                    })
                    .text_size(px(if desktop { 12. } else { 13. }))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if desktop {
                        if active {
                            tokens::ACCENT
                        } else {
                            tokens::MUTED
                        }
                    } else if reserved {
                        tokens::ACCENT
                    } else {
                        tokens::ON_ACCENT
                    }),
                )
                .into_element()
        }
        ReservationControl::Link { url, label } => {
            let target_url = url.to_string();
            let caption = if label.trim().is_empty() {
                "查看预约".to_owned()
            } else {
                label.clone()
            };
            view()
                .test_id(&format!("dynamic-reservation-link-{id}"))
                .flex_none()
                .role(AccessibilityRole::Button)
                .label(caption.clone())
                .px(px(10.))
                .when(desktop, |v| {
                    v.py(px(4.))
                        .rounded(px(tokens::radius::PILL))
                        .bg(tokens::SELECTION)
                })
                .when(!desktop, |v| {
                    v.h(px(32.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(tokens::BORDER)
                })
                .items_center()
                .justify_center()
                .on_press(move || on_link(target_url.clone()))
                .child(
                    text(caption)
                        .text_size(px(if desktop { 12. } else { 13. }))
                        .text_color(tokens::ACCENT),
                )
                .into_element()
        }
        ReservationControl::Unavailable(label) => text(if label.trim().is_empty() {
            "暂不可预约".to_owned()
        } else {
            label.clone()
        })
        .text_size(px(12.))
        .text_color(tokens::MUTED)
        .into_element(),
    };

    view()
        .test_id(&format!("dynamic-reservation-card-{id}"))
        .w_full()
        .when(desktop, |v| v.min_h(px(56.)).px(px(12.)).py(px(8.)))
        .when(!desktop, |v| v.p(px(10.)))
        .flex_row()
        .items_center()
        .gap(px(10.))
        .rounded(px(if desktop { tokens::radius::SM } else { 8. }))
        .bg(move || {
            if desktop {
                tokens::SURFACE.rgba().opacity(0.42)
            } else {
                tokens::SURFACE.rgba()
            }
        })
        .border_1()
        .border_color(if desktop {
            tokens::hairline_strong
        } else {
            || tokens::BORDER.rgba()
        })
        .child(desktop.then(|| {
            ui_nsh_widgets::icons::icon(ui_nsh_widgets::icons::BELL, 16., || tokens::INK.rgba())
        }))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .gap(px(if desktop { 4. } else { 3. }))
                .child(if desktop {
                    text(reservation.title.clone())
                        .text_size(px(14.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(tokens::INK)
                        .number_of_lines(1)
                        .into_element()
                } else {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            view()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(tokens::SELECTION)
                                .child(
                                    text("直播预约")
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(tokens::ACCENT),
                                ),
                        )
                        .child(
                            text(reservation.title.clone())
                                .flex_1()
                                .min_w_0()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens::INK)
                                .number_of_lines(1),
                        )
                        .into_element()
                })
                .child((!subtitle.is_empty()).then(|| {
                    text(subtitle)
                        .text_size(px(12.))
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                })),
        )
        .child(control)
}

pub(in crate::features) fn dynamic_error(error: &app_core::RequestError) -> String {
    match error {
        app_core::RequestError::Unavailable(msg) | app_core::RequestError::SignIn(msg)
            if !msg.trim().is_empty() =>
        {
            msg.clone()
        }
        other => describe(other),
    }
}

pub(in crate::features) fn export_long_image(
    shell: Shell,
    owner: Owner,
    post: Arc<Post>,
    on_status: impl Fn(String) + Copy + 'static,
) {
    on_status("正在生成动态长图…".into());
    let client = shell.client.get();
    crate::spawn_in(owner, async move {
        let result = client
            .read(Priority::Background, move |app| {
                mobile_client::article::export::export_dynamic_long_image(app, &post)
            })
            .await;
        match result {
            Ok(saved) => {
                let opened = open_path(saved.path.clone()).await.is_ok();
                if opened {
                    on_status(format!("已保存并打开长图：{}", saved.filename));
                } else {
                    on_status(format!("已保存长图：{}", saved.filename));
                }
            }
            Err(error) => on_status(dynamic_error(&error)),
        }
    });
}

pub(in crate::features) fn render_modal(
    shell: Shell,
    modal: DynamicModal,
    cb: DynamicCallbacks,
) -> View {
    match modal {
        DynamicModal::Reactions { id, initial } => reactions_modal(shell, id, initial, cb),
        DynamicModal::Vote { post, vote, title } => vote_modal(shell, post, vote, title, cb),
        DynamicModal::Repost {
            id,
            author,
            snippet,
        } => repost_modal(shell, id, author, snippet, cb),
        DynamicModal::Compose {
            edit,
            initial_topic,
        } => compose_modal(shell, edit, initial_topic, cb),
        DynamicModal::Report {
            id,
            author,
            author_name,
        } => report_modal(shell, id, author, author_name, cb),
        DynamicModal::DeleteConfirm { id } => delete_confirm_modal(shell, id, cb),
    }
}

#[derive(Clone, Default)]
struct ReactionTabState {
    items: Vec<ReactionItem>,
    next: Option<String>,
    loaded: bool,
    loading: bool,
    error: Option<String>,
}

fn reactions_modal(
    shell: Shell,
    id: DynamicId,
    initial: ReactionKind,
    cb: DynamicCallbacks,
) -> View {
    let ctx = shell.ui_ctx;
    let active = signal(initial);
    let likes = signal_with(ReactionTabState::default(), SignalEquals::Never);
    let reposts = signal_with(ReactionTabState::default(), SignalEquals::Never);
    let req_likes = crate::Task::new();
    let req_reposts = crate::Task::new();

    let load = move |kind: ReactionKind, append: bool| {
        let state = match kind {
            ReactionKind::Likes => likes,
            ReactionKind::Reposts => reposts,
        };
        let req = match kind {
            ReactionKind::Likes => req_likes,
            ReactionKind::Reposts => req_reposts,
        };
        let offset = if append {
            let next = state.with_untracked(|s| s.next.clone());
            if next.is_none() {
                return;
            }
            next
        } else {
            None
        };
        state.update(|s| {
            s.loading = true;
            s.error = None;
            if !append {
                s.items.clear();
                s.next = None;
            }
        });
        let cursor = offset.clone();
        shell.load(
            req,
            Priority::Interactive,
            move |app| social::reactions(app, id, kind, cursor.as_deref()),
            move |result| {
                state.update(|s| {
                    s.loading = false;
                    s.loaded = true;
                    match result {
                        Ok(page) => {
                            if append {
                                s.items.extend(page.items);
                            } else {
                                s.items = page.items;
                            }
                            s.next = page.next;
                            s.error = None;
                        }
                        Err(error) => {
                            s.error = Some(dynamic_error(&error));
                        }
                    }
                });
            },
        );
    };

    spawn(async move {
        load(initial, false);
    });

    let cb_store = stored(cb);
    let close = move || cb_store.with(|c| (c.on_close)());
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |event| {
        if event.as_str() == Some("back") {
            close();
        }
    });

    let open_target = cb_store.with(|c| c.on_open_target.clone());
    let close_after_nav = cb_store.with(|c| c.on_close.clone());
    let select_kind = move |kind: ReactionKind| {
        if active.get_untracked() == kind {
            return;
        }
        active.set(kind);
        let needs_load = match kind {
            ReactionKind::Likes => likes.with_untracked(|s| !s.loaded && !s.loading),
            ReactionKind::Reposts => reposts.with_untracked(|s| !s.loaded && !s.loading),
        };
        if needs_load {
            load(kind, false);
        }
    };
    const KINDS: [ReactionKind; 2] = [ReactionKind::Likes, ReactionKind::Reposts];
    let body = view()
        .flex_1()
        .min_h_0()
        .gap(px(tokens::space::SM))
        .px(px(tokens::space::MD))
        .pb(px(tokens::space::MD))
        .child(
            view()
                .flex_row()
                .gap(px(tokens::space::SM))
                .children(KINDS.map(move |kind| {
                    let test_id = match kind {
                        ReactionKind::Likes => "reactions-tab-likes",
                        ReactionKind::Reposts => "reactions-tab-reposts",
                    };
                    pill_button(
                        ctx,
                        None,
                        kind.label(),
                        || false,
                        move || active.get() == kind,
                        move || {
                            shell.note_touch_input();
                            select_kind(kind);
                        },
                    )
                    .test_id(test_id)
                })),
        )
        .child(
            crate::kit::tabs::swipe_tabs(shell, move |swipe| {
                if let Some(index) = swipe.index(&KINDS, active.get_untracked()) {
                    select_kind(KINDS[index]);
                }
            })
            .map(crate::kit::transition::changes(
                ctx,
                move || usize::from(active.get() == ReactionKind::Reposts),
                crate::kit::transition::ordered,
            ))
            .test_id("reactions-content")
            .flex_1()
            .min_h_0()
            .child(scroll().flex_1().min_h_0().child(dynamic(move || {
                let kind = active.get();
                let state = match kind {
                    ReactionKind::Likes => likes.get(),
                    ReactionKind::Reposts => reposts.get(),
                };
                let open_target = open_target.clone();
                let close_after_nav = close_after_nav.clone();
                let empty = state.items.is_empty();
                view()
                    .w_full()
                    .gap(px(tokens::space::SM))
                    .children(state.items.into_iter().enumerate().map(move |(i, item)| {
                        let uid = item.person.id;
                        let post_link = item.post;
                        let open_user = open_target.clone();
                        let close_user = close_after_nav.clone();
                        let open_post = open_target.clone();
                        let close_post = close_after_nav.clone();
                        view()
                            .test_id(&format!("reaction-item-{i}"))
                            .w_full()
                            .p(px(10.))
                            .gap(px(6.))
                            .rounded(px(8.))
                            .bg(tokens::SURFACE)
                            .border_1()
                            .border_color(tokens::BORDER)
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        UserCard::new(34., 14., 12.)
                                            .identity(
                                                UserCard::avatar(item.person.avatar, 34.),
                                                item.person.name.clone(),
                                                (!item.action.is_empty())
                                                    .then(|| text(item.action.clone())),
                                                None,
                                                None::<View>,
                                            )
                                            .flex_1()
                                            .on_press(move || {
                                                close_user();
                                                open_user(Target::Creator(uid.into()));
                                            }),
                                    )
                                    .child(post_link.map(move |post_id| {
                                        view()
                                            .test_id(&format!("reaction-post-{i}"))
                                            .role(AccessibilityRole::Button)
                                            .label("查看转发")
                                            .px(px(8.))
                                            .py(px(4.))
                                            .rounded(px(6.))
                                            .bg(tokens::SELECTION)
                                            .on_press(move || {
                                                close_post();
                                                open_post(Target::Reading(ArticleSource::post(
                                                    post_id,
                                                )));
                                            })
                                            .child(
                                                text("查看转发")
                                                    .text_size(px(12.))
                                                    .text_color(tokens::ACCENT),
                                            )
                                    })),
                            )
                            .child(item.text.map(|body| {
                                text(body)
                                    .text_size(px(13.))
                                    .text_color(tokens::INK)
                                    .number_of_lines(4)
                            }))
                    }))
                    .child(state.error.clone().map(|message| {
                        view()
                            .gap(px(8.))
                            .py(px(10.))
                            .items_center()
                            .child(text(message).text_size(px(13.)).text_color(tokens::MUTED))
                            .child(
                                button(
                                    ctx,
                                    None,
                                    "重试",
                                    ButtonVariant::Outlined,
                                    || false,
                                    || false,
                                    || true,
                                    move || load(kind, false),
                                )
                                .test_id("reactions-retry"),
                            )
                    }))
                    .child(state.loading.then(|| {
                        text("正在加载…")
                            .text_size(px(13.))
                            .text_color(tokens::MUTED)
                            .py(px(10.))
                            .text_center()
                    }))
                    .child(
                        (state.loaded && !state.loading && state.error.is_none() && empty).then(
                            || {
                                text("暂无记录")
                                    .text_size(px(13.))
                                    .text_color(tokens::MUTED)
                                    .py(px(16.))
                                    .text_center()
                            },
                        ),
                    )
                    .child((!state.loading && state.next.is_some()).then(|| {
                        button(
                            ctx,
                            None,
                            "继续加载",
                            ButtonVariant::Outlined,
                            || false,
                            || false,
                            || true,
                            move || load(kind, true),
                        )
                        .test_id("reactions-load-more")
                    }))
            }))),
        );

    adaptive_sheet(
        ctx,
        SheetConfig::new("dynamic-reactions-sheet", "赞转名单"),
        close,
        body,
    )
}

fn vote_modal(
    shell: Shell,
    post: DynamicId,
    vote_id: NonZeroU64,
    initial_title: Option<String>,
    cb: DynamicCallbacks,
) -> View {
    let ctx = shell.ui_ctx;
    let state: Signal<Option<Result<Vote, String>>> = signal_with(None, SignalEquals::Never);
    let selected = signal(BTreeSet::<NonZeroU64>::new());
    let busy = signal(false);
    let feedback = signal(String::new());
    let req = crate::Task::new();

    let load = move || {
        state.set(None);
        selected.set(BTreeSet::new());
        shell.load(
            req,
            Priority::Interactive,
            move |app| social::vote(app, vote_id),
            move |result| {
                state.set(Some(result.map_err(|e| dynamic_error(&e))));
            },
        );
    };

    spawn(async move { load() });

    let cb_store = stored(cb);
    let close = move || cb_store.with(|c| (c.on_close)());
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |event| {
        if event.as_str() == Some("back") {
            close();
        }
    });

    let submit = move || {
        if busy.get_untracked() {
            return;
        }
        let choices: Vec<NonZeroU64> = selected.with_untracked(|s| s.iter().copied().collect());
        if choices.is_empty() {
            feedback.set("请至少选择一个投票选项。".into());
            return;
        }
        busy.set(true);
        feedback.set(String::new());
        let client = shell.client.get();
        spawn(async move {
            let result = client
                .write(move |app| social::cast_vote(app, post, vote_id, choices))
                .await;
            busy.set(false);
            match result {
                Ok(()) => {
                    feedback.set("投票已提交".into());
                    cb_store.with(|c| (c.on_feedback)("投票已提交".into()));
                    load();
                }
                Err(error) => {
                    feedback.set(dynamic_error(&error));
                }
            }
        });
    };

    let body = scroll()
        .flex_1()
        .min_h_0()
        .px(px(tokens::space::MD))
        .pb(px(tokens::space::LG))
        .child(dynamic(move || match state.get() {
            None => view()
                .py(px(20.))
                .gap(px(8.))
                .items_center()
                .child(
                    initial_title
                        .clone()
                        .filter(|s| !s.trim().is_empty())
                        .map(|t| {
                            text(t)
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens::INK)
                        }),
                )
                .child(
                    text("正在加载投票…")
                        .text_size(px(13.))
                        .text_color(tokens::MUTED),
                ),
            Some(Err(message)) => view()
                .py(px(16.))
                .gap(px(10.))
                .items_center()
                .child(text(message).text_size(px(13.)).text_color(tokens::MUTED))
                .child(
                    button(
                        ctx,
                        None,
                        "重试",
                        ButtonVariant::Outlined,
                        || false,
                        || false,
                        || true,
                        load,
                    )
                    .test_id("vote-retry"),
                ),
            Some(Ok(vote)) => {
                let voted = !vote.selected.is_empty();
                let ended = social::is_vote_ended(&vote);
                let closed = voted || ended;
                let total_votes: u64 = vote.options.iter().filter_map(|o| o.count).sum();
                let summary = if ended {
                    "投票已结束".to_owned()
                } else if voted {
                    "你已参与投票".to_owned()
                } else if vote.max_choices <= 1 {
                    "单选".to_owned()
                } else {
                    format!("最多可选 {} 项", vote.max_choices)
                };
                let deadline = vote.ends_at.and_then(social::format_vote_deadline);
                let max_choices = vote.max_choices;
                view()
                    .w_full()
                    .gap(px(tokens::space::SM))
                    .child(
                        text(vote.title.clone())
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens::INK),
                    )
                    .child(
                        text(match deadline {
                            Some(end) => format!("{summary}  ·  {end}"),
                            None => summary,
                        })
                        .text_size(px(12.))
                        .text_color(tokens::MUTED),
                    )
                    .children(vote.options.iter().map(move |option| {
                        let choice_id = option.id;
                        let already_voted = vote.selected.contains(&choice_id);
                        let is_selected =
                            move || already_voted || selected.with(|s| s.contains(&choice_id));
                        let count_label = option.count.map(|c| {
                            if total_votes > 0 {
                                let pct = ((c as f64 / total_votes as f64) * 100.).round() as u64;
                                format!("{} 票 ({pct}%)", number(c))
                            } else {
                                format!("{} 票", number(c))
                            }
                        });
                        view()
                            .test_id(&format!("vote-option-{choice_id}"))
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .p(px(10.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(move || {
                                if is_selected() {
                                    tokens::ACCENT.rgba()
                                } else {
                                    tokens::BORDER.rgba()
                                }
                            })
                            .bg(move || {
                                if is_selected() {
                                    tokens::SELECTION.rgba()
                                } else {
                                    tokens::SURFACE.rgba()
                                }
                            })
                            .role(AccessibilityRole::Button)
                            .label(option.text.clone())
                            .disabled(move || closed || busy.get())
                            .on_press(move || {
                                if !closed && !busy.get_untracked() {
                                    selected.update(|s| {
                                        toggle_vote_selection(s, choice_id, max_choices);
                                    });
                                }
                            })
                            .child(option.image.clone().map(|url| {
                                image(ImageSrc::from(url))
                                    .size(px(48.))
                                    .rounded(px(6.))
                                    .object_fit(ResizeMode::Cover)
                            }))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(
                                        text(option.text.clone())
                                            .text_size(px(14.))
                                            .text_color(tokens::INK),
                                    )
                                    .child(count_label.map(|meta| {
                                        text(meta).text_size(px(12.)).text_color(tokens::MUTED)
                                    })),
                            )
                    }))
                    .child(when(
                        move || feedback.with(|f| !f.is_empty()),
                        move || {
                            text(move || feedback.get())
                                .test_id("vote-feedback")
                                .text_size(px(12.))
                                .text_color(tokens::ACCENT)
                        },
                    ))
                    .child((!closed).then(move || {
                        button(
                            ctx,
                            None,
                            move || {
                                if busy.get() {
                                    "提交中…"
                                } else {
                                    "提交投票"
                                }
                            },
                            ButtonVariant::Primary,
                            || false,
                            || false,
                            move || !busy.get() && selected.with(|s| !s.is_empty()),
                            submit,
                        )
                        .test_id("vote-submit")
                    }))
            }
        }));

    adaptive_sheet(
        ctx,
        SheetConfig::new("dynamic-vote-sheet", "动态投票"),
        close,
        body,
    )
}

fn repost_modal(
    shell: Shell,
    id: DynamicId,
    author: String,
    snippet: String,
    cb: DynamicCallbacks,
) -> View {
    let ctx = shell.ui_ctx;
    let body_text = signal(String::new());
    let busy = signal(false);
    let error = signal(String::new());

    let cb_store = stored(cb);
    let close = move || cb_store.with(|c| (c.on_close)());
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |event| {
        if event.as_str() == Some("back") {
            close();
        }
    });

    let submit = move || {
        if busy.get_untracked() {
            return;
        }
        let comment = body_text.get_untracked();
        let draft = match social::build_draft(
            "",
            &comment,
            Vec::new(),
            None,
            Access::Public,
            CommentMode::Open,
            Some(id),
        ) {
            Ok(draft) => draft,
            Err(err) => {
                error.set(dynamic_error(&err));
                return;
            }
        };
        busy.set(true);
        error.set(String::new());
        let client = shell.client.get();
        spawn(async move {
            let result = client.write(move |app| social::publish(app, draft)).await;
            busy.set(false);
            match result {
                Ok(_) => {
                    cb_store.with(|c| {
                        (c.on_close)();
                        (c.on_feedback)("已转发动态".into());
                        (c.on_published)();
                    });
                }
                Err(err) => error.set(dynamic_error(&err)),
            }
        });
    };

    let content = view()
        .flex_1()
        .min_h_0()
        .px(px(tokens::space::MD))
        .pb(px(tokens::space::LG))
        .gap(px(tokens::space::MD))
        .child(
            view()
                .w_full()
                .p(px(10.))
                .gap(px(4.))
                .rounded(px(8.))
                .bg(tokens::SURFACE)
                .border_1()
                .border_color(tokens::BORDER)
                .child(
                    text(if author.trim().is_empty() {
                        "转发原动态".to_owned()
                    } else {
                        format!("@{author}")
                    })
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens::INK),
                )
                .child((!snippet.trim().is_empty()).then(|| {
                    text(snippet)
                        .text_size(px(12.))
                        .text_color(tokens::MUTED)
                        .number_of_lines(3)
                })),
        )
        .child(
            input()
                .test_id("repost-input")
                .w_full()
                .multiline(true)
                .min_h(px(96.))
                .max_h(px(180.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(tokens::CHROME)
                .border_1()
                .border_color(tokens::BORDER)
                .text_color(tokens::INK)
                .text_size(px(14.))
                .max_length(1000)
                .placeholder("说说分享心得（选填）")
                .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
                .disabled(move || busy.get())
                .value(move || body_text.get())
                .on_change(move |value: &str| {
                    body_text.set(value.to_owned());
                    error.set(String::new());
                }),
        )
        .child(when(
            move || error.with(|s| !s.is_empty()),
            move || {
                text(move || error.get())
                    .test_id("repost-error")
                    .text_size(px(12.))
                    .text_color(tokens::status::DANGER)
            },
        ))
        .child(
            view()
                .flex_row()
                .gap(px(tokens::space::SM))
                .child(
                    button(
                        ctx,
                        None,
                        "取消",
                        ButtonVariant::Outlined,
                        || false,
                        || false,
                        move || !busy.get(),
                        close,
                    )
                    .flex_1(),
                )
                .child(
                    button(
                        ctx,
                        None,
                        move || if busy.get() { "转发中…" } else { "转发" },
                        ButtonVariant::Primary,
                        || false,
                        || false,
                        move || !busy.get(),
                        submit,
                    )
                    .test_id("repost-submit")
                    .flex_1(),
                ),
        );

    adaptive_sheet(
        ctx,
        SheetConfig::new("dynamic-repost-sheet", "转发动态"),
        close,
        content,
    )
}

fn compose_modal(
    shell: Shell,
    edit: Option<(DynamicId, Arc<Post>)>,
    initial_topic: Option<Topic>,
    cb: DynamicCallbacks,
) -> View {
    let ctx = shell.ui_ctx;
    let is_edit = edit.is_some();
    let edit_id = edit.as_ref().map(|(id, _)| *id);
    let (init_title, init_body, init_pics, init_topic, init_access, init_comments) = match &edit {
        Some((_, post)) => (
            post.title.clone(),
            plain_text(post),
            post.pictures.clone(),
            post.topic.clone(),
            if post.private {
                Access::Private
            } else {
                Access::Public
            },
            if post.comments_closed {
                CommentMode::Closed
            } else if post.comments_selected {
                CommentMode::Selected
            } else {
                CommentMode::Open
            },
        ),
        None => (
            String::new(),
            String::new(),
            Vec::new(),
            initial_topic,
            Access::Public,
            CommentMode::Open,
        ),
    };

    let title = signal(init_title);
    let body_text = signal(init_body);
    let pictures = signal_with(init_pics, SignalEquals::Never);
    let topic = signal(init_topic);
    let access = signal(init_access);
    let comments = signal(init_comments);
    let topic_open = signal(false);
    let topic_query = signal(String::new());
    let topic_results = signal_with(Vec::<Topic>::new(), SignalEquals::Never);
    let topic_loading = signal(false);
    let topic_req = crate::Task::new();
    let uploading = signal(false);
    let busy = signal(false);
    let error = signal(String::new());

    let cb_store = stored(cb);
    let close = move || cb_store.with(|c| (c.on_close)());
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |event| {
        if event.as_str() == Some("back") {
            close();
        }
    });

    let search_topic = move || {
        let keyword = topic_query.get_untracked();
        topic_loading.set(true);
        shell.load(
            topic_req,
            Priority::Interactive,
            move |app| social::search_topics(app, (!keyword.trim().is_empty()).then_some(&keyword)),
            move |result| {
                topic_loading.set(false);
                match result {
                    Ok(items) => topic_results.set(items),
                    Err(err) => error.set(dynamic_error(&err)),
                }
            },
        );
    };

    let pick_images = move || {
        if uploading.get_untracked() || busy.get_untracked() {
            return;
        }
        let current = pictures.with_untracked(Vec::len);
        let remaining = PICTURE_LIMIT.saturating_sub(current);
        if remaining == 0 {
            error.set(format!("动态最多添加 {PICTURE_LIMIT} 张图片。"));
            return;
        }
        uploading.set(true);
        error.set(String::new());
        let client = shell.client.get();
        spawn(async move {
            let request = FilePickRequest::new(true, remaining as u32)
                .max_size(20 * 1024 * 1024)
                .filter(FileFilter::new(
                    "图片",
                    ["png", "jpg", "jpeg", "gif", "webp"],
                ));
            let files = pick_files(request).await;
            for file in files {
                if pictures.with_untracked(Vec::len) >= PICTURE_LIMIT {
                    break;
                }
                if file.status != PickedStatus::Read {
                    error.set("单张图片大小不能超过 20 MiB。".into());
                    continue;
                }
                let bytes = file.data.bytes().to_vec();
                match client
                    .write(move |app| social::upload_picture_bytes(app, &bytes))
                    .await
                {
                    Ok(picture) => {
                        pictures.update(|list| {
                            if list.len() < PICTURE_LIMIT {
                                list.push(picture);
                            }
                        });
                    }
                    Err(err) => {
                        error.set(dynamic_error(&err));
                        break;
                    }
                }
            }
            uploading.set(false);
        });
    };

    let submit = move || {
        if busy.get_untracked() || uploading.get_untracked() {
            return;
        }
        let draft = match social::build_draft(
            &title.get_untracked(),
            &body_text.get_untracked(),
            pictures.get_untracked(),
            topic.get_untracked(),
            access.get_untracked(),
            comments.get_untracked(),
            None,
        ) {
            Ok(draft) => draft,
            Err(err) => {
                error.set(dynamic_error(&err));
                return;
            }
        };
        busy.set(true);
        error.set(String::new());
        let client = shell.client.get();
        spawn(async move {
            let result = match edit_id {
                Some(id) => client.write(move |app| social::edit(app, id, draft)).await,
                None => {
                    client
                        .write(move |app| social::publish(app, draft).map(|_| ()))
                        .await
                }
            };
            busy.set(false);
            match result {
                Ok(()) => {
                    cb_store.with(|c| {
                        (c.on_close)();
                        if let Some(id) = edit_id {
                            (c.on_feedback)("已保存动态修改".into());
                            (c.on_edited)(id);
                        } else {
                            (c.on_feedback)("已发布动态".into());
                            (c.on_published)();
                        }
                    });
                }
                Err(err) => error.set(dynamic_error(&err)),
            }
        });
    };

    let form = scroll()
        .flex_1()
        .min_h_0()
        .px(px(tokens::space::MD))
        .pb(px(tokens::space::LG))
        .child(
            view()
                .w_full()
                .gap(px(tokens::space::MD))
                .child(
                    view()
                        .gap(px(4.))
                        .child(
                            view()
                                .flex_row()
                                .justify_between()
                                .child(
                                    text("标题（选填）")
                                        .text_size(px(12.))
                                        .text_color(tokens::MUTED),
                                )
                                .child(
                                    text(move || {
                                        format!(
                                            "{}/{TITLE_LIMIT}",
                                            title.with(|s| s.chars().count())
                                        )
                                    })
                                    .text_size(px(12.))
                                    .text_color(tokens::MUTED),
                                ),
                        )
                        .child(
                            input()
                                .test_id("compose-title")
                                .w_full()
                                .h(px(38.))
                                .px(px(10.))
                                .rounded(px(7.))
                                .bg(tokens::CHROME)
                                .border_1()
                                .border_color(tokens::BORDER)
                                .text_color(tokens::INK)
                                .text_size(px(14.))
                                .max_length(TITLE_LIMIT as u32)
                                .placeholder("添加标题（最多 20 字）")
                                .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
                                .disabled(move || busy.get())
                                .value(move || title.get())
                                .on_change(move |value: &str| {
                                    title.set(value.to_owned());
                                    error.set(String::new());
                                }),
                        ),
                )
                .child(
                    input()
                        .test_id("compose-body")
                        .w_full()
                        .multiline(true)
                        .min_h(px(110.))
                        .max_h(px(210.))
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(tokens::CHROME)
                        .border_1()
                        .border_color(tokens::BORDER)
                        .text_color(tokens::INK)
                        .text_size(px(14.))
                        .max_length(2000)
                        .placeholder("分享新鲜事…")
                        .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
                        .disabled(move || busy.get())
                        .value(move || body_text.get())
                        .on_change(move |value: &str| {
                            body_text.set(value.to_owned());
                            error.set(String::new());
                        }),
                )
                .child(
                    view()
                        .gap(px(8.))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(dynamic(move || {
                                    topic.get().map(|t| {
                                        view()
                                            .test_id("compose-topic-chip")
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.))
                                            .px(px(10.))
                                            .py(px(5.))
                                            .rounded_full()
                                            .bg(tokens::SELECTION)
                                            .child(
                                                text(format!("#{}#", t.name))
                                                    .text_size(px(12.))
                                                    .text_color(tokens::ACCENT),
                                            )
                                            .child(
                                                view()
                                                    .test_id("compose-topic-clear")
                                                    .role(AccessibilityRole::Button)
                                                    .label("移除话题")
                                                    .on_press(move || topic.set(None))
                                                    .child(
                                                        text("×")
                                                            .text_size(px(14.))
                                                            .text_color(tokens::ACCENT),
                                                    ),
                                            )
                                    })
                                }))
                                .child(
                                    pill_button(
                                        ctx,
                                        None,
                                        "选择话题",
                                        || false,
                                        move || topic_open.get(),
                                        move || {
                                            let opening = !topic_open.get_untracked();
                                            topic_open.set(opening);
                                            if opening
                                                && topic_results.with_untracked(Vec::is_empty)
                                            {
                                                search_topic();
                                            }
                                        },
                                    )
                                    .test_id("compose-topic-toggle"),
                                ),
                        )
                        .child(when(
                            move || topic_open.get(),
                            move || {
                                view()
                                    .gap(px(8.))
                                    .p(px(10.))
                                    .rounded(px(8.))
                                    .bg(tokens::SURFACE)
                                    .border_1()
                                    .border_color(tokens::BORDER)
                                    .child(
                                        view()
                                            .flex_row()
                                            .gap(px(6.))
                                            .child(
                                                input()
                                                    .test_id("compose-topic-query")
                                                    .flex_1()
                                                    .h(px(34.))
                                                    .px(px(8.))
                                                    .rounded(px(6.))
                                                    .bg(tokens::CHROME)
                                                    .border_1()
                                                    .border_color(tokens::BORDER)
                                                    .text_color(tokens::INK)
                                                    .text_size(px(13.))
                                                    .placeholder("搜索话题关键词")
                                                    .placeholder_color(Hsla::from(
                                                        tokens::MUTED.rgba(),
                                                    ))
                                                    .value(move || topic_query.get())
                                                    .on_change(move |value: &str| {
                                                        topic_query.set(value.to_owned());
                                                    })
                                                    .on_submit(move |_: &str| search_topic()),
                                            )
                                            .child(
                                                button(
                                                    ctx,
                                                    None,
                                                    "搜索",
                                                    ButtonVariant::Outlined,
                                                    || false,
                                                    || false,
                                                    move || !topic_loading.get(),
                                                    search_topic,
                                                )
                                                .test_id("compose-topic-search"),
                                            ),
                                    )
                                    .child(dynamic(move || {
                                        if topic_loading.get() {
                                            return text("正在搜索话题…")
                                                .text_size(px(12.))
                                                .text_color(tokens::MUTED)
                                                .into_element();
                                        }
                                        let items = topic_results.get();
                                        if items.is_empty() {
                                            return text("暂无匹配话题")
                                                .text_size(px(12.))
                                                .text_color(tokens::MUTED)
                                                .into_element();
                                        }
                                        view()
                                            .flex_row()
                                            .flex_wrap()
                                            .gap(px(6.))
                                            .children(items.into_iter().take(12).map(|item| {
                                                let picked = item.clone();
                                                pill_button(
                                                    ctx,
                                                    None,
                                                    format!("#{}#", item.name),
                                                    || false,
                                                    move || {
                                                        topic.with(|current| {
                                                            current
                                                                .as_ref()
                                                                .is_some_and(|c| c.id == picked.id)
                                                        })
                                                    },
                                                    move || {
                                                        topic.set(Some(item.clone()));
                                                        topic_open.set(false);
                                                    },
                                                )
                                            }))
                                            .into_element()
                                    }))
                            },
                        )),
                )
                .child(
                    view()
                        .gap(px(8.))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(move || {
                                        let count = pictures.with(Vec::len);
                                        if uploading.get() {
                                            format!("图片 ({count}/{PICTURE_LIMIT}) · 正在上传…")
                                        } else {
                                            format!("图片 ({count}/{PICTURE_LIMIT})")
                                        }
                                    })
                                    .text_size(px(13.))
                                    .text_color(tokens::MUTED),
                                )
                                .child(
                                    button(
                                        ctx,
                                        Some(tokens::icons::MEDIA_IMAGE),
                                        "添加图片",
                                        ButtonVariant::Outlined,
                                        || false,
                                        || false,
                                        move || {
                                            !busy.get()
                                                && !uploading.get()
                                                && pictures.with(Vec::len) < PICTURE_LIMIT
                                        },
                                        pick_images,
                                    )
                                    .test_id("compose-pick-images"),
                                ),
                        )
                        .child(dynamic(move || {
                            let list: Vec<Picture> = pictures.get();
                            if list.is_empty() {
                                return None;
                            }
                            Some(view().flex_row().flex_wrap().gap(px(8.)).children(
                                list.into_iter().enumerate().map(|(i, pic)| {
                                    let thumb = mobile_client::rich::thumbnail(&pic.url, 160)
                                        .unwrap_or(pic.url);
                                    view()
                                        .test_id(&format!("compose-picture-{i}"))
                                        .size(px(72.))
                                        .rounded(px(6.))
                                        .overflow_hidden()
                                        .bg(tokens::HOVER)
                                        .child(
                                            image(ImageSrc::from(thumb))
                                                .absolute()
                                                .inset_0()
                                                .size_full()
                                                .object_fit(ResizeMode::Cover),
                                        )
                                        .child(
                                            view()
                                                .test_id(&format!("compose-picture-remove-{i}"))
                                                .absolute()
                                                .top(px(2.))
                                                .right(px(2.))
                                                .size(px(20.))
                                                .rounded_full()
                                                .bg(rgb(0).opacity(0.72))
                                                .items_center()
                                                .justify_center()
                                                .role(AccessibilityRole::Button)
                                                .label("移除图片")
                                                .on_press(move || {
                                                    pictures.update(|items| {
                                                        if i < items.len() {
                                                            items.remove(i);
                                                        }
                                                    });
                                                })
                                                .child(
                                                    text("×")
                                                        .text_size(px(12.))
                                                        .text_color(rgb(0xffffff)),
                                                ),
                                        )
                                }),
                            ))
                        })),
                )
                .child(
                    view()
                        .gap(px(6.))
                        .child(
                            view().flex_row().flex_wrap().gap(px(6.)).children(
                                [
                                    (Access::Public, "所有人可见"),
                                    (Access::Private, "仅自己可见"),
                                ]
                                .map(move |(mode, label)| {
                                    pill_button(
                                        ctx,
                                        None,
                                        label,
                                        || false,
                                        move || access.get() == mode,
                                        move || access.set(mode),
                                    )
                                }),
                            ),
                        )
                        .child(
                            view().flex_row().flex_wrap().gap(px(6.)).children(
                                [
                                    (CommentMode::Open, "允许评论"),
                                    (CommentMode::Selected, "精选评论"),
                                    (CommentMode::Closed, "关闭评论"),
                                ]
                                .map(move |(mode, label)| {
                                    pill_button(
                                        ctx,
                                        None,
                                        label,
                                        || false,
                                        move || comments.get() == mode,
                                        move || comments.set(mode),
                                    )
                                }),
                            ),
                        ),
                )
                .child(when(
                    move || error.with(|s| !s.is_empty()),
                    move || {
                        text(move || error.get())
                            .test_id("compose-error")
                            .text_size(px(12.))
                            .text_color(tokens::status::DANGER)
                    },
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(tokens::space::SM))
                        .child(
                            button(
                                ctx,
                                None,
                                "取消",
                                ButtonVariant::Outlined,
                                || false,
                                || false,
                                move || !busy.get(),
                                close,
                            )
                            .flex_1(),
                        )
                        .child(
                            button(
                                ctx,
                                None,
                                move || {
                                    if busy.get() {
                                        "提交中…"
                                    } else if is_edit {
                                        "保存"
                                    } else {
                                        "发布"
                                    }
                                },
                                ButtonVariant::Primary,
                                || false,
                                || false,
                                move || !busy.get() && !uploading.get(),
                                submit,
                            )
                            .test_id("compose-submit")
                            .flex_1(),
                        ),
                ),
        );

    adaptive_sheet(
        ctx,
        SheetConfig::new(
            "dynamic-compose-sheet",
            if is_edit {
                "编辑动态"
            } else {
                "发布动态"
            },
        ),
        close,
        form,
    )
}

fn report_modal(
    shell: Shell,
    id: DynamicId,
    author: NonZeroU64,
    author_name: String,
    cb: DynamicCallbacks,
) -> View {
    let ctx = shell.ui_ctx;
    let reason = signal(None::<u32>);
    let detail = signal(String::new());
    let busy = signal(false);
    let error = signal(String::new());

    let cb_store = stored(cb);
    let close = move || cb_store.with(|c| (c.on_close)());
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |event| {
        if event.as_str() == Some("back") {
            close();
        }
    });

    let submit = move || {
        if busy.get_untracked() {
            return;
        }
        let Some(selected_reason) = reason.get_untracked() else {
            error.set("请选择举报原因。".into());
            return;
        };
        let text = detail.get_untracked().trim().to_owned();
        let action = DynamicAction::Report {
            author,
            reason: selected_reason,
            detail: text,
        };
        if let Err(err) = social::validate_action(&action) {
            error.set(dynamic_error(&err));
            return;
        }
        busy.set(true);
        error.set(String::new());
        let client = shell.client.get();
        spawn(async move {
            let result = client
                .write(move |app| social::action(app, id, action))
                .await;
            busy.set(false);
            match result {
                Ok(()) => {
                    cb_store.with(|c| {
                        (c.on_close)();
                        (c.on_feedback)("已提交举报".into());
                    });
                }
                Err(err) => error.set(dynamic_error(&err)),
            }
        });
    };

    let content = scroll()
        .flex_1()
        .min_h_0()
        .px(px(tokens::space::MD))
        .pb(px(tokens::space::LG))
        .child(
            view()
                .w_full()
                .gap(px(tokens::space::MD))
                .child(
                    text(if author_name.trim().is_empty() {
                        "选择举报原因".to_owned()
                    } else {
                        format!("举报 {author_name} 的动态")
                    })
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens::INK),
                )
                .child(view().flex_row().flex_wrap().gap(px(8.)).children(
                    DYNAMIC_REPORT_REASONS.iter().map(move |&(code, label)| {
                        pill_button(
                            ctx,
                            None,
                            label,
                            || false,
                            move || reason.get() == Some(code),
                            move || {
                                reason.set(Some(code));
                                error.set(String::new());
                            },
                        )
                        .test_id(&format!("report-reason-{code}"))
                    }),
                ))
                .child(
                    input()
                        .test_id("report-detail")
                        .w_full()
                        .multiline(true)
                        .min_h(px(76.))
                        .max_h(px(140.))
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(tokens::CHROME)
                        .border_1()
                        .border_color(tokens::BORDER)
                        .text_color(tokens::INK)
                        .text_size(px(14.))
                        .max_length(300)
                        .placeholder(move || {
                            if reason.get() == Some(OTHER_REPORT_REASON) {
                                "请填写举报说明（必填）".to_owned()
                            } else {
                                "补充说明（选填）".to_owned()
                            }
                        })
                        .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
                        .disabled(move || busy.get())
                        .value(move || detail.get())
                        .on_change(move |value: &str| {
                            detail.set(value.to_owned());
                            error.set(String::new());
                        }),
                )
                .child(when(
                    move || error.with(|s| !s.is_empty()),
                    move || {
                        text(move || error.get())
                            .test_id("report-error")
                            .text_size(px(12.))
                            .text_color(tokens::status::DANGER)
                    },
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(tokens::space::SM))
                        .child(
                            button(
                                ctx,
                                None,
                                "取消",
                                ButtonVariant::Outlined,
                                || false,
                                || false,
                                move || !busy.get(),
                                close,
                            )
                            .flex_1(),
                        )
                        .child(
                            button(
                                ctx,
                                None,
                                move || {
                                    if busy.get() {
                                        "提交中…"
                                    } else {
                                        "提交举报"
                                    }
                                },
                                ButtonVariant::Primary,
                                || false,
                                || false,
                                move || !busy.get() && reason.get().is_some(),
                                submit,
                            )
                            .test_id("report-submit")
                            .flex_1(),
                        ),
                ),
        );

    adaptive_sheet(
        ctx,
        SheetConfig::new("dynamic-report-sheet", "举报动态"),
        close,
        content,
    )
}

fn delete_confirm_modal(shell: Shell, id: DynamicId, cb: DynamicCallbacks) -> View {
    let cb_store = stored(cb);
    let focus = signal(false);
    let busy = signal(false);

    on_back_press(move || {
        if !busy.get_untracked() {
            cb_store.with(|c| (c.on_close)());
        }
        true
    });

    let choose = move |confirmed: bool| {
        if busy.get_untracked() {
            return;
        }
        if !confirmed {
            cb_store.with(|c| (c.on_close)());
            return;
        }
        busy.set(true);
        let client = shell.client.get();
        spawn(async move {
            let result = client
                .write(move |app| social::action(app, id, DynamicAction::Delete))
                .await;
            busy.set(false);
            match result {
                Ok(()) => {
                    cb_store.with(|c| {
                        (c.on_close)();
                        (c.on_feedback)("动态已删除".into());
                        (c.on_deleted)(id);
                    });
                }
                Err(err) => {
                    cb_store.with(|c| {
                        (c.on_close)();
                        (c.on_feedback)(dynamic_error(&err));
                    });
                }
            }
        });
    };

    on_host_event("giligili.key", move |event| {
        if let Some(key) = event.as_str() {
            confirmation_key(key, focus, choose);
        }
    });

    confirmation_dialog(
        shell,
        "删除这条动态？",
        Some("删除后无法恢复。".into()),
        "删除",
        true,
        focus,
        move || !busy.get(),
        choose,
    )
    .test_id("dynamic-delete-confirm")
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::dynamics::{Person, ReservationToggle, Segment, Stats};
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;

    #[test]
    fn vote_selection_enforces_single_and_multi_choice_limits() {
        let mut selected = BTreeSet::new();
        let a = NonZeroU64::new(1).unwrap();
        let b = NonZeroU64::new(2).unwrap();
        let c = NonZeroU64::new(3).unwrap();

        assert!(toggle_vote_selection(&mut selected, a, 1));
        assert_eq!(selected.len(), 1);
        assert!(toggle_vote_selection(&mut selected, b, 1));
        assert_eq!(selected, BTreeSet::from([b]));
        assert!(toggle_vote_selection(&mut selected, b, 1));
        assert!(selected.is_empty());

        assert!(toggle_vote_selection(&mut selected, a, 2));
        assert!(toggle_vote_selection(&mut selected, b, 2));
        assert!(!toggle_vote_selection(&mut selected, c, 2));
        assert_eq!(selected, BTreeSet::from([a, b]));
    }

    fn sample_post() -> Arc<Post> {
        Arc::new(Post {
            id: DynamicId(NonZeroU64::new(42).unwrap()),
            author: Some(Person {
                id: NonZeroU64::new(7).unwrap(),
                name: "动态作者".into(),
                avatar: None,
            }),
            published: "今天 12:00".into(),
            published_action: None,
            title: "原标题".into(),
            body: vec![Segment::Text("原正文内容".into())],
            caption: None,
            commercial: false,
            pictures: vec![Picture {
                url: "https://i0.hdslb.com/sample-1.jpg".into(),
                width: 640,
                height: 480,
                motion: None,
            }],
            topic: Some(Topic {
                id: NonZeroU64::new(99).unwrap(),
                name: "测试话题".into(),
            }),
            original: None,
            media: None,
            stats: Stats::default(),
            pinned: false,
            private: false,
            vote: None,
            vote_title: None,
            reservation: None,
            comment_subject: None,
            folded: None,
            folded_ids: Vec::new(),
            full_text_in_opus: false,
            comments_closed: false,
            comments_selected: false,
        })
    }

    #[component]
    fn ModalHarness() -> impl IntoElement {
        crate::with_shell(|shell| {
            let active = signal_with(None::<DynamicModal>, SignalEquals::Never);
            let closed = signal(0u32);
            let cb = DynamicCallbacks {
                on_close: Rc::new(move || {
                    active.set(None);
                    closed.update(|n| *n += 1);
                }),
                on_feedback: Rc::new(|_| {}),
                on_open_target: Rc::new(|_| {}),
                on_published: Rc::new(|| {}),
                on_edited: Rc::new(|_| {}),
                on_deleted: Rc::new(|_| {}),
            };
            view()
                .size_full()
                .flex_col()
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(4.))
                        .child(
                            view()
                                .test_id("open-compose-new")
                                .on_press(move || {
                                    active.set(Some(DynamicModal::Compose {
                                        edit: None,
                                        initial_topic: Some(Topic {
                                            id: NonZeroU64::new(10).unwrap(),
                                            name: "初始话题".into(),
                                        }),
                                    }))
                                })
                                .child(text("新建")),
                        )
                        .child(
                            view()
                                .test_id("open-compose-edit")
                                .on_press(move || {
                                    let post = sample_post();
                                    active.set(Some(DynamicModal::Compose {
                                        edit: Some((post.id, post)),
                                        initial_topic: None,
                                    }))
                                })
                                .child(text("编辑")),
                        )
                        .child(
                            view()
                                .test_id("open-report")
                                .on_press(move || {
                                    active.set(Some(DynamicModal::Report {
                                        id: DynamicId(NonZeroU64::new(42).unwrap()),
                                        author: NonZeroU64::new(7).unwrap(),
                                        author_name: "作者A".into(),
                                    }))
                                })
                                .child(text("举报")),
                        )
                        .child(
                            view()
                                .test_id("open-repost")
                                .on_press(move || {
                                    active.set(Some(DynamicModal::Repost {
                                        id: DynamicId(NonZeroU64::new(42).unwrap()),
                                        author: "作者A".into(),
                                        snippet: "转发预览文本".into(),
                                    }))
                                })
                                .child(text("转发")),
                        )
                        .child(
                            view()
                                .test_id("open-delete")
                                .on_press(move || {
                                    active.set(Some(DynamicModal::DeleteConfirm {
                                        id: DynamicId(NonZeroU64::new(42).unwrap()),
                                    }))
                                })
                                .child(text("删除")),
                        )
                        .child(
                            view()
                                .test_id("open-reactions")
                                .on_press(move || {
                                    active.set(Some(DynamicModal::Reactions {
                                        id: DynamicId(NonZeroU64::new(42).unwrap()),
                                        initial: ReactionKind::Likes,
                                    }))
                                })
                                .child(text("赞转")),
                        ),
                )
                .child(text(move || format!("closed:{}", closed.get())))
                .child(dynamic(move || {
                    let modal = active.get()?;
                    let cb = cb.clone();
                    Some(untracked(|| render_modal(shell, modal, cb)))
                }))
        })
    }

    #[test]
    fn headless_modals_validate_compose_edit_report_repost_delete_and_reactions()
    -> Result<(), String> {
        let private = tempfile::tempdir().map_err(|_| "tempdir")?;
        let root = windowed_root::<ModalHarness>()
            .app_id("io.github.giligili.social.modals.test")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(840.),
            height: px(640.),
        };
        let dir = private.path();
        cfg.support_dir = Some(dir.join("runtime"));
        cfg.data_dir = Some(dir.join("state"));
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv": false,
                "smallest_width_dp": 840,
                "secure_storage": true,
                "files": crate::fixture_storage().join("files"),
                "cache": crate::fixture_storage().join("cache")
            }),
        )?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:open-compose-new")?;

        ui.press("id:open-compose-new")?;
        ui.wait_for("id:dynamic-compose-sheet")?;
        assert!(ui.shows("#初始话题#"));
        ui.press("id:compose-topic-clear")?;
        assert!(ui.screen().id("id:compose-topic-chip").is_err());
        ui.press("id:compose-submit")?;
        ui.wait_for("id:compose-error")?;
        assert!(ui.shows("请输入动态正文或添加图片。"));
        ui.back()?;
        ui.wait_for("text:closed:1")?;

        ui.press("id:open-compose-edit")?;
        ui.wait_for("id:dynamic-compose-sheet")?;
        assert!(ui.shows("编辑动态"));
        assert!(ui.shows("#测试话题#"));
        assert!(ui.screen().id("id:compose-picture-0").is_ok());
        ui.press("id:compose-picture-remove-0")?;
        assert!(ui.screen().id("id:compose-picture-0").is_err());
        ui.back()?;
        ui.wait_for("text:closed:2")?;

        ui.press("id:open-report")?;
        ui.wait_for("id:dynamic-report-sheet")?;
        ui.press("id:report-reason-0")?;
        ui.press("id:report-submit")?;
        ui.wait_for("id:report-error")?;
        assert!(ui.shows("请填写举报说明。"));
        ui.back()?;
        ui.wait_for("text:closed:3")?;

        ui.press("id:open-repost")?;
        ui.wait_for("id:dynamic-repost-sheet")?;
        assert!(ui.shows("转发预览文本"));
        ui.back()?;
        ui.wait_for("text:closed:4")?;

        ui.press("id:open-delete")?;
        ui.wait_for("id:dynamic-delete-confirm")?;
        assert!(ui.shows("删除这条动态？"));
        ui.press("text:取消")?;
        ui.wait_for("text:closed:5")?;

        ui.press("id:open-reactions")?;
        ui.wait_for("id:dynamic-reactions-sheet")?;
        ui.press("id:reactions-tab-reposts")?;
        ui.back()?;
        ui.wait_for("text:closed:6")?;
        Ok(())
    }

    #[component]
    fn CardsHarness() -> impl IntoElement {
        let state = signal("idle");
        let reservation = Reservation {
            id: NonZeroU64::new(5).unwrap(),
            title: "晚间直播预约".into(),
            time: Some("今晚 20:00".into()),
            participation: Some("88 人预约".into()),
            total: Some(88),
            control: ReservationControl::Toggle(ReservationToggle {
                status: 0,
                checked_status: 1,
                check_label: "已预约".into(),
                uncheck_label: "立即预约".into(),
            }),
        };
        view()
            .size_full()
            .p(px(16.))
            .gap(px(10.))
            .child(text(move || state.get()))
            .child(vote_card("c0", Some("周末玩什么"), false, move || {
                state.set("vote-opened")
            }))
            .child(reservation_card(
                "c0",
                &reservation,
                || false,
                false,
                move || state.set("reservation-toggled"),
                move |_| state.set("reservation-link"),
            ))
    }

    #[test]
    fn inline_vote_and_reservation_cards_trigger_expected_actions() -> Result<(), String> {
        let mut cfg = EngineConfig::new(windowed_root::<CardsHarness>());
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(400.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        assert!(ui.shows("周末玩什么"));
        assert!(ui.shows("晚间直播预约"));
        assert!(ui.shows("立即预约"));
        ui.press("id:dynamic-vote-card-c0")?;
        assert!(ui.shows("vote-opened"));
        ui.press("id:dynamic-reservation-toggle-c0")?;
        assert!(ui.shows("reservation-toggled"));
        Ok(())
    }
}
