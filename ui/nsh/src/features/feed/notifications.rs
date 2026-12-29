mod actions;
mod share;
pub(in crate::features) use share::share_modal;
use std::sync::{Arc, Mutex};
use ui_model::messages::{NoticeEmoteQueue, NoticeEmotes};
use ui_nsh_widgets::{messages as workspace, rich_text::Run as RichRun};

use super::*;
use crate::kit::{
    ScrollableTabs,
    controls::{self, ButtonVariant, button, pill_button},
    focus::{focus_card_chrome, focus_ring_only},
    navigation::{toolbar, toolbar_button},
};
use crate::picker::Picker;
use app_core::messages::{
    MessageTarget, NoticeKind, NoticeSubject, Notification, SessionGroup, UnreadCounts,
};
use mobile_client::messages::{
    self, Action, Command, Cursor as MessageCursor, Page as MessagePage, Row, SessionFilter,
};
use nsh_core::notifications::{Notification as SystemNotification, NotificationPermission};
use std::num::NonZeroU64;

const NOTIFICATION_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Clone, Copy)]
pub(super) struct Badges {
    incoming: Signal<UnreadCounts>,
    counts: Memo<UnreadCounts>,
    pub(super) total: Memo<u64>,
    tracker: Stored<Arc<Mutex<messages::UnreadTracker>>>,
    request: Task,
    poll: Task,
}

fn unread_total(counts: UnreadCounts) -> u64 {
    NoticeKind::ALL
        .into_iter()
        .map(|kind| counts.for_notice(kind))
        .fold(0, u64::saturating_add)
}

impl Badges {
    pub(super) fn new(shell: Shell) -> Self {
        let incoming = signal(UnreadCounts::default());
        let counts = computed(move || shell.preferences.with(|p| p.badges.visible(incoming.get())));
        let badges = Self {
            incoming,
            counts,
            total: computed(move || {
                if shell.tv {
                    return 0;
                }
                let counts = counts.get();
                unread_total(counts).saturating_add(counts.conversations)
            }),
            tracker: stored(Arc::new(Mutex::new(messages::UnreadTracker::default()))),
            request: Task::new(),
            poll: Task::new(),
        };
        effect(move || {
            let _ = shell.identity_epoch.get();
            badges.request.cancel();
            badges
                .tracker
                .replace(Arc::new(Mutex::new(messages::UnreadTracker::default())));
            incoming.set(UnreadCounts::default());
            if !shell.tv {
                close_all_notifications();
                set_badge(0);
            }
            if lifecycle() == Lifecycle::Active {
                badges.refresh(shell);
            }
        });
        effect(move || {
            let active = lifecycle() == Lifecycle::Active;
            let enabled = !shell.tv && shell.preferences.with(|p| p.system_notifications);
            badges.poll.cancel();
            if !shell.tv && !enabled {
                set_badge(0);
            }
            if active && enabled {
                badges.refresh(shell);
                badges.poll.start(async move {
                    loop {
                        timer(NOTIFICATION_POLL_INTERVAL).await;
                        if lifecycle() != Lifecycle::Active
                            || !shell.preferences.with_untracked(|p| p.system_notifications)
                        {
                            break;
                        }
                        badges.refresh(shell);
                    }
                });
            }
        });
        badges
    }

    fn refresh(self, shell: Shell) {
        if shell.tv {
            return;
        }
        let prefs = shell.preferences.get_untracked();
        let emit_alerts = !shell.tv && prefs.system_notifications;
        let tracker = self.tracker.get();
        let epoch = shell.identity_epoch.get_untracked();
        shell.load(
            self.request,
            Priority::Background,
            move |app| {
                let mut guard = tracker
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.poll(app, prefs.badges, emit_alerts)
            },
            move |result| match result {
                Ok((counts, alerts)) => {
                    if epoch != shell.identity_epoch.get_untracked() {
                        return;
                    }
                    self.incoming.set(counts);
                    if !shell.tv {
                        let current_prefs = shell.preferences.get_untracked();
                        if current_prefs.system_notifications {
                            let badge = self.total.get_untracked().min(u64::from(u32::MAX)) as u32;
                            set_badge(badge);
                            if !alerts.is_empty() {
                                let preview_body = current_prefs.badges.notification_preview;
                                shell.owner.run(|| {
                                    spawn(async move {
                                        if notification_permission().await
                                            != NotificationPermission::Granted
                                        {
                                            return;
                                        }
                                        for alert in alerts {
                                            let body = alert.format_body(preview_body);
                                            let _ = show_notification(SystemNotification::new(
                                                alert.id,
                                                alert.title,
                                                body,
                                            ))
                                            .await;
                                        }
                                    });
                                });
                            }
                        } else {
                            set_badge(0);
                        }
                    }
                }
                Err(error) => log::warn!("notification badges: {}", error.diagnostic()),
            },
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Back,
    Tabs,
    Refresh,
    Row(usize),
    Action,
}

#[derive(Clone, PartialEq, Eq)]
enum State {
    Loading,
    Guest,
    Failed(String),
    Ready,
}

#[derive(Clone, Copy)]
struct Panel {
    selected: Signal<Option<MessagePage>>,
    selected_index: Memo<Option<usize>>,
    split: Memo<bool>,
    emotes: Signal<NoticeEmotes>,
    emote_queue: Stored<NoticeEmoteQueue>,
    emote_request: Task,
    parent: Option<Stored<Panel>>,
    detail_menu: Stored<bool>,
    contacts_open: Signal<bool>,
    report_target: Signal<Option<actions::ReportTarget>>,
    emote_open: Signal<bool>,
    chat_emotes: Signal<Option<Result<Rc<Vec<app_core::comments::Emote>>, String>>>,
    chat_emote_request: Task,

    shell: Shell,
    rail: PageRail,
    badges: Badges,
    tab: Signal<usize>,
    browser: Stored<Browser>,
    page: Signal<MessagePage>,
    stack: Stored<Vec<MessagePage>>,
    owner: Signal<Option<NonZeroU64>>,
    draft: Signal<String>,
    sending: Signal<bool>,
    picker: Picker,
    menu: Signal<bool>,
    commands: Stored<Vec<Command>>,
    confirming: Stored<bool>,
    revision: Signal<u64>,
    status: Signal<String>,
    rows: Signal<Vec<Row>>,
    next: Stored<Option<MessageCursor>>,
    state: Signal<State>,
    request: Task,
    focus: Signal<Focus>,
    list: ElementRef,
    account: Signal<bool>,
}

pub(super) fn page(
    b: Browser,
    peer: Option<NonZeroU64>,
    initial_notice: Option<NoticeKind>,
    close: impl Fn() + Copy + 'static,
) -> View {
    let shell = b.shell;
    let ctx = shell.ui_ctx;
    let inbox = !shell.tv;
    let inbox_rows = signal_with(Vec::<Row>::new(), SignalEquals::Never);
    let selected: Signal<Option<MessagePage>> = signal(None);
    let selected_index = computed(move || {
        let current = selected.get()?;
        inbox_rows.with(|rows| rows.iter().position(|row| row.opens(&current)))
    });
    let initial_tab = match initial_notice {
        Some(kind) => {
            NoticeKind::ALL
                .iter()
                .position(|k| *k == kind)
                .unwrap_or_default()
                + usize::from(inbox)
        }
        None => 0,
    };
    let root_page = signal(if let Some(kind) = initial_notice {
        MessagePage::Notices(kind)
    } else if inbox {
        MessagePage::Inbox(SessionGroup::MAIN)
    } else {
        MessagePage::Notices(NoticeKind::Reply)
    });
    let split = computed(move || {
        let c = ctx.get();
        c.is_tablet()
            && c.content_width() >= 840.
            && c.safe_width() > c.safe_height()
            && matches!(
                root_page.get(),
                MessagePage::Inbox(_) | MessagePage::Assistant
            )
            && peer.is_none()
    });
    let p = Panel {
        emotes: signal_with(NoticeEmotes::default(), SignalEquals::Never),
        emote_queue: stored(NoticeEmoteQueue::default()),
        emote_request: Task::new(),
        split,
        selected,
        selected_index,
        parent: None,
        detail_menu: stored(false),
        contacts_open: signal(false),
        report_target: signal_with(None, SignalEquals::Never),
        emote_open: signal(false),
        chat_emotes: signal_with(None, SignalEquals::Never),
        chat_emote_request: Task::new(),

        browser: stored(b),
        page: root_page,
        stack: stored(Vec::new()),
        draft: signal(String::new()),
        sending: signal(false),
        picker: Picker::for_shell(shell),
        menu: signal(false),
        commands: stored(Vec::new()),
        confirming: stored(false),
        revision: signal(0),
        status: signal(String::new()),
        owner: signal(None),
        shell,
        rail: PageRail::new(Some(b), Primary::Notifications, || false),
        badges: b.notices,
        tab: signal(initial_tab),
        rows: inbox_rows,
        next: stored(None),
        state: signal(State::Loading),
        request: Task::new(),
        focus: signal(Focus::Tabs),
        list: element_ref(),
        account: signal(false),
    };
    let chat = Panel {
        parent: Some(stored(p)),
        page: signal(MessagePage::Assistant),
        rows: signal_with(Vec::new(), SignalEquals::Never),
        next: stored(None),
        state: signal(State::Loading),
        request: Task::new(),
        list: element_ref(),
        revision: signal(0),
        focus: signal(Focus::Tabs),
        ..p
    };
    let self_chat_closed = stored(false);
    effect(move || {
        let _ = shell.identity_epoch.get();
        untracked(move || {
            p.chat_emote_request.cancel();
            p.emotes.set(NoticeEmotes::default());
            p.chat_emotes.set(None);
            p.emote_open.set(false);
            p.contacts_open.set(false);
            p.report_target.set(None);
            p.stack.with(Vec::clear);
            p.owner.set(None);
            p.sending.set(false);
            if let Some(uid) = peer
                && b.main_uid() == Some(uid)
            {
                if !self_chat_closed.replace(true) {
                    b.notify("无法给自己发私信");
                    close();
                }
                return;
            }
            p.reset_page();
            if let Some(uid) = peer {
                p.selected.set(Some(MessagePage::Chat(
                    app_core::messages::ConversationId::Direct(uid),
                    b.creator.title(uid),
                )));
            }
        });
    });
    if let Some(uid) = peer {
        effect(move || {
            if (b.main_uid() == Some(uid) || chat.owner.get() == Some(uid))
                && !self_chat_closed.replace(true)
            {
                untracked(move || {
                    b.notify("无法给自己发私信");
                    close();
                });
            }
        });
    }
    effect(move || {
        let _ = shell.identity_epoch.get();
        let selected = p.selected.get();
        untracked(move || {
            dismiss_keyboard();
            chat.emote_open.set(false);
            chat.draft.set(String::new());
            chat.status.set(String::new());
            if let Some(page) = selected {
                chat.page.set(page);
                chat.load(false);
            } else {
                chat.request.cancel();
                chat.revision.update(|r| *r += 1);
                chat.rows.set(Vec::new());
            }
        })
    });
    let split = move || split.get();
    let single = move || p.selected.get().is_some() && !split();
    let choose = move |i| {
        if p.detail_menu.get() {
            chat.choose(i)
        } else {
            p.choose(i)
        }
    };
    let peer_avatar = move || {
        dynamic(move || {
            p.selected_avatar()
                .map(|url| crate::kit::media::avatar(Some(&url), 26.).into_element())
        })
    };
    let more = move || {
        dynamic(move || {
            let commands = p.with_selected_row(Row::commands)?;
            (!commands.is_empty()).then(|| {
                toolbar_button(
                    ctx,
                    MORE_HORIZ,
                    "会话操作",
                    || false,
                    || false,
                    move || p.show_menu(commands.clone()),
                )
                .test_id("conversation-actions")
            })
        })
    };
    let back = move || {
        if p.menu.get_untracked() {
            p.dismiss_menu();
            return;
        }
        if !p.rail.key("back", false) && (peer.is_some() || !p.pop()) {
            close();
        }
    };
    on_back_press(move || {
        if p.account.get_untracked()
            || b.gallery.visible()
            || p.contacts_open.get_untracked()
            || p.report_target.with_untracked(Option::is_some)
        {
            return false;
        }
        back();
        true
    });
    shell.on_key(move |key| {
        if p.account.get_untracked()
            || b.gallery.visible()
            || p.contacts_open.get_untracked()
            || p.report_target.with_untracked(Option::is_some)
            || lifecycle() == Lifecycle::Background
        {
            return;
        }
        shell.note_key_event(key);
        if p.menu.get_untracked() {
            p.picker.key(key, move || p.dismiss_menu(), choose);
        } else if key == "back" {
            back()
        } else {
            if single() { chat } else { p }.key(step_key(key, false), close)
        }
    });
    view()
        .size_full()
        .bg(tokens::BG)
        .test_id("notifications")
        .child(
            view()
                .flex_1()
                .map(crate::kit::transition::reveal(
                    ctx,
                    move || p.account.get(),
                    move || p.menu.get() || p.contacts_open.get() || p.report_target.get().is_some(),
                ))
                .accessibility_elements_hidden(move || p.account.get() || p.menu.get())
                .child(toolbar(
                    ctx,
                    toolbar_button(
                        ctx,
                        BACK,
                        "返回",
                        move || p.focused(Focus::Back),
                        || false,
                        move || {
                            shell.note_touch_input();
                            back()
                        },
                    )
                    .test_id("notifications-back"),
                    when(
                        move || single() || ctx.get().is_phone(),
                        move || {
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .min_w_0()
                                .child(when(single, peer_avatar))
                                .child(
                                    label(
                                        move || {
                                            p.selected.with(|v| {
                                                v.as_ref()
                                                    .map_or("消息", MessagePage::title)
                                                    .to_owned()
                                            })
                                        },
                                        16.,
                                        tokens::INK,
                                    )
                                    .number_of_lines(1)
                                    .min_w_0(),
                                )
                        },
                    )
                    .otherwise(move || {
                        ScrollableTabs::new().view(
                            ctx,
                            move || {
                                let counts = p.badges.counts.get();
                                workspace::tabs(
                                    inbox.then_some(counts.conversations),
                                    NoticeKind::ALL
                                        .into_iter()
                                        .map(|kind| (kind.label(), counts.for_notice(kind))),
                                )
                            },
                            move || p.tab.get(),
                            move || p.focused(Focus::Tabs).then(|| p.tab.get()),
                            move |i| {
                                shell.note_touch_input();
                                p.select(i)
                            },
                        )
                    }),
                    when(single, more).otherwise(move || {
                        toolbar_button(
                            ctx,
                            REFRESH,
                            "刷新消息",
                            move || p.focused(Focus::Refresh),
                            || false,
                            move || {
                                shell.note_touch_input();
                                if split() && p.selected.get_untracked().is_some() {
                                    chat.refresh()
                                } else {
                                    p.refresh()
                                }
                            },
                        )
                        .test_id("notifications-refresh")
                    }),
                ))
                .child(when(
                    move || ctx.get().is_phone() && !single(),
                    move || {
                        let mut bar = view()
                            .w_full()
                            .flex_row()
                            .h(px(40.))
                            .border_b_1()
                            .border_color(tokens::BORDER);
                        for (i, title) in ["私信", "回复", "@我", "点赞", "通知"]
                            .into_iter()
                            .enumerate()
                        {
                            bar = bar.child(
                                crate::kit::tabs::fixed_tab(
                                    shell,
                                    title,
                                    move || p.tab.get() == i,
                                    move || p.focused(Focus::Tabs) && p.tab.get() == i,
                                    move || p.select(i),
                                )
                                .child(when(
                                    move || {
                                        let counts = p.badges.counts.get();
                                        if i == 0 {
                                            counts.conversations > 0
                                        } else {
                                            counts.for_notice(NoticeKind::ALL[i - 1]) > 0
                                        }
                                    },
                                    || {
                                        view()
                                            .absolute()
                                            .right(px(7.))
                                            .top(px(8.))
                                            .size(px(5.))
                                            .rounded(px(3.))
                                            .bg(tokens::ACCENT)
                                    },
                                ))
                                .bind_test_id(move || {
                                    if i == 0 {
                                        "notifications-inbox".to_owned()
                                    } else {
                                        format!("notifications-tab-{}", i - 1)
                                    }
                                }),
                            );
                        }
                        bar
                    },
                ))
                .child(
                    p.rail.body(
                        ctx,
                        view()
                            .flex_1()
                            .min_h_0()
                            .items_center()
                            .pr(move || px(ctx.get().overscan_padding().right))
                            .pb(move || {
                                px(ctx.get().overscan_padding().bottom.max(keyboard_height().0))
                            })
                            .child(
                                view()
                                    .flex_row()
                                    .w_full()
                                    .flex_1()
                                    .min_h_0()
                                    .justify_center()
                                    .map(crate::kit::transition::changes(ctx,
                                        move || (p.tab.get(), p.nested(), single()),
                                        crate::kit::transition::ordered,
                                    ))
                                    .child(when(
                                        move || !single(),
                                        move || {
                                            view()
                                                .flex_1()
                                                .min_h_0()
                                                .min_w_0()
                                                .max_w(move || {
                                                    px(if split() {
                                                        324.
                                                    } else if matches!(
                                                        p.page.get(),
                                                        MessagePage::Notices(_)
                                                    ) {
                                                        800.
                                                    } else {
                                                        ctx.get().safe_width()
                                                    })
                                                })
                                                .child(when(
                                                    move || {
                                                        inbox
                                                            && p.tab.get() == 0
                                                            && !single()
                                                            && !matches!(p.state.get(), State::Guest)
                                                    },
                                                    move || {
                                                        let chips = view()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(6.))
                                                            .children(
                                                                SessionFilter::ALL
                                                                    .into_iter()
                                                                    .enumerate()
                                                                    .map(|(idx, filter)| {
                                                                        controls::pill_button(
                                                                            ctx,
                                                                            None,
                                                                            filter.label(),
                                                                            || false,
                                                                            move || {
                                                                                p.page.with(|pg| {
                                                                                    SessionFilter::from_page(pg)
                                                                                        == Some(filter)
                                                                                })
                                                                            },
                                                                            move || {
                                                                                shell.note_touch_input();
                                                                                p.select_session_filter(filter);
                                                                            },
                                                                        )
                                                                        .test_id(&format!(
                                                                            "session-filter-{idx}"
                                                                        ))
                                                                    }),
                                                            );
                                                        view()
                                                            .test_id("notifications-session-filters")
                                                            .w_full()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(6.))
                                                            .px(px(10.))
                                                            .py(px(6.))
                                                            .border_b_1()
                                                            .border_color(tokens::hairline)
                                                            .child(
                                                                view()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .overflow_hidden()
                                                                    .child(
                                                                        scroll()
                                                                            .horizontal()
                                                                            .scrollbar(false)
                                                                            .w_full()
                                                                            .child(chips),
                                                                    ),
                                                            )
                                                            .child(
                                                                controls::pill_button(
                                                                    ctx,
                                                                    Some(PROFILE),
                                                                    "通讯录",
                                                                    || false,
                                                                    || false,
                                                                    move || {
                                                                        shell.note_touch_input();
                                                                        p.contacts_open.set(true);
                                                                    },
                                                                )
                                                                .test_id("notifications-contacts"),
                                                            )
                                                    },
                                                ))
                                                .child(when(
                                                    move || {
                                                        p.nested()
                                                            && p.page.with(|pg| {
                                                                SessionFilter::from_page(pg)
                                                                    .is_none()
                                                            })
                                                    },
                                                    move || {
                                                        label(
                                                            move || {
                                                                p.page.with(|page| {
                                                                    page.title().to_owned()
                                                                })
                                                            },
                                                            16.,
                                                            tokens::INK,
                                                        )
                                                    },
                                                ))
                                                .child(
                                                    crate::kit::tabs::swipe_tabs(
                                                        shell,
                                                        move |swipe| {
                                                            if single()
                                                                || p.menu.get_untracked()
                                                                || p.account.get_untracked()
                                                                || p.contacts_open.get_untracked()
                                                                || p.report_target
                                                                    .with_untracked(Option::is_some)
                                                                || b.gallery.visible()
                                                            {
                                                                return;
                                                            }
                                                            let count = NoticeKind::ALL.len()
                                                                + usize::from(inbox);
                                                            if let Some(next) = swipe
                                                                .adjacent(p.tab.get_untracked(), count)
                                                            {
                                                                p.select(next);
                                                            }
                                                        },
                                                    )
                                                    .flex_1()
                                                    .min_h_0()
                                                    .test_id("notifications-content")
                                                    .child(p.content()),
                                                )
                                        },
                                    ))
                                    .child(when(split, || view().w(px(1.)).bg(tokens::BORDER)))
                                    .child(
                                        when(
                                            move || p.selected.get().is_some(),
                                            move || {
                                                view()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .min_h_0()
                                                    .child(when(split, move || {
                                                        view()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(8.))
                                                            .child(peer_avatar())
                                                            .h(px(48.))
                                                            .px(px(14.))
                                                            .border_b_1()
                                                            .border_color(tokens::BORDER)
                                                            .child(
                                                                label(
                                                                    move || {
                                                                        chat.page.with(|v| {
                                                                            v.title().to_owned()
                                                                        })
                                                                    },
                                                                    16.,
                                                                    tokens::INK,
                                                                )
                                                                .number_of_lines(1)
                                                                .flex_1(),
                                                            )
                                                            .child(more())
                                                    }))
                                                    .map(crate::kit::transition::changes(ctx,
                                                        move || p.selected.get(),
                                                        |_, _| 0.,
                                                    ))
                                                    .child(chat.content())
                                                    .child(when(
                                                        move || {
                                                            chat.owner.get().is_some()
                                                                && matches!(
                                                                    chat.page.get(),
                                                                    MessagePage::Chat(..)
                                                                )
                                                                && !matches!(
                                                                    chat.state.get(),
                                                                    State::Guest
                                                                )
                                                        },
                                                        move || chat.composer(split),
                                                    ))
                                            },
                                        )
                                        .otherwise(
                                            move || {
                                                when(split, move || {
                                                    view()
                                                        .flex_1()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(label(
                                                            "选择会话查看私信",
                                                            14.,
                                                            tokens::MUTED,
                                                        ))
                                                })
                                            },
                                        ),
                                    ),
                            ),
                        move || p.account.get(),
                    ),
                ),
        )
        .child(when(p.menu, move || {
            p.picker.view(move || p.dismiss_menu(), choose)
        }))
        .child(when(p.contacts_open, move || {
            share::contacts_sheet(
                shell,
                move || p.contacts_open.set(false),
                move |id, name| {
                    p.open(Action::Open(MessagePage::Chat(id, name)));
                },
            )
        }))
        .child(dynamic(move || {
            p.report_target
                .get()
                .map(|target| untracked(move || p.report_sheet(target)))
        }))
        .child(when(p.account, move || {
            account::scoped_page(
                shell,
                Some(b),
                true,
                inbox.then_some(app_core::accounts::Purpose::Main),
                move || p.account.set(false),
            )
        }))
}

impl Panel {
    fn with_selected_row<T>(self, read: impl FnOnce(&Row) -> T) -> Option<T> {
        let index = self.selected_index.get()?;
        self.parent
            .map_or(self, |p| p.get())
            .rows
            .with(|rows| rows.get(index).map(read))
    }

    fn selected_avatar(self) -> Option<String> {
        if let Some(avatar) = self
            .with_selected_row(|row| match row {
                Row::Item(item) => item.avatar.clone(),
                Row::Notice(_) => None,
            })
            .flatten()
        {
            return Some(avatar);
        }
        if let Some(MessagePage::Chat(id, _)) = self.selected.get() {
            return self.browser.get().creator.avatar(id.uid());
        }
        None
    }

    fn focused(self, focus: Focus) -> bool {
        self.shell.keys.get() && !self.rail.focused() && self.focus.get() == focus
    }

    fn nested(self) -> bool {
        !matches!(
            self.page.get(),
            MessagePage::Inbox(SessionGroup::MAIN) | MessagePage::Notices(_)
        )
    }

    fn root(self) -> MessagePage {
        let i = self.tab.get_untracked();
        if !self.shell.tv {
            if i == 0 {
                return MessagePage::Inbox(SessionGroup::MAIN);
            }
            MessagePage::Notices(NoticeKind::ALL[i - 1])
        } else {
            MessagePage::Notices(NoticeKind::ALL[i])
        }
    }

    fn select_session_filter(self, filter: SessionFilter) {
        if let Some(parent) = self.parent {
            return parent.get().select_session_filter(filter);
        }
        let target = filter.page();
        if self.page.get_untracked() == target {
            return;
        }
        self.tab.set(0);
        self.stack.with(Vec::clear);
        if target != MessagePage::Inbox(SessionGroup::MAIN) {
            self.stack.with(|stack| stack.push(target));
        }
        self.reset_page();
    }

    fn select(self, i: usize) {
        if let Some(parent) = self.parent {
            return parent.get().select(i);
        }
        self.focus.set(Focus::Tabs);
        if self.tab.get_untracked() != i || self.nested() || self.selected.get_untracked().is_some()
        {
            self.tab.set(i);
            self.stack.with(Vec::clear);
            self.reset_page();
        }
    }

    fn reset_page(self) {
        self.selected.set(None);
        self.dismiss_menu();
        dismiss_keyboard();
        self.draft.set(String::new());
        self.status.set(String::new());
        self.page.set(
            self.stack
                .with(|stack| stack.last().cloned())
                .unwrap_or_else(|| self.root()),
        );
        self.load(false);
    }

    fn pop(self) -> bool {
        if self.selected.get_untracked().is_some() {
            let root = self.parent.map_or(self, |p| p.get());
            let index = self.selected_index.get_untracked();
            self.selected.set(None);
            if let Some(index) = index
                && self.shell.policy_untracked().content_width() < 840.
            {
                spawn_in(root.request.owner, async move {
                    next_frame().await;
                    if root.selected.try_get() == Some(None) {
                        root.list
                            .scroll_to_index(index as u32, Percentage(0.5), px(0.), false);
                    }
                });
            }
            return true;
        }
        if self.stack.with(Vec::pop).is_none() {
            return false;
        }
        self.reset_page();
        true
    }

    fn open(self, action: Action) {
        if let Some(parent) = self.parent {
            return parent.get().open(action);
        }
        let b = self.browser.get();
        let page = match action {
            Action::Image(image) => return b.gallery.show(vec![image], 0),
            Action::Open(page) => page,
            Action::Target(target) => match target {
                MessageTarget::Notices(kind) => {
                    let index = NoticeKind::ALL
                        .iter()
                        .position(|n| *n == kind)
                        .unwrap_or_default();
                    return self.select(index + usize::from(!self.shell.tv));
                }
                MessageTarget::Content(link) => {
                    if let Some(target) = Target::from_link(link) {
                        b.sheet.set(None);
                        b.open(target);
                    } else {
                        b.notify("无法打开此内容");
                    }
                    return;
                }
                MessageTarget::Web(url) => {
                    b.shell.open_web(
                        crate::features::web::WebRequest::link(url.to_string())
                            .on_error(move |msg| b.notify(msg.to_owned())),
                    );
                    return;
                }
                MessageTarget::Conversation(id) => MessagePage::Chat(id, id.uid().to_string()),
                MessageTarget::FanGroupAssistant => MessagePage::Assistant,
            },
        };
        if self.shell.tv || self.page.get_untracked() == page {
            return;
        }
        if page.chronological() {
            self.selected.set(Some(page));
            return;
        }
        self.tab.set(0);
        self.stack.with(|stack| {
            if stack.len() >= 8 {
                stack.remove(0);
            }
            stack.push(page);
        });
        self.reset_page();
    }

    fn refresh(self) {
        self.badges.refresh(self.shell);
        self.request_page(
            false,
            self.shell.policy_untracked().is_tablet() && !self.page.get_untracked().chronological(),
        );
    }

    fn load(self, append: bool) {
        self.request_page(append, false);
    }

    fn load_notice_emotes(self, owner: NonZeroU64) {
        let Some(source) = self
            .emote_queue
            .with(|queue| self.emotes.with_untracked(|map| queue.start(map)))
        else {
            return;
        };
        self.shell.load(
            self.emote_request,
            Priority::Background,
            move |app| messages::emotes(app, owner, source),
            move |result| {
                self.emote_queue.with(NoticeEmoteQueue::finish);
                match result {
                    Ok(images) => self.emotes.update(|map| map.insert(source, images)),
                    Err(error) => log::debug!("notification emotes: {}", error.diagnostic()),
                }
                self.load_notice_emotes(owner);
            },
        );
    }

    fn request_page(self, append: bool, keep: bool) {
        let page = self.page.get_untracked();
        let chronological = page.chronological();
        let owner = self.owner.get_untracked();
        if !append {
            if self.parent.is_none() {
                self.emote_request.cancel();
                self.emote_queue.replace(NoticeEmoteQueue::default());
            }
            self.revision.update(|n| *n += 1);
            if !keep {
                self.rows.set(Vec::new());
            }
            self.next.replace(None);
            self.focus.set(Focus::Tabs);
        }
        let cursor = self.next.get();
        self.state.set(State::Loading);
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| messages::read(app, page, owner, cursor),
            move |result| match result {
                Ok(page) => {
                    self.owner.set(Some(page.owner));
                    if matches!(self.page.get_untracked(), MessagePage::Notices(_)) {
                        self.emote_queue.with(|queue| {
                            for row in &page.rows {
                                if let Row::Notice(notice) = row {
                                    queue.push(notice);
                                }
                            }
                        });
                        self.load_notice_emotes(page.owner);
                    }
                    let start = self.rows.with_untracked(Vec::len);
                    let added = page.rows.len();
                    self.next.replace(page.next);
                    self.rows.update(|rows| {
                        if keep {
                            *rows = page.rows;
                        } else if chronological {
                            rows.splice(..0, page.rows);
                        } else {
                            rows.extend(page.rows)
                        }
                    });
                    self.state.set(State::Ready);
                    if let Some(receipt) = page.receipt
                        && !self.shell.tv
                    {
                        self.acknowledge(receipt);
                    }
                    if chronological && added > 0 {
                        let at = if append {
                            added.saturating_sub(1)
                        } else {
                            self.rows.with_untracked(Vec::len) - 1
                        };
                        let current = self.page.get_untracked();
                        spawn(async move {
                            next_frame().await;
                            if self.page.try_get() == Some(current) {
                                self.list
                                    .scroll_to_index(at as u32, Percentage(1.), px(0.), false);
                            }
                        });
                    } else if append && added > 0 && self.focus.get_untracked() == Focus::Action {
                        self.move_to(Focus::Row(start));
                    }
                }
                Err(error) if error.needs_sign_in() => {
                    self.rows.set(Vec::new());
                    self.next.replace(None);
                    self.owner.set(None);
                    self.draft.set(String::new());
                    self.state.set(State::Guest);
                }
                Err(error) => {
                    log::warn!("messages: {}", error.diagnostic());
                    self.state.set(State::Failed(describe(&error)));
                }
            },
        );
    }

    fn action(self) {
        match self.state.get_untracked() {
            State::Guest if self.shell.secure_storage => self.account.set(true),
            State::Failed(_) => self.load(self.next.get().is_some()),
            State::Ready if self.next.get().is_some() => self.load(true),
            _ => {}
        }
    }

    fn has_action(self) -> bool {
        match self.state.get() {
            State::Guest => self.shell.secure_storage,
            State::Failed(_) => true,
            State::Ready => self.next.get().is_some(),
            State::Loading => false,
        }
    }

    fn move_to(self, focus: Focus) {
        self.focus.set(focus);
        if focus == Focus::Action && !self.page.get_untracked().chronological() {
            self.list.scroll_to_end(false);
        }
        if let Focus::Row(index) = focus {
            self.list
                .scroll_to_index(index as u32, Percentage(0.5), px(0.), false);
        }
    }

    fn key(self, key: &str, close: impl Fn()) {
        let focus = self.focus.get_untracked();
        if self.rail.key(key, focus == Focus::Back) {
            return;
        }
        let i = self.tab.get_untracked();
        let len = self.rows.with_untracked(Vec::len);
        let next = match (focus, key) {
            (Focus::Back, "ok") => {
                if !self.pop() {
                    close();
                }
                return;
            }
            (Focus::Row(i), "menu") if !self.shell.tv => {
                if let Some(commands) = self
                    .rows
                    .with_untracked(|rows| rows.get(i).map(Row::commands))
                {
                    self.show_menu(commands);
                }
                return;
            }
            (Focus::Row(i), "ok") => {
                if let Some(action) = self
                    .rows
                    .with_untracked(|rows| rows.get(i).and_then(Row::action))
                {
                    self.open(action);
                }
                return;
            }
            (Focus::Refresh, "ok") => return self.refresh(),
            (Focus::Tabs, "left") if i > 0 => return self.select(i - 1),
            (Focus::Tabs, "right")
                if i + 1 < NoticeKind::ALL.len() + usize::from(!self.shell.tv) =>
            {
                return self.select(i + 1);
            }
            (Focus::Tabs, "left") => Focus::Back,
            (Focus::Tabs, "right") => Focus::Refresh,
            (Focus::Back, "right") | (Focus::Refresh, "left") => Focus::Tabs,
            (Focus::Action, "ok") => return self.action(),
            (Focus::Action, "up") if len > 0 => Focus::Row(len - 1),
            (Focus::Row(n), "up") if n > 0 => Focus::Row(n - 1),
            (Focus::Row(n), "down") if n + 1 < len => Focus::Row(n + 1),
            (Focus::Row(_) | Focus::Action, "left") => {
                self.rail.key("rail", false);
                return;
            }
            (Focus::Row(_) | Focus::Action, "up") => Focus::Tabs,
            (Focus::Tabs | Focus::Back | Focus::Refresh, "down" | "ok") if len > 0 => Focus::Row(0),
            (_, "down") if self.has_action() => Focus::Action,
            _ => return,
        };
        self.move_to(next);
    }

    fn content(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let press = move || {
            self.shell.note_touch_input();
            self.action()
        };
        let focused = move || self.focused(Focus::Action);
        when(
            move || self.rows.with(Vec::is_empty),
            move || {
                dynamic(move || match self.state.get() {
                    State::Loading => Notice::Loading.panel(ctx, "正在加载消息", None),
                    State::Guest if self.shell.secure_storage => Notice::SignIn
                        .panel(
                            ctx,
                            "登录以查看消息",
                            Some("接收私信、评论回复、点赞与系统提醒。".into()),
                        )
                        .child(
                            button(
                                ctx,
                                None,
                                "登录主账号",
                                ButtonVariant::Primary,
                                focused,
                                || false,
                                || true,
                                press,
                            )
                            .test_id("notifications-login"),
                        ),
                    State::Guest => Notice::SignIn.panel(ctx, "请先登录主账号", None),
                    State::Failed(message) => {
                        Notice::Error.action(ctx, message, "重试", focused, press)
                    }
                    State::Ready if self.next.get().is_some() => {
                        Notice::Empty.action(ctx, "本页暂无消息", "加载更多", focused, press)
                    }
                    State::Ready => Notice::Empty.panel(
                        ctx,
                        if matches!(self.page.get(), MessagePage::Notices(_)) {
                            "暂无通知"
                        } else {
                            "暂无消息"
                        },
                        None,
                    ),
                })
            },
        )
        .otherwise(move || {
            let history = self.page.get_untracked().chronological();
            let status = dynamic(move || match self.state.get() {
                State::Loading => Some(Notice::Loading.inline(ctx, "正在加载消息")),
                State::Failed(message) => Some(
                    view()
                        .items_center()
                        .child(Notice::Error.inline(ctx, message))
                        .child(pill_button(ctx, None, "重试", focused, || false, press)),
                ),
                _ if self.has_action() => Some(view().items_center().py(px(5.)).child(button(
                    ctx,
                    None,
                    if self.page.get().chronological() {
                        "更早的消息"
                    } else {
                        "加载更多"
                    },
                    ButtonVariant::Outlined,
                    focused,
                    || false,
                    || true,
                    press,
                ))),
                _ if !history => Some(view().items_center().py(px(14.)).child(label(
                    "已加载全部",
                    12.,
                    tokens::META,
                ))),
                _ => None,
            });
            let can_pull = ctx.get_untracked().is_tablet() && !history;
            let pull = animated_value(0.0);
            let refreshing =
                move || self.state.get() == State::Loading && self.next.get().is_none();
            let list = workspace::rows(move || self.rows.with(Vec::len), move |at| self.row(at))
                .element_ref(&self.list)
                .when(can_pull, |v| {
                    v.refreshing(refreshing)
                        .pull_value(&pull)
                        .refresh_indicator(Some(px(ui_nsh_widgets::status::pull_refresh_height())))
                        .on_refresh(move || self.refresh())
                })
                .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input());
            let list = if history {
                list.header(status)
            } else {
                list.footer(status)
                    .load_more_threshold(0.25)
                    .on_load_more(move || {
                        if self.state.get_untracked() == State::Ready
                            && self.next.get().is_some()
                            && !self.shell.tv
                        {
                            self.load(true);
                        }
                    })
            };
            view().relative().flex_1().min_h_0().child(list).child(
                can_pull.then(|| ui_nsh_widgets::status::pull_refresh_indicator(pull, refreshing)),
            )
        })
    }

    fn row(self, at: Position) -> View {
        view().child(dynamic(move || {
            self.render_row(at, list_item(self.rows, at)?)
        }))
    }
    fn render_row(self, at: Position, n: Row) -> Option<View> {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Row(at.index()));
        let action = n.action();
        let commands = if !self.shell.tv {
            n.commands()
        } else {
            Vec::new()
        };
        let selected = self.parent.is_none() && self.selected_index.get() == Some(at.index());
        let card = match n {
            Row::Notice(n) => notification_card(ctx, *n, self.emotes, focused, move |target| {
                self.open(Action::Target(target))
            }),
            Row::Item(item) if self.parent.is_none() => {
                let messages::MessageItem {
                    title,
                    content,
                    timestamp,
                    unread,
                    avatar,
                    ..
                } = *item;
                let card = workspace::Conversation {
                    name: title,
                    avatar,
                    preview: content,
                    timestamp,
                    unread,
                    selected,
                }
                .render();
                focus_card_chrome(card, ctx, focused, tokens::radius::SM)
            }
            Row::Item(item) => {
                let messages::MessageItem {
                    title,
                    content,
                    timestamp,
                    outgoing,
                    system,
                    cover,
                    runs,
                    system_segments,
                    ..
                } = *item;
                let avatar = self.selected_avatar();
                let show_time = !timestamp.is_empty()
                    && self.rows.with(|rows| {
                        let previous = at.index().checked_sub(1).and_then(|i| rows.get(i));
                        !matches!(previous, Some(Row::Item(item)) if item.timestamp == timestamp)
                    });
                let picture = match &action {
                    Some(Action::Image(p)) => Some(
                        mobile_client::rich::width_thumbnail(&p.url, 576)
                            .unwrap_or_else(|| p.url.clone()),
                    ),
                    _ => None,
                };
                let body = if system {
                    if !system_segments.is_empty() && !ctx.get_untracked().is_tv() {
                        system_segments
                            .into_iter()
                            .map(|segment| match segment {
                                app_core::messages::SystemNoticeSegment::Link { label, target } => {
                                    RichRun::link(label, target)
                                }
                                other => RichRun::Plain(other.text().to_owned()),
                            })
                            .collect()
                    } else if content.is_empty() {
                        vec![]
                    } else {
                        vec![RichRun::Plain(content)]
                    }
                } else if picture.is_none() {
                    inline_runs(content, runs)
                } else {
                    vec![]
                };
                let outgoing = outgoing && !system;
                let card = workspace::Bubble {
                    outgoing,
                    system,
                    name: (!system && !outgoing && self.page.with(|p| p.title() != title))
                        .then_some(title),
                    avatar: if system || outgoing { None } else { avatar },
                    timestamp: show_time.then_some(timestamp),
                    cover,
                    body,
                    image: picture,
                    hint: match &action {
                        Some(Action::Target(MessageTarget::Web(url))) if !system => {
                            if mobile_client::web::is_allowed_url(url.as_str()) {
                                "查看详情 ↗".into()
                            } else {
                                "在浏览器打开 ↗".into()
                            }
                        }
                        _ => String::new(),
                    },
                }
                .render(
                    move || {
                        self.rail.content_width(ctx.get())
                            - if self.split.get() { 325. } else { 0. }
                    },
                    14.,
                    move |target| self.open(Action::Target(target)),
                );
                if system {
                    focus_ring_only(card, ctx, focused, tokens::radius::SM)
                } else {
                    focus_card_chrome(card, ctx, focused, tokens::radius::SM)
                }
            }
        };
        let card = if let Some(action) = action {
            card.role(AccessibilityRole::Button).on_press(move || {
                self.shell.note_touch_input();
                self.open(action.clone());
            })
        } else {
            card
        };
        Some(
            view()
                .when(self.parent.is_none(), |v| {
                    v.border_b_1().border_color(tokens::BORDER)
                })
                .when(selected, |v| v.bg(tokens::HOVER))
                .child(if commands.is_empty() {
                    card
                } else {
                    card.on_long_press(move || {
                        self.shell.note_touch_input();
                        self.show_menu(commands.clone())
                    })
                }),
        )
    }
}

fn inline_runs(
    content: String,
    runs: Vec<mobile_client::rich::Run>,
) -> Vec<RichRun<MessageTarget>> {
    use mobile_client::rich::Run;
    if runs.is_empty() {
        return vec![RichRun::Plain(content)];
    }
    runs.into_iter()
        .map(|run| match run {
            Run::Text(s) | Run::Link { label: s, .. } => RichRun::Plain(s),
            Run::Emote {
                source,
                label,
                large,
            } => RichRun::Emote {
                source,
                label,
                large,
            },
        })
        .collect()
}

fn notification_card(
    ctx: Memo<UiContext>,
    mut n: Notification,
    emotes: Signal<NoticeEmotes>,
    focused: impl Fn() -> bool + Copy + 'static,
    open: impl Fn(MessageTarget) + Copy + 'static,
) -> View {
    let actor = n
        .actors
        .first()
        .map(|a| a.name.as_str())
        .unwrap_or_default();
    let liked = n.kind == NoticeKind::Like;
    let heading = if actor.is_empty() {
        n.title.clone()
    } else if liked {
        let what = match n.subject {
            NoticeSubject::Comment => "评论",
            NoticeSubject::Dynamic => "动态",
            NoticeSubject::Video => "视频",
            NoticeSubject::Unknown => "内容",
        };
        let count = n.likes.max(n.actors.len() as u64);
        let suffix = if count > 1 {
            format!(" 等 {count} 人赞了你的{what}")
        } else {
            format!(" 赞了你的{what}")
        };
        format!("{actor}{suffix}")
    } else {
        actor.to_owned()
    };
    let system = n.kind == NoticeKind::System;
    if n.kind == NoticeKind::Mention && n.content.trim().is_empty() {
        n.content = match n.subject {
            NoticeSubject::Comment => "在评论中 @了你",
            NoticeSubject::Dynamic => "在动态中 @了你",
            NoticeSubject::Video => "在视频中 @了你",
            NoticeSubject::Unknown => "@了你",
        }
        .into();
    }
    let prose = |s: String| {
        let runs = emotes.with(|map| messages::inline_runs(&s, map.images()));
        inline_runs(s, runs)
    };
    let quoted = if liked && n.quoted_reply.is_none() {
        if n.content.trim().is_empty() && !actor.is_empty() {
            Some(n.title)
        } else {
            Some(std::mem::take(&mut n.content))
        }
    } else {
        n.quoted_reply
    };
    let c = ctx.get();
    let body = if system && !n.system_segments.is_empty() && !c.is_tv() {
        n.system_segments
            .into_iter()
            .map(|segment| match segment {
                app_core::messages::SystemNoticeSegment::Link { label, target } => {
                    RichRun::link(label, target)
                }
                other => RichRun::Plain(other.text().to_owned()),
            })
            .collect()
    } else if n.content.is_empty() {
        vec![]
    } else {
        prose(n.content)
    };
    let card = workspace::Notice {
        heading,
        avatar: n.actors.first().and_then(|a| a.avatar.clone()),
        timestamp: n.timestamp,
        system,
        body,
        quote: quoted
            .filter(|s| !s.is_empty())
            .map(prose)
            .unwrap_or_default(),
        cover: catalog::cover_url(n.cover.as_deref(), 160, false),
    }
    .render(
        if c.is_tv() {
            TypeScale::for_distance(c.distance).body
        } else {
            14.
        },
        if c.is_phone() { 46. } else { 72. },
        open,
    );
    focus_card_chrome(card, ctx, focused, tokens::radius::SM)
}
#[cfg(test)]
mod tests;
