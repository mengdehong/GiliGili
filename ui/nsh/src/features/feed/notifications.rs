mod actions;

use super::*;
use crate::kit::{
    ScrollableTabs, TabItem,
    controls::{ButtonVariant, button, pill_button},
    focus::focus_card_chrome,
    navigation::{toolbar, toolbar_button},
};
use crate::picker::Picker;
use app_core::messages::{
    MessageTarget, NoticeKind, NoticeSubject, Notification, SessionGroup, UnreadCounts,
};
use mobile_client::messages::Command;
use mobile_client::messages::{self, Action, Cursor as MessageCursor, Page as MessagePage, Row};
use std::num::NonZeroU64;

#[derive(Clone, Copy)]
pub(super) struct Badges {
    incoming: Signal<UnreadCounts>,
    counts: Memo<UnreadCounts>,
    pub(super) total: Memo<u64>,
    request: Task,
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
                let counts = counts.get();
                unread_total(counts).saturating_add(if !shell.tv {
                    counts.conversations
                } else {
                    0
                })
            }),
            request: Task::new(),
        };
        effect(move || {
            let _ = shell.identity_epoch.get();
            badges.request.cancel();
            incoming.set(UnreadCounts::default());
            if lifecycle() == Lifecycle::Active {
                badges.refresh(shell);
            }
        });
        badges
    }

    fn refresh(self, shell: Shell) {
        shell.load(
            self.request,
            Priority::Background,
            |app| {
                let Some(client) = app.selected_messages_client()? else {
                    return Ok(UnreadCounts::default());
                };
                client.unread()
            },
            move |result| match result {
                Ok(counts) => self.incoming.set(counts),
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
    emotes: Signal<messages::Emotes>,
    parent: Option<Stored<Panel>>,
    detail_menu: Stored<bool>,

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
    let root_page = signal(if inbox {
        MessagePage::Inbox(SessionGroup::MAIN)
    } else {
        MessagePage::Notices(NoticeKind::Reply)
    });
    let split = computed(move || {
        let c = ctx.get();
        c.is_tablet()
            && c.content_width() >= 840.
            && c.safe_width() > c.safe_height()
            && matches!(root_page.get(), MessagePage::Inbox(_))
            && peer.is_none()
    });
    let p = Panel {
        emotes: signal_with(messages::Emotes::new(), SignalEquals::Never),
        split,
        selected,
        selected_index,
        parent: None,
        detail_menu: stored(false),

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
        tab: signal(0),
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
    let emote_request = Task::new();
    let requested = stored(false);
    effect(move || {
        if let Some(owner) = p.owner.get()
            && matches!(
                p.page.get(),
                MessagePage::Notices(NoticeKind::Like | NoticeKind::Mention | NoticeKind::Reply)
            )
            && !requested.replace(true)
        {
            shell.load(
                emote_request,
                Priority::Background,
                move |app| messages::emotes(app, owner),
                move |result| {
                    if let Ok(map) = result {
                        p.emotes.set(map)
                    } else {
                        requested.replace(false);
                    }
                },
            );
        }
    });
    let initial = stored(peer);
    effect(move || {
        let _ = shell.identity_epoch.get();
        untracked(move || {
            emote_request.cancel();
            requested.replace(false);
            p.emotes.set(messages::Emotes::new());
            p.stack.with(Vec::clear);
            p.owner.set(None);
            p.sending.set(false);
            p.reset_page();
            if let Some(uid) = initial.replace(None) {
                p.selected.set(Some(MessagePage::Chat(
                    app_core::messages::ConversationId::direct(uid),
                    b.creator.title(uid),
                )));
            }
        });
    });
    effect(move || {
        let selected = p.selected.get();
        untracked(move || {
            dismiss_keyboard();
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
        if p.account.get_untracked() || b.gallery.visible() {
            return false;
        }
        back();
        true
    });
    on_host_event("giligili.key", move |event| {
        if p.account.get_untracked() || b.gallery.visible() || lifecycle() == Lifecycle::Background
        {
            return;
        }
        if let Some(key) = event.as_str() {
            shell.note_key_event(key);
            if p.menu.get_untracked() {
                p.picker.key(key, move || p.dismiss_menu(), choose);
            } else if key == "back" {
                back()
            } else {
                if single() { chat } else { p }.key(step_key(key, false), close)
            }
        }
    });
    view()
        .size_full()
        .bg(tokens::BG)
        .test_id("notifications")
        .child(
            view()
                .flex_1()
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
                                let mut tabs: Vec<_> = NoticeKind::ALL
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, kind)| {
                                        let tab = TabItem::new(kind.label())
                                            .with_test_id(format!("notifications-tab-{i}"));
                                        let count = p.badges.counts.get().for_notice(kind);
                                        if count == 0 {
                                            tab
                                        } else {
                                            tab.with_badge(if count > 99 {
                                                "99+".to_owned()
                                            } else {
                                                count.to_string()
                                            })
                                        }
                                    })
                                    .collect();
                                if inbox {
                                    let tab =
                                        TabItem::new("私信").with_test_id("notifications-inbox");
                                    let count = p.badges.counts.get().conversations;
                                    tabs.insert(
                                        0,
                                        if count == 0 {
                                            tab
                                        } else {
                                            tab.with_badge(if count > 99 {
                                                "99+".to_owned()
                                            } else {
                                                count.to_string()
                                            })
                                        },
                                    );
                                }
                                tabs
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
                                                    move || p.nested(),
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
                                                .child(p.content())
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
        self.with_selected_row(|row| match row {
            Row::Item(item) => item.avatar.clone(),
            Row::Notice(_) => None,
        })?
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
                spawn(async move {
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
                    spawn(async move {
                        if !open_url(url.to_string()).await {
                            b.notify("无法打开链接");
                        }
                    });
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

    fn request_page(self, append: bool, keep: bool) {
        let page = self.page.get_untracked();
        let chronological = page.chronological();
        let owner = self.owner.get_untracked();
        if !append {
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
                _ if self.has_action() => Some(
                    view().items_center().py(px(5.)).child(
                        view()
                            .border_1()
                            .border_color(tokens::BORDER)
                            .rounded(px(18.))
                            .child(pill_button(
                                ctx,
                                None,
                                if self.page.get().chronological() {
                                    "更早的消息"
                                } else {
                                    "加载更多"
                                },
                                focused,
                                || false,
                                press,
                            )),
                    ),
                ),
                _ if !history => Some(view().items_center().py(px(14.)).child(label(
                    "已加载全部",
                    12.,
                    tokens::META,
                ))),
                _ => None,
            });
            let list = list(move || self.rows.with(Vec::len), move |at| self.row(at))
                .element_ref(&self.list)
                .when(ctx.get_untracked().is_tablet() && !history, |v| {
                    v.refreshing(move || {
                        self.state.get() == State::Loading && self.next.get().is_none()
                    })
                    .on_refresh(move || self.refresh())
                })
                .flex_1()
                .estimated_item_size(px(100.))
                .scrollbar(false)
                .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input());
            if history {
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
            }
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
                let card = view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(12.))
                    .child(crate::kit::media::avatar(avatar.as_deref(), 38.))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(
                                        label(title, 14., tokens::INK)
                                            .number_of_lines(1)
                                            .flex_1()
                                            .min_w_0(),
                                    )
                                    .child(label(timestamp, 11., tokens::MUTED)),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        label(
                                            content.replace(['\r', '\n'], " "),
                                            13.,
                                            tokens::MUTED,
                                        )
                                        .number_of_lines(1)
                                        .flex_1()
                                        .min_w_0(),
                                    )
                                    .child((unread > 0 && !selected).then(|| {
                                        view().size(px(6.)).rounded(px(3.)).bg(tokens::ACCENT)
                                    })),
                            ),
                    );
                focus_card_chrome(card, ctx, focused, tokens::radius::SM)
            }
            Row::Item(item) => {
                let messages::MessageItem {
                    title,
                    content,
                    timestamp,
                    outgoing,
                    cover,
                    runs,
                    ..
                } = *item;
                let avatar = self.selected_avatar();
                let show_time = !timestamp.is_empty()
                    && self.rows.with(|rows| {
                        let previous = at.index().checked_sub(1).and_then(|i| rows.get(i));
                        !matches!(previous, Some(Row::Item(item)) if item.timestamp == timestamp)
                    });
                let picture = match &action {
                    Some(Action::Image(p)) => Some(p.url.clone()),
                    _ => None,
                };
                let bubble = view()
                    .min_w_0()
                    .max_w(move || {
                        let c = ctx.get();
                        let width =
                            self.rail.content_width(c) - if self.split.get() { 325. } else { 0. };
                        px((width * 0.71).clamp(120., 540.))
                    })
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .when(outgoing, |v| v.rounded_tr(px(4.)))
                    .when(!outgoing, |v| v.rounded_tl(px(4.)))
                    .border_1()
                    .border_color(tokens::BORDER)
                    .bg(move || {
                        if outgoing {
                            tokens::ACCENT.rgba().opacity(0.18)
                        } else {
                            tokens::HOVER.rgba()
                        }
                    })
                    .gap(px(6.))
                    .child(cover.map(|url| {
                        view()
                            .rounded(px(7.))
                            .overflow_hidden()
                            .w(px(190.))
                            .h(px(107.))
                            .child(
                                image(ImageSrc::from(url))
                                    .size_full()
                                    .object_fit(ResizeMode::Cover),
                            )
                    }))
                    .child(picture.clone().map(|url| {
                        view()
                            .rounded(px(7.))
                            .overflow_hidden()
                            .w(px(164.))
                            .h(px(130.))
                            .child(
                                image(ImageSrc::from(url))
                                    .size_full()
                                    .object_fit(ResizeMode::Contain),
                            )
                    }))
                    .child(picture.is_none().then(|| {
                        let body = inline_text(content, runs, 17.);
                        body.text_size(px(14.))
                            .line_height(px(20.5))
                            .text_color(tokens::INK)
                    }))
                    .child(
                        matches!(action, Some(Action::Target(MessageTarget::Web(_))))
                            .then(|| label("在浏览器打开 ↗", 12., tokens::ACCENT)),
                    );
                let card = view()
                    .px(px(10.))
                    .py(px(7.))
                    .gap(px(6.))
                    .child(show_time.then(|| {
                        view()
                            .items_center()
                            .child(label(timestamp, 11., tokens::META))
                    }))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(8.))
                            .when(outgoing, |v| v.justify_end())
                            .child(
                                (!outgoing)
                                    .then(|| crate::kit::media::avatar(avatar.as_deref(), 32.)),
                            )
                            .child(
                                view()
                                    .min_w_0()
                                    .gap(px(3.))
                                    .child(
                                        (!outgoing && self.page.with(|p| p.title() != title))
                                            .then(|| label(title, 12., tokens::MUTED)),
                                    )
                                    .child(bubble),
                            ),
                    );
                focus_card_chrome(card, ctx, focused, tokens::radius::SM)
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

fn inline_text(content: String, runs: Vec<mobile_client::rich::Run>, size: f32) -> Text {
    use mobile_client::rich::Run;
    if runs.is_empty() {
        text(content)
    } else {
        text("").children(runs.into_iter().map(|run| {
            match run {
                Run::Text(s) | Run::Link(s, _) => text(s).into_element(),
                Run::Emote { source, label, .. } => image(ImageSrc::from(source))
                    .label(label)
                    .object_fit(ResizeMode::Contain)
                    .size(px(size))
                    .into_element(),
            }
        }))
    }
}

fn notification_card(
    ctx: Memo<UiContext>,
    mut n: Notification,
    emotes: Signal<messages::Emotes>,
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
        text(n.title.clone())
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
        text("")
            .child(
                text(actor.to_owned())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens::INK),
            )
            .child(
                text(suffix)
                    .text_color(tokens::MUTED)
                    .font_weight(FontWeight::NORMAL),
            )
    } else {
        text(actor.to_owned())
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
    let prose = |s: String, size| {
        let runs = emotes.with(|map| messages::inline_runs(&s, map));
        inline_text(s, runs, size)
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
    let scale = move || TypeScale::for_distance(ctx.get().distance);
    let cover = catalog::cover_url(n.cover.as_deref(), 160, false);
    let card = view()
        .flex_row()
        .gap(px(10.))
        .px(px(12.))
        .py(px(12.))
        .child((!system).then(|| {
            crate::kit::media::avatar(n.actors.first().and_then(|a| a.avatar.as_deref()), 36.)
        }))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .gap(px(if system { 5. } else { 6. }))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            heading
                                .min_w_0()
                                .flex_1()
                                .number_of_lines(if system || liked { 3 } else { 1 })
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    tokens::INK.rgba().opacity(if system || liked {
                                        1.
                                    } else {
                                        0.78
                                    })
                                })
                                .text_size(move || {
                                    px(if ctx.get().is_tv() {
                                        scale().body
                                    } else if system {
                                        14.5
                                    } else {
                                        13.
                                    })
                                }),
                        )
                        .child(
                            text(n.timestamp)
                                .text_color(tokens::META)
                                .text_size(move || {
                                    px(if ctx.get().is_tv() {
                                        scale().meta
                                    } else {
                                        11.5
                                    })
                                })
                                .flex_none(),
                        ),
                )
                .child((!n.content.is_empty()).then(|| {
                    let body = if system && !n.system_segments.is_empty() && !ctx.get().is_tv() {
                        text("").children(n.system_segments.into_iter().map(|segment| {
                            match segment {
                                app_core::messages::SystemNoticeSegment::Link { label, target } => {
                                    text(label)
                                        .text_color(tokens::ACCENT)
                                        .on_press(move || open(target.clone()))
                                }
                                other => text(other.text().to_owned()),
                            }
                        }))
                    } else {
                        prose(n.content, 17.)
                    };
                    let size = move || {
                        if ctx.get().is_tv() {
                            scale().body
                        } else if system {
                            13.
                        } else {
                            14.5
                        }
                    };
                    body.line_height(move || px(size() * if system { 1.45 } else { 1.42 }))
                        .text_size(move || px(size()))
                        .text_color(move || {
                            tokens::INK.rgba().opacity(if system { 0.78 } else { 1. })
                        })
                }))
                .child(quoted.filter(|q| !q.is_empty()).map(|q| {
                    view()
                        .border_l(px(2.))
                        .border_color(tokens::BORDER)
                        .pl(px(8.))
                        .child(
                            prose(q, 15.)
                                .line_height(move || {
                                    px(if ctx.get().is_tv() {
                                        scale().label * 1.4
                                    } else {
                                        17.5
                                    })
                                })
                                .text_size(move || {
                                    px(if ctx.get().is_tv() {
                                        scale().label
                                    } else {
                                        12.5
                                    })
                                })
                                .text_color(tokens::MUTED),
                        )
                })),
        )
        .child(cover.map(|url| {
            view()
                .w(move || px(if ctx.get().is_phone() { 46. } else { 72. }))
                .h(px(44.))
                .rounded(px(6.))
                .overflow_hidden()
                .child(
                    image(ImageSrc::from(url))
                        .size_full()
                        .object_fit(ResizeMode::Cover),
                )
        }));
    focus_card_chrome(card, ctx, focused, tokens::radius::SM)
}

#[cfg(test)]
mod tests;
