use std::num::NonZeroU64;

use crate::kit::{
    controls::{self, ButtonVariant},
    search::search_field,
    sheet::{SheetConfig, adaptive_sheet},
};
use app_core::messages::{ConversationId, ShareCard};
use nsh_client::messages::{self, Contact, ContactCursor, ContactFilter};
use nsh_core::element::ImageSrc;
use ui_nsh_widgets::relations::selection_badge;

use super::*;

#[derive(Clone, PartialEq, Eq)]
enum LoadState {
    Loading,
    Guest,
    Failed(String),
    Ready,
}

fn contact_browser(
    shell: Shell,
    share_card: Option<ShareCard>,
    close: impl Fn() + Copy + 'static,
    on_pick: impl Fn(ConversationId, String) + Copy + 'static,
    on_sent: impl Fn(&str) + Copy + 'static,
) -> View {
    let ctx = shell.ui_ctx;
    let sharing = share_card.is_some();
    let initial_filter = if sharing {
        ContactFilter::Recent
    } else {
        ContactFilter::Following
    };
    let filters: &'static [ContactFilter] = if sharing {
        &[
            ContactFilter::Recent,
            ContactFilter::Following,
            ContactFilter::Fans,
        ]
    } else {
        &[ContactFilter::Following, ContactFilter::Fans]
    };
    let filter = signal(initial_filter);
    let query = signal(String::new());
    let submitted = signal(String::new());
    let owner = signal(None::<NonZeroU64>);
    let items = signal_with(Vec::<Contact>::new(), SignalEquals::Never);
    let next_cursor = stored(None::<ContactCursor>);
    let state = signal(LoadState::Loading);
    let request = Task::new();
    let selected = signal(None::<Contact>);
    let sending = signal(false);
    let send_error = signal(String::new());

    let load = move |append: bool| {
        let active_filter = filter.get_untracked();
        let active_query = submitted.get_untracked();
        let expected_owner = owner.get_untracked();
        let cursor = if append { next_cursor.get() } else { None };
        if !append {
            items.set(Vec::new());
            next_cursor.replace(None);
        }
        state.set(LoadState::Loading);
        shell.load(
            request,
            Priority::Interactive,
            move |app| {
                messages::contacts(app, expected_owner, active_filter, &active_query, cursor)
            },
            move |result| match result {
                Ok(page) => {
                    owner.set(Some(page.owner));
                    next_cursor.replace(page.next);
                    items.update(|list| {
                        if append {
                            list.extend(page.items);
                        } else {
                            *list = page.items;
                        }
                    });
                    state.set(LoadState::Ready);
                }
                Err(err) if err.needs_sign_in() => {
                    owner.set(None);
                    items.set(Vec::new());
                    next_cursor.replace(None);
                    state.set(LoadState::Guest);
                }
                Err(err) => {
                    state.set(LoadState::Failed(describe(&err)));
                }
            },
        );
    };

    effect(move || {
        let _ = shell.identity_epoch.get();
        let _ = filter.get();
        let _ = submitted.get();
        untracked(move || load(false));
    });

    let dismiss = move || {
        if sending.get_untracked() {
            return;
        }
        request.cancel();
        dismiss_keyboard();
        close();
    };
    on_back_press(move || {
        dismiss();
        true
    });
    crate::host::on_event(crate::host::KEY, move |e| {
        if e.as_str() == Some("back") {
            dismiss();
        }
    });

    let card_for_send = share_card.clone();
    let do_send = move || {
        let (Some(card), Some(recipient), Some(actor)) = (
            card_for_send.clone(),
            selected.get_untracked(),
            owner.get_untracked(),
        ) else {
            return;
        };
        if sending.get_untracked() {
            return;
        }
        sending.set(true);
        send_error.set(String::new());
        let client = shell.client.get();
        let epoch = shell.identity_epoch.get_untracked();
        let scope = Owner::current();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| messages::send_share_card(app, actor, recipient.id, card))
                    .await;
                if shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                if scope.is_live() {
                    sending.set(false);
                }
                match result {
                    Ok(()) => {
                        on_sent("已分享到私信");
                        if scope.is_live() {
                            dismiss_keyboard();
                            close();
                        }
                    }
                    Err(err) if scope.is_live() => send_error.set(describe(&err)),
                    Err(err) => on_sent(&describe(&err)),
                }
            });
        });
    };

    let apply_search = move || {
        dismiss_keyboard();
        submitted.set(query.get_untracked().trim().to_owned());
    };

    let direct_uid = computed(move || {
        let uid = query.with(|s| s.trim().parse::<NonZeroU64>().ok())?;
        (owner.get() != Some(uid)).then_some(uid)
    });

    let choose_contact = move |contact: Contact| {
        if sharing {
            send_error.set(String::new());
            selected.set(Some(contact));
        } else {
            dismiss_keyboard();
            on_pick(contact.id, contact.name);
            close();
        }
    };

    let card_preview = share_card.map(|card| {
        let cover = nsh_client::catalog::cover_url(card.cover.as_deref(), 200, false);
        view()
            .test_id("share-dm-preview")
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .p(px(10.))
            .rounded(px(tokens::radius::SM))
            .bg(tokens::SURFACE)
            .border_1()
            .border_color(tokens::hairline)
            .child(cover.map(|url| {
                image(ImageSrc::from(url))
                    .w(px(64.))
                    .h(px(40.))
                    .rounded(px(tokens::radius::SM))
                    .object_fit(ResizeMode::Cover)
                    .flex_none()
            }))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        text(card.title)
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens::INK)
                            .number_of_lines(2),
                    )
                    .child((!card.description.trim().is_empty()).then(|| {
                        text(card.description)
                            .text_size(px(11.))
                            .text_color(tokens::MUTED)
                            .number_of_lines(1)
                    })),
            )
    });

    let filter_bar = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .children(filters.iter().copied().enumerate().map(|(idx, kind)| {
            controls::pill_button(
                ctx,
                None,
                kind.label(),
                || false,
                move || filter.get() == kind,
                move || {
                    if filter.get_untracked() != kind {
                        filter.set(kind);
                    }
                },
            )
            .test_id(&format!("contacts-filter-{idx}"))
        }));

    let search_bar = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(
            view().flex_1().min_w_0().child(
                search_field(ctx, "搜索联系人或输入 UID", 40, || false)
                    .test_id("contacts-search-input")
                    .value(query)
                    .disabled(sending)
                    .on_change(move |s: &str| {
                        query.set(s.to_owned());
                        if s.trim().is_empty() && !submitted.with_untracked(String::is_empty) {
                            submitted.set(String::new());
                        }
                    })
                    .return_key_type(ReturnKeyType::Search)
                    .on_submit(move |_: &str| apply_search()),
            ),
        )
        .child(
            controls::pill_button(ctx, Some(SEARCH), "搜索", || false, || false, apply_search)
                .test_id("contacts-search-submit"),
        );

    let uid_action = dynamic(move || {
        let uid = direct_uid.get()?;
        let label_text = if sharing {
            format!("选择 UID {uid}")
        } else {
            format!("私信 UID {uid}")
        };
        Some(
            controls::pill_button(
                ctx,
                Some(PROFILE),
                label_text,
                || false,
                || false,
                move || {
                    choose_contact(Contact {
                        id: ConversationId::Direct(uid),
                        name: format!("UID {uid}"),
                        avatar: None,
                        subtitle: String::new(),
                    });
                },
            )
            .test_id("contacts-direct-uid"),
        )
    });

    let list_body = view()
        .w_full()
        .flex_1()
        .min_h(px(180.))
        .child(dynamic(move || {
            let list_items = items.get();
            if list_items.is_empty() {
                return match state.get() {
                    LoadState::Loading => Notice::Loading.panel(ctx, "正在读取联系人…", None),
                    LoadState::Guest => Notice::SignIn.panel(ctx, "请先登录主账号", None),
                    LoadState::Failed(msg) => {
                        Notice::Error.action(ctx, msg, "重试", || false, move || load(false))
                    }
                    LoadState::Ready => Notice::Empty.panel(ctx, "没有找到联系人", None),
                };
            }
            let chosen_id = selected.get().map(|c| c.id);
            let rows = list_items
                .into_iter()
                .enumerate()
                .map(move |(index, contact)| {
                    let is_selected = chosen_id == Some(contact.id);
                    let avatar = contact
                        .avatar
                        .as_deref()
                        .and_then(|url| nsh_client::rich::thumbnail(url, 96));
                    let name = contact.name.clone();
                    let subtitle = contact.subtitle.clone();
                    let picked = contact.clone();
                    view()
                        .test_id(&format!("contact-row-{index}"))
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .px(px(10.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(tokens::hairline)
                        .rounded(px(tokens::radius::SM))
                        .when(is_selected, |v| v.bg(tokens::HOVER))
                        .role(AccessibilityRole::Button)
                        .label(name.clone())
                        .on_press(move || choose_contact(picked.clone()))
                        .child(crate::kit::media::avatar(avatar.as_deref(), 36.))
                        .child(
                            view()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(
                                    text(name)
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(tokens::INK)
                                        .number_of_lines(1),
                                )
                                .child((!subtitle.trim().is_empty()).then(|| {
                                    text(subtitle)
                                        .text_size(px(12.))
                                        .text_color(tokens::MUTED)
                                        .number_of_lines(1)
                                })),
                        )
                        .child(sharing.then(|| selection_badge(is_selected)))
                });
            let footer = match state.get() {
                LoadState::Loading => Some(Notice::Loading.inline(ctx, "正在加载更多…")),
                LoadState::Failed(msg) => Some(
                    view()
                        .items_center()
                        .gap(px(6.))
                        .child(Notice::Error.inline(ctx, msg))
                        .child(controls::pill_button(
                            ctx,
                            None,
                            "重试",
                            || false,
                            || false,
                            move || load(true),
                        )),
                ),
                LoadState::Ready if next_cursor.with(|c| c.is_some()) => Some(
                    view().items_center().py(px(6.)).child(
                        controls::pill_button(
                            ctx,
                            None,
                            "加载更多",
                            || false,
                            || false,
                            move || load(true),
                        )
                        .test_id("contacts-load-more"),
                    ),
                ),
                _ => None,
            };
            view().w_full().flex_1().min_h_0().child(
                scroll()
                    .flex_1()
                    .child(view().w_full().children(rows).children(footer)),
            )
        }));

    let footer_bar = sharing.then(move || {
        view()
            .w_full()
            .pt(px(8.))
            .border_t_1()
            .border_color(tokens::hairline)
            .gap(px(6.))
            .child(when(
                move || !send_error.with(String::is_empty),
                move || {
                    text(move || send_error.get())
                        .test_id("share-dm-error")
                        .text_size(px(12.))
                        .text_color(tokens::status::DANGER)
                },
            ))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        label(
                            move || {
                                selected.with(|sel| match sel {
                                    Some(c) => format!("发送给：{}", c.name),
                                    None => "请选择一位收件人".into(),
                                })
                            },
                            13.,
                            tokens::MUTED,
                        )
                        .flex_1()
                        .min_w_0()
                        .number_of_lines(1),
                    )
                    .child(
                        controls::pill_button(ctx, None, "取消", || false, || false, dismiss)
                            .test_id("share-dm-cancel"),
                    )
                    .child(
                        controls::button(
                            ctx,
                            None,
                            "发送",
                            ButtonVariant::Primary,
                            || false,
                            || false,
                            move || {
                                !sending.get()
                                    && selected.with(Option::is_some)
                                    && owner.get().is_some()
                            },
                            do_send,
                        )
                        .test_id("share-dm-send"),
                    ),
            )
    });

    let content = view()
        .w_full()
        .flex_1()
        .min_h_0()
        .p(px(14.))
        .gap(px(10.))
        .children(card_preview)
        .child(filter_bar)
        .child(search_bar)
        .child(uid_action)
        .child(list_body)
        .children(footer_bar);

    adaptive_sheet(
        ctx,
        SheetConfig::new(
            if sharing {
                "share-dm-sheet"
            } else {
                "contacts-sheet"
            },
            if sharing {
                "通过私信分享"
            } else {
                "通讯录"
            },
        ),
        dismiss,
        content,
    )
}

pub(in crate::features) fn share_modal(
    shell: Shell,
    card: ShareCard,
    close: impl Fn() + Copy + 'static,
    on_sent: impl Fn(&str) + Copy + 'static,
) -> View {
    contact_browser(shell, Some(card), close, |_, _| {}, on_sent)
}

pub(super) fn contacts_sheet(
    shell: Shell,
    close: impl Fn() + Copy + 'static,
    on_pick: impl Fn(ConversationId, String) + Copy + 'static,
) -> View {
    contact_browser(shell, None, close, on_pick, |_| {})
}
